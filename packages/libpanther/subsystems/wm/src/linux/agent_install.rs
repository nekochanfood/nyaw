//! GNOME Shell のエージェント（`agents/gnome` の拡張）の導入。
//!
//! 拡張のファイルはアプリのバイナリに埋め込み、ユーザーの拡張のディレクトリー（`$XDG_DATA_HOME/gnome-shell/extensions/`）へ
//! 置く。root が要らないので、AppImage と tar.gz でも、パッケージ（deb、rpm、pkg.tar.zst）でも同じ手順になる。
//! 埋め込むので、アプリと拡張の版は食い違わない。名前はアプリの識別情報から作り、アプリごとに別の拡張になる。
//!
//! 起動中の GNOME Shell は、後から置いた拡張を見つけない（再ログインで読み込まれる）。置いた後は、
//! `org.gnome.shell` の `enabled-extensions` に名前を足し、次のログインで有効になるようにする。

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use super::{desktop_is, gnome, run_timed, wayland};
use crate::agent::{Enabled, State};

/// 拡張の名前（`metadata.json` の `uuid`。拡張のディレクトリーの名前でもある）。D-Bus の名前から最後の要素を除き、
/// ドメインの順に戻したものを `@` の後に付ける（`io.github.<所有者>.<アプリ>` は `<所有者>.github.io`）。
fn uuid_of(app: &os::AppInfo) -> String {
    let domain: Vec<_> = app.bus.rsplit('.').skip(1).collect();
    format!("{}-agent@{}", app.id, domain.join("."))
}

fn uuid() -> &'static str {
    static UUID: LazyLock<String> = LazyLock::new(|| uuid_of(&os::app()));
    &UUID
}

/// 拡張のファイル。導入先の `<uuid>/` の直下に置く（拡張は `interface.xml` を自分のディレクトリーから読む）。
static FILES: LazyLock<[(&str, String); 3]> = LazyLock::new(|| files_of(&os::app()));

fn files_of(app: &os::AppInfo) -> [(&'static str, String); 3] {
    let named = |template: &str| template.replace("@BUS@", app.bus);
    let mut metadata: serde_json::Value =
        serde_json::from_str(include_str!("../../agents/gnome/metadata.json"))
            .expect("the embedded metadata is valid JSON");
    metadata["uuid"] = uuid_of(app).into();
    metadata["name"] = format!("{} agent", app.name).into();
    metadata["description"] = format!(
        "Lets {} (VR overlay) find, focus and read windows on GNOME Shell.",
        app.name
    )
    .into();
    if let Some(url) = app.repository {
        metadata["url"] = url.into();
    }
    [
        (
            "extension.js",
            named(include_str!("../../agents/gnome/extension.js")),
        ),
        ("metadata.json", format!("{metadata:#}\n")),
        (
            "interface.xml",
            named(include_str!("../../agents/interface.xml")),
        ),
    ]
}

/// `gsettings` の応答を待つ上限。
const WAIT: Duration = Duration::from_secs(5);

/// 置いてある拡張のファイルが、このアプリのものと同じか。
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
    let files = extensions_dir().map_or(Files::Missing, |dir| files_in(&dir.join(uuid())));
    let running = gnome::running();
    // 設定の確認（`gsettings` の起動）は、動いていない拡張に限る。
    let enabled = if files == Files::Current && !running {
        is_enabled(&Gsettings)
    } else {
        None
    };
    classify(files, running, enabled)
}

