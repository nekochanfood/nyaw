//! `nyaw.storage` の値の読み書き。ファイル（`<設定のフォルダー>/plugin-data/<ID>.json`）は別のスレッドで読み書きする。
//!
//! 読む: プラグインのファイルを読むのと同じ別のスレッドで、`plugin.toml` の ID の値を読み（[`read_for`]）、VM を
//! 動かす前に渡す（`init.luau` から読める）。一度読んだら覚え（[`Stored`]）、読み直しでは覚えた値を渡す。読めなかったか
//! 形が壊れていたら、その起動の間は書かない（読めなかったファイルを、空から始めた値で上書きしないため）。
//!
//! 書く: 変えた値は、呼び終えてから別のスレッドで、最後の値を書く（[`crate::save`]）。書けなかったら、少し待って
//! 5 回まで書き直す（VM が止まっていても、値は頼みが持つ）。削除したプラグインの値は、
//! フォルダーを消せてから消す（`forget_storage`）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kernel::subsystems::os;

pub(crate) type Values = BTreeMap<String, String>;

/// 覚えている値。`writable` が偽なら、読めなかったので書かない。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stored {
    pub values: Values,
    pub writable: bool,
}

/// 読んだプラグインのファイル `files` の `plugin.toml` の ID と、その値（別のスレッドで呼ぶ）。ID が読めなければ `None`。
pub(crate) fn read_for(
    dir: &Path,
    files: &[(String, Vec<u8>)],
) -> Option<(String, Result<Values, String>)> {
    let (_, manifest) = files.iter().find(|(p, _)| p == "plugin.toml")?;
    let table: toml::Table = toml::from_str(std::str::from_utf8(manifest).ok()?).ok()?;
    let id = table.get("id")?.as_str()?.to_string();
    // 読み込むときと同じ形（逆ドメイン）の ID だけを読む（値の置き場の外を読まないため）。
    if !crate::manifest::valid_id(&id) {
        return None;
    }
    let read = read(&path(dir, &id));
    Some((id, read))
}

/// プラグイン `id` の値のファイル。
pub(crate) fn path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// ファイルを読む（無ければ空）。読めないか、形が壊れていれば失敗。
pub(crate) fn read(path: &Path) -> Result<Values, String> {
    match os::read_text(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Values::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// 書く頼み（`None` はファイルを消す）。
pub(crate) type Write = Option<Values>;

/// `write` を書く（別のスレッドで呼ぶ）。
pub(crate) fn write(path: &Path, write: &Write) -> Result<(), String> {
    match write {
        Some(values) => {
            let text = serde_json::to_string(values).map_err(|e| e.to_string())?;
            // パスワードも入るので、ほかの利用者に読めないファイルにする。
            os::replace_private_file(path, text).map_err(|e| e.to_string())
        }
        None => match os::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_writes_and_removes() {
        let dir = std::env::temp_dir().join(format!("nyaw-storage-{}", std::process::id()));
        let file = path(&dir, "a.b.c");
        assert_eq!(read(&file), Ok(Values::new()));
        let values = Values::from([("k".to_string(), "1".to_string())]);
        write(&file, &Some(values.clone())).unwrap();
        assert_eq!(read(&file), Ok(values));
        write(&file, &None).unwrap();
        assert_eq!(read(&file), Ok(Values::new()));
        os::write_file(&file, "{").unwrap();
        assert!(read(&file).is_err());
        let _ = os::remove_tree(&dir);
    }
}
