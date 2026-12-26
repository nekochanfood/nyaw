//! 変換関数の単体テストと、テスト専用の D-Bus（`dbus-daemon`）に立てたモックのポータルでの検証。ユーザーのセッション
//! バスには接続しない。モックのポータルは復元用トークンを返さないため、ユーザーの保存した選択も書き換えない。

use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
    sync::{atomic::AtomicUsize, mpsc},
};

use reis::request::EisRequest;
use zbus::{
    Connection, ObjectServer,
    connection::Builder,
    fdo, interface,
    message::Header,
    wire::{OwnedFd as BusFd, OwnedObjectPath, OwnedVariant, Variant},
};

use super::*;
use crate::linux::eis::tests::{KEYS, LEFT, Server, ok};

const PATH: &str = "/org/freedesktop/portal/desktop";
const KEYBOARD: u32 = 1;
const POINTER: u32 = 2;
/// カーソルの表示方法。
const HIDDEN: u32 = 1;
const EMBEDDED: u32 = 2;
const METADATA: u32 = 4;

/// テスト専用のセッションバス。ドロップすると停止する。
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("the tests need dbus-daemon on PATH");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Self { daemon, address }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// モックのポータルの振る舞い。
#[derive(Clone, Copy)]
struct Setup {
    /// RemoteDesktop の版。`None` なら提供しない。
    remote: Option<u32>,
    cursor_modes: u32,
    /// 許可する操作。
    devices: u32,
    /// 共有するモニターの左上の位置。
    streams: &'static [(i32, i32)],
    /// 2回目以降の開始要求で共有するモニター。`None` なら `streams` と同じ。
    then_streams: Option<&'static [(i32, i32)]>,
    /// 開始要求の応答（0は成功、1は取り消し）。
    response: u32,
    /// 2回目以降の開始要求の応答。`None` なら `response` と同じ。
    then: Option<u32>,
    /// 何回目（0から）の `SelectSources` の応答でキャプチャーが閉じられるか。
    close_on_select: Option<usize>,
    /// 最初の開始の要求の応答で、取り込みが閉じられる。
    close_on_start: bool,
    /// libei で接続できる。
    eis: bool,
    /// 開くときに渡す復元用のトークン。
    restore_token: Option<&'static str>,
    /// 開始の応答に復元用のトークンを含める。
    return_token: bool,
    reject_release: Option<i32>,
}

const SETUP: Setup = Setup {
    remote: Some(2),
    cursor_modes: HIDDEN | EMBEDDED | METADATA,
    devices: KEYBOARD | POINTER,
    streams: &[(0, 0)],
    then_streams: None,
    response: 0,
    then: None,
    close_on_select: None,
    close_on_start: false,
    eis: true,
    restore_token: None,
    return_token: false,
    reject_release: None,
};

type Calls = Arc<Mutex<Vec<String>>>;
type Options = HashMap<String, OwnedVariant>;

/// 応答の結果（`a{sv}`）。
type Results = HashMap<&'static str, Variant<'static>>;

#[derive(Clone)]
struct Fake {
    setup: Setup,
    calls: Calls,
    eis: mpsc::Sender<Server>,
    starts: Arc<AtomicUsize>,
    selects: Arc<AtomicUsize>,
    /// 取り込みの停止（`Wake` と共有する）。
    stop: Option<Arc<AtomicBool>>,
}

fn number(options: &Options, key: &str) -> Option<u32> {
    options.get(key).and_then(|v| v.downcast_ref::<u32>().ok())
}

/// 要求とセッションのオブジェクトの場所（呼び出し元と、呼び出し元が選んだトークンで決まる）。
fn object(kind: &str, header: &Header<'_>, options: &Options, token: &str) -> String {
    let sender = header
        .sender()
        .unwrap()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = options[token].downcast_ref::<&str>().unwrap().to_owned();
    format!("{PATH}/{kind}/{sender}/{token}")
}

impl Fake {
    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    fn close(&self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Release);
        }
    }

    fn selected(&self) {
        let n = self.selects.fetch_add(1, Ordering::SeqCst);
        if self.setup.close_on_select == Some(n) {
            self.close();
        }
    }

    /// 開始要求の応答（2回目以降は `then`）とその結果。
    fn start(&self) -> (u32, Results) {
        let setup = &self.setup;
        let first = self.starts.fetch_add(1, Ordering::SeqCst) == 0;
        if first && setup.close_on_start {
            self.close();
        }
        let response = if first { None } else { setup.then };
        let streams = setup.then_streams.filter(|_| !first);
        (
            response.unwrap_or(setup.response),
            self.started(streams.unwrap_or(setup.streams)),
        )
    }

    /// 要求の場所を返し、その場所の `Response` シグナルで結果を伝える。
    async fn respond(
        &self,
        connection: &Connection,
        header: &Header<'_>,
        options: &Options,
        response: u32,
        results: Results,
    ) -> fdo::Result<OwnedObjectPath> {
        let path = OwnedObjectPath::try_from(object("request", header, options, "handle_token"))?;
        connection
            .emit_signal(
                header.sender(),
                &path,
                "org.freedesktop.portal.Request",
                "Response",
                &(response, results),
            )
            .await?;
        Ok(path)
    }

    async fn create(
        &self,
        connection: &Connection,
        server: &ObjectServer,
        header: &Header<'_>,
        options: &Options,
    ) -> fdo::Result<OwnedObjectPath> {
        let session = object("session", header, options, "session_handle_token");
        server
            .at(session.as_str(), SessionObject(self.calls.clone()))
            .await?;
        let results = Results::from([("session_handle", Variant::new(session))]);
        self.respond(connection, header, options, 0, results).await
    }

    fn started(&self, streams: &[(i32, i32)]) -> Results {
        let streams: Vec<(u32, Results)> = (40..)
            .zip(streams)
            .map(|(node, &position)| {
                let properties = Results::from([
                    ("position", Variant::new(position)),
                    ("size", Variant::new((100, 100))),
                    ("source_type", Variant::new(1u32)),
                ]);
                (node, properties)
            })
            .collect();
        let mut results = Results::from([
            ("devices", Variant::new(self.setup.devices)),
            ("streams", Variant::new(streams)),
        ]);
        if self.setup.return_token {
            results.insert("restore_token", Variant::new("fake-token-123"));
        }
        results
    }
}

