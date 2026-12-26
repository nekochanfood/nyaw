//! ホストのデスクトップのコンポジター（ウィンドウマネージャー）ごとの違いを吸収するサブシステム。
//!
//! Wayland では、ほかのアプリのウィンドウの位置を知ることも、フォーカスを移すことも、クライアントにはできない。
//! そこで、コンポジターごとの手段（sway と Hyprland の IPC、KWin へのスクリプトの注入、GNOME Shell の拡張）で
//! 同じことを要求し、呼び出し側には1つの API だけを見せる。どの手段を使うかと、手段を持たない環境で何を返すかは
//! ここで決める。
//!
//! ウィンドウの選び方（最も大きいウィンドウ、ほかのウィンドウに覆われていない中央）は、どのコンポジターでも同じ規則にする（[`Window`] の
//! 一覧から求める）。コンポジターごとのコードは、一覧の取得、前面化、キーの送信だけを持つ。
//!
//! どの関数もコンポジターへの問い合わせを待つ（数十 ms から、応答しないコンポジターでは数秒）。
//! フレームループからは呼ばない。

#[cfg(target_os = "linux")]
mod linux;

use std::time::Duration;

/// デスクトップの論理座標の矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn center(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }

    fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    fn area(self) -> i64 {
        i64::from(self.width) * i64::from(self.height)
    }
}

/// ホストのデスクトップの、見えているウィンドウ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub pid: u32,
    pub rect: Rect,
    /// キーボードの入力がこのウィンドウに届くか。
    pub focused: bool,
}

/// 押して離すキーの組み合わせ（`Ctrl+V` など）。コンポジターによって受け取る形が違うので、両方を渡せるようにする。
#[derive(Clone, Copy)]
pub struct Chord<'a> {
    /// 押す順の keysym（GNOME はコンポジターが配列からキーを引く）。
    pub keysyms: &'a [u32],
    /// 押す順の evdev のキーコード（KWin の `fake_input` はキーコードで受け取る）。分からなければ `None`。
    /// 配列を読むのは手間がかかり、要らないコンポジターもあるので、要るときだけ呼ぶ。
    pub codes: &'a dyn Fn() -> Option<Vec<u16>>,
}

/// ウィンドウの一覧を、手前から順に返す。照会に失敗したときは `None`、手段を持たない環境（X11 や、対応していない
/// コンポジター）では空の一覧を返す。X11 のウィンドウは、X11 のプロトコルで扱う（`desktop` が持つ）。
pub fn windows() -> Option<Vec<Window>> {
    #[cfg(target_os = "linux")]
    return linux::windows();
    #[cfg(not(target_os = "linux"))]
    Some(Vec::new())
}

/// ウィンドウを持つプロセスの一覧。照会に失敗したときは `None`。
pub fn window_pids() -> Option<Vec<u32>> {
    Some(windows()?.into_iter().map(|w| w.pid).collect())
}

/// プロセス `pid` がウィンドウを持つか。照会に失敗したときは `None`（「持たない」と区別する）。
pub fn window_presence(pid: u32) -> Option<bool> {
    Some(windows()?.iter().any(|w| w.pid == pid))
}

/// プロセス `pid` のウィンドウのうち最も大きいものの中央。
pub fn window_center(pid: u32) -> Option<(i32, i32)> {
    largest(&windows()?, pid).map(|w| w.rect.center())
}

/// プロセス `pid` の最も大きいウィンドウの中央。手前のほかのウィンドウに中央が覆われていれば、そこへ落とすと
/// そちらに届くため `None`。このプロセス自身の面（ドラッグの間だけ出す、入力を受けない覆い）は数えない。
pub fn drop_point(pid: u32) -> Option<(i32, i32)> {
    let own = std::process::id();
    let windows: Vec<Window> = windows()?.into_iter().filter(|w| w.pid != own).collect();
    drop_point_in(&windows, pid)
}

/// `at` にある最も手前のウィンドウ。このプロセス自身の面は数えない。
pub fn window_at(at: (i32, i32)) -> Option<Window> {
    let own = std::process::id();
    windows()?
        .into_iter()
        .find(|w| w.pid != own && w.rect.contains(at))
}

/// プロセス `pid` のウィンドウが、キーボードのフォーカスを持つか。
pub fn focused(pid: u32) -> bool {
    windows().is_some_and(|windows| windows.iter().any(|w| w.pid == pid && w.focused))
}

/// プロセス `pid` のウィンドウを前面にして、フォーカスを移す。`wait` まで待って、移ったかを返す。
/// 移るまでに時間のかかるコンポジター（GNOME は起動直後のオーバービューが閉じるまで移らない）があるので、
/// 移るまで繰り返し要求する。
pub fn focus(pid: u32, wait: Duration) -> bool {
    #[cfg(target_os = "linux")]
    return linux::focus(pid, wait);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pid, wait);
        false
    }
}

