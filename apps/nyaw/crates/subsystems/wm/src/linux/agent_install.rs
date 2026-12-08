//! GNOME Shell のエージェント（`agents/gnome` の拡張）の導入。
//!
//! 拡張のファイルは nyaw のバイナリに埋め込み、利用者の拡張のディレクトリ（`$XDG_DATA_HOME/gnome-shell/extensions/`）へ
//! 置く。root が要らないので、AppImage と tar.gz でも、パッケージ（deb、rpm、pkg.tar.zst）でも同じ手順になる。
//! 埋め込むので、nyaw と拡張の版は食い違わない。
//!
//! 起動中の GNOME Shell は、後から置いた拡張を見つけない（再ログインで読み込まれる）。置いた後は、
//! `org.gnome.shell` の `enabled-extensions` に名前を足し、`disabled-extensions` から除いて、次のログインで有効になるようにする。

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use super::{desktop_is, gnome, run_timed, wayland};
use crate::agent::{Enabled, State};

/// 拡張の名前（`agents/gnome/metadata.json` の `uuid`。拡張のディレクトリの名前でもある）。
pub(crate) const UUID: &str = "nyaw-agent@nekochanfood.github.io";

/// 拡張のファイル。導入先の `<UUID>/` の直下に置く（拡張は `interface.xml` を自分のディレクトリから読む）。
const FILES: [(&str, &str); 3] = [
    (
        "extension.js",
        include_str!("../../agents/gnome/extension.js"),
    ),
    (
        "metadata.json",
        include_str!("../../agents/gnome/metadata.json"),
    ),
    ("interface.xml", include_str!("../../agents/interface.xml")),
];

/// `gsettings` の応答を待つ上限。
const WAIT: Duration = Duration::from_secs(5);

/// 置いてある拡張のファイルが、この nyaw のものと同じか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Files {
    Missing,
    Current,
    Different,
}

pub(crate) fn applicable() -> bool {
    wayland() && desktop_is("GNOME")
}

pub(crate) fn state() -> State {
    if !applicable() {
        return State::NotApplicable;
    }
    let files = extensions_dir().map_or(Files::Missing, |dir| files_in(&dir.join(UUID)));
    classify(
        files,
        files != Files::Missing && gnome::running(),
        &Gsettings,
    )
}

fn classify(files: Files, running: bool, settings: &impl Settings) -> State {
    match files {
        Files::Missing => State::NotInstalled,
        Files::Different => State::Outdated { running },
        Files::Current if running => State::Running,
        Files::Current if configured_enabled(settings) => State::NeedsLogin,
        Files::Current => State::Installed,
    }
}

/// 拡張を置き、`enabled-extensions` に足す。置くファイルが同じなら書き直さない。
pub(crate) fn install() -> io::Result<Enabled> {
    if !applicable() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "not a GNOME Wayland session",
        ));
    }
    let dir = extensions_dir().ok_or_else(|| io::Error::other("no home directory"))?;
    write_files(&dir.join(UUID))?;
    Ok(enable(&Gsettings))
}

/// 拡張のディレクトリ。GNOME Shell は `GLib.get_user_data_dir()`（`$XDG_DATA_HOME`）の下を探す。
fn extensions_dir() -> Option<PathBuf> {
    extensions_dir_in(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
}

fn extensions_dir_in(
    xdg_data_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    // 仕様では、相対パスの `XDG_DATA_HOME` は無効として扱う。
    let data = xdg_data_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".local/share"))
        })?;
    Some(data.join("gnome-shell/extensions"))
}

fn files_in(dir: &Path) -> Files {
    if !dir.is_dir() {
        return Files::Missing;
    }
    let same = FILES
        .iter()
        .all(|(name, content)| fs::read(dir.join(name)).is_ok_and(|b| b == content.as_bytes()));
    if same {
        Files::Current
    } else {
        Files::Different
    }
}

/// `dir` に拡張のファイルを置く。違うファイルだけを、一時ファイルを経て置き換える（読み込み中の Shell が
/// 書きかけのファイルを読まないようにする）。
fn write_files(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    for (name, content) in FILES {
        let path = dir.join(name);
        if fs::read(&path).is_ok_and(|b| b == content.as_bytes()) {
            continue;
        }
        let temp = dir.join(format!(".{name}.nyaw-tmp"));
        fs::write(&temp, content)?;
        fs::rename(&temp, &path).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })?;
    }
    Ok(())
}