struct SessionObject(Calls);

#[interface(name = "org.freedesktop.portal.Session")]
impl SessionObject {
    fn close(&self) {
        self.0.lock().unwrap().push("Close".into());
    }
}

struct FakeScreencast(Fake);

#[interface(name = "org.freedesktop.portal.ScreenCast")]
impl FakeScreencast {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        5
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        self.0.setup.cursor_modes
    }

    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<OwnedObjectPath> {
        self.0.record("ScreenCast.CreateSession".into());
        self.0.create(connection, server, &header, &options).await
    }

    async fn select_sources(
        &self,
        _session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let [types, cursor, persist] =
            ["types", "cursor_mode", "persist_mode"].map(|k| number(&options, k));
        self.0.record(format!(
            "SelectSources types={types:?} cursor={cursor:?} persist={persist:?}"
        ));
        self.0.selected();
        self.0
            .respond(connection, &header, &options, 0, Results::new())
            .await
    }

    async fn start(
        &self,
        _session: OwnedObjectPath,
        _window: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        self.0.record("ScreenCast.Start".into());
        let (response, results) = self.0.start();
        self.0
            .respond(connection, &header, &options, response, results)
            .await
    }
}

struct FakeRemoteDesktop(Fake);

#[interface(name = "org.freedesktop.portal.RemoteDesktop")]
impl FakeRemoteDesktop {
    #[zbus(property, name = "version")]
    fn version(&self) -> fdo::Result<u32> {
        // 提供していないインターフェースには、xdg-desktop-portal（GDBus）と同じエラーを返す（zbus の応答は異なる）。
        self.0.setup.remote.ok_or_else(|| {
            fdo::Error::InvalidArgs(
                "No such interface “org.freedesktop.portal.RemoteDesktop”".into(),
            )
        })
    }

    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<OwnedObjectPath> {
        self.0.record("RemoteDesktop.CreateSession".into());
        self.0.create(connection, server, &header, &options).await
    }

    async fn select_devices(
        &self,
        _session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let [types, persist] = ["types", "persist_mode"].map(|k| number(&options, k));
        let token = options.contains_key("restore_token");
        self.0.record(format!(
            "SelectDevices types={types:?} persist={persist:?} token={token}"
        ));
        self.0
            .respond(connection, &header, &options, 0, Results::new())
            .await
    }

    async fn start(
        &self,
        _session: OwnedObjectPath,
        _window: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        self.0.record("RemoteDesktop.Start".into());
        let (response, results) = self.0.start();
        self.0
            .respond(connection, &header, &options, response, results)
            .await
    }

    #[zbus(name = "ConnectToEIS")]
    fn connect_to_eis(&self, _session: OwnedObjectPath, _options: Options) -> fdo::Result<BusFd> {
        self.0.record("ConnectToEIS".into());
        if !self.0.setup.eis {
            return Err(fdo::Error::Failed("no libei".into()));
        }
        let (client, server) = UnixStream::pair().map_err(|e| fdo::Error::Failed(e.to_string()))?;
        let started = self.0.eis.clone();
        std::thread::spawn(move || started.send(Server::start(server, &[LEFT, KEYS])));
        Ok(std::os::fd::OwnedFd::from(client).into())
    }

    fn notify_pointer_motion_absolute(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
        stream: u32,
        x: f64,
        y: f64,
    ) {
        self.0.record(format!("Motion {stream} {x} {y}"));
    }

    fn notify_pointer_button(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
        button: i32,
        state: u32,
    ) {
        self.0.record(format!("Button {button} {state}"));
    }

    fn notify_pointer_axis_discrete(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
        axis: u32,
        steps: i32,
    ) {
        self.0.record(format!("Axis {axis} {steps}"));
    }

    fn notify_keyboard_keycode(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
        code: i32,
        state: u32,
    ) -> fdo::Result<()> {
        self.0.record(format!("Keycode {code} {state}"));
        if state == 0 && self.0.setup.reject_release == Some(code) {
            return Err(fdo::Error::Failed("release rejected".into()));
        }
        Ok(())
    }

    fn notify_keyboard_keysym(
        &self,
        _session: OwnedObjectPath,
        _options: Options,
        keysym: i32,
        state: u32,
    ) {
        self.0.record(format!("Keysym {keysym} {state}"));
    }
}

