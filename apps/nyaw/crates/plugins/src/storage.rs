//! `nyaw.storage` の値の読み書き。ファイル（`<設定のフォルダー>/plugin-data/<ID>.json`）は別のスレッドで読み書きする。
//!
//! 読む: 読み込むプラグインの値を覚えていなければ、空の値で動かし始め、別のスレッドで読む（[`Stored::Reading`]）。
//! 読めたら覚えて、値があればそのプラグインを読み直す（`init.luau` から残した値を読めるように）。読んでいる間に
//! 変えた値は、読んだ値に重ねて書く。読めなかったら、その起動の間は書かない（読めなかったファイルを、空から始めた値で
//! 上書きしないため）。削除したプラグインの値は、フォルダーを消せてから消す（`forget_storage`）。
//!
//! 書く: 変えた値は、呼び終えてから別のスレッドで書く。頼んだ順に番号を振り、後の番号をもう書いていたら、前の番号は
//! 書かない。書けなかったら、次の呼び出しでもう一度書く（[`crate::vm::Vm::retry_storage`]）。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kernel::subsystems::os;

pub(crate) type Values = BTreeMap<String, String>;

/// 覚えている値。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stored {
    /// 別のスレッドで読んでいる途中（`token` はこの読み取りの番号。読み終えたとき、同じ番号の読み取りが残っていなければ
    /// 結果を捨てる）。`changed` は読んでいる間にプラグインが変えた値（読み終えたら、読んだ値に重ねて書く）。
    Reading { token: u64, changed: Option<Values> },
    /// 読めた（無かったなら空）。`writable` が偽なら、読めなかったので書かない。
    Ready { values: Values, writable: bool },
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

/// 書けた頼みの番号（プラグインの ID ごと）。書くのはこのロックを取ってから 1 つずつ。
static WRITTEN: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// `n` 番の頼み `write` を書く（別のスレッドで呼ぶ）。後の番号をもう書いていれば、何もしない。
pub(crate) fn write(path: &Path, id: &str, n: u64, write: &Write) -> Result<(), String> {
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    let done = written.get_or_insert_with(HashMap::new);
    if done.get(id).is_some_and(|&m| m > n) {
        return Ok(());
    }
    let result = match write {
        Some(values) => {
            let text = serde_json::to_string(values).map_err(|e| e.to_string())?;
            // パスワードも入るので、ほかの利用者に読めないファイルにする。
            os::replace_private_file(path, text).map_err(|e| e.to_string())
        }
        None => match os::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    };
    if result.is_ok() {
        done.insert(id.to_string(), n);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_writes_and_keeps_the_order() {
        let dir = std::env::temp_dir().join(format!("nyaw-storage-{}", std::process::id()));
        let file = path(&dir, "a.b.c");
        assert_eq!(read(&file), Ok(Values::new()));
        let one = Values::from([("k".to_string(), "1".to_string())]);
        let two = Values::from([("k".to_string(), "2".to_string())]);
        write(&file, "a.b.c", 2, &Some(two.clone())).unwrap();
        // 後の番号を書いた後に届いた前の番号は書かない。
        write(&file, "a.b.c", 1, &Some(one)).unwrap();
        assert_eq!(read(&file), Ok(two));
        write(&file, "a.b.c", 3, &None).unwrap();
        assert_eq!(read(&file), Ok(Values::new()));
        os::write_file(&file, "{").unwrap();
        assert!(read(&file).is_err());
        let _ = os::remove_tree(&dir);
    }
}
