//! 変換の関数の単体テストと、テスト専用の D-Bus（`dbus-daemon`）に立てた偽のポータルでの検証。利用者のセッション
//! バスには接続しない。偽のポータルは復元用のトークンを返さないため、利用者の保存した選択も書き換えない。

use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
    sync::mpsc,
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

/// 偽のポータルの振る舞い。
#[derive(Clone, Copy)]
struct Setup {
    /// RemoteDesktop の版。`None` なら提供しない。
    remote: Option<u32>,
    cursor_modes: u32,
    /// 許可する操作。
    devices: u32,
    /// 共有するモニターの左上の位置。
    streams: &'static [(i32, i32)],
    /// 開始の要求の応答（0 は成功、1 は取り消し）。
    response: u32,
    /// libei で接続できる。
    eis: bool,
    /// 開くときに渡す復元用のトークン。
    restore_token: Option<&'static str>,
    /// トークンの保存先（パス）。無いときは保存しない。
    token_file: Option<&'static str>,
    /// 開始の応答に復元用のトークンを含める。
    return_token: bool,
}

const SETUP: Setup = Setup {
    remote: Some(2),
    cursor_modes: HIDDEN | EMBEDDED | METADATA,
    devices: KEYBOARD | POINTER,
    streams: &[(0, 0)],
    response: 0,
    eis: true,
    restore_token: None,
    token_file: None,
    return_token: false,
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

    fn started(&self) -> Results {
        let streams: Vec<(u32, Results)> = (40..)
            .zip(self.setup.streams)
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
        let (response, results) = (self.0.setup.response, self.0.started());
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
        let (response, results) = (self.0.setup.response, self.0.started());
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
    ) {
        self.0.record(format!("Keycode {code} {state}"));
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

/// 偽のポータルと、それに接続して開いた結果。`opened` を先に捨てるため、先頭に置く。
struct Desktop {
    opened: Result<Portal, Error>,
    calls: Calls,
    eis: mpsc::Receiver<Server>,
    _service: Connection,
    _bus: Bus,
}

impl Desktop {
    fn open(setup: Setup) -> Self {
        let bus = Bus::start();
        let calls = Calls::default();
        let (started, eis) = mpsc::channel();
        let fake = Fake {
            setup,
            calls: calls.clone(),
            eis: started,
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
            let token_file = setup.token_file.map(std::path::PathBuf::from);
            (
                service,
                Portal::open_on(screencast, token, token_file).await,
            )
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

    /// ここまでに受けた呼び出しを取り出す。
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    /// libei の偽のサーバー。2 つの装置の使い始めまで読む。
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
    // モニターもストリームも 1 つなら、位置が違っても使う。
    let one = Desktop::open(Setup {
        devices: 0,
        ..SETUP
    });
    assert_eq!(node(&one, 500, 1), Some(40));
    assert_eq!(node(&one, 500, 2), None);
}

/// 論理座標は画素に丸めて送る。小数のまま送ると KWin が切り捨て、1 画素手前に置く。
#[test]
fn positions_are_rounded_to_logical_pixels() {
    assert_eq!(logical_pixel(0.0, 0.0, (1920, 1080)), (0.0, 0.0));
    assert_eq!(logical_pixel(1.0, 1.0, (1920, 1080)), (1919.0, 1079.0));
    assert_eq!(logical_pixel(0.5, 0.5, (101, 101)), (50.0, 50.0));
    // 範囲の外は端の画素にし、大きさが未取得（0 以下）でも負の画素を作らない。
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

fn token_file(name: &str) -> (std::path::PathBuf, &'static str) {
    let path = std::env::temp_dir().join(format!("nyaw-portal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let leaked: &'static str = Box::leak(path.to_string_lossy().into_owned().into_boxed_str());
    (path, leaked)
}

/// 操作を許可されなかった選択のトークンは保存せず、保存済みの選択も消す。
/// 残すと、次回から確認画面なしで操作できない状態が続くためである。
#[test]
fn a_token_is_saved_only_when_the_pointer_is_allowed() {
    let (path, file) = token_file("saved");
    let desktop = Desktop::open(Setup {
        token_file: Some(file),
        return_token: true,
        ..SETUP
    });
    desktop.portal();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fake-token-123");

    let (path, file) = token_file("cleared");
    std::fs::write(&path, "old-token").unwrap();
    let desktop = Desktop::open(Setup {
        devices: KEYBOARD,
        token_file: Some(file),
        return_token: true,
        ..SETUP
    });
    desktop.portal();
    assert!(!path.exists(), "a view-only choice must not be restored");
}

/// 復元した選択でキーボードが許可されていなければ、トークンを使わず開き直す。
#[test]
fn a_restored_session_without_all_permissions_asks_again_without_the_token() {
    let (_path, file) = token_file("restored");
    let desktop = Desktop::open(Setup {
        devices: POINTER,
        restore_token: Some("old-token"),
        token_file: Some(file),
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
