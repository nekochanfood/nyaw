use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Instant,
};
use zbus::zvariant::OwnedObjectPath;

use super::super::{Aim, Command as Output, Desktop};

/// fcitx の `CapabilityFlag`（変換中の文字列、伏せる欄、書式付きの変換中の文字列）。
const PREEDIT: u64 = 1 << 1 | 1 << 4;
const PASSWORD: u64 = 1 << 3;
const SENSITIVE: u64 = 1 << 36;
/// fcitx の `TextFormatFlag`（下線、強調、フォーカスを失っても確定しない）。
const UNDERLINE: i32 = 1 << 3;
const HIGHLIGHT: i32 = 1 << 4;
const DONT_COMMIT: i32 = 1 << 5;

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 使い捨ての D-Bus と fcitx5。ユーザーの fcitx5 と設定には触れない。
struct Session {
    fcitx: Option<Killed>,
    address: String,
    _daemon: Killed,
    dir: Dir,
    /// fcitx5 に使わせる Xvfb と、その表示の名前（`:99` など）。
    display: Option<(Killed, String)>,
}

impl Session {
    fn start(name: &str) -> Self {
        Self::with_display(name, None)
    }

    /// Xvfb を起動し、その表示の名前を返す。
    fn x_server() -> (Killed, String) {
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap())
            .read_line(&mut number)
            .unwrap();
        (Killed(server), format!(":{}", number.trim()))
    }

    fn with_display(name: &str, display: Option<(Killed, String)>) -> Self {
        let dir = std::env::temp_dir().join(format!("ime-desktop-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let mut this = Self {
            fcitx: None,
            address: address.trim().into(),
            _daemon: Killed(daemon),
            dir: Dir(dir),
            display,
        };
        this.launch();
        this
    }

    fn launch(&mut self) {
        self.fcitx = None;
        let bus = connect(Some(&self.address)).unwrap();
        let running = || {
            DBusProxy::new(&bus)
                .unwrap()
                .name_has_owner(SERVICE.try_into().unwrap())
                .unwrap()
        };
        let until = |want: bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while running() != want {
                assert!(Instant::now() < deadline, "fcitx5 running: {}", !want);
                thread::sleep(Duration::from_millis(10));
            }
        };
        until(false);
        let mut command = Command::new("fcitx5");
        let disabled = "--disable=wayland,waylandim,xim,classicui,notificationitem";
        match &self.display {
            Some((_, display)) => command.arg(disabled).env("DISPLAY", display),
            None => command.arg(format!("{disabled},xcb")).env_remove("DISPLAY"),
        };
        let fcitx = command
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .env("FCITX_CONFIG_HOME", self.dir.0.join("config"))
            .env("FCITX_DATA_HOME", self.dir.0.join("data"))
            .env_remove("WAYLAND_DISPLAY")
            .stderr(Stdio::null())
            .spawn()
            .expect("fcitx5");
        self.fcitx = Some(Killed(fcitx));
        until(true);
    }

    /// つないだ接続。
    fn desktop(&self) -> Desktop {
        let (address, dir) = (self.address.clone(), self.dir.0.clone());
        let open = move |events| {
            let target = Target {
                bus: Some(address.clone()),
                own: dir.join("own"),
                data: dir.join("data"),
            };
            Ok(Box::new(Link::open(target, events)?) as Box<dyn Host>)
        };
        let desktop = Desktop::with_host(|| true, open);
        desktop.send(Output::Connect);
        wait(&desktop, |e| *e == Event::Connected(true));
        desktop
    }
}

/// 文字を受け取るアプリの役。fcitx5 の入力欄を1つ持つ。
struct App {
    bus: Connection,
    field: OwnedObjectPath,
    shown: mpsc::Receiver<Shown>,
}

#[derive(Debug, PartialEq)]
enum Shown {
    /// 変換中の文字列（字と書式）とカーソル。
    Preedit(Vec<(String, i32)>, i32),
    Commit(String),
}

impl App {
    fn new(session: &Session) -> Self {
        Self::on(session, &[("program", "test")])
    }