/// `org.gnome.shell` の設定の読み書き（テストでは、利用者の dconf に触れないよう差し替える）。
trait Settings {
    /// `gsettings get org.gnome.shell <key>` の出力。
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> bool;
}

struct Gsettings;

impl Settings for Gsettings {
    fn get(&self, key: &str) -> Option<String> {
        let out = run_timed("gsettings", &["get", "org.gnome.shell", key], &[], WAIT)?;
        String::from_utf8(out).ok()
    }

    fn set(&self, key: &str, value: &str) -> bool {
        run_timed(
            "gsettings",
            &["set", "org.gnome.shell", key, value],
            &[],
            WAIT,
        )
        .is_some()
            // dconf の書き込み失敗を、gsettings が警告だけで報告することがある。
            && self.get(key).as_deref().and_then(parse_list) == parse_list(value)
    }
}

fn configured_enabled(settings: &impl Settings) -> bool {
    settings
        .get("disable-user-extensions")
        .as_deref()
        .map(str::trim)
        == Some("false")
        && extension_list(settings, "enabled-extensions")
            .is_some_and(|list| list.iter().any(|name| name == UUID))
        && extension_list(settings, "disabled-extensions")
            .is_some_and(|list| list.iter().all(|name| name != UUID))
}

fn extension_list(settings: &impl Settings, key: &str) -> Option<Vec<String>> {
    settings.get(key).as_deref().and_then(parse_list)
}

fn enable(settings: &impl Settings) -> Enabled {
    // 利用者が、ユーザーの拡張をすべて無効にしているときは、その選択を変えない。
    match settings
        .get("disable-user-extensions")
        .as_deref()
        .map(str::trim)
    {
        Some("true") => return Enabled::UserExtensionsDisabled,
        Some("false") => {}
        _ => return Enabled::Unavailable,
    }
    let Some(mut enabled) = extension_list(settings, "enabled-extensions") else {
        return Enabled::Unavailable;
    };
    let Some(mut disabled) = extension_list(settings, "disabled-extensions") else {
        return Enabled::Unavailable;
    };
    if enabled.iter().all(|name| name != UUID) {
        enabled.push(UUID.to_owned());
        if !settings.set("enabled-extensions", &format_list(&enabled)) {
            return Enabled::Unavailable;
        }
    }
    let before = disabled.len();
    disabled.retain(|name| name != UUID);
    if disabled.len() != before && !settings.set("disabled-extensions", &format_list(&disabled)) {
        return Enabled::Unavailable;
    }
    Enabled::Yes
}

/// GVariant の文字列の配列の文字列表記（`['a', 'b']`、空は `@as []`）を読む。読めなければ `None`
/// （読めないものを書き戻して、利用者の設定を壊さない）。
fn parse_list(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    let text = text.strip_prefix("@as").map_or(text, str::trim_start);
    let inner = text.strip_prefix('[')?.strip_suffix(']')?;
    let mut items = Vec::new();
    let mut chars = inner.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(quote) = chars.next() else {
            return Some(items);
        };
        if quote != '\'' && quote != '"' {
            return None;
        }
        let mut item = String::new();
        loop {
            match chars.next()? {
                '\\' => item.push(match chars.next()? {
                    'a' => '\x07',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'v' => '\x0b',
                    c @ ('\\' | '\'' | '"') => c,
                    _ => return None,
                }),
                c if c == quote => break,
                c => item.push(c),
            }
        }
        items.push(item);
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        match chars.next() {
            None => return Some(items),
            Some(',') => {}
            Some(_) => return None,
        }
    }
}

