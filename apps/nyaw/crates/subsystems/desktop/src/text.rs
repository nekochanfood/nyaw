//! 取得元で選択されている部分の読み取り（[`Stream::selection`]）と、ゲームのウィンドウへの貼り付け
//! （[`Stream::paste_into`]）。どちらも OS の呼び出しが長引くことがあるので、別のスレッドで行う。

use std::sync::mpsc::Sender;

use super::*;

/// 読み取る文字数の上限。
const MAX_CHARS: usize = 10_000;

/// OS の呼び出し。テストは [`mock`] が差し替える。
pub(crate) trait TextHost: Send + Sync {
    fn selection(&self, source: Option<Source>, press: [f32; 2], reply: Sender<Selection>);
    fn paste(&self, pid: u32, text: String);
    fn drag_image(&self, source: &Source) -> Option<Icon>;
}

pub(crate) struct Os;

impl TextHost for Os {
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

    fn paste(&self, pid: u32, text: String) {
        let _ = std::thread::Builder::new()
            .name("desktop-paste".into())
            .spawn(move || {
                if let Err(error) = paste(pid, &text) {
                    logger::warn!("cannot paste into the game", pid = pid, error = error);
                }
            });
    }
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

fn paste(pid: u32, text: &str) -> Result<(), Error> {
    #[cfg(windows)]
    return windows::text::paste(pid, text);
    #[cfg(target_os = "linux")]
    return linux::text::paste(pid, text);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (pid, text);
        Err(Error("pasting is not available on this platform".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
