//! GNOME Shell のエージェント（`agents/gnome` の拡張）。契約は `agents/interface.xml` で、ここは呼ぶだけにする。
//! GNOME の Wayland では、ほかのアプリのウィンドウを知る手段も、フォーカスを移す手段もクライアントに無いので、
//! Shell の中で動く拡張に頼む。キーは拡張が Clutter の仮想キーボードで送り、許可の確認画面は出ない。

use std::{collections::HashMap, sync::OnceLock, time::Duration};

use zbus::{
    blocking::Connection,
    zvariant::{OwnedValue, Value},
};

use crate::{Rect, Window};

const NAME: &str = "io.github.nekochanfood.Nyaw.Agent";
const PATH: &str = "/io/github/nekochanfood/Nyaw/Agent";
const INTERFACE: &str = "io.github.nekochanfood.Nyaw.Agent1";
/// この版の契約。版が違うエージェントは使わない（メソッドの型が違う可能性がある）。
const VERSION: u32 = 1;

fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| Connection::session().ok()).as_ref()
}

fn call<B>(method: &str, body: &B) -> zbus::Result<zbus::message::Message>
where
    B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    let bus = bus().ok_or_else(|| zbus::Error::Failure("no session bus".into()))?;
    bus.call_method(Some(NAME), PATH, Some(INTERFACE), method, body)
}

/// 拡張が動いていればその機能の名前、この版の契約を持たなければ `None`。
fn capabilities() -> Option<Vec<String>> {
    let reply = call("Describe", &()).ok()?;
    let (version, _, capabilities) = reply
        .body()
        .deserialize::<(u32, String, Vec<String>)>()
        .ok()?;
    (version == VERSION).then_some(capabilities)
}

/// 拡張が動いていて、この版の契約を持つか。
pub(super) fn available() -> bool {
    capabilities().is_some()
}

/// 拡張がポインタを動かせるか（`pointer` の機能は、契約の版 1 の途中で足した）。
pub(super) fn pointer_available() -> bool {
    capabilities().is_some_and(|c| c.iter().any(|c| c == "pointer"))
}

pub(super) fn motion(x: i32, y: i32) -> std::io::Result<()> {
    call("Pointer", &(f64::from(x), f64::from(y)))
        .map(drop)
        .map_err(std::io::Error::other)
}

/// ボタン（1 が左）を押すか離す。
pub(super) fn button(button: u32, down: bool) -> std::io::Result<()> {
    call("Button", &(button, down))
        .map(drop)
        .map_err(std::io::Error::other)
}

pub(super) fn windows() -> Option<Vec<Window>> {
    let reply = call("Windows", &()).ok()?;
    let entries: Vec<HashMap<String, OwnedValue>> = reply.body().deserialize().ok()?;
    Some(entries.iter().filter_map(window).collect())
}

/// 一覧の 1 件。知らない鍵は読み飛ばし、要る鍵が無いものと最小化したものは除く。
fn window(entry: &HashMap<String, OwnedValue>) -> Option<Window> {
    let get = |key: &str| -> Option<Value<'static>> {
        Some(Value::from(entry.get(key)?.try_clone().ok()?))
    };
    let int = |key: &str| i32::try_from(get(key)?).ok();
    let flag = |key: &str| {
        get(key)
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false)
    };
    if flag("minimized") {
        return None;
    }
    Some(Window {
        pid: u32::try_from(get("pid")?).ok().filter(|pid| *pid != 0)?,
        rect: Rect {
            x: int("x")?,
            y: int("y")?,
            width: int("width")?,
            height: int("height")?,
        },
        focused: flag("focused"),
    })
}

pub(super) fn focus(pid: u32) -> bool {
    call("Activate", &(pid,))
        .and_then(|reply| reply.body().deserialize::<bool>())
        .unwrap_or(false)
}

pub(super) fn chord(keysyms: &[u32], hold: Duration) -> std::io::Result<()> {
    let key = |keysym: u32, down: bool| {
        call("Key", &(keysym, down))
            .map(drop)
            .map_err(std::io::Error::other)
    };
    let mut pressed = Vec::new();
    let result = keysyms.iter().try_for_each(|&keysym| {
        key(keysym, true)?;
        pressed.push(keysym);
        Ok(())
    });
    if result.is_ok() {
        std::thread::sleep(hold);
    }
    // 押したキーは、途中で失敗しても離す（押したままにしない）。
    let released = pressed
        .iter()
        .rev()
        .try_for_each(|&keysym| key(keysym, false));
    result.and(released)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pairs: &[(&str, Value)]) -> HashMap<String, OwnedValue> {
        pairs
            .iter()
            .map(|(k, v)| {
                (
                    (*k).to_owned(),
                    OwnedValue::try_from(v.try_clone().unwrap()).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn an_entry_becomes_a_window_and_unknown_keys_are_ignored() {
        let e = entry(&[
            ("pid", Value::U32(42)),
            ("x", Value::I32(10)),
            ("y", Value::I32(20)),
            ("width", Value::I32(300)),
            ("height", Value::I32(200)),
            ("focused", Value::Bool(true)),
            ("someday", Value::from("new key")),
        ]);
        assert_eq!(
            window(&e),
            Some(Window {
                pid: 42,
                rect: Rect {
                    x: 10,
                    y: 20,
                    width: 300,
                    height: 200
                },
                focused: true,
            })
        );
    }

    #[test]
    fn minimized_and_pidless_windows_are_left_out() {
        let base = [
            ("x", Value::I32(0)),
            ("y", Value::I32(0)),
            ("width", Value::I32(1)),
            ("height", Value::I32(1)),
        ];
        let with = |extra: &[(&str, Value)]| {
            let mut pairs: Vec<(&str, Value)> = base
                .iter()
                .map(|(k, v)| (*k, v.try_clone().unwrap()))
                .collect();
            pairs.extend(extra.iter().map(|(k, v)| (*k, v.try_clone().unwrap())));
            entry(&pairs)
        };
        assert!(
            window(&with(&[
                ("pid", Value::U32(1)),
                ("minimized", Value::Bool(true))
            ]))
            .is_none()
        );
        assert!(window(&with(&[("pid", Value::U32(0))])).is_none());
        assert!(window(&with(&[])).is_none());
    }

    /// 契約（agents/interface.xml）に、ここで呼ぶメソッドが同じ型で書かれているか。
    #[test]
    fn the_contract_has_the_methods_called_here() {
        let xml = include_str!("../../agents/interface.xml");
        assert!(xml.contains(&format!(r#"<interface name="{INTERFACE}">"#)));
        for method in ["Describe", "Windows", "Activate", "Key"] {
            assert!(
                xml.contains(&format!(r#"<method name="{method}">"#)),
                "{method}"
            );
        }
        assert!(xml.contains(r#"<arg name="windows" type="aa{sv}" direction="out"/>"#));
        assert!(xml.contains(r#"<arg name="keysym" type="u" direction="in"/>"#));
        let extension = include_str!("../../agents/gnome/extension.js");
        assert!(extension.contains(&format!("const NAME = '{NAME}';")));
        assert!(extension.contains(&format!("const PATH = '{PATH}';")));
        assert!(extension.contains(&format!("const VERSION = {VERSION};")));
    }
}