/// モックのポータルと、それに接続して開いた結果。`opened` を先にドロップするため先頭に置く。
struct Desktop {
    opened: Result<Portal, Error>,
    calls: Calls,
    eis: mpsc::Receiver<Server>,
    _service: Connection,
    _bus: Bus,
}

impl Desktop {
    fn open(setup: Setup) -> Self {
        Self::open_for(setup, None)
    }

    /// `wake` の取り込みのために開く。`None` なら OS キーボードのために開く。
    fn open_for(setup: Setup, wake: Option<&Wake>) -> Self {
        let screen = wake.map(|wake| Screen {
            wake,
            wanted: &|p: &Portal| p.streams.iter().any(|s| s.position() == Some((0, 0))),
        });
        let bus = Bus::start();
        let calls = Calls::default();
        let (started, eis) = mpsc::channel();
        let fake = Fake {
            setup,
            calls: calls.clone(),
            eis: started,
            starts: Arc::default(),
            selects: Arc::default(),
            stop: wake.map(|w| w.stop.clone()),
        };
        let (service, opened) = pollster::block_on(async {
            let service = Builder::address(bus.address.as_str())
                .name("org.freedesktop.portal.Desktop")
                .serve_at(PATH, FakeScreencast(fake.clone()))
                .serve_at(PATH, FakeRemoteDesktop(fake))
                .build()
                .await
                .unwrap();
            let client = Builder::address(bus.address.as_str())
                .build()
                .await
                .unwrap();
            let screencast = Screencast::with_connection(client).await.unwrap();
            let token = setup.restore_token.map(str::to_owned);
            (service, Portal::open_on(screencast, token, screen).await)
        });
        Self {
            opened,
            calls,
            eis,
            _service: service,
            _bus: bus,
        }
    }

    fn portal(&self) -> &Portal {
        self.opened.as_ref().unwrap_or_else(|e| panic!("{e}"))
    }

    /// 開いたセッションを取り出す。モックのポータルより先にドロップすること（ドロップ時にセッションを閉じるため）。
    fn take(&mut self) -> Arc<Portal> {
        let opened = std::mem::replace(&mut self.opened, Err(Error(String::new())));
        Arc::new(opened.unwrap_or_else(|e| panic!("{e}")))
    }

    /// ここまでに受けた呼び出しを取り出す。
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    /// `libei` のモックサーバー。2つのデバイスの開始まで読む。
    fn eis(&self) -> Server {
        let mut server = self.eis.recv_timeout(Duration::from_secs(5)).unwrap();
        server.started("left");
        server.started("keys");
        server
    }
}

const TAP: [os::keyboard::KeyEvent; 2] = [
    os::keyboard::KeyEvent {
        code: 30,
        down: true,
    },
    os::keyboard::KeyEvent {
        code: 30,
        down: false,
    },
];

#[test]
fn a_remote_desktop_session_sends_input_over_libei() {
    let mut desktop = Desktop::open(SETUP);
    let mut server = desktop.eis();
    assert!(desktop.portal().keyboard());
    assert_eq!(
        desktop.calls(),
        [
            "RemoteDesktop.CreateSession",
            "SelectDevices types=Some(3) persist=Some(2) token=false",
            "SelectSources types=Some(1) cursor=Some(4) persist=None",
            "RemoteDesktop.Start",
            "ConnectToEIS",
        ]
    );

    // libei には keysym を送る手段が無いため送らない。次に届くのはキー。
    desktop.portal().keysym(0x61).unwrap();
    desktop.portal().keys(&TAP).unwrap();
    for _ in TAP {
        assert!(matches!(server.input(), (_, EisRequest::KeyboardKey(k)) if k.key == 30));
    }

    let Kind::Remote { eis: Some(eis), .. } = &desktop.portal().kind else {
        panic!("libei is not connected");
    };
    let mut out = Libei {
        eis,
        target: eis::Target {
            mapping_id: None,
            origin: (0, 0),
        },
        size: (100, 100),
    };
    ok(out.motion(1.0, 0.0));
    ok(out.press(Button::Left, true));
    ok(out.wheel(1, 0));
    assert!(matches!(
        server.input(),
        (_, EisRequest::PointerMotionAbsolute(m)) if (m.dx_absolute, m.dy_absolute) == (99.0, 0.0)
    ));
    assert!(matches!(server.input(), (_, EisRequest::Button(b)) if b.button == 0x110));
    assert!(matches!(server.input(), (_, EisRequest::ScrollDiscrete(s)) if s.discrete_dy == -120));

    // 通信は libei だけで、Notify* は呼ばない。セッションは、捨てるときに閉じる。
    assert_eq!(desktop.calls(), [""; 0]);
    desktop.opened = Err(Error(String::new()));
    assert_eq!(desktop.calls(), ["Close"]);
}

