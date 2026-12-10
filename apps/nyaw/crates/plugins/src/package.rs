//! プラグインのパッケージ（`.nyawplugin`。プラグインのフォルダーを zip にしたもの）。プラグインは、フォルダーのままでも
//! パッケージのままでも置ける（Minecraft のリソースパックと同じ）。パッケージは展開せず、読むたびに中身をメモリーに
//! 読む。ファイルの関連付けで開いたパッケージは [`install`] でインストール先に写す。インストールしたプラグインは、
//! フォルダーと同じく、利用者が有効にするまで動かさない。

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

/// パッケージ `path` のファイル（プラグインのフォルダーからの相対パスと中身）。
pub(crate) fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bytes = os::read_file(path, SIZE_LIMIT).map_err(|e| e.to_string())?;
    unpack(&bytes)
}

/// パッケージ `package` を検査して、インストール先 `root` に `<ID>.nyawplugin` の名前で写す（同じ名前のものは置き換える
/// ので、同じプラグインの新しい版で更新できる）。写した先を返す。
pub fn install(package: &Path, root: &Path) -> Result<PathBuf, String> {
    let files = read(package)?;
    let manifest = (files.iter())
        .find(|(p, _)| p == "plugin.toml")
        .ok_or("plugin.toml is missing")?;
    let text = std::str::from_utf8(&manifest.1).map_err(|_| "plugin.toml: not UTF-8")?;
    let manifest = Manifest::parse(text, false).map_err(|e| e.to_string())?;
    let to = root.join(format!("{}.{EXTENSION}", manifest.id));
    os::copy_file(package, &to).map_err(|e| e.to_string())?;
    Ok(to)
}

/// zip の中身を、プラグインのフォルダーからの相対パス（区切りは `/`、並びはパスの順）と中身の組にする。`plugin.toml`
/// は zip の一番上か、一番上のフォルダー 1 つの直下に置く（フォルダーごと zip にしたものも読めるように）。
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
        // `..` や絶対パスは拒む（プラグインのフォルダーと同じ形のパスだけを渡す）。
        let Some(path) = entry.enclosed_name() else {
            return Err(format!("{name}: unsafe path"));
        };
        let path: Vec<String> = (path.components())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        // 宣言された大きさは信じず、読んだ量で数える。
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
