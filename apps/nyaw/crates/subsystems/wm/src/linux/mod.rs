//! Linux のコンポジタごとの手段の選択。sway と Hyprland は IPC（`swaymsg`、`hyprctl`）、KWin はスクリプトの注入と
//! fake_input、GNOME は Shell の拡張（`agents/gnome`。セッションバスの `io.github.nekochanfood.Nyaw.Agent`）を使う。

mod gnome;
mod hyprland;
mod kwin;
mod mutter;
mod sway;

use std::time::{Duration, Instant};

use super::{Chord, Window};

/// 今のセッションのコンポジタと、それに頼む手段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Host {
    Sway,
    Hyprland,
    Kwin,
    /// GNOME Shell。拡張が動いているときだけ選ぶ。
    Gnome,
}

fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case(name)))
}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// 環境変数とセッションバスから、今のコンポジタを決める。決められない（X11 や、手段の無いコンポジタ）ときは `None`。
/// GNOME の拡張は後から有効にされることがあるので、毎回調べる。
fn host() -> Option<Host> {
    if sway::available() {
        Some(Host::Sway)
    } else if hyprland::available() {
        Some(Host::Hyprland)
    } else if wayland() && desktop_is("KDE") {
        Some(Host::Kwin)
    } else if wayland() && desktop_is("GNOME") && gnome::available() {
        Some(Host::Gnome)
    } else {
        None
    }
}

pub(crate) fn backend() -> Option<&'static str> {
    Some(match host()? {
        Host::Sway => "sway",
        Host::Hyprland => "hyprland",
        Host::Kwin => "kwin",
        Host::Gnome => "gnome-shell",
    })
}

pub(crate) fn windows() -> Option<Vec<Window>> {
    match host() {
        Some(Host::Sway) => sway::windows(),
        Some(Host::Hyprland) => hyprland::windows(),
        Some(Host::Kwin) => kwin::windows(),
        Some(Host::Gnome) => gnome::windows(),
        None => Some(Vec::new()),
    }
}