/// キーボードのフォーカスのある所へ、許可の確認画面を出さずに `chord` を `hold` のあいだ押す。
/// 送る手段を持たない環境では `None`（呼び出し側は今までの手段を使う）。
pub fn chord(app: &str, chord: Chord, hold: Duration) -> Option<std::io::Result<()>> {
    #[cfg(target_os = "linux")]
    return linux::chord(app, chord, hold);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, chord, hold);
        None
    }
}

/// [`chord`] でキーを送れる環境か。
pub fn chord_available() -> bool {
    #[cfg(target_os = "linux")]
    return linux::chord_available();
    #[cfg(not(target_os = "linux"))]
    false
}

/// 許可の確認画面を出さずに、フォーカスのある所へ送るキーボード。KDE（fake_input）と GNOME（Mutter の
/// RemoteDesktop）で使える。wlroots 系は仮想キーボード（zwp_virtual_keyboard_v1）をクライアントが直接使えるので、
/// ここでは持たない。
pub struct Keyboard(#[cfg(target_os = "linux")] linux::Keyboard);

impl Keyboard {
    /// 送る手段を持たない環境では `None`。
    pub fn new(app: &str) -> Option<std::io::Result<Self>> {
        #[cfg(target_os = "linux")]
        return linux::Keyboard::new(app).map(|k| k.map(Self));
        #[cfg(not(target_os = "linux"))]
        {
            let _ = app;
            None
        }
    }

    /// evdev のキーコード `code` を押すか離す（コンポジターの配列で解釈される）。
    pub fn key(&mut self, code: u16, down: bool) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.key(code, down);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (code, down);
            Ok(())
        }
    }
}

/// デスクトップの配置の論理座標で、許可の確認画面を出さずに動かすポインター（左ボタンだけ）。
/// 確認した範囲では、KDE（`fake_input`）と GNOME（エージェント）で使える。wlroots 系は仮想ポインター
/// （`zwlr_virtual_pointer_v1`）をクライアントが直接使えるので、ここでは持たない。
pub struct Pointer(#[cfg(target_os = "linux")] linux::Pointer);

impl Pointer {
    /// 手段を持たない環境では `None`。
    pub fn new(app: &str) -> Option<Self> {
        #[cfg(target_os = "linux")]
        return linux::Pointer::new(app).map(Self);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = app;
            None
        }
    }

    pub fn motion(&mut self, (x, y): (i32, i32)) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.motion(x, y);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (x, y);
            Ok(())
        }
    }

    /// 左ボタンを押すか離す。
    pub fn button(&mut self, down: bool) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.button(down);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = down;
            Ok(())
        }
    }
}

/// 確認画面を出さずに取り込む、1つの出力の PipeWire のストリーム（KDE は `zkde_screencast`、GNOME は Mutter の
/// ScreenCast）と、その出力へのポインターの入力。落とすと取り込みを終える。PipeWire のストリームは、ユーザーの
/// PipeWire のデーモンにある。
pub struct Cast(#[cfg(target_os = "linux")] linux::Cast);

impl Cast {
    /// この環境で作れそうか（作れなければ [`Cast::new`] が `None` か失敗を返す）。
    pub fn available() -> bool {
        #[cfg(target_os = "linux")]
        return linux::Cast::available();
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// 出力（Wayland のグローバルの名前 `global`、コネクタの名前 `connector`、左上の論理座標 `origin`）を取り込む。
    /// 手段を持たない環境では `None`。
    pub fn new(
        app: &str,
        global: u32,
        connector: &str,
        origin: (i32, i32),
    ) -> Option<std::io::Result<Self>> {
        #[cfg(target_os = "linux")]
        return linux::Cast::new(app, global, connector, origin).map(|cast| cast.map(Self));
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (app, global, connector, origin);
            None
        }
    }

    /// PipeWire のノードの番号。
    pub fn node(&self) -> u32 {
        #[cfg(target_os = "linux")]
        return self.0.node();
        #[cfg(not(target_os = "linux"))]
        0
    }

    /// 出力の左上からの論理座標へポインターを動かす。
    pub fn motion(&mut self, x: f64, y: f64) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.motion(x, y);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (x, y);
            Ok(())
        }
    }

    /// evdev のボタンの番号 `button` を押すか離す。
    pub fn button(&mut self, button: u32, down: bool) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.button(button, down);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (button, down);
            Ok(())
        }
    }

    /// ホイールのノッチ数（上・右が正）。
    pub fn scroll(&mut self, vertical: i32, horizontal: i32) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        return self.0.scroll(vertical, horizontal);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (vertical, horizontal);
            Ok(())
        }
    }
}

