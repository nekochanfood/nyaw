//! 取得元で選択されている部分の読み取り（[`Stream::selection`]）と、ゲームのウィンドウへの入力
//! （[`Stream::type_into`]）。どちらも OS の呼び出しが長引くことがあるので、別のスレッドで行う。

use std::sync::mpsc::Sender;

#[cfg(windows)]
use std::sync::Once;

#[cfg(any(windows, target_os = "linux"))]
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

use super::*;

/// 読み取る文字数の上限。
const MAX_CHARS: usize = 10_000;
/// ゲームへ入力する文字数の上限。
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
#[cfg(windows)]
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

/// 受け取り側が後で読むため、次回起動後の最初の書き出しまで残す。
#[cfg(target_os = "linux")]
pub(crate) fn drop_folder() -> Option<PathBuf> {
    use std::{
        fs::{self, DirBuilder},
        io::ErrorKind,
        os::unix::fs::{DirBuilderExt, MetadataExt},
        sync::OnceLock,
    };

    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // SAFETY: geteuid は引数を取らず、このプロセスの実効 UID を返す。
    let uid = unsafe { libc::geteuid() };
    let private = |path: &std::path::Path| {
        fs::symlink_metadata(path)
            .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o777 == 0o700)
    };
    let create = |path: &std::path::Path| DirBuilder::new().mode(0o700).create(path);
    let usable = |root: &std::path::Path| match create(root) {
        Ok(()) => true,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => private(root),
        Err(_) => false,
    };
    let root = ROOT
        .get_or_init(|| {
            let root = std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute() && private(path))
                .map(|path| path.join("nyaw-drop"))
                .filter(|path| usable(path))
                .or_else(|| {
                    let path = PathBuf::from("/tmp").join(format!("nyaw-drop-{uid}"));
                    usable(&path).then_some(path)
                })?;
            // 前回までのファイルを消す。検証済みのルート自体はそのまま使う。
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                }
            }
            Some(root)
        })
        .as_ref()?;
    loop {
        let folder = root.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
        match create(&folder) {
            Ok(()) => return Some(folder),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
}

/// ゲームへ入力する形にする。改行は Enter になり、書きかけの文章が送信されるので、改行などの制御文字は空白にする。
pub(crate) fn one_line(text: &str) -> String {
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

        /// 送る文字列。
        fn strings() -> Vec<(&'static str, String)> {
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
                (
                    "japanese",
                    "日本語の文字を送る。ひらがなカタカナ漢字".into(),
                ),
                (
                    "japanese and ascii",
                    "abc日本語def https://example.com/あ".into(),
                ),
                ("emoji", "🙂👍🏽🇯🇵".into()),
                ("accents", "café naïve Ünïcödé ñ".into()),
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
                    .args(["-geometry", "60x6"])
                    // 貼り付けは、ゲームと同じ Ctrl+V（クリップボード）にする。
                    .args(["-xrm", "XTerm*VT100.translations: #override Ctrl <Key>V: insert-selection(CLIPBOARD)"])
                    .args(["-e", "sh", "-c"])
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
                        // 画面に出てから、入力を受ける状態になるまで待つ。
                        std::thread::sleep(Duration::from_millis(800));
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
        fn every_string_arrives_unchanged() {
            let mut failures = Vec::new();
            for (index, (name, text)) in strings().into_iter().enumerate() {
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

        /// KDE の Klipper の、履歴の先頭の項目。Klipper が無ければ `None`。
        fn history_top() -> Option<String> {
            let output = Command::new("qdbus6")
                .args([
                    "org.kde.klipper",
                    "/klipper",
                    "getClipboardHistoryItem",
                    "0",
                ])
                .output()
                .ok()?;
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        }

        /// 貼り付けで送っても、クリップボードは元の中身に戻り、履歴にも残らない。
        #[test]
        #[ignore = "manual: needs a desktop session with Xwayland or X11, and xterm"]
        fn the_clipboard_is_restored_and_not_recorded() {
            let mut clipboard = arboard::Clipboard::new().unwrap();
            let mine = format!("clipboard-before-{}", std::process::id());
            clipboard.set_text(mine.clone()).unwrap();
            let history = history_top();
            for (index, text) in ["https://example.com/a?b=c", "日本語の文字"]
                .iter()
                .enumerate()
            {
                let (result, received) = deliver(text, &format!("clip{index}"));
                assert!(result.is_ok(), "{result:?}");
                assert_eq!(received, one_line(text).as_bytes());
                assert_eq!(clipboard.get_text().unwrap(), mine, "restored after {text}");
                assert_eq!(history_top(), history, "recorded in the history: {text}");
            }
        }

        /// Wayland のクリップボードの中身を、形式ごとに設定する（空なら消す）。
        fn set_clipboard(contents: &[(&str, &[u8])]) {
            use wl_clipboard_rs::copy::{
                ClipboardType, MimeSource, MimeType, Options, Seat, Source, clear,
            };
            if contents.is_empty() {
                clear(ClipboardType::Regular, Seat::All).unwrap();
                return;
            }
            let sources = contents
                .iter()
                .map(|(mime, bytes)| MimeSource {
                    source: Source::Bytes(bytes.to_vec().into_boxed_slice()),
                    mime_type: MimeType::Specific((*mime).into()),
                })
                .collect();
            Options::new().copy_multi(sources).unwrap();
        }

        /// Wayland のクリップボードの中身（形式、バイト列）を、形式の順に返す。履歴に残さない指定は除く。
        fn clipboard() -> Vec<(String, Vec<u8>)> {
            use std::io::Read;
            use wl_clipboard_rs::paste::{
                ClipboardType, MimeType, Seat, get_contents, get_mime_types,
            };
            let Ok(mimes) = get_mime_types(ClipboardType::Regular, Seat::Unspecified) else {
                return Vec::new();
            };
            let mut all: Vec<_> = mimes
                .into_iter()
                .filter(|m| m != "x-kde-passwordManagerHint")
                .map(|mime| {
                    let (mut pipe, _) = get_contents(
                        ClipboardType::Regular,
                        Seat::Unspecified,
                        MimeType::Specific(&mime),
                    )
                    .unwrap();
                    let mut bytes = Vec::new();
                    pipe.read_to_end(&mut bytes).unwrap();
                    (mime, bytes)
                })
                .collect();
            all.sort();
            all
        }

        /// 貼り付けで送っても、元のクリップボードは、形式ごとに元の中身へ戻る（空、HTML つきの文字、画像）。
        #[test]
        #[ignore = "manual: needs a Wayland session with data-control, and xterm"]
        fn the_clipboard_is_restored_in_every_shape() {
            let png: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
            type Shape<'a> = (&'a str, Vec<(&'a str, &'a [u8])>);
            let shapes: [Shape; 4] = [
                ("empty", vec![]),
                (
                    "text",
                    vec![("text/plain;charset=utf-8", b"plain".as_slice())],
                ),
                (
                    "text and html",
                    vec![
                        ("text/plain;charset=utf-8", b"bold".as_slice()),
                        ("text/html", b"<b>bold</b>".as_slice()),
                    ],
                ),
                ("image", vec![("image/png", png.as_slice())]),
            ];
            for (index, (name, contents)) in shapes.iter().enumerate() {
                set_clipboard(contents);
                // 空は、空の文字に戻る（消さない）ので、中身のある形式だけを比べる。
                let filled = || -> Vec<_> {
                    clipboard()
                        .into_iter()
                        .filter(|(_, b)| !b.is_empty())
                        .collect()
                };
                let before = filled();
                let (result, received) = deliver("日本語 and ascii", &format!("shape{index}"));
                assert!(result.is_ok(), "{name}: {result:?}");
                assert_eq!(received, one_line("日本語 and ascii").as_bytes(), "{name}");
                // コンポジタと Xwayland が、戻した中身を反映するまで待つ。
                let since = Instant::now();
                while filled() != before && since.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let after = filled();
                // KDE の Klipper は、クリップボードが空になると、直前の中身を戻す（履歴に残さない指定の中身も）。
                // 空だった場合は、空のままか、借りた文字が残ることを許す。
                let klipper = *name == "empty"
                    && after
                        .iter()
                        .all(|(_, b)| b == "日本語 and ascii".as_bytes());
                assert!(after == before || klipper, "restored: {name}");
            }
        }
    }
}