#[test]
fn without_libei_input_goes_through_the_portal() {
    let desktop = Desktop::open(Setup {
        eis: false,
        ..SETUP
    });
    let portal = desktop.portal();
    desktop.calls();

    portal.keys(&TAP).unwrap();
    portal.keysym(0x61).unwrap();
    assert_eq!(
        desktop.calls(),
        ["Keycode 30 1", "Keycode 30 0", "Keysym 97 1", "Keysym 97 0"]
    );

    let Kind::Remote {
        portal, session, ..
    } = &portal.kind
    else {
        panic!("not a remote desktop session");
    };
    let mut out = Notify {
        portal,
        session,
        node: 40,
        size: (100, 100),
    };
    ok(out.motion(1.0, 0.0));
    ok(out.press(Button::Right, true));
    ok(out.press(Button::Right, false));
    // 動かない軸は送らない。
    ok(out.wheel(2, 0));
    assert_eq!(
        desktop.calls(),
        [
            "Motion 40 99 0",
            "Button 273 1",
            "Button 273 0",
            "Axis 0 -2"
        ]
    );
}

#[test]
fn the_keyboard_is_only_used_when_allowed() {
    let desktop = Desktop::open(Setup {
        devices: POINTER,
        eis: false,
        ..SETUP
    });
    assert!(!desktop.portal().keyboard());
    assert!(desktop.portal().keys(&TAP).is_err());
    assert!(desktop.portal().keysym(0x61).is_err());
    assert!(desktop.calls().contains(&"ConnectToEIS".into()));

    // 何も許可されなければ、libei にも接続しない。
    let desktop = Desktop::open(Setup {
        devices: 0,
        ..SETUP
    });
    desktop.portal();
    assert!(!desktop.calls().contains(&"ConnectToEIS".into()));
}

#[test]
fn without_remote_desktop_the_screens_are_view_only() {
    for remote in [None, Some(1)] {
        let desktop = Desktop::open(Setup {
            remote,
            cursor_modes: HIDDEN | EMBEDDED,
            ..SETUP
        });
        assert!(!desktop.portal().keyboard());
        assert_eq!(
            desktop.calls(),
            [
                "ScreenCast.CreateSession",
                "SelectSources types=Some(1) cursor=Some(1) persist=Some(2)",
                "ScreenCast.Start",
            ],
            "{remote:?}"
        );
    }
    // 隠すこともできなければ、映像に焼き込む。
    let desktop = Desktop::open(Setup {
        cursor_modes: EMBEDDED,
        eis: false,
        ..SETUP
    });
    assert!(
        desktop
            .calls()
            .contains(&"SelectSources types=Some(1) cursor=Some(2) persist=None".into())
    );
}

#[test]
fn a_refusal_or_an_empty_selection_is_reported_as_denied() {
    for setup in [
        Setup {
            response: 1,
            ..SETUP
        },
        Setup {
            streams: &[],
            devices: 0,
            ..SETUP
        },
        Setup {
            response: 1,
            remote: None,
            ..SETUP
        },
    ] {
        let error = Desktop::open(setup).opened.err().map(|e| e.0);
        assert_eq!(error.as_deref(), Some(crate::failure::DENIED));
    }
}

#[test]
fn a_monitor_is_matched_to_its_stream_by_position() {
    let output = |x| wayland::Output {
        global: 1,
        connector: "DP-1".into(),
        product: None,
        logical: (x, 0, 100, 100),
    };
    let node = |desktop: &Desktop, x, outputs| {
        let stream = desktop.portal().stream(&output(x), outputs);
        stream.map(PortalStream::pipe_wire_node_id)
    };
    let two = Desktop::open(Setup {
        streams: &[(0, 0), (100, 0)],
        devices: 0,
        ..SETUP
    });
    assert_eq!(node(&two, 100, 2), Some(41));
    assert_eq!(node(&two, 500, 1), None);
    // モニターもストリームも1つなら、位置が異なっていても使う。
    let one = Desktop::open(Setup {
        devices: 0,
        ..SETUP
    });
    assert_eq!(node(&one, 500, 1), Some(40));
    assert_eq!(node(&one, 500, 2), None);
}

/// 論理座標はピクセルに丸めて送る。小数のまま送ると KWin が切り捨て、1ピクセル手前に置く。
#[test]
fn positions_are_rounded_to_logical_pixels() {
    assert_eq!(logical_pixel(0.0, 0.0, (1920, 1080)), (0.0, 0.0));
    assert_eq!(logical_pixel(1.0, 1.0, (1920, 1080)), (1919.0, 1079.0));
    assert_eq!(logical_pixel(0.5, 0.5, (101, 101)), (50.0, 50.0));
    // 範囲外は端のピクセルにし、サイズが未取得（0以下）でも負のピクセルを作らない。
    assert_eq!(logical_pixel(2.0, -1.0, (100, 100)), (99.0, 0.0));
    assert_eq!(logical_pixel(0.7, 0.7, (-5, 0)), (0.0, 0.0));
}

/// ボタンは linux/input-event-codes.h の BTN_LEFT・BTN_RIGHT・BTN_MIDDLE の番号で送る。
#[test]
fn buttons_use_their_evdev_codes() {
    assert_eq!(evdev_button(Button::Left), 272);
    assert_eq!(evdev_button(Button::Right), 273);
    assert_eq!(evdev_button(Button::Middle), 274);
}

