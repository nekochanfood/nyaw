//! 内蔵コンポジターへ接続するアプリの起動環境。表示先、ツールキットの選択、IME の設定はコンポジターの状態
//! （ソケット、`xwayland-satellite` の X ディスプレイ、fcitx5 の接続）に依るため、`desktop` ではなくここで決める。

use std::process::Command;

use std::sync::atomic::Ordering;

use super::{Handle, xwayland};

impl Handle {
    /// `command` に、このコンポジターへ接続させる環境変数を設定する。
    pub fn configure_app(&self, command: &mut Command) {
        let x11 = self
            .x11
            .as_deref()
            .filter(|_| xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire));
        // `xwayland-satellite` がある場合に限り、Wayland に対応しないビルド（xcb だけの Qt など）を X11 へ退避させる。
        let fallback = x11.is_some();
        command
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("XDG_SESSION_TYPE", "wayland")
            .env(
                "GDK_BACKEND",
                if fallback { "wayland,x11" } else { "wayland" },
            )
            .env(
                "QT_QPA_PLATFORM",
                if fallback { "wayland;xcb" } else { "wayland" },
            )
            .env(
                "SDL_VIDEODRIVER",
                if fallback { "wayland,x11" } else { "wayland" },
            )
            .env("MOZ_ENABLE_WAYLAND", "1")
            .env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
            .env_remove("WAYLAND_SOCKET");
        // X11 専用のアプリは `xwayland-satellite` を通して接続させる。無ければホストの X に出ないよう、`DISPLAY` を外す。
        match x11 {
            Some(display) => command.env("DISPLAY", display),
            None => command.env_remove("DISPLAY"),
        };
        // fcitx5 をコンポジターにつないだら、アプリには `text-input-v3`（X11 アプリは `xwayland-satellite` の X 上の XIM）
        // で使わせる。ホストの IME へ D-Bus で直接つなぐと、変換候補のウィンドウがホストの画面に出て VR では見えない。
        // GTK には IM モジュールを指定せず、ホストから引き継いだ指定（`fcitx` など）だけを消す。GTK は、指定が無ければ
        // Wayland では `text-input-v3` のモジュールを選ぶ。`wayland` を指定すると、GTK 3は X11 で動くアプリにも Wayland の
        // モジュールを読み込み、右クリックのメニューなどで IM を使った時点で落ちる（X11 で動く Spotify）。
        if self.fcitx {
            command
                .env_remove("GTK_IM_MODULE")
                .env("QT_IM_MODULE", "wayland");
            match &self.xim {
                Some(server) => command.env("XMODIFIERS", format!("@im={server}")),
                None => command.env_remove("XMODIFIERS"),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsStr,
        sync::{Arc, Mutex},
    };

    use super::*;

    /// `XWAYLAND_RUNNING` はプロセス全体で共有されるので、これを書き換えるテストは同時に動かさない。
    static XWAYLAND: Mutex<()> = Mutex::new(());

    fn handle(x11: Option<&str>, fcitx: bool, xim: Option<&str>) -> Handle {
        let (commands, _receiver) = crate::channel::channel();
        Handle {
            socket: "wayland-test".into(),
            x11: x11.map(str::to_owned),
            fcitx,
            xim: xim.map(str::to_owned),
            commands,
            shared: Arc::new(crate::Shared {
                windows: Mutex::new(Vec::new()),
                focused: Default::default(),
                drag_icon: Default::default(),
                drag_types: Default::default(),
                pending_blurs: Default::default(),
                pointed: Default::default(),
                cursor: Mutex::new(None),
                generation: Default::default(),
                epoch: 1,
                stopped: Default::default(),
            }),
            subscribers: Default::default(),
        }
    }

    /// 設定した値（`Some(Some(v))`）、外した指定（`Some(None)`）、触れていない（`None`）を区別して引く。
    fn env<'a>(command: &'a Command, key: &str) -> Option<Option<&'a OsStr>> {
        command
            .get_envs()
            .find(|(name, _)| *name == OsStr::new(key))
            .map(|(_, value)| value)
    }

    fn configured(handle: &Handle, running: bool) -> Command {
        let _guard = XWAYLAND.lock().unwrap_or_else(|e| e.into_inner());
        xwayland::XWAYLAND_RUNNING.store(running, Ordering::Release);
        let mut command = Command::new("true");
        handle.configure_app(&mut command);
        xwayland::XWAYLAND_RUNNING.store(false, Ordering::Release);
        command
    }

    #[test]
    fn apps_are_pointed_at_the_embedded_compositor_only() {
        let command = configured(&handle(None, false, None), false);
        assert_eq!(
            env(&command, "WAYLAND_DISPLAY"),
            Some(Some(OsStr::new("wayland-test")))
        );
        assert_eq!(
            env(&command, "GDK_BACKEND"),
            Some(Some(OsStr::new("wayland")))
        );
        assert_eq!(
            env(&command, "QT_QPA_PLATFORM"),
            Some(Some(OsStr::new("wayland")))
        );
        assert_eq!(
            env(&command, "SDL_VIDEODRIVER"),
            Some(Some(OsStr::new("wayland")))
        );
        // ホストから引き継いだ指定が、アプリをホストの表示へつなげない。
        assert_eq!(env(&command, "WAYLAND_SOCKET"), Some(None));
        assert_eq!(env(&command, "DISPLAY"), Some(None));
    }

    #[test]
    fn x11_apps_are_sent_to_the_satellite_while_it_runs() {
        let command = configured(&handle(Some(":12"), false, None), true);
        assert_eq!(env(&command, "DISPLAY"), Some(Some(OsStr::new(":12"))));
        assert_eq!(
            env(&command, "GDK_BACKEND"),
            Some(Some(OsStr::new("wayland,x11")))
        );
        assert_eq!(
            env(&command, "QT_QPA_PLATFORM"),
            Some(Some(OsStr::new("wayland;xcb")))
        );
        assert_eq!(
            env(&command, "SDL_VIDEODRIVER"),
            Some(Some(OsStr::new("wayland,x11")))
        );
    }

    #[test]
    fn a_stopped_satellite_leaves_no_x11_display() {
        // 終了した xwayland-satellite の X ディスプレイへ、アプリを向けない。
        let command = configured(&handle(Some(":12"), false, None), false);
        assert_eq!(env(&command, "DISPLAY"), Some(None));
        assert_eq!(
            env(&command, "GDK_BACKEND"),
            Some(Some(OsStr::new("wayland")))
        );
    }

    #[test]
    fn the_input_method_is_set_only_when_fcitx_is_connected() {
        let without = configured(&handle(None, false, None), false);
        assert_eq!(env(&without, "QT_IM_MODULE"), None);
        assert_eq!(env(&without, "GTK_IM_MODULE"), None);
        assert_eq!(env(&without, "XMODIFIERS"), None);

        let with = configured(&handle(None, true, None), false);
        assert_eq!(
            env(&with, "QT_IM_MODULE"),
            Some(Some(OsStr::new("wayland")))
        );
        // GTK には `wayland` を指定せず、ホストの指定だけを外す。
        assert_eq!(env(&with, "GTK_IM_MODULE"), Some(None));
        assert_eq!(env(&with, "XMODIFIERS"), Some(None));
    }

    #[test]
    fn x11_apps_use_the_xim_server_fcitx_opened() {
        let command = configured(&handle(Some(":12"), true, Some("ibus")), true);
        assert_eq!(
            env(&command, "XMODIFIERS"),
            Some(Some(OsStr::new("@im=ibus")))
        );
    }
}
