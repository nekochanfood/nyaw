//! nyaw の中のコンポジタへ接続するアプリの起動の環境。表示先、ツールキットの選択、IME の設定はコンポジタの状態
//! （ソケット、xwayland-satellite の X ディスプレイ、fcitx5 の接続）に依るので、`desktop` ではなくここで決める。

use std::process::Command;

use std::sync::atomic::Ordering;

use super::{Handle, xwayland};

impl Handle {
    /// `command` に、このコンポジタへ接続させる環境変数を設定する。
    pub fn configure_app(&self, command: &mut Command) {
        let x11 = self
            .x11
            .as_deref()
            .filter(|_| xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire));
        // xwayland-satellite がある場合に限り、Wayland に対応しないビルド（xcb だけの Qt など）を X11 へ退避させる。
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
        // X11 専用のアプリは xwayland-satellite を通して接続させる。無ければホストの X に出ないよう、DISPLAY を外す。
        match x11 {
            Some(display) => command.env("DISPLAY", display),
            None => command.env_remove("DISPLAY"),
        };
        // fcitx5 をコンポジタにつないだら、アプリには text-input-v3（X11 のアプリは xwayland-satellite の X での XIM）
        // で使わせる。ホストの IME へ D-Bus で直接つなぐと、変換候補の窓がホストの画面に出て、VR では見えない。
        // GTK には IM モジュールを指定せず、ホストから引き継いだ指定（fcitx など）だけを消す。GTK は、指定が無ければ
        // Wayland では text-input-v3 のモジュールを選ぶ。`wayland` を指定すると、GTK 3 は X11 で動くアプリにも Wayland の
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
