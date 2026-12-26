//! テスト専用の D-Bus（`dbus-daemon`）に模擬の通知サーバーとアプリを立て、監視から押下の配送と削除までを検証する。
//! ユーザーのセッションバスには接続しない。

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command as Process, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

use zbus::message::Flags;
use zbus::zvariant::{OwnedValue, Structure};

use super::*;
use crate::{Notification, Notifications};

/// 条件が満たされるのを待つ上限。
const TIMEOUT: Duration = Duration::from_secs(10);
const APP: &str = "org.example.Chat-App";
const APP_PATH: &str = "/org/example/Chat_App";

/// テスト専用のセッションバス。ドロップすると停止する。
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut daemon = Process::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            // 監視の開始と終了を出力するため、標準エラー出力は捨てる。
            .stderr(Stdio::null())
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

    /// このバスに接続する設定。呼び出しを受ける模擬の相手は、`serve_at` と `name` もここに指定する。接続の後から
    /// 登録すると、受信の開始（非同期）より先に届いた呼び出しが失われ、送信側が時間切れになる。
    fn builder(&self) -> Builder<'_> {
        Builder::address(self.address.as_str())
            .unwrap()
            .method_timeout(TIMEOUT)
    }

    fn connection(&self) -> Connection {
        self.builder().build().unwrap()
    }

    /// 監視を始めたバックエンド。
    fn backend(&self) -> Linux {
        Linux::connect(Some(&self.address)).unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// 模擬の相手が受け取った呼び出し。
type Calls = Arc<Mutex<Vec<String>>>;

fn record(calls: &Calls, call: String) {
    calls.lock().unwrap().push(call);
}

fn taken(calls: &Calls) -> Vec<String> {
    std::mem::take(&mut calls.lock().unwrap())
}

struct Fdo {
    name: &'static str,
    next: u32,
    calls: Calls,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Fdo {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        _app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        _body: String,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        if summary == "rejected" {
            return Err(zbus::fdo::Error::Failed("rejected".into()));
        }
        if replaces_id != 0 {
            return Ok(replaces_id);
        }
        self.next += 1;
        Ok(self.next)
    }

    fn close_notification(&self, id: u32) {
        record(&self.calls, format!("CloseNotification {id}"));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (self.name.into(), "test".into(), "1".into(), "1.2".into())
    }
}

struct Kde(Calls);

#[zbus::interface(name = "org.kde.NotificationManager")]
impl Kde {
    fn invoke_action(&self, id: u32, action_key: String) {
        record(&self.0, format!("kde InvokeAction {id} {action_key}"));
    }
}

struct Mako(Calls);

#[zbus::interface(name = "fr.emersion.Mako")]
impl Mako {
    fn invoke_action(&self, id: u32, action_key: String) {
        record(&self.0, format!("mako InvokeAction {id} {action_key}"));
    }
}

struct Dunst(Calls);

#[zbus::interface(name = "org.dunstproject.cmd0")]
impl Dunst {
    fn notification_remove_from_history(&self, id: u32) {
        record(&self.0, format!("RemoveFromHistory {id}"));
    }
}

struct Gtk(Calls);

#[zbus::interface(name = "org.gtk.Notifications")]
impl Gtk {
    fn add_notification(
        &self,
        _app: String,
        _id: String,
        _notification: HashMap<String, OwnedValue>,
    ) {
    }

    fn remove_notification(&self, app: String, id: String) {
        record(&self.0, format!("gtk RemoveNotification {app} {id}"));
    }
}

struct Portal;

#[zbus::interface(name = "org.freedesktop.impl.portal.Notification")]
impl Portal {
    fn add_notification(
        &self,
        _app: String,
        _id: String,
        _notification: HashMap<String, OwnedValue>,
    ) {
    }

    fn remove_notification(&self, _app: String, _id: String) {}
}

struct Application(Calls);

#[zbus::interface(name = "org.freedesktop.Application")]
impl Application {
    fn activate(&self, _platform_data: HashMap<String, OwnedValue>) {
        record(&self.0, "Activate".into());
    }

    fn activate_action(
        &self,
        action_name: String,
        parameter: Vec<OwnedValue>,
        _platform_data: HashMap<String, OwnedValue>,
    ) {
        let parameter: Vec<String> = parameter
            .iter()
            .map(|v| String::try_from(v.try_clone().unwrap()).unwrap())
            .collect();
        record(
            &self.0,
            format!("ActivateAction {action_name} {parameter:?}"),
        );
    }
}

/// `name` を名乗る通知サーバー。`Plasma` と `mako` と `dunst` は、固有の API も持つ。
fn server(bus: &Bus, name: &'static str, calls: &Calls) -> Connection {
    server_builder(bus, name, calls).build().unwrap()
}

/// [`server`] の接続前の設定。
fn server_builder<'a>(bus: &'a Bus, name: &'static str, calls: &Calls) -> Builder<'a> {
    let fdo = Fdo {
        name,
        next: 0,
        calls: calls.clone(),
    };
    let builder = bus.builder().serve_at(FDO_PATH, fdo).unwrap();
    match name {
        "Plasma" => builder.serve_at(FDO_PATH, Kde(calls.clone())),
        "mako" => builder.serve_at("/fr/emersion/Mako", Mako(calls.clone())),
        "dunst" => builder.serve_at(FDO_PATH, Dunst(calls.clone())),
        _ => Ok(builder),
    }
    .and_then(|builder| builder.name(FDO))
    .unwrap()
}

/// 呼び出しを `path` の `object` で受ける、バス名 `name` の接続。
fn service(
    bus: &Bus,
    name: &'static str,
    path: &'static str,
    object: impl zbus::object_server::Interface,
) -> Connection {
    bus.builder()
        .serve_at(path, object)
        .and_then(|builder| builder.name(name))
        .and_then(Builder::build)
        .unwrap()
}

fn application(bus: &Bus, calls: &Calls) -> Connection {
    service(bus, APP, APP_PATH, Application(calls.clone()))
}

/// 通知を送信するアプリ側の呼び出し。
struct Post<'a> {
    replaces: u32,
    title: &'a str,
    body: &'a str,
    actions: &'a [&'a str],
    hints: Vec<(&'a str, Value<'a>)>,
}

