//! Mutter の D-Bus（`org.gnome.Mutter.ScreenCast` と `org.gnome.Mutter.RemoteDesktop`）での画面の取り込みと入力。
//! xdg-desktop-portal の GNOME の実装が使う、Mutter 自身の API である。portal と違い、確認画面を出さない
//! （GNOME 51 で確かめた）。Shell の拡張（エージェント）は要らない。

use std::{collections::HashMap, io, sync::mpsc, thread, time::Duration};

use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedObjectPath, Value},
};

const REMOTE: &str = "org.gnome.Mutter.RemoteDesktop";
const REMOTE_SESSION: &str = "org.gnome.Mutter.RemoteDesktop.Session";
const CAST: &str = "org.gnome.Mutter.ScreenCast";
/// ストリームのノードが届くのを待つ上限。
const WAIT: Duration = Duration::from_secs(5);
/// カーソルを画像に描かず、PipeWire のメタデータで送る。
const CURSOR_METADATA: u32 = 2;

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Mutter の取り込みの API があるか。
pub(super) fn available() -> bool {
    Connection::session()
        .and_then(|bus| {
            zbus::blocking::fdo::DBusProxy::new(&bus)?
                .name_has_owner(CAST.try_into()?)
                .map_err(Into::into)
        })
        .unwrap_or(false)
}

/// 入力のセッション（RemoteDesktop）。落とすと終える。
pub(crate) struct Remote {
    bus: Connection,
    session: OwnedObjectPath,
}

impl Remote {
    fn create() -> io::Result<Self> {
        let bus = Connection::session().map_err(other)?;
        let remote =
            Proxy::new(&bus, REMOTE, "/org/gnome/Mutter/RemoteDesktop", REMOTE).map_err(other)?;
        let session: OwnedObjectPath = remote.call("CreateSession", &()).map_err(other)?;
        Ok(Self { bus, session })
    }

    fn proxy(&self) -> io::Result<Proxy<'_>> {
        Proxy::new(&self.bus, REMOTE, self.session.as_ref(), REMOTE_SESSION).map_err(other)
    }

    /// キーボードだけのセッションを始める。
    pub(super) fn new() -> io::Result<Self> {
        let remote = Self::create()?;
        remote
            .proxy()?
            .call::<_, _, ()>("Start", &())
            .map_err(other)?;
        Ok(remote)
    }

    fn notify<B>(&self, method: &str, body: &B) -> io::Result<()>
    where
        B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        self.bus
            .call_method(
                Some(REMOTE),
                self.session.as_ref(),
                Some(REMOTE_SESSION),
                method,
                body,
            )
            .map(drop)
            .map_err(other)
    }

    /// evdev のキーコード `code` を押すか離す（Mutter の配列で解釈される）。
    pub(super) fn key(&self, code: u16, down: bool) -> io::Result<()> {
        self.notify("NotifyKeyboardKeycode", &(u32::from(code), down))
    }

    /// keysym を押すか離す（Mutter が配列から探す）。
    pub(super) fn keysym(&self, keysym: u32, down: bool) -> io::Result<()> {
        self.notify("NotifyKeyboardKeysym", &(keysym, down))
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.notify("Stop", &());
    }
}

/// 1 つのモニターの取り込みと、そのモニターへの入力のセッション。落とすと終える。
pub(crate) struct Cast {
    remote: Remote,
    stream: OwnedObjectPath,
    node: u32,
}

impl Cast {
    /// コネクタの名前が `connector` のモニターを取り込む。
    pub(super) fn new(connector: &str) -> io::Result<Self> {
        let mut cast = Self {
            remote: Remote::create()?,
            stream: OwnedObjectPath::default(),
            node: 0,
        };
        // 失敗しても、作ったセッションは落とすときに止める。
        cast.start(connector)?;
        Ok(cast)
    }

    fn start(&mut self, connector: &str) -> io::Result<()> {
        let bus = self.remote.bus.clone();
        let remote = self.remote.proxy()?;
        let id: String = remote.get_property("SessionId").map_err(other)?;
        let casts = Proxy::new(&bus, CAST, "/org/gnome/Mutter/ScreenCast", CAST).map_err(other)?;
        let properties = HashMap::from([("remote-desktop-session-id", Value::from(id.as_str()))]);
        let cast_session: OwnedObjectPath =
            casts.call("CreateSession", &(properties,)).map_err(other)?;
        let cast = Proxy::new(&bus, CAST, cast_session.as_ref(), format!("{CAST}.Session"))
            .map_err(other)?;
        let options = HashMap::from([("cursor-mode", Value::from(CURSOR_METADATA))]);
        self.stream = cast
            .call("RecordMonitor", &(connector, options))
            .map_err(other)?;
        // ノードは、セッションを始めた後にシグナルで届く。始める前に受け取りを用意する。
        let stream = Proxy::new(
            &bus,
            CAST,
            self.stream.clone().into_inner(),
            format!("{CAST}.Stream"),
        )
        .map_err(other)?;
        let mut added = stream
            .receive_signal("PipeWireStreamAdded")
            .map_err(other)?;
        let (send, node) = mpsc::channel();
        // ponytail: 届かなければ、このスレッドはセッションが終わるまで残る。期限付きの受け取りが要るなら非同期の API にする。
        thread::Builder::new()
            .name("mutter-cast".into())
            .spawn(move || {
                if let Some(message) = added.next() {
                    let _ = send.send(message.body().deserialize::<u32>());
                }
            })
            .map_err(other)?;
        remote.call::<_, _, ()>("Start", &()).map_err(other)?;
        self.node = node
            .recv_timeout(WAIT)
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "Mutter did not start the stream")
            })?
            .map_err(other)?;
        Ok(())
    }

    pub(super) fn node(&self) -> u32 {
        self.node
    }

    fn notify<B>(&self, method: &str, body: &B) -> io::Result<()>
    where
        B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        self.remote.notify(method, body)
    }

    /// モニターの左上からの論理座標へ動かす。
    pub(super) fn motion(&self, x: f64, y: f64) -> io::Result<()> {
        self.notify("NotifyPointerMotionAbsolute", &(self.stream.as_str(), x, y))
    }

    /// evdev のボタンの番号 `button` を押すか離す。
    pub(super) fn button(&self, button: u32, down: bool) -> io::Result<()> {
        self.notify("NotifyPointerButton", &(button as i32, down))
    }

    /// ホイールのノッチ数（上・右が正）。Mutter は下・右を正とする。
    pub(super) fn scroll(&self, vertical: i32, horizontal: i32) -> io::Result<()> {
        for (axis, steps) in [(0u32, -vertical), (1, horizontal)] {
            if steps != 0 {
                self.notify("NotifyPointerAxisDiscrete", &(axis, steps))?;
            }
        }
        Ok(())
    }
}
