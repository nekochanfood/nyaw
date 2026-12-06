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
    fn typed_text_keeps_every_printable_character_and_turns_controls_into_spaces() {
        let cases = [
            ("", ""),
            ("hello", "hello"),
            // 改行、タブ、垂直タブ、ESC、NEL は空白になる（Enter や操作として働かないように）。
            ("a\nb", "a b"),
            ("a\r\n\r\nb", "a  b"),
            ("a\tb\u{b}c\u{1b}d\u{85}e", "a b c d e"),
            // 見える文字は、記号も、複数のコードポイントの文字も、そのまま残す。
            (
                "https://example.com/a?b=c&d=e#f%20g",
                "https://example.com/a?b=c&d=e#f%20g",
            ),
            (
                "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~",
                "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~",
            ),
            ("日本語の文字", "日本語の文字"),
            ("e\u{301}", "e\u{301}"),
            ("🙂👍🏽", "🙂👍🏽"),
            ("  先頭と末尾の空白  ", "  先頭と末尾の空白  "),
        ];
        for (input, expected) in cases {
            assert_eq!(one_line(input), expected, "input: {input:?}");
        }
    }

    #[test]
    fn typed_text_is_cut_at_the_limit_on_a_character_boundary() {
        for unit in ["a", "あ", "🙂", "e\u{301}"] {
            let typed = one_line(&unit.repeat(MAX_TYPED + 1));
            assert_eq!(typed.chars().count(), MAX_TYPED, "unit: {unit:?}");
            assert!(typed.is_char_boundary(typed.len()));
        }
        let exact = "x".repeat(MAX_TYPED);
        assert_eq!(one_line(&exact), exact);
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

    /// 実機: Xwayland に `xterm`（入力を 1 バイトずつそのまま書き出す状態）を立ち上げ、`type_text` で送った文字が、そのまま届くか。
    /// ゲームの代わりに X11 のウィンドウを送り先にして、前面にする手順（KWin、sway）から XTest での入力までを通す。
    /// デスクトップのウィンドウを前面にし、キー入力を送るので、操作中には実行しない。
    /// `cargo test -p desktop --lib live_typing -- --ignored --nocapture --test-threads=1`
    #[cfg(target_os = "linux")]
    mod live_typing {
        use super::super::*;
        use std::process::{Child, Command, Stdio};
        use std::time::{Duration, Instant};

        /// 送る文字列。空きのキーコードを使わずに済む、配列にある文字だけ。
        fn typable() -> Vec<(&'static str, String)> {
            let ascii: String = (0x20u8..0x7f).map(char::from).collect();
            vec![
                ("lowercase", "the quick brown fox".into()),
                ("uppercase and shift", "Hello World ABC XYZ".into()),
                ("digits", "0123456789".into()),
                ("every printable ascii", ascii),
                ("symbols", "!@#$%^&*()_+-=[]{};':\",./<>?`~|\\".into()),
                (
                    "url",
                    "https://example.com/path/a_b-c?x=1&y=%E3%81%82#frag".into(),
                ),
                ("repeated characters", "aaaa llll ssss  ".into()),
                ("single character", "x".into()),
                ("vrchat chat limit", "0123456789abcdef".repeat(9)),
                ("newline becomes a space", "line1\nline2\tline3".into()),
            ]
        }

        struct Terminal {
            child: Child,
            out: std::path::PathBuf,
        }

        impl Terminal {
            /// `bytes` バイトを読んだら終わる `xterm`。ウィンドウが出るのを待つ。
            fn open(bytes: usize, tag: &str) -> Option<Self> {
                let out = std::env::temp_dir()
                    .join(format!("nyaw-live-typing-{}-{tag}", std::process::id()));
                let _ = std::fs::remove_file(&out);
                let child = Command::new("xterm")
                    .args(["-geometry", "60x6", "-e", "sh", "-c"])
                    .arg(format!(
                        "stty raw -echo; dd bs=1 count={bytes} of='{}' 2>/dev/null",
                        out.display()
                    ))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()?;
                let terminal = Self { child, out };
                let since = Instant::now();
                while since.elapsed() < Duration::from_secs(5) {
                    if crate::linux::text::has_x11_window(terminal.child.id()) {
                        // 画面に出てから、入力を受ける状態になるまで少し待つ。
                        std::thread::sleep(Duration::from_millis(300));
                        return Some(terminal);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                None
            }

            fn received(&mut self) -> Vec<u8> {
                let since = Instant::now();
                while since.elapsed() < Duration::from_secs(3) {
                    if matches!(self.child.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::fs::read(&self.out).unwrap_or_default()
            }
        }

        impl Drop for Terminal {
            fn drop(&mut self) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let _ = std::fs::remove_file(&self.out);
            }
        }

        fn deliver(text: &str, tag: &str) -> (Result<(), Error>, Vec<u8>) {
            let typed = one_line(text);
            let mut terminal = Terminal::open(typed.len(), tag)
                .expect("xterm did not open a window on the X display");
            let result = type_text(terminal.child.id(), &typed);
            (result, terminal.received())
        }

        #[test]
        #[ignore = "manual: needs a desktop session with Xwayland or X11, and xterm"]
        fn every_typable_string_arrives_unchanged() {
            let mut failures = Vec::new();
            for (index, (name, text)) in typable().into_iter().enumerate() {
                let (result, received) = deliver(&text, &index.to_string());
                let expected = one_line(&text);
                let ok = result.is_ok() && received == expected.as_bytes();
                println!(
                    "{} {name}: {} chars",
                    if ok { "ok  " } else { "FAIL" },
                    expected.chars().count()
                );
                if !ok {
                    failures.push(format!(
                        "{name}: result={result:?} expected={expected:?} received={:?}",
                        String::from_utf8_lossy(&received)
                    ));
                }
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        }

        /// 配列に無い文字を含むときは、その文字で入力をやめ、ほかのキーを送らない（エラーになる）。KDE（Wayland）の制限（#415）。
        #[test]
        #[ignore = "manual: needs a desktop session with Xwayland or X11, and xterm"]
        fn a_character_missing_from_the_layout_stops_the_input_with_an_error() {
            let (result, received) = deliver("abc日本語", "layout");
            let received = String::from_utf8_lossy(&received).into_owned();
            println!("result={result:?} received={received:?}");
            // 配列に空きがある環境（空きのキーコードを割り当てられる）では、そのまま届く。
            match result {
                Ok(()) => assert_eq!(received, "abc日本語"),
                Err(_) => assert!(received.starts_with("abc")),
            }
        }
    }
}
