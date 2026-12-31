//! OS サブシステム。保存先・ランタイム検出・タイマー精度・GPU 優先度を提供する（Windows / Linux）。
//! OS 固有の実装はバックエンドに閉じ、上位層へ公開しない。

use std::{fs, io, path::Path};

mod app;
pub use app::{AppInfo, app, env, set_app};
pub mod keyboard;
#[cfg(windows)]
pub mod side_by_side;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    attach_console, config_dir, data_dir, elevated, error_dialog, error_dialog_with_action,
    high_gpu_priority, launch_path, log_dir, openvr_paths_file, openxr_runtime_manifest,
    precise_timers, ui_language, ui_locale,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{
    attach_console, config_dir, data_dir, data_search_dirs, elevated, error_dialog,
    error_dialog_with_action, file_uri_path, high_gpu_priority, launch_path, log_dir,
    openvr_paths_file, openxr_runtime_manifest, precise_timers, running_appimage, ui_language,
    ui_locale,
};

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("no OS backend is implemented for this target");

/// ロケール名（`zh_CN.UTF-8`、`zh-Hant-TW` など）を `-` 区切りの言語タグ（`zh-CN`、`zh-Hant-TW`）に正規化する。
/// 文字エンコーディング（`.UTF-8`）と修飾子（`@...`）は落とす。`C`・`POSIX`・空は `None`。
fn locale_tag(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?.trim();
    if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return None;
    }
    Some(base.replace('_', "-"))
}

/// ロケール名の言語部分（`ja`、`fr`。小文字）。文字体系と地域は参照しない。
fn primary_language(locale: &str) -> Option<String> {
    let tag = locale_tag(locale)?;
    let language = tag.split('-').next()?.to_ascii_lowercase();
    (!language.is_empty()).then_some(language)
}

/// `path` に `contents` を書き込む（親ディレクトリーが存在しなければ作成する）。内容が同一であれば書き込まない。
pub fn write_file(path: &Path, contents: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, contents)
}

/// `path` を `contents` に置き換える。一時ファイルに書いてから名前を変えるので、途中で失敗しても、読む側には元の内容か
/// 新しい内容のどちらかが見える。
pub fn replace_file(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    replace(path, contents.as_ref(), false)
}

/// [`replace_file`] と同じだが、ファイルを自分だけが読み書きできるものにする（Unix では0600。パスワードなどを書く
/// ため）。Windows では、配置先（`%LOCALAPPDATA%`）のユーザーごとの権限に従う。
pub fn replace_private_file(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    replace(path, contents.as_ref(), true)
}

fn replace(path: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // 一時ファイルはプロセスごとに分ける（同じファイルを置き換えるほかのプロセスと、書きかけを混ぜないため）。
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    // 前に残った一時ファイルは消してから作る（作るときにだけ権限を決められるため）。
    let _ = fs::remove_file(&tmp);
    let written = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut file = options.open(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    // 書けなかったら、書きかけの一時ファイルを残さない（秘密を含む値でも残らないように）。
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// `path` のテキストファイルを読む。
pub fn read_text(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

/// ロックのファイル `lock` を（ほかのプロセスとも）取り合い、取れている間だけ `f` を呼ぶ。再読み込みしてから書くまでの間に、
/// 同じファイルをほかのプロセスに書かせないために使う。
pub fn locked<T>(lock: &Path, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    if let Some(dir) = lock.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    file.lock()?;
    // 閉じると放されるので、`file` を `f` の後まで残す。
    let result = f();
    drop(file);
    result
}

/// 動いている間だけ持つロック（[`hold_instance`]）。捨てると放す。
pub struct Instance(#[allow(dead_code)] fs::File);

/// ロックのファイル `lock` を、ほかのプロセスが持っていなければ持つ（同じユーザーのアプリが1つだけ動くようにする）。
/// ほかのプロセスが持っていれば `Ok(None)`。プロセスが終わると OS が放すので、落ちても残らない。
pub fn hold_instance(lock: &Path) -> io::Result<Option<Instance>> {
    if let Some(dir) = lock.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Instance(file))),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

/// `a` と `b` が同じ場所を指すか（リンクや `..` を解いて比べる。どちらかが無ければ、書いたとおりに比べる）。
pub fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `path` が通常のファイルか（無ければ偽）。
pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// `path` がディレクトリーか（無ければ `false`）。
pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

/// ディレクトリー `dir` を（親を含めて）作る。あれば何もしない。
pub fn create_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// ディレクトリー `dir` を内容ごと消す。中のシンボリックリンクはたどらず、リンクだけを消す。
pub fn remove_tree(dir: &Path) -> io::Result<()> {
    fs::remove_dir_all(dir)
}

/// ディレクトリー `dir` を OS のファイルマネージャーで開く（Windows はエクスプローラー、Linux は xdg-open）。
pub fn open_folder(dir: &Path) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(dir).spawn()?;
    Ok(())
}

/// 通常のファイルとして開く（名前付きパイプなどは、待たずに断る）。調べた後にシンボリックリンクへ差し替えられても、リンクの先は読まない
/// （Linux は `O_NOFOLLOW`、Windows はリンクそのものを開いて種類を確認する）。
fn open_regular(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK: 名前付きパイプ（FIFO）を開いても、書き手を待って止まらない（開いた後の種類の確認で断る）。
        // 通常のファイルの読み取りには効かない。
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::other(format!(
            "not a regular file: {}",
            path.display()
        )));
    }
    Ok(file)
}

