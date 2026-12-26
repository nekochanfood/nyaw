//! `nyaw.storage` の値の読み書き。ファイル（`<設定ディレクトリー>/plugin-data/<ID>.json`）は別スレッドで読み書きする。
//!
//! 読み込み: プラグインのファイル読み込みと同じ別スレッドで `plugin.toml` の ID の値を読み込み（[`read_for`]）、VM を
//! 起動する前に渡す（`init.luau` から読める）。一度読んだら保持し（[`Stored`]）、リロード時は保持した値を渡す。読めなかったか
//! 形式が壊れていたら、その起動中は書かない（読めなかったファイルを空の値で上書きしないため）。
//!
//! 書き込み: 変更した値は、呼び出し終了後に別スレッドで最後の値を書く（[`crate::save`]）。失敗したら少し待って
//! 5回まで再試行する（VM が停止していても値はリクエストが保持する）。削除したプラグインの値は、
//! ディレクトリーを削除できてから消す（[`forget`]）。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use gpui::{App, BorrowAppContext};
use kernel::subsystems::os;
use mlua::{Lua, Table};

use crate::vm::Vm;
use crate::{Change, Plugins};

pub(crate) type Values = BTreeMap<String, String>;

/// 保持している値。`writable` が `false` なら、読めなかったので書かない。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stored {
    pub values: Values,
    pub writable: bool,
}

/// 読んだプラグインのファイル `files` の `plugin.toml` の ID とその値（別スレッドで呼ぶ）。ID が読めなければ `None`。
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

/// 書き込みリクエスト（`None` はファイル削除）。
pub(crate) type Write = Option<Values>;

/// `write` を書く（別スレッドで呼ぶ）。
pub(crate) fn write(path: &Path, write: &Write) -> Result<(), String> {
    match write {
        Some(values) => {
            let text = serde_json::to_string(values).map_err(|e| e.to_string())?;
            // パスワードも含まれるため、他のユーザーに読めないファイルにする。
            os::replace_private_file(path, text).map_err(|e| e.to_string())
        }
        None => match os::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

/// `nyaw.storage` の大きさの上限（キーと値を合わせたバイト）。
pub(crate) const MAX_STORAGE: usize = 64 * 1024;

/// VM の中の値（キー → 値）と、前回から変えたか（ホストが書き出す）。
#[derive(Default)]
pub(crate) struct State {
    values: RefCell<Values>,
    changed: Cell<bool>,
}

impl State {
    pub(crate) fn new(values: Values) -> Self {
        Self {
            values: RefCell::new(values),
            changed: Cell::new(false),
        }
    }
}

/// どのプラグインにも `nyaw.storage` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table) -> mlua::Result<()> {
    nyaw.set("storage", vm.storage()?)
}

impl Vm {
    /// `nyaw.storage`: プラグインごとに保持する文字列（キー 1〜128バイト、合計 [`MAX_STORAGE`] まで）。書いた値は、
    /// 呼び出し終了後にホストがファイルに書く。
    fn storage(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let storage = lua.create_table()?;
        let shared = self.shared.clone();
        storage.set(
            "get",
            lua.create_function(move |_, key: String| {
                Ok(shared.storage.values.borrow().get(&key).cloned())
            })?,
        )?;
        let shared = self.shared.clone();
        let set = move |_: &Lua, (key, value): (mlua::LuaString, Option<mlua::LuaString>)| {
            // 描画中に変更しても描画完了時には書き出さないため、受け付けない。
            if shared.rendering.get() {
                return Err(mlua::Error::runtime(
                    "nyaw.storage.set cannot be called while rendering",
                ));
            }
            let key_len = key.as_bytes().len();
            if key_len == 0 || key_len > 128 {
                return Err(mlua::Error::runtime("a storage key must be 1 to 128 bytes"));
            }
            let key = key.to_str()?.to_string();
            let mut map = shared.storage.values.borrow_mut();
            let used: usize = (map.iter())
                .filter(|(k, _)| **k != key)
                .map(|(k, v)| k.len() + v.len())
                .sum();
            match value {
                Some(value) => {
                    if used + key.len() + value.as_bytes().len() > MAX_STORAGE {
                        return Err(mlua::Error::runtime(format!(
                            "the storage is larger than {MAX_STORAGE} bytes"
                        )));
                    }
                    let value = value.to_str()?.to_string();
                    if map.get(&key) != Some(&value) {
                        map.insert(key, value);
                        shared.storage.changed.set(true);
                    }
                }
                None => {
                    if map.remove(&key).is_some() {
                        shared.storage.changed.set(true);
                    }
                }
            }
            Ok(())
        };
        storage.set("set", lua.create_function(set)?)?;
        Ok(storage)
    }

    /// 前回から変えた `nyaw.storage` の値（変えていなければ `None`）。
    pub fn take_storage(&self) -> Option<Values> {
        self.shared
            .storage
            .changed
            .replace(false)
            .then(|| self.shared.storage.values.borrow().clone())
    }

    /// 書けなかった `nyaw.storage` の値を、次の呼び出しの後にもう一度書かせる。
    pub fn retry_storage(&self) {
        self.shared.storage.changed.set(true);
    }
}

/// プラグイン `id` の、VM に渡す `nyaw.storage` の値。保持していればそれを渡す（ファイルより新しいことがあるため）。
/// 保持していなければ、別スレッドで読んだ値 `disk` を保持して渡す。保存先がある（`known`）のに読めていなければ、空を渡し、
/// その起動中は書かない。
pub(crate) fn stored_values(
    stored: &mut HashMap<String, Stored>,
    known: bool,
    disk: Option<(String, Result<Values, String>)>,
    id: &str,
) -> Values {
    if let Some(kept) = stored.get(id) {
        return kept.values.clone();
    }
    let kept = match disk.filter(|(d, _)| d == id) {
        Some((_, Ok(values))) => Stored {
            values,
            writable: true,
        },
        Some((_, Err(e))) => {
            logger::warn!("cannot read the plugin storage", plugin = id, error = e);
            Stored {
                values: Values::new(),
                writable: false,
            }
        }
        // 保存先が無ければ（テスト）、この起動中だけ保持する。
        None => Stored {
            values: Values::new(),
            writable: !known,
        },
    };
    let values = kept.values.clone();
    stored.insert(id.to_string(), kept);
    values
}

/// 読んだプラグインのファイルに、その ID の保存値を添える（ファイルを読むため別スレッドで呼ぶ）。
pub(crate) fn attach_disk(changes: &mut [Change], dir: Option<&Path>) {
    let Some(dir) = dir else {
        return;
    };
    for change in changes {
        if let Change::Read {
            files: Ok(files),
            disk,
            ..
        } = change
        {
            *disk = read_for(dir, files);
        }
    }
}

/// プラグイン `key` が `nyaw.storage` を変更していれば、保持している値を更新し、別スレッドでファイルに書く。失敗したら
/// 次の呼び出しで再試行する。読み込み中なら読み込み完了後に読んだ値へ重ねて書く。ナビゲーションバーの表示可否を変えていれば
/// 再描画する。
pub(crate) fn save(key: &str, cx: &mut App) {
    let changed = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let vm = plugin.vm.as_ref()?;
        Some((vm.take_storage(), vm.take_bar_changed()))
    });
    if let Some((values, bar)) = changed {
        keep(key, values, bar, cx);
    }
}