impl<'a> Post<'a> {
    fn new(title: &'a str) -> Self {
        Self {
            replaces: 0,
            title,
            body: "",
            actions: &[],
            hints: vec![("desktop-entry", APP.into())],
        }
    }

    fn send(self, sender: &Connection) -> zbus::Result<u32> {
        let hints: HashMap<&str, Value<'_>> = self.hints.into_iter().collect();
        sender
            .call_method(
                Some(FDO),
                FDO_PATH,
                Some(FDO),
                "Notify",
                &(
                    "Chat",
                    self.replaces,
                    "",
                    self.title,
                    self.body,
                    self.actions,
                    hints,
                    -1i32,
                ),
            )?
            .body()
            .deserialize()
    }
}

fn close(server: &Connection, id: u32, reason: u32) {
    server
        .emit_signal(
            None::<&str>,
            FDO_PATH,
            FDO,
            "NotificationClosed",
            &(id, reason),
        )
        .unwrap();
}

/// `condition` が値を返すまで読み取りを繰り返す。
fn wait<T>(backend: &mut Linux, condition: impl Fn(&[Raw]) -> Option<T>) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let raws = backend.read().unwrap();
        if let Some(value) = condition(&raws) {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out: {raws:#?}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// 見出し `title` の通知が現れるまで待つ。
fn titled(backend: &mut Linux, title: &str) -> Raw {
    wait(backend, |raws| {
        raws.iter().find(|r| r.texts[0] == title).cloned()
    })
}

fn titles(backend: &mut Linux) -> Vec<String> {
    let raws = backend.read().unwrap();
    raws.into_iter().map(|r| r.texts[0].clone()).collect()
}

const ACTIONS: [&str; 4] = ["default", "Open", "mute", "Mute"];

#[test]
fn notifications_are_read_replaced_and_closed() {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    // 監視は、通知サーバーより先に始めてもよい。
    let server = server(&bus, "Plasma", &calls);
    let app = bus.connection();
    let id = Post {
        body: "<b>Hello</b> &amp; welcome",
        ..Post::new("first")
    }
    .send(&app)
    .unwrap();
    assert!(Post::new("rejected").send(&app).is_err());
    Post::new("second").send(&app).unwrap();
    let second = titled(&mut backend, "second");
    assert_eq!(titles(&mut backend), ["first", "second"]);
    let first = titled(&mut backend, "first");
    assert_eq!(
        (first.app_id.as_str(), first.app_name.as_str()),
        (APP, "Chat")
    );
    assert_eq!(first.texts[1], "Hello & welcome");
    assert_ne!(first.id, second.id);

    Post {
        replaces: id,
        ..Post::new("edited")
    }
    .send(&app)
    .unwrap();
    let edited = titled(&mut backend, "edited");
    assert_eq!((edited.id, edited.revision), (first.id, 1));

    // 表示時間が過ぎた通知は残り、閉じた通知は消える。
    close(&server, id, 1);
    wait(&mut backend, |raws| {
        raws.iter().any(|r| r.revision == 2).then_some(())
    });
    close(&server, id, 2);
    wait(&mut backend, |raws| (raws.len() == 1).then_some(()));
    assert_eq!(titles(&mut backend), ["second"]);
}

/// 監視の開始後に受信した通知は、最初の読み取りにあっても新着とする。
#[test]
fn notifications_received_before_the_first_read_are_new() {
    let bus = Bus::start();
    let _server = server(&bus, "Plasma", &Calls::default());
    let mut backend = bus.backend();
    assert!(!backend.lists_earlier());
    Post::new("early").send(&bus.connection()).unwrap();
    titled(&mut backend, "early");
}

/// アクションを実行できるサーバー（KDE と mako）では、その API で押下を届け、通知を閉じる。
fn actions_are_invoked_through(name: &'static str, prefix: &str) {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let server = server(&bus, name, &calls);
    let app = bus.connection();
    let id = Post {
        actions: &ACTIONS,
        ..Post::new("message")
    }
    .send(&app)
    .unwrap();
    let raw = titled(&mut backend, "message");
    let (launch, buttons) = backend.plans(&raw);
    assert_eq!(launch, Plan::Invoke("default".into()));
    assert_eq!(buttons, [("Mute".to_owned(), Plan::Invoke("0".into()))]);
    assert!(backend.activate(raw.id, APP, &launch));
    assert!(backend.activate(raw.id, APP, &buttons[0].1));
    assert!(!backend.activate(raw.id, APP, &Plan::Invoke("9".into())));
    assert_eq!(
        taken(&calls),
        [
            format!("{prefix} InvokeAction {id} default"),
            format!("{prefix} InvokeAction {id} mute")
        ]
    );
    backend.remove(raw.id);
    assert_eq!(taken(&calls), [format!("CloseNotification {id}")]);
    assert!(titles(&mut backend).is_empty());

    // 表示時間が過ぎると、アプリへ届けるアクションは使えない。
    let id = Post {
        actions: &ACTIONS,
        ..Post::new("late")
    }
    .send(&app)
    .unwrap();
    titled(&mut backend, "late");
    close(&server, id, 1);
    let raw = wait(&mut backend, |raws| {
        raws.iter().find(|r| r.revision == 1).cloned()
    });
    assert_eq!(backend.plans(&raw), (Plan::Launch, Vec::new()));
}

#[test]
fn plasma_actions_are_invoked() {
    actions_are_invoked_through("Plasma", "kde");
}

#[test]
fn mako_actions_are_invoked() {
    actions_are_invoked_through("mako", "mako");
}

/// ID を指定してアクションを実行できないサーバーでは、本文でアプリを開くだけにし、削除は受け付けるサーバーに求める。
fn actions_are_unavailable_on(name: &'static str, closing: &[&str]) {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let _server = server(&bus, name, &calls);
    let _application = application(&bus, &calls);
    Post {
        actions: &ACTIONS,
        ..Post::new("message")
    }
    .send(&bus.connection())
    .unwrap();
    let raw = titled(&mut backend, "message");
    assert_eq!(backend.plans(&raw), (Plan::Launch, Vec::new()), "{name}");
    assert!(backend.activate(raw.id, APP, &Plan::Launch));
    assert_eq!(taken(&calls), ["Activate"]);
    backend.remove(raw.id);
    assert_eq!(taken(&calls), closing, "{name}");
    assert!(titles(&mut backend).is_empty());
}

#[test]
fn dunst_removes_from_its_history() {
    actions_are_unavailable_on("dunst", &["CloseNotification 1", "RemoveFromHistory 1"]);
}

#[test]
fn gnome_is_not_asked_to_close_other_apps_notifications() {
    actions_are_unavailable_on("gnome-shell", &[]);
}

#[test]
fn other_servers_are_asked_to_close() {
    actions_are_unavailable_on("quickshell", &["CloseNotification 1"]);
}

#[test]
fn opening_an_app_without_dbus_activation_fails() {
    let bus = Bus::start();
    let mut backend = bus.backend();
    let _server = server(&bus, "Plasma", &Calls::default());
    let app = bus.connection();
    for (title, entry) in [("absent", "org.example.Absent"), ("plain", "firefox")] {
        Post {
            hints: vec![("desktop-entry", entry.into())],
            ..Post::new(title)
        }
        .send(&app)
        .unwrap();
        let raw = titled(&mut backend, title);
        assert!(!backend.activate(raw.id, entry, &Plan::Launch), "{entry}");
    }
}

#[test]
fn a_restarted_server_is_not_asked_about_old_ids() {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let old = server(&bus, "Plasma", &calls);
    Post {
        actions: &ACTIONS,
        ..Post::new("old")
    }
    .send(&bus.connection())
    .unwrap();
    let raw = titled(&mut backend, "old");
    old.close().unwrap();
    let new = server(&bus, "Plasma", &calls);
    assert!(!backend.activate(raw.id, APP, &Plan::Invoke("default".into())));
    backend.remove(raw.id);
    assert!(taken(&calls).is_empty());
    // 新しいサーバーの通知は、監視を作り直さずに受信する。
    Post::new("new").send(&bus.connection()).unwrap();
    titled(&mut backend, "new");
    drop(new);
}

/// GNOME は、受け取った通知を内部の通知サーバーへ転送する。
#[test]
fn forwarded_notifications_are_not_listed_twice() {
    let bus = Bus::start();
    let _server = server(&bus, "gnome-shell", &Calls::default());
    let mut backend = bus.backend();
    let app = bus.connection();
    Post {
        hints: vec![("x-shell-sender", ":1.2".into())],
        ..Post::new("forwarded")
    }
    .send(&app)
    .unwrap();
    Post::new("direct").send(&app).unwrap();
    titled(&mut backend, "direct");
    assert_eq!(titles(&mut backend), ["direct"]);
}

/// `reply` が `false` の呼び出しは、GLib と同じく応答を要求しない。
fn add(sender: &Connection, destination: &str, path: &str, interface: &str, id: &str, reply: bool) {
    let target = Value::new(Value::from("room"));
    let button = HashMap::from([
        ("label", Value::from("Reply")),
        ("action", Value::from("app.reply")),
        ("target", target),
    ]);
    let notification: HashMap<&str, Value<'_>> = HashMap::from([
        ("title", Value::from(id)),
        ("body", Value::from("text")),
        ("default-action", Value::from("app.open")),
        ("buttons", Value::from(vec![button])),
    ]);
    let call = Message::method_call(path, "AddNotification")
        .unwrap()
        .destination(destination)
        .unwrap()
        .interface(interface)
        .unwrap();
    let call = if reply {
        call
    } else {
        call.with_flags(Flags::NoReplyExpected).unwrap()
    };
    let call = call.build(&(APP, id, notification)).unwrap();
    sender.send(&call).unwrap();
}

