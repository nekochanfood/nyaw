//! `nyaw.storage` の値の読み書き。ファイル（`<設定のフォルダー>/plugin-data/<ID>.json`）は別のスレッドで読み書きする。
//!
//! 読む: プラグインのファイルを読むのと同じ別のスレッドで、`plugin.toml` の ID の値を読み（[`read_for`]）、VM を
//! 動かす前に渡す（`init.luau` から読める）。一度読んだら覚え（[`Stored`]）、読み直しでは覚えた値を渡す。読めなかったか
//! 形が壊れていたら、その起動の間は書かない（読めなかったファイルを、空から始めた値で上書きしないため）。
//!
//! 書く: 変えた値は、呼び終えてから別のスレッドで、最後の値を書く（[`crate::save`]）。書けなかったら、少し待って
//! 5 回まで書き直す（VM が止まっていても、値は頼みが持つ）。削除したプラグインの値は、
//! フォルダーを消せてから消す（[`forget`]）。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use gpui::{App, BorrowAppContext};
use kernel::subsystems::os;
use mlua::{Lua, Table};

use crate::vm::Vm;
use crate::{Change, Plugins};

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
    /// `nyaw.storage`: プラグインごとに残す文字列（キー 1〜128 バイト、合わせて [`MAX_STORAGE`] まで）。書いた値は、
    /// 呼び終えてからホストがファイルに書く。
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
            // 描画の中で変えても、描き終えたときには書かないので、受け付けない。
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

/// プラグイン `id` の、VM に渡す `nyaw.storage` の値。覚えていればそれを渡す（ファイルより新しいことがあるため）。
/// 覚えていなければ、別のスレッドで読んだ値 `disk` を覚えて渡す。書く先がある（`known`）のに読めていなければ、空を渡し、
/// その起動の間は書かない。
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
        // 書く先が無ければ（試験）、この起動の間だけ覚える。
        None => Stored {
            values: Values::new(),
            writable: !known,
        },
    };
    let values = kept.values.clone();
    stored.insert(id.to_string(), kept);
    values
}

/// 読んだプラグインのファイルに、その ID の残した値を添える（ファイルを読むので、別のスレッドで呼ぶ）。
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

/// プラグイン `key` が `nyaw.storage` を変えていれば、覚えている値を変え、別のスレッドでファイルに書く。書けなければ、
/// 次の呼び出しでもう一度書く。読んでいる途中なら、読み終えてから読んだ値に重ねて書く。バーに出すかを変えていれば、
/// 描き直す。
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

/// プラグイン `id` の値のファイルを別のスレッドで書く（`None` なら消す）。書けなければ記録に残し、間を置いて書き直す。
/// VM が止まっていても書けるよう、値は頼みが持つ。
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

/// 削除したプラグイン `id` の残した値を空にし、ファイルを消す（後から同じ ID の別のプラグインに渡さないため）。覚えた値は
/// 空のまま残し、この起動の間はファイルを読み直さない。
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
