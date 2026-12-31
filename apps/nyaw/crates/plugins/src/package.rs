//! プラグインのパッケージ（`.nyawplugin`。プラグインのディレクトリーを zip 化したもの）。プラグインはディレクトリーのままでも
//! パッケージのままでも配置できる（Minecraft のリソースパックと同様）。パッケージは展開せず、読むたびに内容をメモリーに
//! 読み込む。ファイルの関連付けで開いたパッケージは [`install`] でインストール先へコピーする。インストールしたプラグインは、
//! ディレクトリーと同様、ユーザーが有効にするまで動かさない。

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use kernel::subsystems::os;

use crate::{Manifest, SIZE_LIMIT};

/// パッケージの拡張子。
pub const EXTENSION: &str = "nyawplugin";

/// `path` がパッケージか（拡張子で見る。大文字と小文字は区別しない）。
pub fn is_package(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// パッケージ `path` の、変わったかを見る値。
pub(crate) fn stamp(path: &Path) -> std::io::Result<u64> {
    os::file_stamp(path)
}

/// パッケージ `path` のファイル（プラグインディレクトリーからの相対パスと内容）。
pub(crate) fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    unpack(&read_bytes(path)?)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    crate::freeze::check()?;
    os::read_file(path, SIZE_LIMIT).map_err(|e| e.to_string())
}

/// パッケージ `package` を検査し（宣言とテーマ）、インストール先 `root` にコピーして配置先を返す。同じ ID のパッケージがインストール先に
/// あれば（名前が違っても）それを置き換えて更新し、無ければ `<ID>.nyawplugin` の名前で置く。同じ ID のプラグインが
/// ディレクトリーで置かれているときや、`<ID>.nyawplugin` の名前を他のプラグインが使っているときは、置き換えずに失敗にする（ユーザーが
/// 手動で置いたものを消さないため）。
pub fn install(package: &Path, root: &Path) -> Result<PathBuf, String> {
    // 確認した内容をそのまま書く（確認後に元ファイルが変わっても、未確認の内容を書かない）。
    let bytes = read_bytes(package)?;
    let files = unpack(&bytes)?;
    let manifest = manifest(&files)?;
    // 置き換えた後に読み込めないと分かっているバージョンで動作中のバージョンを上書きしないよう、テーマとメッセージも先に検査する。
    let themes = crate::theme::read(&files)?;
    let fonts = crate::font::read(&files)?;
    let key_sounds = crate::key_sound::read(&files)?;
    crate::vm::locales(&files)?;
    // コードもテーマも無いパッケージは何もしないので、動作中のバージョンを置き換えない（空白のみの `init.luau` もコード無しとみなす）。
    let code = (files.iter()).any(|(p, b)| p == "init.luau" && !b.trim_ascii().is_empty());
    if themes.is_empty() && fonts.is_empty() && key_sounds.is_empty() && !code {
        return Err("the package has no init.luau, themes, fonts or key sounds".into());
    }
    // 実行時はソースのみ読み込むため、バイトコード版で動作中のバージョンを置き換えない。
    if (files.iter()).any(|(p, b)| p == "init.luau" && crate::vm::is_bytecode(b)) {
        return Err("init.luau must be Luau source, not bytecode".into());
    }
    // 置く先を決めてから書き終えるまで、削除（`remove_entry`）と混ぜない。
    locked(root, || {
        place(&bytes, &manifest.id, root).map_err(std::io::Error::other)
    })
    .map_err(|e| e.to_string())
}

/// インストール先 `root` の内容を変える処理 `f` を、他の nyaw とも1つずつ排他実行する。
pub(crate) fn locked<T>(root: &Path, f: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    os::locked(&root.with_extension("lock"), f)
}