/// GNOME Shell のエージェント（拡張）の導入。GNOME の Wayland は、ほかのアプリのウィンドウを知る手段も、フォーカスを
/// 移す手段もクライアントに与えないので、Shell の中で動く拡張に要求する（`agents/gnome`）。拡張はアプリのバイナリに
/// 埋め込んであり、ユーザーの拡張のディレクトリーへ置く（root は要らない）。Shell は、起動中には後から置いた拡張を
/// 見つけないので、動くのは次のログインからになる。
pub mod agent {
    /// 拡張の導入の状態。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum State {
        /// この環境には要らない（GNOME の Wayland のセッションではない）。
        NotApplicable,
        /// 拡張が置かれていない。
        NotInstalled,
        /// 置いてある拡張が、このアプリのものと違う。`running` は、その古い拡張が動いているか
        /// （動いていれば、古い機能で使える。動いていなければ、入れ直すまで使えない）。
        Outdated { running: bool },
        /// このアプリの拡張が置いてあるが、有効になっていない（有効にする設定が無い、拡張ごとに無効にしている、
        /// ユーザーがユーザーの拡張をすべて無効にしている）。有効にする操作が要る。
        NotEnabled,
        /// このアプリの拡張が置いてあり、有効にする設定もあるが、動いていない。再ログインが要る。
        Installed,
        /// 拡張が動いている。
        Running,
    }

    /// 拡張を置いた後に、有効にできたか。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Enabled {
        /// 次のログインで有効になる（動いている Shell が拡張を知っていれば、すぐ有効になる）。
        Yes,
        /// ユーザーが、ユーザーの拡張をすべて無効にしている。この設定は変えない。
        UserExtensionsDisabled,
        /// `gsettings` が使えない、または応答が読めない。
        Unavailable,
    }

    /// 今の導入の状態。ファイルの確認と拡張への問い合わせを待つので、フレームループからは呼ばない。
    pub fn state() -> State {
        #[cfg(target_os = "linux")]
        return crate::linux::agent_install::state();
        #[cfg(not(target_os = "linux"))]
        State::NotApplicable
    }

    /// 拡張を置き、次のログインで有効になるようにする。置くファイルが同じなら書き直さず、有効にする設定も
    /// すでに足してあれば何もしない。GNOME の Wayland のセッションでなければ、`Unsupported` で失敗する。
    pub fn install() -> std::io::Result<Enabled> {
        #[cfg(target_os = "linux")]
        return crate::linux::agent_install::install();
        #[cfg(not(target_os = "linux"))]
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

/// 使っている手段の名前（ログ用）。手段を持たない環境では `None`。
pub fn backend() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    return linux::backend();
    #[cfg(not(target_os = "linux"))]
    None
}

fn largest(windows: &[Window], pid: u32) -> Option<&Window> {
    windows
        .iter()
        .filter(|w| w.pid == pid)
        .max_by_key(|w| w.rect.area())
}

fn drop_point_in(windows: &[Window], pid: u32) -> Option<(i32, i32)> {
    let center = largest(windows, pid)?.rect.center();
    // 一覧は手前から順なので、中央を含む最初のウィンドウが、そこに落としたものを受け取る。
    let top = windows.iter().find(|w| w.rect.contains(center))?;
    (top.pid == pid).then_some(center)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(pid: u32, x: i32, y: i32, width: i32, height: i32) -> Window {
        Window {
            pid,
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            focused: false,
        }
    }

    #[test]
    fn the_largest_window_of_the_process_is_chosen() {
        let windows = [window(7, 0, 0, 10, 10), window(7, 800, 100, 400, 300)];
        assert_eq!(
            largest(&windows, 7).map(|w| w.rect.center()),
            Some((1000, 250))
        );
        assert!(largest(&windows, 8).is_none());
    }

    #[test]
    fn a_drop_point_covered_by_a_window_in_front_is_refused() {
        let back = window(7, 0, 0, 800, 600);
        // 手前の別のプロセスのウィンドウが中央を覆うときは、そこへ落とさない。
        let covered = [window(8, 300, 200, 400, 400), back.clone()];
        assert_eq!(drop_point_in(&covered, 7), None);
        // 覆わないウィンドウが手前にあるときは、中央へ落とせる。
        let clear = [window(8, 0, 0, 100, 100), back.clone()];
        assert_eq!(drop_point_in(&clear, 7), Some((400, 300)));
        // 奥のウィンドウは覆わない。
        let behind = [back, window(8, 300, 200, 400, 400)];
        assert_eq!(drop_point_in(&behind, 7), Some((400, 300)));
    }
}