/// `dir` の下のファイル（サブディレクトリーを含む）を、`dir` からの相対パス（区切りは `/`）と内容のペアで返す。並びはパスの順。
/// 大きさの合計が `limit` バイトを超えたら読むのをやめてエラーにする（ユーザーが置いたディレクトリーを読むため）。
pub fn read_tree(dir: &Path, limit: u64) -> io::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read;
    let mut files = Vec::new();
    let mut total = 0;
    walk(dir, &mut |path, _| {
        // 調べた後にファイルが伸びても上限を超えて読まないよう、残りの量までしか読まない。
        let mut contents = Vec::new();
        open_regular(path)?
            .take((limit - total).saturating_add(1))
            .read_to_end(&mut contents)?;
        total += contents.len() as u64;
        if total > limit {
            return Err(io::Error::other(format!("larger than {limit} bytes")));
        }
        files.push((relative(dir, path), contents));
        Ok(())
    })?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// `path` のファイルを読む。`limit` バイトを超えたら読むのをやめてエラーにする（ユーザーが置いたファイルを読むため）。
/// シンボリックリンクはたどらない。
pub fn read_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut contents = Vec::new();
    open_regular(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut contents)?;
    if contents.len() as u64 > limit {
        return Err(io::Error::other(format!("larger than {limit} bytes")));
    }
    Ok(contents)
}

/// `dir` の直下の通常のファイル（名前の順。シンボリックリンクは含めない）。`dir` が無ければ空。
pub fn files(dir: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// ファイル `path` を消す。
pub fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// ファイルかディレクトリー `path` を、内容ごと消す。無ければ何もしない。シンボリックリンクはたどらず、リンクだけを消す。
pub fn remove_path(path: &Path) -> io::Result<()> {
    let removed = match path.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    match removed {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// 通常のファイル `path` の更新時刻と大きさから作る値（シンボリックリンクはたどらない）。ファイルを変えると値が変わる。
pub fn file_stamp(path: &Path) -> io::Result<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::other(format!(
            "not a regular file: {}",
            path.display()
        )));
    }
    let mut hasher = DefaultHasher::new();
    (meta.len(), meta.modified().ok()).hash(&mut hasher);
    Ok(hasher.finish())
}

/// `dir` の下のファイルの更新時刻と大きさから作る値。ファイルを変える、足す、消すと値が変わる（再読み込みするかの判定に使う）。
pub fn tree_stamp(dir: &Path) -> io::Result<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut entries = Vec::new();
    walk(dir, &mut |path, meta| {
        entries.push((relative(dir, path), meta.len(), meta.modified().ok()));
        Ok(())
    })?;
    entries.sort();
    let mut hasher = DefaultHasher::new();
    entries.hash(&mut hasher);
    Ok(hasher.finish())
}