/// `enabled` は、置いてある拡張が有効になっているか（確認できなければ `None`）。
fn classify(files: Files, running: bool, enabled: Option<bool>) -> State {
    match files {
        Files::Missing => State::NotInstalled,
        Files::Different => State::Outdated { running },
        Files::Current if running => State::Running,
        Files::Current if enabled == Some(false) => State::NotEnabled,
        // 有効かどうかを確認できないときは、再ログインを待つ状態として扱う。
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
    write_files(&dir.join(uuid()))?;
    Ok(enable(&Gsettings))
}

/// 拡張のディレクトリー。GNOME Shell は `GLib.get_user_data_dir()`（`$XDG_DATA_HOME`）の下を探す。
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
/// 書きかけのファイルを読まないようにする）。途中で失敗したら、置き換え済みのファイルを元に戻す（古いバージョンと
/// 新しいバージョンが混ざった状態を、Shell が読み込まないようにする）。元に戻すときに内容を書き直さなくて済むよう、
/// 置き換える前のファイルは、ハードリンク（できなければ複製）のバックアップとして残し、成功したときに消す。
fn write_files(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    // 置き換えたファイルと、そのバックアップ（元から無ければ `None`）。
    let mut replaced: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (name, content) in FILES.iter() {
        let path = dir.join(name);
        if fs::read(&path).is_ok_and(|b| b == content.as_bytes()) {
            continue;
        }
        let result = backup(&path).and_then(|backup| {
            replace(&path, content.as_bytes())
                .inspect_err(|_| {
                    if let Some(backup) = &backup {
                        let _ = fs::remove_file(backup);
                    }
                })
                .map(|()| backup)
        });
        match result {
            Ok(backup) => replaced.push((path, backup)),
            Err(e) => {
                // 戻す操作は名前の付け替えだけで、書き込みの容量を使わない。
                for (path, backup) in replaced.into_iter().rev() {
                    let _ = match backup {
                        Some(backup) => fs::rename(backup, &path),
                        None => fs::remove_file(&path),
                    };
                }
                return Err(e);
            }
        }
    }
    for (_, backup) in replaced {
        if let Some(backup) = backup {
            let _ = fs::remove_file(backup);
        }
    }
    Ok(())
}

/// `path` のバックアップを作る。ファイルが無ければ `None`。
fn backup(path: &Path) -> io::Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let backup = path.with_file_name(format!(".{name}.agent-bak"));
    let _ = fs::remove_file(&backup);
    fs::hard_link(path, &backup)
        .or_else(|_| fs::copy(path, &backup).map(drop))
        .inspect_err(|_| {
            let _ = fs::remove_file(&backup);
        })?;
    Ok(Some(backup))
}

/// `path` を、一時ファイルを経て置き換える。
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let temp = path.with_file_name(format!(".{name}.agent-tmp"));
    fs::write(&temp, content)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// `org.gnome.shell` の設定の読み書き（テストでは、ユーザーの dconf に触れないよう差し替える）。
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
    }
}

/// 書いた直後に再読み込みして、足した名前が残っているかを確認する回数の上限。
const ATTEMPTS: usize = 3;

/// 設定の一覧（`enabled-extensions` など）。読めなければ `None`。
fn read_list(settings: &impl Settings, key: &str) -> Option<Vec<String>> {
    settings.get(key).as_deref().and_then(parse_list)
}

/// 置いてある拡張が、設定の上で有効か。読めない設定があれば `None`。
fn is_enabled(settings: &impl Settings) -> Option<bool> {
    let all_off = settings.get("disable-user-extensions")?;
    if all_off.trim() != "false" {
        return Some(false);
    }
    let enabled = read_list(settings, "enabled-extensions")?;
    let disabled = read_list(settings, "disabled-extensions")?;
    Some(enabled.iter().any(|n| n == uuid()) && !disabled.iter().any(|n| n == uuid()))
}

/// 一覧の `key` に、名前が入るか（`present`）、外れるように書く。すでにそうなっていれば書かない。
/// 書いた後に再読み込みし、ほかの書き手に上書きされていたら、再読み込みして再試行する
/// （`gsettings` は読み書きを一度に行えないので、完全には防げない）。
fn settle(settings: &impl Settings, key: &str, present: bool) -> bool {
    for _ in 0..ATTEMPTS {
        let Some(mut list) = read_list(settings, key) else {
            return false;
        };
        if list.iter().any(|n| n == uuid()) == present {
            return true;
        }
        if present {
            list.push(uuid().to_owned());
        } else {
            list.retain(|n| n != uuid());
        }
        if !settings.set(key, &format_list(&list)) {
            return false;
        }
    }
    // 最後に書いた結果を確認する。
    read_list(settings, key).is_some_and(|l| l.iter().any(|n| n == uuid()) == present)
}

fn enable(settings: &impl Settings) -> Enabled {
    // ユーザーが、ユーザーの拡張をすべて無効にしているときは、その選択を変えない。
    match settings
        .get("disable-user-extensions")
        .as_deref()
        .map(str::trim)
    {
        Some("true") => return Enabled::UserExtensionsDisabled,
        Some("false") => {}
        _ => return Enabled::Unavailable,
    }
    // GNOME は、`disabled-extensions`（この拡張だけを無効にする設定）を `enabled-extensions` より優先する。
    // ほかの名前と設定は変えない。
    if settle(settings, "disabled-extensions", false)
        && settle(settings, "enabled-extensions", true)
    {
        Enabled::Yes
    } else {
        Enabled::Unavailable
    }
}

