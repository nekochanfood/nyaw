//! Linux: 通知は D-Bus の監視（`monitor`）で取得し、`store` が一覧にする。押下の配信と削除は、通知サーバーごとの
//! D-Bus の API を使う。サーバーごとの対応範囲は AGENT.md を参照。

mod monitor;
mod parse;
mod store;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::mpsc::Receiver;
use std::time::{Duration, SystemTime};

use zbus::blocking::{Connection, connection::Builder};
use zbus::export::serde::Serialize;
use zbus::message::Message;
use zbus::names::WellKnownName;
use zbus::zvariant::{DynamicType, Value};

use self::parse::{Command, DEFAULT_KEY, URLS_HINT};
use self::store::{Event, Key, Origin, Record, Store};
use super::{Backend, Image, Outgoing, Plan, Raw};

const FDO: &str = "org.freedesktop.Notifications";
const FDO_PATH: &str = "/org/freedesktop/Notifications";
const GTK: &str = "org.gtk.Notifications";
const GTK_PATH: &str = "/org/gtk/Notifications";
const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
/// アプリを起動して呼び出す場合も含めた、応答を待つ上限。
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// テスト通知の送信元の名前と `.desktop` の ID。
const SENDER: &str = "nyaw";

/// 通知サーバーの種類。`GetServerInformation` の名前で判別する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plasma,
    Mako,
    Dunst,
    Gnome,
    Other,
}

impl Kind {
    fn of(name: &str) -> Self {
        match name {
            "Plasma" => Self::Plasma,
            "mako" => Self::Mako,
            "dunst" => Self::Dunst,
            "gnome-shell" => Self::Gnome,
            _ => Self::Other,
        }
    }

    /// 送信元ではないプロセスが、通知の ID を指定してアクションを実行する API（パスとインターフェース）。
    fn invoker(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Plasma => Some((FDO_PATH, "org.kde.NotificationManager")),
            Self::Mako => Some(("/fr/emersion/Mako", "fr.emersion.Mako")),
            // dunst は表示の順番でしか指定できず、GNOME とほかのサーバーには API がない。
            Self::Dunst | Self::Gnome | Self::Other => None,
        }
    }
}

/// 現在の通知サーバー。
#[derive(Debug)]
struct Server {
    /// バス上の固有名。
    owner: String,
    kind: Kind,
}

pub(crate) struct Linux {
    /// 呼び出し用の接続。
    bus: Connection,
    /// 監視用の接続。閉じると受信用のスレッドが終了する。
    monitor: Connection,
    events: Receiver<Event>,
    store: Store,
    /// 最初の読み取りを済ませた。
    primed: bool,
}

impl Linux {
    pub(crate) fn new() -> Option<Self> {
        Self::connect(None)
            .map_err(|e| logger::info!("cannot monitor the notifications", error = e))
            .ok()
    }

    /// `address` のバス（`None` はセッションバス）に接続して監視を始める。
    fn connect(address: Option<&str>) -> zbus::Result<Self> {
        let builder = || match address {
            Some(address) => Builder::address(address),
            None => Builder::session(),
        };
        let bus = builder()?.method_timeout(CALL_TIMEOUT).build()?;
        let (monitor, events) = monitor::start(builder()?)?;
        Ok(Self {
            bus,
            monitor,
            events,
            store: Store::default(),
            primed: false,
        })
    }