pub(crate) fn focus(pid: u32, wait: Duration) -> bool {
    let Some(host) = host() else {
        return false;
    };
    let ask = || match host {
        Host::Sway => sway::focus(pid),
        Host::Hyprland => hyprland::focus(pid),
        Host::Kwin => kwin::focus(pid),
        Host::Gnome => gnome::focus(pid),
    };
    let deadline = Instant::now() + wait;
    loop {
        if ask() && super::focused(pid) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn chord(chord: Chord, hold: Duration) -> Option<std::io::Result<()>> {
    match host()? {
        Host::Kwin => kwin::chord(&(chord.codes)()?, hold),
        Host::Gnome => Some(gnome::chord(chord.keysyms, hold)),
        // wlroots 系は、desktop の仮想キーボード（zwp_virtual_keyboard_v1）で送る。
        Host::Sway | Host::Hyprland => None,
    }
}

pub(crate) fn chord_available() -> bool {
    match host() {
        Some(Host::Kwin) => kwin::fake_input_available(),
        Some(Host::Gnome) => true,
        _ => false,
    }
}

/// 許可の確認画面を出さずに動かすポインタ。wlroots 系は desktop の仮想ポインタを使うので持たない。
pub(crate) enum Pointer {
    Kwin(kwin::FakeInput),
    Gnome,
}

const BTN_LEFT: u32 = 0x110;

impl Pointer {
    pub(crate) fn new() -> Option<Self> {
        match host()? {
            Host::Kwin => kwin::FakeInput::new("drop data into a window").map(Self::Kwin),
            Host::Gnome => gnome::pointer_available().then_some(Self::Gnome),
            Host::Sway | Host::Hyprland => None,
        }
    }

    pub(crate) fn motion(&mut self, x: i32, y: i32) -> std::io::Result<()> {
        match self {
            Self::Kwin(input) => input.motion(x.into(), y.into()),
            Self::Gnome => gnome::motion(x, y),
        }
    }

    pub(crate) fn button(&mut self, down: bool) -> std::io::Result<()> {
        match self {
            Self::Kwin(input) => input.button(BTN_LEFT, down),
            // Clutter のボタンの番号は X11 と同じで、1 が左。
            Self::Gnome => gnome::button(1, down),
        }
    }
}

/// 許可の確認画面を出さずに、フォーカスのある所へ送るキーボード。wlroots 系は desktop の仮想キーボードを使うので持たない。
pub(crate) enum Keyboard {
    Kwin(kwin::FakeInput),
    Mutter(mutter::Remote),
}

impl Keyboard {
    pub(crate) fn new() -> Option<std::io::Result<Self>> {
        if !wayland() {
            None
        } else if desktop_is("KDE") {
            kwin::FakeInput::new("type with the VR keyboard").map(|input| Ok(Self::Kwin(input)))
        } else if desktop_is("GNOME") && mutter::available() {
            Some(mutter::Remote::new().map(Self::Mutter))
        } else {
            None
        }
    }

    pub(crate) fn key(&mut self, code: u16, down: bool) -> std::io::Result<()> {
        match self {
            Self::Kwin(input) => input.key(code, down),
            Self::Mutter(remote) => remote.key(code, down),
        }
    }

    pub(crate) fn keysym(&mut self, keysym: u32) -> std::io::Result<bool> {
        match self {
            // fake_input は keysym を送れない。
            Self::Kwin(_) => Ok(false),
            Self::Mutter(remote) => {
                remote.keysym(keysym, true)?;
                remote.keysym(keysym, false)?;
                Ok(true)
            }
        }
    }
}

/// 確認画面を出さずに取り込む、1 つの出力の PipeWire のストリームと、その出力への入力。
pub(crate) enum Cast {
    Kwin(kwin::Cast),
    Mutter(mutter::Cast),
}

impl Cast {
    pub(crate) fn available() -> bool {
        // KWin が取り込みの手段を持たない版なら、作るときに `None` になり、呼び出し側は portal を使う。
        wayland() && (desktop_is("KDE") || (desktop_is("GNOME") && mutter::available()))
    }

    pub(crate) fn new(
        global: u32,
        connector: &str,
        origin: (i32, i32),
    ) -> Option<std::io::Result<Self>> {
        if !wayland() {
            None
        } else if desktop_is("KDE") {
            Some(kwin::Cast::new(global, origin)?.map(Self::Kwin))
        } else if desktop_is("GNOME") && mutter::available() {
            Some(mutter::Cast::new(connector).map(Self::Mutter))
        } else {
            None
        }
    }

    pub(crate) fn node(&self) -> u32 {
        match self {
            Self::Kwin(cast) => cast.node(),
            Self::Mutter(cast) => cast.node(),
        }
    }

    pub(crate) fn motion(&mut self, x: f64, y: f64) -> std::io::Result<()> {
        match self {
            Self::Kwin(cast) => cast.motion(x, y),
            Self::Mutter(cast) => cast.motion(x, y),
        }
    }

    pub(crate) fn button(&mut self, button: u32, down: bool) -> std::io::Result<()> {
        match self {
            Self::Kwin(cast) => cast.button(button, down),
            Self::Mutter(cast) => cast.button(button, down),
        }
    }

    pub(crate) fn scroll(&mut self, vertical: i32, horizontal: i32) -> std::io::Result<()> {
        match self {
            Self::Kwin(cast) => cast.scroll(vertical, horizontal),
            Self::Mutter(cast) => cast.scroll(vertical, horizontal),
        }
    }
}

/// 外部コマンドを `wait` まで実行する。応答しない道具で、呼び出し側のスレッドが滞留しないようにする。
/// 成功したときだけ標準出力を返す。
fn run_timed(
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
    wait: Duration,
) -> Option<Vec<u8>> {
    use std::{
        io::Read as _,
        process::{Command, Stdio},
        thread,
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = reader.join().unwrap_or_default();
                return status.success().then_some(out);
            }
            // 間隔は応答の速さに直結する（10ms では短い応答でも 10ms 近く待つため 1ms にする）。
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(1));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_command_is_cut_off_and_a_fast_one_returns_its_output() {
        let out = run_timed(
            "sh",
            &["-c", "printf $V"],
            &[("V", "ok")],
            Duration::from_secs(5),
        );
        assert_eq!(out.as_deref(), Some(&b"ok"[..]));
        assert_eq!(
            run_timed("sleep", &["2"], &[], Duration::from_millis(100)),
            None
        );
        assert_eq!(run_timed("false", &[], &[], Duration::from_secs(5)), None);
    }
}