/// GVariant の文字列の配列の文字列表記（`['a', 'b']`、空は `@as []`）を読む。読めなければ `None`
/// （読めないものを書き戻して、ユーザーの設定を壊さない）。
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
                // GVariant の文字列のエスケープ。知らないものは、読めないとして書き戻さない。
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

    /// 識別情報を指定しないアプリ（[`os::AppInfo::UNNAMED`]）の拡張の名前。
    const UUID: &str = "app-agent@app";

    #[test]
    fn the_embedded_extension_is_named_after_the_app() {
        assert_eq!(uuid(), UUID);
        let app = os::AppInfo {
            name: "My \"VR\"",
            id: "my-app",
            bus: "io.github.owner.MyApp",
            repository: Some("https://example.com/my-app"),
            ..os::AppInfo::UNNAMED
        };
        let [(_, extension), (_, metadata), (_, interface)] = files_of(&app);
        let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(metadata["uuid"], "my-app-agent@owner.github.io");
        assert_eq!(metadata["name"], "My \"VR\" agent");
        assert_eq!(metadata["url"], "https://example.com/my-app");
        assert!(metadata["shell-version"].is_array());
        assert!(extension.contains("const NAME = 'io.github.owner.MyApp.Agent';"));
        assert!(interface.contains(r#"<interface name="io.github.owner.MyApp.Agent1">"#));
        assert!(!extension.contains("@BUS@") && !interface.contains("@BUS@"));
        let names: Vec<_> = FILES.iter().map(|(n, _)| *n).collect();
        // 拡張は、ディレクトリーの直下の `extension.js` と `metadata.json` で読み込まれ、`interface.xml` を自分で読む。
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
        let dir = std::env::temp_dir().join(format!("wm-agent-{name}-{}", std::process::id()));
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
        for (name, content) in FILES.iter() {
            assert_eq!(&fs::read_to_string(dir.join(name)).unwrap(), content);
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
            .filter(|e| e.file_name().to_string_lossy().ends_with(".agent-tmp"))
            .collect();
        assert!(leftovers.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_state_follows_the_files_the_settings_and_whether_the_agent_answers() {
        assert_eq!(classify(Files::Missing, false, None), State::NotInstalled);
        assert_eq!(classify(Files::Missing, true, None), State::NotInstalled);
        // 古い版は、動いているかどうかも持つ（動いていなければ、入れ直すまで使えない）。
        assert_eq!(
            classify(Files::Different, true, None),
            State::Outdated { running: true }
        );
        assert_eq!(
            classify(Files::Different, false, Some(true)),
            State::Outdated { running: false }
        );
        assert_eq!(classify(Files::Current, true, None), State::Running);
        // 有効にする設定が無ければ、再ログインではなく有効にする操作が要る。
        assert_eq!(
            classify(Files::Current, false, Some(false)),
            State::NotEnabled
        );
        assert_eq!(
            classify(Files::Current, false, Some(true)),
            State::Installed
        );
        // 確認できないときは、再ログインを待つ状態として扱う。
        assert_eq!(classify(Files::Current, false, None), State::Installed);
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
        // 制御文字のエスケープ。知らないエスケープは、読めないとして扱う。
        assert_eq!(parse_list(r"['a\nb\t']"), Some(vec!["a\nb\t".into()]));
        assert_eq!(parse_list(r"['a\qb']"), None);
        let items = vec![
            "a@b".to_owned(),
            "it's".to_owned(),
            r"x\y".to_owned(),
            "tab\tline\n".to_owned(),
        ];
        assert_eq!(parse_list(&format_list(&items)), Some(items));
        assert_eq!(format_list(&[]), "[]");
    }

    #[derive(Default)]
    struct Fake {
        values: RefCell<HashMap<String, String>>,
        writes: RefCell<Vec<(String, String)>>,
        fail_set: bool,
        /// 最初の書き込みを、別の書き手に上書きされたように捨てる。
        lose_first_write: std::cell::Cell<bool>,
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
            if self.fail_set {
                return false;
            }
            if !self.lose_first_write.replace(false) {
                self.values.borrow_mut().insert(key.into(), value.into());
            }
            true
        }
    }

    #[test]
    fn enabling_adds_the_name_and_keeps_the_others() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("enabled-extensions", "['other@x']\n"),
            ("disabled-extensions", "@as []\n"),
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
            ("enabled-extensions", "@as []\n"),
            ("disabled-extensions", "@as []\n"),
        ]);
        assert_eq!(enable(&empty), Enabled::Yes);
        assert_eq!(empty.writes.borrow()[0].1, format!("['{UUID}']"));
    }

    #[test]
    fn enabling_twice_writes_nothing_the_second_time() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("enabled-extensions", &format!("['{UUID}']\n")),
            ("disabled-extensions", "@as []\n"),
        ]);
        assert_eq!(enable(&fake), Enabled::Yes);
        assert!(fake.writes.borrow().is_empty());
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
            ("enabled-extensions", "<unexpected>\n"),
            ("disabled-extensions", "@as []\n"),
        ]);
        assert_eq!(enable(&odd), Enabled::Unavailable);
        assert!(odd.writes.borrow().is_empty());
        // 書けない。
        let mut failing = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("enabled-extensions", "[]\n"),
            ("disabled-extensions", "[]\n"),
        ]);
        failing.fail_set = true;
        assert_eq!(enable(&failing), Enabled::Unavailable);
    }

    #[test]
    fn enabling_clears_the_per_extension_disable_and_nothing_else() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            // すでに有効の一覧にあっても、無効の一覧が優先されるので、外す。
            ("enabled-extensions", &format!("['{UUID}', 'keep@x']\n")),
            ("disabled-extensions", &format!("['a@x', '{UUID}']\n")),
        ]);
        assert_eq!(enable(&fake), Enabled::Yes);
        assert_eq!(
            *fake.writes.borrow(),
            [("disabled-extensions".into(), "['a@x']".into())]
        );
        assert_eq!(is_enabled(&fake), Some(true));
    }

    #[test]
    fn an_extension_that_is_off_in_the_settings_is_not_enabled() {
        let make = |all_off: &str, enabled: &str, disabled: &str| {
            Fake::with(&[
                ("disable-user-extensions", all_off),
                ("enabled-extensions", enabled),
                ("disabled-extensions", disabled),
            ])
        };
        let on = format!("['{UUID}']\n");
        assert_eq!(is_enabled(&make("false\n", &on, "[]\n")), Some(true));
        assert_eq!(is_enabled(&make("false\n", "[]\n", "[]\n")), Some(false));
        assert_eq!(is_enabled(&make("false\n", &on, &on)), Some(false));
        assert_eq!(is_enabled(&make("true\n", &on, "[]\n")), Some(false));
        // 読めなければ、分からない。
        assert_eq!(is_enabled(&Fake::default()), None);
        assert_eq!(is_enabled(&make("false\n", "<?>", "[]\n")), None);
    }

    #[test]
    fn a_write_lost_to_another_writer_is_noticed_and_redone() {
        let fake = Fake::with(&[
            ("disable-user-extensions", "false\n"),
            ("enabled-extensions", "['other@x']\n"),
            ("disabled-extensions", "[]\n"),
        ]);
        fake.lose_first_write.set(true);
        assert_eq!(enable(&fake), Enabled::Yes);
        assert_eq!(fake.writes.borrow().len(), 2);
        assert_eq!(is_enabled(&fake), Some(true));
    }

    #[test]
    fn a_failed_update_puts_the_previous_files_back() {
        let root = temp_dir("rollback");
        let dir = root.join(UUID);
        write_files(&dir).unwrap();
        // 三つとも古いバージョンにして、最後のファイル（`interface.xml`）の置き換えだけを失敗させる
        // （同名のディレクトリーがあると、置き換えられない）。
        fs::write(dir.join("extension.js"), "old-js").unwrap();
        fs::write(dir.join("metadata.json"), "old-meta").unwrap();
        fs::remove_file(dir.join("interface.xml")).unwrap();
        fs::create_dir(dir.join("interface.xml")).unwrap();
        assert!(write_files(&dir).is_err());
        assert_eq!(
            fs::read_to_string(dir.join("extension.js")).unwrap(),
            "old-js"
        );
        assert_eq!(
            fs::read_to_string(dir.join("metadata.json")).unwrap(),
            "old-meta"
        );
        // バックアップは残さない。
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".agent-bak"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        fs::remove_dir_all(root).unwrap();
    }
}