    fn call<B>(
        &self,
        destination: &str,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message>
    where
        B: Serialize + DynamicType,
    {
        self.bus
            .call_method(Some(destination), path, Some(interface), method, body)
    }

    /// バス名 `name` を持つ接続の固有名。
    fn owner(&self, name: &str) -> Option<String> {
        self.call(DBUS, DBUS_PATH, DBUS, "GetNameOwner", &(name,))
            .and_then(|m| m.body().deserialize::<String>())
            .ok()
    }

    fn server(&self) -> Option<Server> {
        let owner = self.owner(FDO)?;
        let name = self
            .call(&owner, FDO_PATH, FDO, "GetServerInformation", &())
            .and_then(|m| m.body().deserialize::<(String, String, String, String)>())
            .map_or_else(
                |e| {
                    logger::debug!("cannot identify the notification server", error = e);
                    String::new()
                },
                |(name, ..)| name,
            );
        Some(Server {
            kind: Kind::of(&name),
            owner,
        })
    }

    /// 受信した出来事を一覧に反映する。
    fn receive(&mut self) {
        let own = self.bus.unique_name().map(|n| n.to_string());
        while let Ok(mut event) = self.events.try_recv() {
            if let Event::Post { sender, post, .. } = &mut event {
                // URL を開くボタンは、nyaw が送信したテスト通知にだけ認める。
                if own.as_deref() != Some(sender.as_str()) {
                    post.content.urls.clear();
                }
                // ほかのサーバーへ転送するポータルの実装は、転送先の通知で取得する。
                if let Origin::Portal { destination, .. } = &post.origin
                    && !self.is_server(destination)
                {
                    continue;
                }
                let content = &mut post.content;
                if content.app_name.is_empty() {
                    content.app_name = desktop::installed_app(&content.app_id)
                        .map_or_else(|| content.app_id.clone(), |app| app.name);
                }
            }
            self.store.apply(event, SystemTime::now());
        }
    }

    /// 呼び出し先 `name` が通知サーバー自身であるか。
    fn is_server(&self, name: &str) -> bool {
        self.owner(FDO)
            .is_some_and(|server| self.owner(name) == Some(server))
    }

    /// 通知 `record` のアクション `command` をアプリへ届けられるか。
    fn deliverable(record: &Record, server: Option<&Server>, command: &Command) -> bool {
        if record.expired {
            return false;
        }
        match (command, &record.key) {
            (Command::Key(_), Key::Fdo { server: owner, .. }) => {
                server.is_some_and(|s| s.owner == *owner && s.kind.invoker().is_some())
            }
            (Command::Action { .. }, _) => object_path(&record.content.app_id).is_some(),
            (Command::Key(_), _) => false,
        }
    }

    /// `org.freedesktop.Application` を実装するアプリを呼び出す。起動していなければバスが起動する。
    fn application<B>(&self, app: &str, method: &str, body: &B) -> zbus::Result<()>
    where
        B: Serialize + DynamicType,
    {
        let path = object_path(app).ok_or_else(|| {
            zbus::Error::Failure("the app does not support D-Bus activation".into())
        })?;
        self.call(app, &path, "org.freedesktop.Application", method, body)
            .map(drop)
    }

    fn deliver(&self, record: &Record, command: Option<&Command>) -> zbus::Result<()> {
        let app = &record.content.app_id;
        // ウィンドウを前面に出すための activation token は、監視する側からは取得できない。
        let platform: HashMap<&str, Value<'_>> = HashMap::new();
        match command {
            None => self.application(app, "Activate", &(platform,)),
            Some(Command::Action { name, target }) => {
                let target: Vec<&Value<'_>> = target.iter().map(|t| &**t).collect();
                self.application(app, "ActivateAction", &(name, target, platform))
            }
            Some(Command::Key(key)) => {
                let Key::Fdo { server: owner, id } = &record.key else {
                    return Err(zbus::Error::Failure("not a server notification".into()));
                };
                let (path, interface) = self
                    .server()
                    .filter(|s| s.owner == *owner)
                    .and_then(|s| s.kind.invoker())
                    .ok_or_else(|| {
                        zbus::Error::Failure("the server cannot invoke the action".into())
                    })?;
                self.call(owner, path, interface, "InvokeAction", &(id, key))
                    .map(drop)
            }
        }
    }

    /// 通知サーバーの一覧からも通知を消す。送信元以外の削除を受け付けないサーバーでは何もしない。
    fn close(&self, key: &Key) -> zbus::Result<()> {
        match key {
            Key::Fdo { server: owner, id } => {
                let Some(server) = self.server().filter(|s| s.owner == *owner) else {
                    return Ok(());
                };
                if server.kind == Kind::Gnome {
                    return Ok(());
                }
                self.call(owner, FDO_PATH, FDO, "CloseNotification", &(id,))?;
                if server.kind == Kind::Dunst {
                    // dunst は閉じた通知を履歴に残す。
                    self.call(
                        owner,
                        FDO_PATH,
                        "org.dunstproject.cmd0",
                        "NotificationRemoveFromHistory",
                        &(id,),
                    )?;
                }
                Ok(())
            }
            Key::Gtk { app, id } => self
                .call(GTK, GTK_PATH, GTK, "RemoveNotification", &(app, id))
                .map(drop),
            // ポータルの通知を取り下げる API は、ポータルだけが呼び出す内部のものである。
            Key::Portal { .. } => Ok(()),
        }
    }

    /// テスト通知を `Notify` で送信する。
    fn notify(&self, toast: &Outgoing) -> zbus::Result<()> {
        let mut actions = vec![DEFAULT_KEY.to_owned(), String::new()];
        for (i, (label, _)) in toast.buttons.iter().enumerate() {
            actions.extend([format!("button-{i}"), label.clone()]);
        }
        let urls: Vec<&str> = std::iter::once(toast.url.as_str())
            .chain(toast.buttons.iter().map(|(_, url)| url.as_str()))
            .collect();
        let hints = HashMap::from([
            ("desktop-entry", Value::from(SENDER)),
            (URLS_HINT, Value::from(urls)),
        ]);
        // 本文は書式として解釈されるため、記号を文字参照にする。
        let body = toast
            .body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        self.call(
            FDO,
            FDO_PATH,
            FDO,
            "Notify",
            &(
                SENDER,
                0u32,
                SENDER,
                &toast.title,
                body,
                actions,
                hints,
                -1i32,
            ),
        )
        .map(drop)
    }
}

impl Drop for Linux {
    fn drop(&mut self) {
        let _ = self.monitor.clone().close();
    }
}

impl Backend for Linux {
    fn read(&mut self) -> Option<Vec<Raw>> {
        // 呼び出し側は、最初の読み取りにある通知を起動前のものとみなす。監視は起動後の通知だけを受信するため、
        // 最初は空を返し、受信済みのものを次の読み取りで返す。
        if !self.primed {
            self.primed = true;
            return Some(Vec::new());
        }
        self.receive();
        Some(
            self.store
                .records()
                .map(|r| Raw {
                    id: r.id,
                    app_id: r.content.app_id.clone(),
                    app_name: r.content.app_name.clone(),
                    texts: vec![r.content.title.clone(), r.content.body.clone()],
                    arrived: r.arrived,
                    revision: r.revision,
                })
                .collect(),
        )
    }