fn token_file(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("test-portal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// 操作を許可されなかった選択のトークンは保存せず、保存済みの選択も消す。
/// 残すと、次回から確認画面なしで操作できない状態が続くためである。
#[test]
fn a_token_is_saved_only_when_the_pointer_is_allowed() {
    let path = token_file("saved");
    let desktop = Desktop::open(Setup {
        return_token: true,
        ..SETUP
    });
    // 開いただけでは保存しない。
    assert!(!path.exists());
    desktop.portal().save(&Some(path.clone()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fake-token-123");

    let path = token_file("cleared");
    std::fs::write(&path, "old-token").unwrap();
    let desktop = Desktop::open(Setup {
        devices: KEYBOARD,
        return_token: true,
        ..SETUP
    });
    desktop.portal().save(&Some(path.clone()));
    assert!(!path.exists(), "a view-only choice must not be restored");
}

/// 復元した選択でキーボードが許可されていなければ、トークンを使わず開き直す。
#[test]
fn a_restored_session_without_all_permissions_asks_again_without_the_token() {
    let desktop = Desktop::open(Setup {
        devices: POINTER,
        restore_token: Some("old-token"),
        return_token: true,
        ..SETUP
    });
    assert!(!desktop.portal().restored);
    let calls = desktop.calls();
    let selects: Vec<&String> = calls
        .iter()
        .filter(|c| c.starts_with("SelectDevices"))
        .collect();
    assert_eq!(selects.len(), 2, "{calls:?}");
    assert!(selects[0].contains("token=true"), "{calls:?}");
    assert!(selects[1].contains("token=false"), "{calls:?}");
}

/// 出し直した確認画面が閉じられても、復元した選択は使える（キーボードだけを求める呼び出しなど）。
#[test]
fn a_restored_session_is_kept_when_asking_again_is_refused() {
    let desktop = Desktop::open(Setup {
        devices: POINTER,
        restore_token: Some("old-token"),
        then: Some(1),
        ..SETUP
    });
    assert!(desktop.portal().restored);
    assert!(!desktop.portal().keyboard());
    let calls = desktop.calls();
    let selects = calls.iter().filter(|c| c.starts_with("SelectDevices"));
    assert_eq!(selects.count(), 2, "{calls:?}");
}

/// 復元を待つ間に閉じられた取り込みは、操作の許可が足りなくても確認画面を出し直さない。
#[test]
fn a_capture_closed_while_restoring_does_not_ask_again_for_missing_permissions() {
    let setup = Setup {
        devices: POINTER,
        restore_token: Some("old-token"),
        ..SETUP
    };
    for (close_on_start, asks) in [(true, 1), (false, 2)] {
        let setup = Setup {
            close_on_start,
            ..setup
        };
        let desktop = Desktop::open_for(setup, Some(&wake(false)));
        assert!(desktop.portal().restored == close_on_start);
        let calls = desktop.calls();
        let selects = calls.iter().filter(|c| c.starts_with("SelectDevices"));
        assert_eq!(selects.count(), asks, "{calls:?}");
    }
}

/// 最初の開始の要求（確認画面を出す、トークンを使わない差し替えを含む）の直前にも、閉じられていれば開始しない。
#[test]
fn a_capture_closed_before_the_first_start_does_not_start() {
    let desktop = Desktop::open_for(
        Setup {
            close_on_select: Some(0),
            ..SETUP
        },
        Some(&wake(false)),
    );
    assert!(desktop.opened.is_err());
    let calls = desktop.calls();
    assert!(!calls.contains(&"RemoteDesktop.Start".into()), "{calls:?}");
    assert!(calls.contains(&"Close".into()), "{calls:?}");
}

fn wake(stop: bool) -> Wake {
    Wake {
        tx: mpsc::sync_channel(1).0,
        pending: Arc::default(),
        update: Arc::default(),
        asked: Arc::default(),
        stop: Arc::new(AtomicBool::new(stop)),
    }
}

fn replace<'a>(stale: &'a Arc<Portal>, wanted: &'a dyn Fn(&Portal) -> bool) -> Option<Replace<'a>> {
    replace_for(1, stale, wanted)
}

fn replace_for<'a>(
    monitor: isize,
    stale: &'a Arc<Portal>,
    wanted: &'a dyn Fn(&Portal) -> bool,
) -> Option<Replace<'a>> {
    Some(Replace {
        stale,
        wanted,
        monitor,
        connect: &|_| Ok(()),
    })
}

fn state(portal: &Arc<Portal>, failure: Failure) -> Shared {
    let shared = Shared::new();
    shared.state().portal = Arc::downgrade(portal);
    shared.state().failure = failure;
    shared
}

fn denied() -> Error {
    Error(crate::failure::DENIED.into())
}

fn not_reopened(_: Option<String>) -> Result<Portal, Error> {
    panic!("the portal must not be opened");
}

fn live(shared: &Shared) -> Option<Arc<Portal>> {
    shared.state().portal.upgrade()
}

/// 差し替えを待っていた要求は、先に失敗した差し替えの結果を返し、確認画面を出し直さない。
/// 共有中のセッションは残り、失敗の後に始まった要求は開き直せる。
#[test]
fn requests_waiting_for_a_failed_replacement_get_its_failure() {
    let mut old = Desktop::open(SETUP);
    let mut new = Desktop::open(SETUP);
    let (old, new) = (old.take(), new.take());
    let asked = Instant::now();
    let state = state(&old, Some((Instant::now(), denied(), None)));
    let any = |_: &Portal| true;

    let waited = open_in(
        &state,
        Some(&wake(false)),
        asked,
        replace(&old, &any),
        &None,
        not_reopened,
    );
    assert_eq!(waited.err(), Some(denied()));
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &old));

    // 失敗した後に始まった要求は、確認画面を出し直す。
    std::thread::sleep(Duration::from_millis(5));
    let opened = Arc::into_inner(new).unwrap();
    let retried = open_in(
        &state,
        Some(&wake(false)),
        Instant::now(),
        replace(&old, &any),
        &None,
        |token| {
            assert_eq!(
                token, None,
                "a replacement does not restore the saved choice"
            );
            Ok(opened)
        },
    )
    .unwrap();
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &retried));
    assert_eq!(state.state().failure, None);
}