/// `dir` の直下のディレクトリー（名前の順）。
pub fn subdirs(dir: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// [`read_tree`] と [`tree_stamp`] が1つのディレクトリーの下で調べる項目（ファイルとディレクトリー）の数の上限。
/// 小さなファイルが大量にあるフォルダーで、調べるだけで時間とメモリーを使い切らないようにする。
pub const MAX_TREE_ENTRIES: usize = 4096;

/// `dir` の下の通常のファイルを順に `visit` に渡す。シンボリックリンクはたどらない（フォルダーの外を読ませないため）。
/// 項目が [`MAX_TREE_ENTRIES`] を超えたらエラーにする。
fn walk(
    dir: &Path,
    visit: &mut dyn FnMut(&Path, &fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    walk_counted(dir, visit, &mut 0)
}

fn walk_counted(
    dir: &Path,
    visit: &mut dyn FnMut(&Path, &fs::Metadata) -> io::Result<()>,
    seen: &mut usize,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        *seen += 1;
        if *seen > MAX_TREE_ENTRIES {
            return Err(io::Error::other(format!(
                "more than {MAX_TREE_ENTRIES} files and folders"
            )));
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            walk_counted(&path, visit, seen)?;
        } else if kind.is_file() {
            visit(&path, &entry.metadata()?)?;
        }
    }
    Ok(())
}

fn relative(dir: &Path, path: &Path) -> String {
    let rest = path.strip_prefix(dir).unwrap_or(path);
    let parts: Vec<_> = rest.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::disallowed_methods, clippy::disallowed_types)]

    /// 名前付きパイプは、書き手を待たずに断る。
    #[cfg(target_os = "linux")]
    #[test]
    fn a_fifo_is_refused_without_waiting() {
        let path = std::env::temp_dir().join(format!("test-os-fifo-{}.plugin", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        // 待って止まったら、テストごと止まらないよう、期限で失敗にする。
        let (tx, rx) = std::sync::mpsc::channel();
        let reading = path.clone();
        std::thread::spawn(move || tx.send(super::read_file(&reading, 10).is_err()));
        let refused = rx.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(refused, Ok(true), "名前付きパイプを待たずに断る");
        let _ = std::fs::remove_file(&path);
    }

    /// ロックを持てるのは1つだけで、放せばまた持てる。
    #[test]
    fn only_one_holds_the_instance_lock() {
        let lock = std::env::temp_dir().join(format!("test-os-lock-{}", std::process::id()));
        let first = super::hold_instance(&lock).unwrap();
        assert!(first.is_some());
        assert!(super::hold_instance(&lock).unwrap().is_none());
        drop(first);
        assert!(super::hold_instance(&lock).unwrap().is_some());
        let _ = std::fs::remove_file(&lock);
    }
    use super::*;

    #[test]
    fn locale_name_gives_its_language() {
        assert_eq!(primary_language("ja_JP.UTF-8").as_deref(), Some("ja"));
        assert_eq!(
            primary_language("en-GB").as_deref(),
            Some("en"),
            "地域は参照しない"
        );
        assert_eq!(primary_language("FR").as_deref(), Some("fr"));
        assert_eq!(primary_language("C"), None);
        assert_eq!(primary_language("C.UTF-8"), None);
        assert_eq!(primary_language(""), None);
        assert_eq!(locale_tag("zh_CN.UTF-8").as_deref(), Some("zh-CN"));
        assert_eq!(locale_tag("zh_Hant_TW").as_deref(), Some("zh-Hant-TW"));
        assert_eq!(locale_tag("sr_RS@latin").as_deref(), Some("sr-RS"));
        assert_eq!(locale_tag("POSIX"), None);
    }

    /// 置き換えは、元のファイルがあってもなくても、新しい内容だけを残す。
    #[test]
    fn replace_file_swaps_the_contents() {
        let path = std::env::temp_dir().join(format!("os-replace-{}.toml", std::process::id()));
        replace_file(&path, "a").unwrap();
        replace_file(&path, "b").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "b");
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".{}.tmp", std::process::id()));
        assert!(!std::path::PathBuf::from(tmp).exists());
        let _ = fs::remove_file(&path);
    }

    /// 自分だけのファイルは、Unix では0600で作る（元のファイルが広い権限でも、置き換えた後は0600）。
    #[test]
    fn private_files_are_only_for_the_owner() {
        let path = std::env::temp_dir().join(format!("os-private-{}.json", std::process::id()));
        replace_file(&path, "a").unwrap();
        replace_private_file(&path, "b").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "b");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_file(&path);
    }

    /// ロックを取っている間は、ほかのハンドル（ほかのプロセスと同じ扱い）からは取れない。放した後は取れる。
    #[test]
    fn a_lock_excludes_other_handles_until_released() {
        let lock = std::env::temp_dir().join(format!("os-lock-{}", std::process::id()));
        let try_other = || {
            let file = fs::OpenOptions::new().write(true).open(&lock).unwrap();
            file.try_lock().is_ok()
        };
        let held = locked(&lock, || Ok(try_other())).unwrap();
        assert!(!held, "取っている間は取れない");
        assert!(try_other(), "放した後は取れる");
        let _ = fs::remove_file(&lock);
    }

    /// ディレクトリーの内容を相対パスで読み、変更で値の変わるマーカーを作る。
    #[test]
    fn reads_a_tree_and_notices_changes() {
        let dir = std::env::temp_dir().join(format!("os-tree-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("locales")).unwrap();
        fs::write(dir.join("init.luau"), "return 1").unwrap();
        fs::write(dir.join("locales/ja.toml"), "a = 'b'").unwrap();
        let files = read_tree(&dir, 1024).unwrap();
        let names: Vec<_> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["init.luau", "locales/ja.toml"]);
        assert_eq!(files[0].1, b"return 1");
        assert!(read_tree(&dir, 4).is_err(), "上限を超えたら読まない");
        let many = dir.join("many");
        fs::create_dir_all(&many).unwrap();
        for i in 0..MAX_TREE_ENTRIES {
            fs::write(many.join(i.to_string()), "").unwrap();
        }
        assert!(
            tree_stamp(&dir).is_err(),
            "項目が多すぎるフォルダーは調べない"
        );
        fs::remove_dir_all(&many).unwrap();
        // リンクを指すパスは開かない（調べた後に差し替えられた場合）。
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink(dir.join("init.luau"), dir.join("link")).unwrap();
            assert!(open_regular(&dir.join("link")).is_err());
            fs::remove_file(dir.join("link")).unwrap();
        }
        let before = tree_stamp(&dir).unwrap();
        fs::write(dir.join("extra.luau"), "").unwrap();
        assert_ne!(tree_stamp(&dir).unwrap(), before, "ファイルを足すと変わる");
        assert_eq!(subdirs(&dir).unwrap(), [dir.join("locales")]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