    fn plans(&mut self, raw: &Raw) -> (Plan, Vec<(String, Plan)>) {
        let Some(record) = self.store.get(raw.id) else {
            return (Plan::Launch, Vec::new());
        };
        let content = &record.content;
        if let Some((body, buttons)) = content.urls.split_first() {
            let buttons = content
                .buttons
                .iter()
                .zip(buttons)
                .map(|((label, _), url)| (label.clone(), Plan::Url(url.clone())))
                .collect();
            return (Plan::Url(body.clone()), buttons);
        }
        let server = matches!(record.key, Key::Fdo { .. })
            .then(|| self.server())
            .flatten();
        let deliverable = |command| Self::deliverable(record, server.as_ref(), command);
        let launch = match &content.default {
            Some(command) if deliverable(command) => Plan::Invoke(DEFAULT_KEY.into()),
            _ => Plan::Launch,
        };
        // ボタンは番号で指定する。
        let buttons = content
            .buttons
            .iter()
            .enumerate()
            .filter(|(_, (_, command))| deliverable(command))
            .map(|(i, (label, _))| (label.clone(), Plan::Invoke(i.to_string())))
            .collect();
        (launch, buttons)
    }

    /// アプリのアイコン、通知が指定するアイコン、通知に埋め込まれた画像の順に使う。
    fn icon(&mut self, raw: &Raw) -> Option<Image> {
        let content = &self.store.get(raw.id)?.content;
        [&content.app_id, &content.app_name]
            .into_iter()
            .find_map(|id| desktop::installed_app(id)?.icon)
            .or_else(|| {
                content
                    .icons
                    .iter()
                    .find_map(|icon| desktop::themed_icon(&local_path(icon)?))
            })
            .or_else(|| content.image.clone())
    }

    fn activate(&mut self, id: u32, app: &str, plan: &Plan) -> bool {
        let Some(record) = self.store.get(id) else {
            return false;
        };
        let command = match plan {
            Plan::Url(_) => return false,
            Plan::Launch => None,
            Plan::Invoke(key) => {
                let command = if key == DEFAULT_KEY {
                    record.content.default.as_ref()
                } else {
                    key.parse::<usize>()
                        .ok()
                        .and_then(|i| record.content.buttons.get(i))
                        .map(|(_, command)| command)
                };
                let Some(command) = command else {
                    return false;
                };
                Some(command)
            }
        };
        self.deliver(record, command)
            .map_err(|e| {
                logger::warn!(
                    "cannot deliver the notification to the app",
                    app = app,
                    error = e
                );
            })
            .is_ok()
    }

    fn remove(&mut self, id: u32) {
        let Some(record) = self.store.remove(id) else {
            return;
        };
        if let Err(e) = self.close(&record.key) {
            logger::debug!("cannot remove the notification", id = id, error = e);
        }
    }

    fn send(&mut self, toast: &Outgoing) {
        if let Err(e) = self.notify(toast) {
            logger::warn!("cannot show the test notification", error = e);
        }
    }
}

/// `org.freedesktop.Application` のオブジェクトのパス。バス名として使えない ID のアプリは `None`。
fn object_path(app: &str) -> Option<String> {
    WellKnownName::try_from(app).ok()?;
    Some(format!("/{}", app.replace('.', "/").replace('-', "_")))
}

/// アイコンの指定（アイコン名、絶対パス、`file` の URI）を、アイコン名かパスにする。
fn local_path(icon: &str) -> Option<String> {
    let Some(rest) = icon.strip_prefix("file://") else {
        return Some(icon.to_owned());
    };
    // ホスト名のない、このマシンのファイルだけを読む。
    if !rest.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let hex = [input.next()?, input.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    OsString::from_vec(bytes).into_string().ok()
}