    /// `properties` を付けた入力欄を持つ。
    fn on(session: &Session, properties: &[(&str, &str)]) -> Self {
        let bus = connect(Some(&session.address)).unwrap();
        let messages = MessageIterator::from(&bus);
        let (sender, shown) = mpsc::channel();
        thread::spawn(move || {
            for message in messages.map_while(|m| m.ok()) {
                let header = message.header();
                let body = message.body();
                let _ = match header.member().map(|m| m.as_str()) {
                    Some("UpdateFormattedPreedit") => {
                        let (text, cursor) = body.deserialize().unwrap();
                        sender.send(Shown::Preedit(text, cursor))
                    }
                    Some("CommitString") => sender.send(Shown::Commit(body.deserialize().unwrap())),
                    _ => Ok(()),
                };
            }
        });
        let reply = bus
            .call_method(
                Some(SERVICE),
                "/org/freedesktop/portal/inputmethod",
                Some("org.fcitx.Fcitx.InputMethod1"),
                "CreateInputContext",
                &(properties,),
            )
            .unwrap();
        let (field, _): (OwnedObjectPath, Vec<u8>) = reply.body().deserialize().unwrap();
        let app = Self { bus, field, shown };
        app.call("SetCapability", &(PREEDIT,));
        app
    }

    fn call<B: Serialize + DynamicType>(&self, method: &str, body: &B) -> Message {
        self.bus
            .call_method(
                Some(SERVICE),
                &self.field,
                Some("org.fcitx.Fcitx.InputContext1"),
                method,
                body,
            )
            .unwrap()
    }

    fn next(&self) -> Shown {
        self.shown.recv_timeout(Duration::from_secs(3)).unwrap()
    }

    /// 変換中の文字列が消える（消えた後のカーソルの位置は、fcitx5 の決める値なので見ない）。
    fn cleared(&self) {
        let next = self.next();
        assert!(
            matches!(&next, Shown::Preedit(text, _) if text.is_empty()),
            "{next:?}"
        );
    }
}

/// 条件に合う結果が届くまで受け取る。
fn wait(desktop: &Desktop, want: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = desktop.events.recv_timeout(left).expect("no such event");
        if want(&event) {
            return event;
        }
    }
}

fn commit(text: &str, field: u64) -> Output {
    Output::Commit {
        text: text.into(),
        field,
    }
}

fn preedit(segments: &[(&str, bool)], cursor: Option<usize>) -> Output {
    let segment = |&(text, focused): &(&str, bool)| Segment {
        text: text.into(),
        focused,
    };
    Output::Preedit {
        segments: segments.iter().map(segment).collect(),
        cursor,
    }
}

/// 変換中の文字列は下線と強調の付いた文字列としてアプリに届き、確定すると消えてから文字が入る。
#[test]
#[ignore = "needs fcitx5"]
fn preedit_and_commit_reach_the_focused_field() {
    let session = Session::start("commit");
    let desktop = session.desktop();
    let app = App::new(&session);
    app.call("FocusIn", &());
    let Event::Field(Some(field)) = wait(&desktop, |e| matches!(e, Event::Field(Some(_)))) else {
        unreachable!()
    };
    assert!(!field.secret);

    desktop.send(preedit(&[("今日は", true), ("晴れ", false)], Some(9)));
    assert_eq!(
        app.next(),
        Shown::Preedit(
            vec![
                ("今日は".into(), UNDERLINE | HIGHLIGHT | DONT_COMMIT),
                ("晴れ".into(), UNDERLINE | DONT_COMMIT)
            ],
            9
        )
    );
    // 別の入力欄宛ての確定は入れない。
    desktop.send(commit("違う欄", field.id ^ 1));
    app.cleared();
    desktop.send(commit("今日は晴れ", field.id));
    assert_eq!(app.next(), Shown::Commit("今日は晴れ".into()));
    // 処理し終えると、続けてキーを送れる。
    let deadline = Instant::now() + Duration::from_secs(3);
    while desktop.busy() {
        assert!(Instant::now() < deadline, "still busy");
        thread::sleep(Duration::from_millis(1));
    }
    drop(desktop);
}

/// 物理キーボードで打つと、変換中の文字列は消え、アプリに通知される。入力欄を離れたときは、入力欄が無くなったとだけ通知する。
/// 切ったときも残らない。
#[test]
#[ignore = "needs fcitx5"]
fn other_input_and_disconnecting_clear_the_preedit() {
    let session = Session::start("cancel");
    let desktop = session.desktop();
    let app = App::new(&session);
    app.call("FocusIn", &());
    wait(&desktop, |e| matches!(e, Event::Field(Some(_))));

    desktop.send(preedit(&[("あ", false)], None));
    assert!(matches!(app.next(), Shown::Preedit(text, _) if !text.is_empty()));
    // 物理キーボードの a。ユーザーの入力メソッドは切り替わっていないので、そのままアプリに返る。
    let used: bool = app
        .call("ProcessKeyEvent", &(0x61u32, 38u32, 0u32, false, 0u32))
        .body()
        .deserialize()
        .unwrap();
    assert!(!used);
    wait(&desktop, |e| *e == Event::Cancelled);
    app.cleared();

    desktop.send(preedit(&[("い", false)], None));
    assert!(matches!(app.next(), Shown::Preedit(text, _) if !text.is_empty()));
    // 切ると消え、同じワーカーでつなぎ直せる。
    desktop.send(Output::Disconnect);
    app.cleared();
    desktop.send(Output::Connect);
    wait(&desktop, |e| matches!(e, Event::Field(Some(_))));
    desktop.send(preedit(&[("う", false)], None));
    assert!(matches!(app.next(), Shown::Preedit(text, _) if !text.is_empty()));
    // 入力欄を離れると文字列は消えるが、取り消しとは知らせない（アプリは次の入力欄に出し直す）。
    app.call("FocusOut", &());
    assert_eq!(
        wait(&desktop, |e| matches!(
            e,
            Event::Cancelled | Event::Field(None)
        )),
        Event::Field(None)
    );
    let left = std::iter::from_fn(|| app.shown.recv_timeout(Duration::from_millis(300)).ok());
    assert!(!left.into_iter().any(|s| matches!(s, Shown::Commit(_))));
}

