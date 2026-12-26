//! コンポジターが外部へ公開する型。`desktop` の型には依存せず、`desktop` が自分の型へ変換する。

use std::{fmt, sync::Arc};

/// ウィンドウ一覧の1件。アイコンなどアプリの情報は、`app_id` から利用する側が引く。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// ほかのウィンドウを親にしたまま、独立して一覧に載せたウィンドウ（Unity の切り離したウィンドウ）。
    pub floating: bool,
    pub id: u64,
    pub title: String,
    pub app_id: String,
    /// アプリのプロセス。`xwayland-satellite` を経由する X11 アプリと、安全にプロセスを特定できないクライアントは `None`。
    pub process: Option<super::Process>,
    /// このウィンドウに重ねて出ているダイアログの数。
    pub dialogs: usize,
}

/// ウィンドウの画像（ストレートアルファの RGBA）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 共有できる RGBA の画像（メニューやカーソル）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// ウィンドウの手前に出ているメニューなど。
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    pub id: u64,
    /// ウィンドウの範囲の幅・高さを1とした位置と大きさ（x, y, 幅, 高さ）。
    pub area: [f32; 4],
    pub image: Image,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub image: Image,
    pub hotspot: (u32, u32),
}

/// アプリが申告したウィンドウの大きさの範囲（0は指定なし）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SizeLimits {
    pub min: (u32, u32),
    pub max: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// 対象のウィンドウが無い（閉じた）。
    NoWindow,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoWindow => f.write_str("the embedded window is gone"),
            Error::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

/// 新しい画像が出たときに、ミラーリングのワーカーを起こす。
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// コンポジターが、利用する側（`desktop`）へ依存する処理。
#[derive(Clone, Copy)]
pub struct Host {
    /// OS キーボードとして報告する配列（名前, バリアント）。アプリのキーコードをこの配列で解釈する。
    pub system_layout: fn() -> Option<(String, String)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_reported_with_their_message() {
        assert_eq!(Error::NoWindow.to_string(), "the embedded window is gone");
        assert_eq!(Error::Failed("no socket".into()).to_string(), "no socket");
    }

    #[test]
    fn size_limits_default_to_unspecified() {
        // 0は指定なしを表す。既定値が0でなくなると、申告のないアプリの大きさが制限される。
        assert_eq!(
            SizeLimits::default(),
            SizeLimits {
                min: (0, 0),
                max: (0, 0)
            }
        );
    }
}
