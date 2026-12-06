//! 取得元で選択されている部分の読み取り（[`Stream::selection`]）と、ゲームのウィンドウへの入力
//! （[`Stream::type_into`]）。どちらも OS の呼び出しが長引くことがあるので、別のスレッドで行う。

use std::sync::mpsc::Sender;

#[cfg(any(windows, target_os = "linux"))]
use std::{
    path::PathBuf,
    sync::{
        Once,
        atomic::{AtomicU32, Ordering},
    },
};

use super::*;

/// 読み取る文字数の上限。
const MAX_CHARS: usize = 10_000;
/// ゲームへ入力する文字数の上限。
// ponytail: 1 文字ずつ入力するので、長い文章は時間がかかる。ゲームの入力欄に足りなければ上げる。
const MAX_TYPED: usize = 1_000;

/// OS の呼び出し。テストは [`mock`] が差し替える。
pub(crate) trait TextHost: Send + Sync {
    fn selection(&self, source: Option<Source>, press: [f32; 2], reply: Sender<Selection>);
    fn type_text(&self, pid: u32, text: String);
    fn drag_image(&self, source: &Source) -> Option<Icon>;
    fn drag_is_item(&self, source: &Source) -> bool;
}

pub(crate) struct Os;

impl TextHost for Os {
    fn drag_is_item(&self, source: &Source) -> bool {
        #[cfg(target_os = "linux")]
        return linux::text::drag_is_item(source);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = source;
            false
        }
    }

    fn drag_image(&self, source: &Source) -> Option<Icon> {
        #[cfg(target_os = "linux")]
        if source.kind == SourceKind::Window {
            return linux::text::drag_image();
        }
        let _ = source;
        None
    }

    fn selection(&self, source: Option<Source>, press: [f32; 2], reply: Sender<Selection>) {
        // 起こせなければ `reply` が落ち、受信側は選択なしとして扱う。
        let _ = std::thread::Builder::new()
            .name("desktop-selection".into())
            .spawn(move || {
                let mut selection = source
                    .map(|source| selected(&source, press))
                    .unwrap_or_default();
                selection.text = selection.text.and_then(clean);
                let _ = reply.send(selection);
            });
    }

    fn type_text(&self, pid: u32, text: String) {
        let _ = std::thread::Builder::new()
            .name("desktop-typing".into())
            .spawn(move || {
                if let Err(error) = type_text(pid, &one_line(&text)) {
                    logger::warn!("cannot type into the game", pid = pid, error = error);
                }
            });
    }
}

/// 中身をファイルにして渡すときに書き出すフォルダ。受け取った側が後で読むので消さず、次に起動して最初に使うときに
/// まとめて消す。
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn drop_folder() -> Option<PathBuf> {
    static CLEAR: Once = Once::new();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join("nyaw-drop");
    CLEAR.call_once(|| {
        let _ = std::fs::remove_dir_all(&root);
    });
    let folder = root.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// ゲームへ入力する形にする。改行は Enter になり、書きかけの文章が送信されるので、改行などの制御文字は空白にする。
fn one_line(text: &str) -> String {
    text.replace("\r\n", " ")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TYPED)
        .collect()
}

/// 選択した文字を整える。末尾の改行は落とす（ゲームのチャット欄では、改行が送信になる）。空白だけなら選択なし。
/// 長すぎる選択は切り詰める。
fn clean(text: String) -> Option<String> {
    let text = text.trim_end_matches(['\r', '\n']);
    (!text.trim().is_empty()).then(|| text.chars().take(MAX_CHARS).collect())
}

fn selected(source: &Source, press: [f32; 2]) -> Selection {
    #[cfg(windows)]
    return windows::text::selected(source, press, MAX_CHARS);
    #[cfg(target_os = "linux")]
    {
        let _ = press;
        linux::text::selected(source)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (source, press);
        Selection::default()
    }
}

fn type_text(pid: u32, text: &str) -> Result<(), Error> {
    #[cfg(windows)]
    return windows::text::type_text(pid, text);
    #[cfg(target_os = "linux")]
    return linux::text::type_text(pid, text);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (pid, text);
        Err(Error("typing is not available on this platform".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_has_no_newlines_that_would_submit_it() {
        assert_eq!(one_line("a\r\nb\nc\td"), "a b c d");
        assert_eq!(
            one_line(&"あ".repeat(MAX_TYPED + 5)).chars().count(),
            MAX_TYPED
        );
    }

    #[test]
    fn a_selection_loses_trailing_newlines_and_blank_ones_are_ignored() {
        assert_eq!(clean("hello\r\n".into()).as_deref(), Some("hello"));
        assert_eq!(clean(" a\nb \n\n".into()).as_deref(), Some(" a\nb "));
        assert_eq!(clean(" \t\n".into()), None);
        assert_eq!(clean(String::new()), None);
        let long = clean("あ".repeat(MAX_CHARS + 5)).unwrap();
        assert_eq!(long.chars().count(), MAX_CHARS);
    }
}