/// 共有しているセッションを求めるだけの要求は、差し替えの失敗に関わらずそれを受け取る。
#[test]
fn a_plain_request_gets_the_live_session_despite_a_failed_replacement() {
    let mut desktop = Desktop::open(SETUP);
    let portal = desktop.take();
    let state = state(&portal, Some((Instant::now(), denied(), None)));
    let got = open_in(&state, None, Instant::now(), None, &None, not_reopened);
    assert!(Arc::ptr_eq(&got.unwrap(), &portal));
}

/// 差し替えが求めるモニターを含まなければ、共有中のセッションも保存した選択もそのままにする。
#[test]
fn a_replacement_without_the_wanted_monitor_is_not_kept() {
    let mut old = Desktop::open(SETUP);
    let old = old.take();
    let path = token_file("replaced");
    std::fs::write(&path, "old-token").unwrap();
    let state = state(&old, None);
    let two = |p: &Portal| p.streams.len() == 2;
    let reopen = |streams| {
        let mut desktop = Desktop::open(Setup {
            streams,
            return_token: true,
            ..SETUP
        });
        let opened = std::mem::replace(&mut desktop.opened, Err(denied()));
        (desktop, opened)
    };

    let (_one, opened) = reopen(&[(0, 0)]);
    let rejected = open_in(
        &state,
        Some(&wake(false)),
        Instant::now(),
        replace(&old, &two),
        &Some(path.clone()),
        |_| opened,
    );
    assert_eq!(
        rejected.err().map(|e| e.0),
        Some(crate::failure::NOT_SHARED.into())
    );
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &old));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old-token");
    // 同時に待っていた要求は、同じ失敗を受け取る。
    assert!(state.state().failure.is_some());

    std::thread::sleep(Duration::from_millis(5));
    let (_both, opened) = reopen(&[(0, 0), (100, 0)]);
    let kept = open_in(
        &state,
        Some(&wake(false)),
        Instant::now(),
        replace(&old, &two),
        &Some(path.clone()),
        |_| opened,
    )
    .unwrap();
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &kept));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fake-token-123");
}

/// 別のモニターを含まなかっただけの失敗は、そのモニターを求める要求にだけ返す。
#[test]
fn a_missing_monitor_failure_is_returned_only_for_that_monitor() {
    let mut old = Desktop::open(SETUP);
    let mut new = Desktop::open(SETUP);
    let (old, new) = (old.take(), new.take());
    let miss = Error(crate::failure::NOT_SHARED.into());
    let state = state(&old, Some((Instant::now(), miss.clone(), Some(1))));
    let asked = Instant::now() - Duration::from_secs(1);
    let any = |_: &Portal| true;
    let wake = wake(false);

    let same = open_in(
        &state,
        Some(&wake),
        asked,
        replace_for(1, &old, &any),
        &None,
        not_reopened,
    );
    assert_eq!(same.err(), Some(miss));

    // 別のモニターの要求は、確認画面を出して選び直せる。
    let opened = Arc::into_inner(new).unwrap();
    let other = open_in(
        &state,
        Some(&wake),
        asked,
        replace_for(2, &old, &any),
        &None,
        |_| Ok(opened),
    );
    assert!(other.is_ok());
}

/// 待っている間に別の差し替えが共有を置き換えていて、それが求めるモニターを含まなければ、もう一度開き直す。
#[test]
fn a_replaced_session_is_reused_only_if_it_has_the_wanted_monitor() {
    let mut a = Desktop::open(SETUP);
    let mut b = Desktop::open(SETUP);
    let mut c = Desktop::open(SETUP);
    let (a, b) = (a.take(), b.take());
    let state = state(&b, None);
    let wake = wake(false);
    let (has, lacks) = (|_: &Portal| true, |_: &Portal| false);

    let kept = open_in(
        &state,
        Some(&wake),
        Instant::now(),
        replace(&a, &has),
        &None,
        not_reopened,
    );
    assert!(Arc::ptr_eq(&kept.unwrap(), &b));

    let opened = Arc::into_inner(c.take()).unwrap();
    let reopened = open_in(
        &state,
        Some(&wake),
        Instant::now(),
        replace(&a, &lacks),
        &None,
        |_| Ok(opened),
    );
    // 開き直したセッションも `lacks` を満たさないため、共有は置き換わらない。
    assert!(reopened.is_err());
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &b));
}