fn format_list(items: &[String]) -> String {
    let quoted: Vec<String> = items
        .iter()
        .map(|item| {
            let mut quoted = String::from("'");
            for c in item.chars() {
                match c {
                    '\x07' => quoted.push_str(r"\a"),
                    '\x08' => quoted.push_str(r"\b"),
                    '\x0c' => quoted.push_str(r"\f"),
                    '\n' => quoted.push_str(r"\n"),
                    '\r' => quoted.push_str(r"\r"),
                    '\t' => quoted.push_str(r"\t"),
                    '\x0b' => quoted.push_str(r"\v"),
                    '\\' => quoted.push_str(r"\\"),
                    '\'' => quoted.push_str(r"\'"),
                    c => quoted.push(c),
                }
            }
            quoted.push('\'');
            quoted
        })
        .collect();
    format!("[{}]", quoted.join(", "))
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashMap};

    use super::*;

    #[test]
    fn the_embedded_extension_is_the_one_the_contract_names() {
        let metadata = FILES.iter().find(|(n, _)| *n == "metadata.json").unwrap().1;
        assert!(metadata.contains(&format!(r#""uuid": "{UUID}""#)));
        let names: Vec<_> = FILES.iter().map(|(n, _)| *n).collect();
        // 拡張は、ディレクトリの直下の extension.js と metadata.json で読み込まれ、interface.xml を自分で読む。
        assert_eq!(names, ["extension.js", "metadata.json", "interface.xml"]);
    }

    #[test]
    fn the_directory_follows_xdg_data_home_then_home() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(
            extensions_dir_in(os("/data"), os("/home/u")),
            Some("/data/gnome-shell/extensions".into())
        );
        assert_eq!(
            extensions_dir_in(None, os("/home/u")),
            Some("/home/u/.local/share/gnome-shell/extensions".into())
        );
        // 相対パスは仕様で無効。
        assert_eq!(
            extensions_dir_in(os("data"), os("/home/u")),
            Some("/home/u/.local/share/gnome-shell/extensions".into())
        );
        assert_eq!(extensions_dir_in(None, os("home")), None);
        assert_eq!(extensions_dir_in(None, None), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        use std::os::unix::fs::DirBuilderExt;
        let dir = std::env::temp_dir().join(format!("nyaw-agent-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        dir
    }

    #[test]
    fn files_are_written_once_and_replaced_when_they_differ() {
        let root = temp_dir("write");
        let dir = root.join(UUID);
        assert_eq!(files_in(&dir), Files::Missing);
        write_files(&dir).unwrap();
        assert_eq!(files_in(&dir), Files::Current);
        for (name, content) in FILES {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), content);
        }
        // 同じなら書き直さない（更新時刻が変わらない）。
        let before = fs::metadata(dir.join("extension.js"))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write_files(&dir).unwrap();
        assert_eq!(
            fs::metadata(dir.join("extension.js"))
                .unwrap()
                .modified()
                .unwrap(),
            before
        );
        // 古い版は置き換わり、一時ファイルは残らない。
        fs::write(dir.join("extension.js"), "old").unwrap();
        assert_eq!(files_in(&dir), Files::Different);
        write_files(&dir).unwrap();
        assert_eq!(files_in(&dir), Files::Current);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".nyaw-tmp"))
            .collect();
        assert!(leftovers.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_state_follows_the_files_and_whether_the_agent_answers() {
        let settings = Fake::default();
        assert_eq!(
            classify(Files::Missing, false, &settings),
            State::NotInstalled
        );
        assert_eq!(
            classify(Files::Missing, true, &settings),
            State::NotInstalled
        );
        for running in [false, true] {
            assert_eq!(
                classify(Files::Different, running, &settings),
                State::Outdated { running }
            );
        }
        assert_eq!(classify(Files::Current, false, &settings), State::Installed);
        assert_eq!(classify(Files::Current, true, &settings), State::Running);
    }

    #[test]
    fn only_a_configured_extension_waits_for_login() {
        let listed = format!("['{UUID}']");
        for (global, enabled, disabled, expected) in [
            ("false", listed.as_str(), "[]", State::NeedsLogin),
            ("true", listed.as_str(), "[]", State::Installed),
            ("false", "[]", "[]", State::Installed),
            ("false", listed.as_str(), listed.as_str(), State::Installed),
            ("false", listed.as_str(), "unreadable", State::Installed),
        ] {
            let settings = Fake::with(&[
                ("disable-user-extensions", global),
                ("enabled-extensions", enabled),
                ("disabled-extensions", disabled),
            ]);
            assert_eq!(classify(Files::Current, false, &settings), expected);
        }
    }

    #[test]
    fn lists_are_read_and_written_in_the_gsettings_notation() {
        assert_eq!(parse_list("@as []\n"), Some(vec![]));
        assert_eq!(parse_list("[]"), Some(vec![]));
        assert_eq!(
            parse_list("['a@b', 'c']\n"),
            Some(vec!["a@b".into(), "c".into()])
        );
        assert_eq!(
            parse_list(r#"["it's", 'x\\y']"#),
            Some(vec!["it's".into(), r"x\y".into()])
        );
        // 読めないものは `None`（書き戻さない）。
        for bad in [
            "",
            "true",
            "['a'",
            "[a]",
            "['a' 'b']",
            "['a',, 'b']",
            r"['a\']",
        ] {
            assert_eq!(parse_list(bad), None, "{bad:?}");
        }
        let items = vec!["a@b".to_owned(), "it's".to_owned(), r"x\y".to_owned()];
        assert_eq!(parse_list(&format_list(&items)), Some(items));
        assert_eq!(format_list(&[]), "[]");
    }

    #[derive(Default)]
    struct Fake {
        values: RefCell<HashMap<String, String>>,
        writes: RefCell<Vec<(String, String)>>,
        fail_set: bool,
    }

    impl Fake {
        fn with(pairs: &[(&str, &str)]) -> Self {
            Self {
                values: RefCell::new(
                    pairs
                        .iter()
                        .map(|(k, v)| ((*k).into(), (*v).into()))
                        .collect(),
                ),
                ..Self::default()
            }
        }
    }

    impl Settings for Fake {
        fn get(&self, key: &str) -> Option<String> {
            self.values.borrow().get(key).cloned()
        }
        fn set(&self, key: &str, value: &str) -> bool {
            self.writes.borrow_mut().push((key.into(), value.into()));
            !self.fail_set
        }
    }

    #[test]
    fn enabling_adds_the_name_and_keeps_the_others() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("disabled-extensions", "@as []"),
            ("enabled-extensions", "['other@x']\n"),
        ]);
        assert_eq!(enable(&fake), Enabled::Yes);
        assert_eq!(
            *fake.writes.borrow(),
            [(
                "enabled-extensions".into(),
                format!("['other@x', '{UUID}']")
            )]
        );
        let empty = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("disabled-extensions", "@as []"),
            ("enabled-extensions", "@as []\n"),
        ]);
        assert_eq!(enable(&empty), Enabled::Yes);
        assert_eq!(empty.writes.borrow()[0].1, format!("['{UUID}']"));
    }

    #[test]
    fn enabling_twice_writes_nothing_the_second_time() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("disabled-extensions", "@as []"),
            ("enabled-extensions", &format!("['{UUID}']\n")),
        ]);
        assert_eq!(enable(&fake), Enabled::Yes);
        assert!(fake.writes.borrow().is_empty());
    }

    #[test]
    fn enabling_removes_only_the_target_from_the_disabled_list() {
        let already_enabled = format!("['{UUID}', 'on@other']");
        let disabled = format!("['before@other', '{UUID}', 'after@other', '{UUID}']");
        for enabled in ["['on@other']", already_enabled.as_str()] {
            let mut settings = Fake::with(&[
                ("disable-user-extensions", "false"),
                ("enabled-extensions", enabled),
                ("disabled-extensions", &disabled),
            ]);
            assert_eq!(enable(&settings), Enabled::Yes);
            let mut expected = Vec::new();
            if enabled != already_enabled {
                expected.push((
                    "enabled-extensions".into(),
                    format!("['on@other', '{UUID}']"),
                ));
            }
            expected.push((
                "disabled-extensions".into(),
                "['before@other', 'after@other']".into(),
            ));
            assert_eq!(*settings.writes.borrow(), expected);
            settings.fail_set = true;
            assert_eq!(enable(&settings), Enabled::Unavailable);
        }
    }

    #[test]
    fn an_unreadable_disabled_list_prevents_even_an_already_enabled_extension_from_succeeding() {
        for enabled in ["[]", &format!("['{UUID}']")] {
            let settings = Fake::with(&[
                ("disable-user-extensions", "false"),
                ("enabled-extensions", enabled),
            ]);
            assert_eq!(enable(&settings), Enabled::Unavailable);
            assert!(settings.writes.borrow().is_empty());
        }
    }

    #[test]
    fn the_users_choice_to_disable_extensions_is_left_alone() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "true\n"),
            ("enabled-extensions", "[]\n"),
        ]);
        assert_eq!(enable(&fake), Enabled::UserExtensionsDisabled);
        assert!(fake.writes.borrow().is_empty());
    }

    #[test]
    fn an_unreadable_or_unwritable_setting_is_reported_without_writing_garbage() {
        // gsettings が無い。
        assert_eq!(enable(&Fake::default()), Enabled::Unavailable);
        // 読めない形。
        let odd = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("disabled-extensions", "@as []"),
            ("enabled-extensions", "<unexpected>\n"),
        ]);
        assert_eq!(enable(&odd), Enabled::Unavailable);
        assert!(odd.writes.borrow().is_empty());
        // 書けない。
        let mut failing = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("disabled-extensions", "@as []"),
            ("enabled-extensions", "[]\n"),
        ]);
        failing.fail_set = true;
        assert_eq!(enable(&failing), Enabled::Unavailable);
    }
}