/// [`save`] の、VM から取り出した後の処理（呼んだ関数がエラーでも、それまでに変えた値は書くため、止める前に
/// 取り出して渡す）。
pub(crate) fn keep(key: &str, values: Option<Values>, bar: bool, cx: &mut App) {
    if bar {
        cx.refresh_windows();
    }
    let Some(values) = values else {
        return;
    };
    let job = cx.update_global::<Plugins, _>(|plugins, _| {
        let known = plugins.data_dir.is_some();
        let kept = (plugins.stored)
            .entry(key.to_string())
            .or_insert_with(|| Stored {
                values: Values::new(),
                writable: !known,
            });
        kept.values = values.clone();
        if !kept.writable {
            logger::warn!(
                "the plugin storage is not saved (it could not be read)",
                plugin = key
            );
            return None;
        }
        Some(path(plugins.data_dir.as_ref()?, key))
    });
    if let Some(path) = job {
        request_write(key, path, Some(values), cx);
    }
}

/// 値のファイルを書いてみる回数。
const STORAGE_TRIES: u32 = 5;

/// プラグイン `id` の値ファイルを別スレッドで書く（`None` なら削除）。失敗したらログに記録し、間隔を置いて再試行する。
/// VM が停止していても書けるよう、値はリクエストが保持する。
fn request_write(id: &str, path: PathBuf, values: Write, cx: &mut App) {
    let id = id.to_string();
    crate::save::save(
        path.clone(),
        STORAGE_TRIES,
        move || write(&path, &values),
        move |result, _| {
            if let Err(e) = result {
                logger::warn!("cannot save the plugin storage", plugin = id, error = e);
            }
        },
        cx,
    );
}

/// 削除したプラグイン `id` の保存値を空にし、ファイルを削除する（後から同じ ID の別のプラグインに渡さないため）。保持した値は
/// 空のまま残し、この起動中はファイルを再読み込みしない。
pub(crate) fn forget(id: &str, cx: &mut App) {
    let job = cx.update_global::<Plugins, _>(|plugins, _| {
        let empty = Stored {
            values: Values::new(),
            writable: true,
        };
        plugins.stored.insert(id.to_string(), empty);
        Some(path(plugins.data_dir.as_ref()?, id))
    });
    if let Some(path) = job {
        request_write(id, path, None, cx);
    }
    // 消している間に、同じ ID の別のプラグインが動き出していれば、その値を次の呼び出しで書かせる（消している間は
    // 書かなかったため）。
    if let Some(vm) = (cx.try_global::<Plugins>())
        .and_then(|p| p.list.iter().find(|p| p.key() == id))
        .and_then(|p| p.vm.as_ref())
    {
        vm.retry_storage();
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