/// 差し替えたセッションの映像に接続できなければ、共有中のセッションも保存した選択もそのままにする。
#[test]
fn a_replacement_that_cannot_be_connected_is_not_kept() {
    let mut old = Desktop::open(SETUP);
    let mut new = Desktop::open(SETUP);
    let old = old.take();
    let path = token_file("unconnected");
    std::fs::write(&path, "old-token").unwrap();
    let state = state(&old, None);
    let any = |_: &Portal| true;
    let opened = std::mem::replace(&mut new.opened, Err(denied()));
    let failed = open_in(
        &state,
        Some(&wake(false)),
        Instant::now(),
        Some(Replace {
            connect: &|_| Err(Error("no PipeWire".into())),
            ..replace(&old, &any).unwrap()
        }),
        &Some(path.clone()),
        |_| opened,
    );
    assert_eq!(failed.err().map(|e| e.0).as_deref(), Some("no PipeWire"));
    assert!(Arc::ptr_eq(&live(&state).unwrap(), &old));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old-token");
}

/// 他のミラーリングが差し替えの確認画面を待っていても、共有中のセッションを使える要求は待たない。
#[test]
fn a_live_session_is_used_while_another_request_is_asking() {
    let mut desktop = Desktop::open(SETUP);
    let portal = desktop.take();
    let state = state(&portal, None);
    let _asking = state.opening.lock().unwrap();
    let got = open_in(&state, None, Instant::now(), None, &None, not_reopened);
    assert!(Arc::ptr_eq(&got.unwrap(), &portal));
}

/// 出し直した確認画面で求めるモニターが選ばれなければ、それを含む復元した選択を使い続ける。
#[test]
fn a_restored_session_is_kept_when_the_new_choice_lacks_the_wanted_monitor() {
    let desktop = Desktop::open_for(
        Setup {
            devices: POINTER,
            restore_token: Some("old-token"),
            then_streams: Some(&[(100, 0)]),
            ..SETUP
        },
        Some(&wake(false)),
    );
    assert!(desktop.portal().restored);
    let calls = desktop.calls();
    let starts = calls.iter().filter(|c| *c == "RemoteDesktop.Start");
    assert_eq!(starts.count(), 2, "{calls:?}");
}

/// OS キーボードのためなら、復元した選択にポインター許可がなくても確認画面を再表示しない。
#[test]
fn the_keyboard_does_not_ask_again_for_the_pointer() {
    let setup = Setup {
        devices: KEYBOARD,
        restore_token: Some("old-token"),
        ..SETUP
    };
    assert!(Desktop::open(setup).portal().restored);
    assert!(
        !Desktop::open_for(setup, Some(&wake(false)))
            .portal()
            .restored
    );
}