/// 伏せる欄には変換中の文字列を出さず、伏せる欄だと通知する。
#[test]
#[ignore = "needs fcitx5"]
fn secret_fields_never_show_the_preedit() {
    let session = Session::start("secret");
    let desktop = session.desktop();
    let app = App::new(&session);
    app.call("SetCapability", &(PREEDIT | PASSWORD,));
    app.call("FocusIn", &());
    let Event::Field(Some(field)) =
        wait(&desktop, |e| matches!(e, Event::Field(Some(f)) if f.secret))
    else {
        unreachable!()
    };
    desktop.send(preedit(&[("ひみつ", false)], None));
    desktop.send(commit("x", field.id));
    // 変換中の文字列は届かず、確定した字だけが届く。
    assert_eq!(app.next(), Shown::Commit("x".into()));
}

/// 打った字を覚えないよう求める欄は、伏せずに、そうと通知する。
#[test]
#[ignore = "needs fcitx5"]
fn private_fields_show_the_preedit() {
    let session = Session::start("private");
    let desktop = session.desktop();
    let app = App::new(&session);
    app.call("SetCapability", &(PREEDIT | SENSITIVE,));
    app.call("FocusIn", &());
    let Event::Field(Some(field)) = wait(
        &desktop,
        |e| matches!(e, Event::Field(Some(f)) if f.private),
    ) else {
        unreachable!()
    };
    assert!(!field.secret);
    desktop.send(preedit(&[("きょう", false)], None));
    assert!(matches!(app.next(), Shown::Preedit(..)));
}

/// 内蔵コンポジターの入力欄とそれ以外の入力欄が同時にフォーカスを持っていても、キーの宛先の側にだけ出す。
#[test]
#[ignore = "needs fcitx5 and Xvfb"]
fn the_aim_keeps_text_on_the_side_that_gets_the_keys() {
    // ユーザーの画面と内蔵コンポジターの役の X ディスプレイ。
    let session = Session::with_display("aim", Some(Session::x_server()));
    let host = session.display.as_ref().unwrap().1.clone();
    let (_server, x11) = Session::x_server();
    let desktop = session.desktop();
    connect(Some(&session.address))
        .unwrap()
        .call_method(
            Some(SERVICE),
            CONTROLLER.0,
            Some(CONTROLLER.1),
            "OpenX11Connection",
            &(&x11,),
        )
        .unwrap();
    let on = |display: &str| {
        let display = format!("x11:{display}");
        App::on(&session, &[("program", "test"), ("display", &display)])
    };
    let (other, embedded) = (on(&host), on(&x11));
    let aim = |embedded| {
        desktop.send(Output::Aim(Aim {
            embedded,
            x11: Some(x11.clone()),
        }));
    };
    let field = |want: &dyn Fn(&Field) -> bool| {
        let Event::Field(Some(field)) =
            wait(&desktop, |e| matches!(e, Event::Field(Some(f)) if want(f)))
        else {
            unreachable!()
        };
        field
    };
    aim(false);
    other.call("FocusIn", &());
    let first = field(&|_| true);
    // 後からフォーカスを得た内蔵コンポジターの欄（パスワード）は、宛先になるまで使わない。
    embedded.call("SetCapability", &(PREEDIT | PASSWORD,));
    embedded.call("FocusIn", &());
    desktop.send(commit("外", first.id));
    assert_eq!(other.next(), Shown::Commit("外".into()));

    aim(true);
    let second = field(&|f| f.secret);
    desktop.send(preedit(&[("ひみつ", false)], None));
    desktop.send(commit("内", second.id));
    assert_eq!(embedded.next(), Shown::Commit("内".into()));

    // それ以外の欄が後からフォーカスを得ても、宛先が内蔵コンポジターの間は使わない。
    other.call("FocusOut", &());
    other.call("FocusIn", &());
    desktop.send(commit("奥", second.id));
    assert_eq!(embedded.next(), Shown::Commit("奥".into()));
    assert!(
        other
            .shown
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    );

    // 宛先が戻ると、出していた変換中の文字列は、離れた欄に残らない。
    aim(false);
    let third = field(&|f| !f.secret);
    desktop.send(preedit(&[("あ", false)], None));
    assert!(matches!(other.next(), Shown::Preedit(text, _) if !text.is_empty()));
    aim(true);
    other.cleared();
    desktop.send(commit("x", third.id));
    assert!(
        other
            .shown
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    );
    assert!(embedded.shown.try_recv().is_err());
}

