//! ホストの fcitx5 を、コンポジターの IME につなぐ（D-Bus）。

use super::*;

/// ホストで動いている fcitx5 を、コンポジターにもつなぐ（D-Bus で接続を渡す）。fcitx5 はホストの表示サーバーと
/// 同時に、コンポジターの IME（`input-method-v2`）として働き、変換候補のウィンドウをコンポジター内に出す。X11 アプリ向けに、
/// `xwayland-satellite` の X ディスプレイにも XIM を開かせ、その XIM サーバー名を返す。ibus は `input-method-v2` に
/// 対応していないため、つながない。
pub(super) fn connect_fcitx(
    commands: &channel::Sender<Command>,
    x11: Option<&str>,
) -> Result<Option<String>, String> {
    const NAME: &str = "org.fcitx.Fcitx5";
    const CONTROLLER: &str = "org.fcitx.Fcitx.Controller1";
    let bus = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    // 動いていなければ、D-Bus に起動させない。
    let running = zbus::blocking::fdo::DBusProxy::new(&bus)
        .map_err(|e| e.to_string())?
        .name_has_owner(
            NAME.try_into()
                .map_err(|e: zbus::names::Error| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    if !running {
        return Err("fcitx5 is not running".into());
    }
    let stream = input_method_stream(commands).map_err(|e| e.to_string())?;
    let fd = zbus::zvariant::OwnedFd::from(std::os::fd::OwnedFd::from(stream));
    bus.call_method(
        Some(NAME),
        "/controller",
        Some(CONTROLLER),
        "OpenWaylandConnectionSocket",
        &(fd,),
    )
    .map_err(|e| e.to_string())?;
    let Some(display) = x11 else {
        return Ok(None);
    };
    if let Err(error) = bus.call_method(
        Some(NAME),
        "/controller",
        Some(CONTROLLER),
        "OpenX11Connection",
        &(display,),
    ) {
        logger::info!(
            "fcitx5 does not serve X11 apps in the embedded compositor",
            error = error.to_string()
        );
        return Ok(None);
    }
    Ok(xim_server(display))
}

/// `display` の XIM のサーバー名（ルートウィンドウの `XIM_SERVERS` の `@server=` の後ろ）。fcitx5 は XIM を開くのに
/// 少しかかるので、出るまで待つ。fcitx5 の XIM の名前は、fcitx5 の `XMODIFIERS` に合わせて変わる（GNOME では
/// `ibus`）ので、起動するアプリの `XMODIFIERS` はこの名前にする。
fn xim_server(display: &str) -> Option<String> {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _},
    };
    let (conn, screen) = x11rb::connect(Some(display)).ok()?;
    let root = conn.setup().roots[screen].root;
    let servers = conn
        .intern_atom(false, b"XIM_SERVERS")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let atoms: Vec<u32> = conn
            .get_property(false, root, servers, AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default();
        for atom in atoms {
            let name = conn.get_atom_name(atom).ok()?.reply().ok()?.name;
            if let Some(server) = String::from_utf8_lossy(&name).strip_prefix("@server=") {
                return Some(server.to_owned());
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    logger::info!("fcitx5 opened no XIM for X11 apps in the embedded compositor");
    None
}