/// 復元している間に取り込みが閉じられても、更新されたトークンは保存する（使ったトークンはもう復元できない）。
#[test]
fn a_token_refreshed_for_a_closed_capture_is_saved() {
    let closing = wake(false);
    let mut desktop = Desktop::open_for(
        Setup {
            restore_token: Some("old-token"),
            return_token: true,
            close_on_start: true,
            ..SETUP
        },
        Some(&closing),
    );
    let opened = std::mem::replace(&mut desktop.opened, Err(denied()));
    let path = token_file("refreshed");
    std::fs::write(&path, "old-token").unwrap();
    // 開き始めたときは、まだ閉じられていない。
    closing.stop.store(false, Ordering::Release);
    let state = Shared::new();
    let closed = open_in(
        &state,
        Some(&closing),
        Instant::now(),
        None,
        &Some(path.clone()),
        |_| {
            closing.stop.store(true, Ordering::Release);
            opened
        },
    );
    assert!(closed.is_err());
    assert!(live(&state).is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fake-token-123");
}

/// 選択を保存も削除もできなければ、この起動中は、残った古い選択を使わない。
#[test]
fn a_choice_that_cannot_be_saved_is_remembered() {
    let path = token_file("unwritable");
    std::fs::create_dir_all(path.join("in-use")).unwrap();
    let unwritable = Some(path.clone());
    assert_eq!(store_token(&unwritable, None), Some(None));
    let token = Some("new".to_owned());
    assert_eq!(
        store_token(&unwritable, token.as_deref()),
        Some(token.clone())
    );

    let mut desktop = Desktop::open(SETUP);
    let opened = std::mem::replace(&mut desktop.opened, Err(denied()));
    let state = Shared::new();
    state.state().unsaved = Some(None);
    let saved = token_file("ignored");
    std::fs::write(&saved, "old-token").unwrap();
    let got = open_in(&state, None, Instant::now(), None, &Some(saved), |token| {
        assert_eq!(token, None);
        opened
    });
    assert!(got.is_ok());
    std::fs::remove_dir_all(path).unwrap();
}

/// 確認画面を出す開始の要求の直前に取り込みが閉じられていれば、開始せずにセッションを閉じる。
#[test]
fn a_capture_closed_before_asking_again_does_not_start() {
    let wake = wake(false);
    let desktop = Desktop::open_for(
        Setup {
            devices: POINTER,
            restore_token: Some("old-token"),
            close_on_select: Some(1),
            ..SETUP
        },
        Some(&wake),
    );
    assert!(desktop.portal().restored);
    let calls = desktop.calls();
    let starts = calls.iter().filter(|c| *c == "RemoteDesktop.Start");
    assert_eq!(starts.count(), 1, "{calls:?}");
    assert!(calls.contains(&"Close".into()), "{calls:?}");
}

/// 閉じられた取り込みは、確認画面を待たず、新たに出しもしない。
#[test]
fn a_closed_capture_does_not_ask_again() {
    let mut desktop = Desktop::open(SETUP);
    let portal = desktop.take();
    let any = |_: &Portal| true;

    let state = state(&portal, None);
    let closed = open_in(
        &state,
        Some(&wake(true)),
        Instant::now(),
        replace(&portal, &any),
        &None,
        not_reopened,
    );
    assert!(closed.is_err());

    let empty = Shared::new();
    let closed = open_in(
        &empty,
        Some(&wake(true)),
        Instant::now(),
        None,
        &None,
        not_reopened,
    );
    assert!(closed.is_err());

    // 開いている間に閉じられたら、結果は共有にも保存した選択にも反映しない。待っていた別のミラーリングが開き直せる。
    let mut late = Desktop::open(SETUP);
    let opened = std::mem::replace(&mut late.opened, Err(denied())).unwrap();
    let path = token_file("closed");
    std::fs::write(&path, "old-token").unwrap();
    let closing = wake(false);
    let state = Shared::new();
    let closed = open_in(
        &state,
        Some(&closing),
        Instant::now(),
        None,
        &Some(path.clone()),
        |_| {
            closing.stop.store(true, Ordering::Release);
            Ok(opened)
        },
    );
    assert!(closed.is_err());
    assert!(live(&state).is_none());
    assert_eq!(state.state().failure, None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old-token");

    // 他のミラーリングが開いている間に閉じられたときも、その完了を待たない。
    let busy = empty.opening.lock().unwrap();
    let closed = open_in(
        &empty,
        Some(&wake(true)),
        Instant::now(),
        None,
        &None,
        not_reopened,
    );
    assert!(closed.is_err());
    drop(busy);
}

#[test]
fn key_states_follow_the_press() {
    assert!(matches!(key_state(true), KeyState::Pressed));
    assert!(matches!(key_state(false), KeyState::Released));
}

#[test]
fn the_portal_axes_are_positive_down_and_right() {
    let steps = |v, h| axis_steps(v, h).map(|(_, n)| n);
    assert_eq!(steps(1, 0), [-1, 0]);
    assert_eq!(steps(-2, 3), [2, 3]);
    assert!(matches!(
        axis_steps(0, 0),
        [(Axis::Vertical, 0), (Axis::Horizontal, 0)]
    ));
}

/// `Ctrl+V` のコードを引くための配列 (左 Ctrl と v)。
const KEYMAP: &str = r#"xkb_keymap {
    xkb_keycodes "t" { minimum = 8; maximum = 255; <LCTL> = 37; <AB04> = 55; };
    xkb_types "t" { type "ONE_LEVEL" { modifiers = none; level_name[Level1] = "Any"; }; };
    xkb_compatibility "t" { };
    xkb_symbols "t" { key <LCTL> { [ Control_L ] }; key <AB04> { [ v ] }; };
};"#;

fn ctrl_v_codes() -> [u16; 2] {
    let layout = os::keyboard::xkb::Layout::parse(KEYMAP).unwrap();
    super::super::keyboard::ctrl_v_codes(&layout).unwrap()
}

/// evdev の 左 Ctrl (29) と V (47) を、配列から引いたコードで送る。
#[test]
fn ctrl_v_sends_the_chord_through_the_portal() {
    let desktop = Desktop::open(Setup {
        eis: false,
        ..SETUP
    });
    let portal = desktop.portal();
    desktop.calls();
    let codes = ctrl_v_codes();
    assert_eq!(codes, [29, 47]);
    portal.send_chord(codes, Duration::ZERO).unwrap();
    assert_eq!(
        desktop.calls(),
        [
            "Keycode 29 1",
            "Keycode 47 1",
            "Keycode 29 0",
            "Keycode 47 0"
        ]
    );
}

#[test]
fn ctrl_v_releases_the_second_key_when_the_first_release_fails() {
    let desktop = Desktop::open(Setup {
        eis: false,
        reject_release: Some(29),
        ..SETUP
    });
    let portal = desktop.portal();
    desktop.calls();
    let error = portal.send_chord([29, 47], Duration::ZERO).unwrap_err();
    assert!(error.to_string().contains("release rejected"));
    assert_eq!(
        desktop.calls(),
        [
            "Keycode 29 1",
            "Keycode 47 1",
            "Keycode 29 0",
            "Keycode 47 0"
        ]
    );
}

#[test]
fn ctrl_v_sends_the_chord_over_libei() {
    let desktop = Desktop::open(SETUP);
    let mut server = desktop.eis();
    desktop.calls();
    desktop
        .portal()
        .send_chord(ctrl_v_codes(), Duration::ZERO)
        .unwrap();
    for (code, down) in [(29, true), (47, true), (29, false), (47, false)] {
        assert!(matches!(
            server.input(),
            (_, EisRequest::KeyboardKey(k))
                if k.key == code
                    && (k.state == reis::ei::keyboard::KeyState::Press) == down
        ));
    }
    assert_eq!(desktop.calls(), [""; 0]);
}

/// キーボードが許可されていなければ、何も送らずに失敗する。
#[test]
fn ctrl_v_is_not_sent_when_the_keyboard_is_not_allowed() {
    let desktop = Desktop::open(Setup {
        devices: POINTER,
        eis: false,
        ..SETUP
    });
    desktop.calls();
    assert!(
        desktop
            .portal()
            .ctrl_v_with([29, 47], Duration::ZERO)
            .is_err()
    );
    assert!(desktop.calls().is_empty());
}