fn gtk(bus: &Bus, calls: &Calls) -> Connection {
    service(bus, GTK, GTK_PATH, Gtk(calls.clone()))
}

#[test]
fn gtk_notifications_call_the_app_and_are_removed() {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let _gtk = gtk(&bus, &calls);
    let _application = application(&bus, &calls);
    let sender = bus.connection();
    add(&sender, GTK, GTK_PATH, GTK, "one", false);
    let raw = titled(&mut backend, "one");
    assert_eq!((raw.app_id.as_str(), raw.texts[1].as_str()), (APP, "text"));
    let (launch, buttons) = backend.plans(&raw);
    assert_eq!(launch, Plan::Invoke("default".into()));
    assert_eq!(buttons, [("Reply".to_owned(), Plan::Invoke("0".into()))]);
    assert!(backend.activate(raw.id, APP, &launch));
    assert!(backend.activate(raw.id, APP, &buttons[0].1));
    assert_eq!(
        taken(&calls),
        ["ActivateAction open []", r#"ActivateAction reply ["room"]"#]
    );
    backend.remove(raw.id);
    assert_eq!(taken(&calls), [format!("gtk RemoveNotification {APP} one")]);

    add(&sender, GTK, GTK_PATH, GTK, "two", true);
    titled(&mut backend, "two");
    sender
        .call_method(
            Some(GTK),
            GTK_PATH,
            Some(GTK),
            "RemoveNotification",
            &(APP, "two"),
        )
        .unwrap();
    wait(&mut backend, |raws| raws.is_empty().then_some(()));
}

/// KDE は通知サーバー自身がポータルの実装を持つ。ほかの実装は通知サーバーへ転送するため、転送先で取得する。
#[test]
fn portal_notifications_are_listed_only_when_the_server_shows_them_itself() {
    const NATIVE: &str = "org.freedesktop.impl.portal.desktop.plasmanotify";
    const FORWARDING: &str = "org.freedesktop.impl.portal.desktop.gtk";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const INTERFACE: &str = "org.freedesktop.impl.portal.Notification";
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let _server = server_builder(&bus, "Plasma", &calls)
        .serve_at(PATH, Portal)
        .and_then(|builder| builder.name(NATIVE))
        .and_then(Builder::build)
        .unwrap();
    let _forwarding = service(&bus, FORWARDING, PATH, Portal);
    let _application = application(&bus, &calls);
    let portal = bus.connection();
    add(&portal, FORWARDING, PATH, INTERFACE, "forwarded", true);
    add(&portal, NATIVE, PATH, INTERFACE, "native", true);
    let raw = titled(&mut backend, "native");
    assert_eq!(titles(&mut backend), ["native"]);
    let (launch, _) = backend.plans(&raw);
    assert!(backend.activate(raw.id, APP, &launch));
    assert_eq!(taken(&calls), ["ActivateAction open []"]);
    backend.remove(raw.id);
    assert!(taken(&calls).is_empty());
}

#[test]
fn the_test_notification_opens_its_urls() {
    let bus = Bus::start();
    let calls = Calls::default();
    let mut backend = bus.backend();
    let _server = server(&bus, "gnome-shell", &calls);
    backend.send(&Outgoing {
        title: "test".into(),
        body: "a < b & c".into(),
        url: "https://example.com/".into(),
        buttons: vec![("Releases".into(), "https://example.com/releases".into())],
    });
    let raw = titled(&mut backend, "test");
    assert_eq!(
        (raw.app_name.as_str(), raw.texts[1].as_str()),
        (os::app().name, "a < b & c")
    );
    assert_eq!(
        backend.plans(&raw),
        (
            Plan::Url("https://example.com/".into()),
            vec![(
                "Releases".to_owned(),
                Plan::Url("https://example.com/releases".into())
            )]
        )
    );

    // ほかの送信元が同じヒントを付けても、URL は開かない。
    Post {
        hints: vec![(urls_hint().as_str(), vec!["https://example.com/"].into())],
        ..Post::new("other")
    }
    .send(&bus.connection())
    .unwrap();
    let raw = titled(&mut backend, "other");
    assert_eq!(backend.plans(&raw), (Plan::Launch, Vec::new()));
}

#[test]
fn icons_come_from_files_and_embedded_images() {
    let bus = Bus::start();
    let mut backend = bus.backend();
    let _server = server(&bus, "Plasma", &Calls::default());
    let app = bus.connection();
    let file = std::env::temp_dir().join(format!("test notify {}.png", std::process::id()));
    image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]))
        .save(&file)
        .unwrap();
    let uri = format!("file://{}", file.display()).replace(' ', "%20");
    Post {
        hints: vec![("image-path", uri.into())],
        ..Post::new("file")
    }
    .send(&app)
    .unwrap();
    let raw = titled(&mut backend, "file");
    let icon = backend.icon(&raw).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!((icon.width, &icon.rgba[..4]), (8, &[1, 2, 3, 255][..]));

    let pixel = Structure::from((1i32, 1i32, 4i32, true, 8i32, 4i32, vec![4u8, 5, 6, 7]));
    Post {
        hints: vec![("image-data", Value::from(pixel))],
        ..Post::new("data")
    }
    .send(&app)
    .unwrap();
    let raw = titled(&mut backend, "data");
    assert_eq!(&backend.icon(&raw).unwrap().rgba[..], [4, 5, 6, 7]);
}

