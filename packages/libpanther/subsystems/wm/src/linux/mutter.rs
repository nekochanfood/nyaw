//! Mutter の D-Bus（`org.gnome.Mutter.ScreenCast` と `org.gnome.Mutter.RemoteDesktop`）での画面の取り込みと入力。
//! xdg-desktop-portal の GNOME の実装が使う、Mutter 自身の API である。portal と違い、確認画面を出さない
//! （GNOME 51 で確かめた）。Shell の拡張（エージェント）は要らない。

use std::{collections::HashMap, io, time::Duration};

use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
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

/// 論理モニターの一覧の 1 件（`org.gnome.Mutter.DisplayConfig.GetCurrentState`）。
type LogicalMonitor = (
    i32,
    i32,
    f64,
    u32,
    bool,
    Vec<(String, String, String, String)>,
    HashMap<String, OwnedValue>,
);
/// `GetCurrentState` の応答（版、モニター、論理モニター、属性）。
type DisplayState = (
    u32,
    Vec<Monitor>,
    Vec<LogicalMonitor>,
    HashMap<String, OwnedValue>,
);
type Mode = (
    String,
    i32,
    i32,
    f64,
    f64,
    Vec<f64>,
    HashMap<String, OwnedValue>,
);
type Monitor = (
    (String, String, String, String),
    Vec<Mode>,
    HashMap<String, OwnedValue>,
);

/// コネクタが `connector` のモニターの、論理座標からストリームの座標への倍率。Mutter は、論理の配置
/// （layout-mode が 1。Wayland の既定）ではストリームの座標をモニターの倍率で割って論理座標にする。
/// 物理の配置では、論理座標が画素なので 1。読めなければ 1 とする。
fn stream_scale(bus: &Connection, connector: &str) -> f64 {
    let state = || -> zbus::Result<DisplayState> {
        Proxy::new(
            bus,
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            "org.gnome.Mutter.DisplayConfig",
        )?
        .call("GetCurrentState", &())
    };
    let Ok((_, _, logical, properties)) = state() else {
        return 1.0;
    };
    let layout_mode = properties
        .get("layout-mode")
        .and_then(|mode| u32::try_from(mode).ok())
        // 鍵が無い版は論理の配置。
        .unwrap_or(1);
    let scale = logical
        .iter()
        .find(|monitor| monitor.5.iter().any(|m| m.0 == connector))
        .map_or(1.0, |monitor| monitor.2);
    scale_for(layout_mode, scale)
}

fn scale_for(layout_mode: u32, scale: f64) -> f64 {
    if layout_mode == 1 && scale > 0.0 {
        scale
    } else {
        1.0
    }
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
    /// モニターの論理座標から、ストリームの座標への倍率。
    scale: f64,
}

impl Cast {
    /// コネクタの名前が `connector` のモニターを取り込む。
    pub(super) fn new(connector: &str) -> io::Result<Self> {
        let mut cast = Self {
            remote: Remote::create()?,
            stream: OwnedObjectPath::default(),
            node: 0,
            scale: 1.0,
        };
        // 失敗しても、作ったセッションは落とすときに止める。
        cast.start(connector)?;
        cast.scale = stream_scale(&cast.remote.bus, connector);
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
        self.node = async_io::block_on(async {
            use futures_lite::{StreamExt, future};
            let stream = zbus::Proxy::new(
                bus.inner(),
                CAST,
                self.stream.as_str(),
                format!("{CAST}.Stream"),
            )
            .await
            .map_err(other)?;
            let mut added = stream
                .receive_signal("PipeWireStreamAdded")
                .await
                .map_err(other)?;
            remote
                .inner()
                .call::<_, _, ()>("Start", &())
                .await
                .map_err(other)?;
            future::race(
                async {
                    added
                        .next()
                        .await
                        .ok_or_else(|| io::Error::other("Mutter stream closed"))?
                        .body()
                        .deserialize::<u32>()
                        .map_err(other)
                },
                async {
                    async_io::Timer::after(WAIT).await;
                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Mutter did not start the stream",
                    ))
                },
            )
            .await
        })?;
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

    /// モニターの左上からの論理座標へ動かす。Mutter はストリームの座標で受け取る。
    pub(super) fn motion(&self, x: f64, y: f64) -> io::Result<()> {
        let (x, y) = (x * self.scale, y * self.scale);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_layouts_scale_the_stream_and_physical_ones_do_not() {
        assert_eq!(scale_for(1, 2.0), 2.0);
        assert_eq!(scale_for(1, 1.5), 1.5);
        assert_eq!(scale_for(2, 2.0), 1.0);
        assert_eq!(scale_for(1, 0.0), 1.0);
    }
}