/// fcitx5 が動いていないセッションでは、接続を捨てても D-Bus に fcitx5 を起動させない（ibus を使うユーザーのセッションで
/// 起動すると、ibus の役を引き継いでしまう）。
#[test]
#[ignore = "needs dbus-daemon"]
fn the_app_never_starts_fcitx() {
    let dir = Dir(std::env::temp_dir().join(format!("ime-desktop-start-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let started = dir.0.join("started");
    std::fs::write(
        dir.0.join(format!("{SERVICE}.service")),
        format!(
            "[D-BUS Service]\nName={SERVICE}\nExec=/usr/bin/touch {}\n",
            started.display()
        ),
    )
    .unwrap();
    let config = dir.0.join("bus.conf");
    std::fs::write(
        &config,
        format!(
            "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>\
             <servicedir>{}</servicedir><policy context=\"default\"><allow send_destination=\"*\"/>\
             <allow own=\"*\"/><allow eavesdrop=\"true\"/></policy></busconfig>",
            dir.0.display()
        ),
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .args(["--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon");
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let _daemon = Killed(daemon);
    let (events, received) = mpsc::channel();
    let target = Target {
        bus: Some(address.trim().into()),
        own: dir.0.join("own"),
        data: dir.0.join("data"),
    };
    let link = Link::open(target, events).unwrap();
    link.announce();
    assert_eq!(received.try_recv(), Ok(Event::Connected(false)));
    drop(link);
    thread::sleep(Duration::from_millis(500));
    assert!(!started.exists(), "fcitx5 was started through D-Bus");
}

/// fcitx5 が再起動しても、アドオンは読み込まれたままで、つなぎ直す。
#[test]
#[ignore = "needs fcitx5"]
fn a_restarted_fcitx_is_connected_again() {
    let mut session = Session::start("restart");
    let desktop = session.desktop();
    session.launch();
    wait(&desktop, |e| *e == Event::Connected(false));
    wait(&desktop, |e| *e == Event::Connected(true));
    let app = App::new(&session);
    app.call("FocusIn", &());
    let Event::Field(Some(field)) = wait(&desktop, |e| matches!(e, Event::Field(Some(_)))) else {
        unreachable!()
    };
    desktop.send(commit("猫", field.id));
    assert_eq!(app.next(), Shown::Commit("猫".into()));
}

/// アドオンは、先に使い始めた接続だけが使える。ほかの接続は、使っている接続が切れるまで使えず、合言葉の無い要求で入力欄に
/// 文字を入れられない。
#[test]
#[ignore = "needs fcitx5"]
fn only_the_connection_that_claimed_the_addon_can_use_it() {
    let session = Session::start("claim");
    let desktop = session.desktop();
    let app = App::new(&session);
    app.call("FocusIn", &());
    let Event::Field(Some(field)) = wait(&desktop, |e| matches!(e, Event::Field(Some(_)))) else {
        unreachable!()
    };
    let other = connect(Some(&session.address)).unwrap();
    let claimed: String = call(&other, SERVICE, ADDON, "Claim", &())
        .unwrap()
        .body()
        .deserialize()
        .unwrap();
    assert!(claimed.is_empty());
    for token in ["", "0123456789abcdef0123456789abcdef"] {
        let reply = call(&other, SERVICE, ADDON, "Commit", &(token, "偽", field.id)).unwrap();
        assert!(!reply.body().deserialize::<bool>().unwrap());
    }
    // 使っていた接続が切れると、ほかの接続が使える。
    drop(desktop);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let claimed: String = call(&other, SERVICE, ADDON, "Claim", &())
            .unwrap()
            .body()
            .deserialize()
            .unwrap();
        if !claimed.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "the addon was never released");
        thread::sleep(Duration::from_millis(20));
    }
    // 不正な確定は、入力欄に届いていない。
    while let Ok(shown) = app.shown.try_recv() {
        assert_ne!(shown, Shown::Commit("偽".into()));
    }
}