#[test]
fn file_uris_become_paths() {
    assert_eq!(local_path("mail").as_deref(), Some("mail"));
    assert_eq!(local_path("file:///a%20b.png").as_deref(), Some("/a b.png"));
    assert_eq!(local_path("file://host/a.png"), None);
    assert_eq!(local_path("file:///a%2"), None);
}

/// ワーカーを通して、一覧への反映、押下の配送、削除を行う。
#[test]
fn the_worker_lists_and_activates_notifications() {
    let bus = Bus::start();
    let calls = Calls::default();
    let _server = server(&bus, "Plasma", &calls);
    let address = bus.address.clone();
    let (ready, started) = std::sync::mpsc::channel();
    let notifications = Notifications::spawn(move || {
        let backend = Linux::connect(Some(&address)).ok()?;
        ready.send(()).ok()?;
        Some(Box::new(backend) as Box<dyn Backend>)
    });
    started.recv_timeout(TIMEOUT).unwrap();
    let id = Post {
        actions: &ACTIONS,
        ..Post::new("message")
    }
    .send(&bus.connection())
    .unwrap();
    let until = |condition: &dyn Fn(&[Arc<Notification>]) -> bool| {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let list = notifications.now();
            if condition(&list) {
                return list;
            }
            assert!(Instant::now() < deadline, "timed out: {list:#?}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    let list = until(&|list| !list.is_empty());
    assert_eq!(list[0].title, "message");
    assert_eq!(list[0].actions[0].label, "Mute");
    notifications.activate(list[0].id, Some(0));
    until(&|list| list.is_empty());
    assert_eq!(
        taken(&calls),
        [
            format!("kde InvokeAction {id} mute"),
            format!("CloseNotification {id}")
        ]
    );
}