/// 検査したパッケージの内容 `bytes`（ID は `id`）をインストール先 `root` に配置する。
fn place(bytes: &[u8], id: &str, root: &Path) -> Result<PathBuf, String> {
    let to = match installed(root, id) {
        Some(dir) if os::is_dir(&dir) => {
            return Err(format!(
                "a folder with the same id is installed; remove it first: {}",
                dir.display()
            ));
        }
        Some(file) => file,
        // 名前を手で変えた別のプラグインがその名前を使っていたら、上書きしない。
        None => {
            let to = root.join(format!("{id}.{EXTENSION}"));
            if os::is_file(&to) || os::is_dir(&to) {
                return Err(format!("another plugin uses the name: {}", to.display()));
            }
            to
        }
    };
    os::replace_file(&to, bytes).map_err(|e| e.to_string())?;
    Ok(to)
}

/// ファイル `files` の宣言（`plugin.toml`）。
fn manifest(files: &[(String, Vec<u8>)]) -> Result<Manifest, String> {
    let manifest = (files.iter())
        .find(|(p, _)| p == "plugin.toml")
        .ok_or("plugin.toml is missing")?;
    let text = std::str::from_utf8(&manifest.1).map_err(|_| "plugin.toml: not UTF-8")?;
    Manifest::parse(text, false).map_err(|e| e.to_string())
}

/// インストール先 `root` に置いた、ID が `id` のプラグイン（ディレクトリーかパッケージ）。宣言を読めないものは無視する。
fn installed(root: &Path, id: &str) -> Option<PathBuf> {
    let dirs = os::subdirs(root).unwrap_or_default();
    let packages = (os::files(root).unwrap_or_default().into_iter()).filter(|f| is_package(f));
    dirs.into_iter().chain(packages).find(|entry| {
        let files = if os::is_dir(entry) {
            os::read_file(&entry.join("plugin.toml"), SIZE_LIMIT)
                .map(|text| vec![("plugin.toml".to_string(), text)])
                .map_err(|e| e.to_string())
        } else {
            read(entry)
        };
        // 宣言は ID のみを読む（古いバージョンの宣言が現行の検査を通らなくても、同じ ID の更新として置き換えられるように）。
        files
            .ok()
            .and_then(|f| declared_id(&f))
            .is_some_and(|found| found == id)
    })
}

/// `plugin.toml` の `id`（ほかの項目は検査しない）。
fn declared_id(files: &[(String, Vec<u8>)]) -> Option<String> {
    let (_, bytes) = files.iter().find(|(p, _)| p == "plugin.toml")?;
    let table: toml::Table = toml::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
    table.get("id")?.as_str().map(str::to_string)
}

/// zip の内容を、プラグインディレクトリーからの相対パス（区切りは `/`、パス順）と内容のペアにする。`plugin.toml`
/// は zip のルートか、最上位ディレクトリー1つの直下に置く（ディレクトリーごと zip にしたものも読めるように）。
fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if zip.len() > os::MAX_TREE_ENTRIES {
        return Err(format!("more than {} entries", os::MAX_TREE_ENTRIES));
    }
    let mut files = Vec::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        if entry.is_symlink() {
            return Err(format!("{name}: links are not allowed"));
        }
        // `..` や絶対パスは拒否する（プラグインのディレクトリーと同じ形のパスのみ渡す）。
        let Some(path) = entry.enclosed_name() else {
            return Err(format!("{name}: unsafe path"));
        };
        let path: Vec<String> = (path.components())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        // 宣言されたサイズは信用せず、実際に読んだバイト数でカウントする。
        let mut contents = Vec::new();
        (&mut entry)
            .take((SIZE_LIMIT - total).saturating_add(1))
            .read_to_end(&mut contents)
            .map_err(|e| e.to_string())?;
        total += contents.len() as u64;
        if total > SIZE_LIMIT {
            return Err(format!("larger than {SIZE_LIMIT} bytes when unpacked"));
        }
        files.push((path.join("/"), contents));
    }
    if !files.iter().any(|(p, _)| p == "plugin.toml") {
        let top = (files.first())
            .and_then(|(p, _)| p.split_once('/'))
            .map(|(t, _)| format!("{t}/"));
        if let Some(top) = top
            && files.iter().all(|(p, _)| p.starts_with(&top))
        {
            for (p, _) in &mut files {
                p.drain(..top.len());
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

#[cfg(test)]
pub(crate) mod tests;
