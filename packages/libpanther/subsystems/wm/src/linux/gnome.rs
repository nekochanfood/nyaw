//! GNOME Shell のエージェント（`agents/gnome` の拡張）。契約は `agents/interface.xml` で、ここは呼ぶだけにする。
//! GNOME の Wayland では、ほかのアプリのウィンドウを知る手段も、フォーカスを移す手段もクライアントに無いので、
//! Shell の中で動く拡張に要求する。キーは拡張が Clutter の仮想キーボードで送り、許可の確認画面は出ない。

use std::{collections::HashMap, sync::OnceLock, time::Duration};

use zbus::{
    blocking::Connection,
    zvariant::{OwnedValue, Value},
};

use crate::{Rect, Window};

/// エージェントが名乗る名前。オブジェクトのパスは、この `.` を `/` に替えたもの（`agents/gnome/extension.js`）。
fn agent_name() -> String {
    format!("{}.Agent", os::app().bus)
}

/// GNOME Shell 自身の名前。
const SHELL: &str = "org.gnome.Shell";
/// この版の契約。版が違うエージェントは使わない（メソッドの型が違う可能性がある）。
const VERSION: u32 = 1;

/// 拡張の応答を待つ上限。固まった gnome-shell で、呼び出し側のスレッドが滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| {
        zbus::blocking::connection::Builder::session()
            .and_then(|builder| builder.method_timeout(WAIT).build())
            .ok()
    })
    .as_ref()
}

/// 名前の持ち主の一意名。
fn owner(bus: &Connection, name: &str) -> zbus::Result<String> {
    bus.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "GetNameOwner",
        &(name,),
    )?
    .body()
    .deserialize()
}

/// エージェントの名前が、GNOME Shell の接続のものであるときだけ、その一意名を返す。拡張は Shell の接続で名前を
/// 持つので、別の接続が同じ名前を持っていれば、不正なエージェントである。
fn trusted(agent: &str, shell: &str) -> Option<String> {
    (agent == shell).then(|| agent.to_owned())
}

fn call<B>(method: &str, body: &B) -> zbus::Result<zbus::message::Message>
where
    B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    let bus = bus().ok_or_else(|| zbus::Error::Failure("no session bus".into()))?;
    let name = agent_name();
    // 持ち主を確認した一意名へ送る。名前のまま送ると、確認した後に持ち主が替わった場合に、別の接続へ届く。
    let destination = trusted(&owner(bus, &name)?, &owner(bus, SHELL)?)
        .ok_or_else(|| zbus::Error::Failure("the agent is not owned by GNOME Shell".into()))?;
    bus.call_method(
        Some(destination.as_str()),
        format!("/{}", name.replace('.', "/")),
        Some(format!("{name}1")),
        method,
        body,
    )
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

/// 拡張が動いていて、この版の契約で `names` の機能をすべて持つか。古い拡張には無い機能があるので、
/// 使う前に機能の名前を確認する。
fn has(names: &[&str]) -> bool {
    capabilities().is_some_and(|c| names.iter().all(|name| c.iter().any(|c| c == name)))
}

/// 拡張が動いていて、この版の契約で応答するか。
pub(super) fn running() -> bool {
    capabilities().is_some()
}

/// 拡張がウィンドウの一覧と前面化を持つか（GNOME をコンポジターとして選ぶ条件）。
pub(super) fn available() -> bool {
    has(&["windows", "activate"])
}

/// 拡張がキーを送れるか。
pub(super) fn keys_available() -> bool {
    has(&["keys"])
}

/// 拡張がポインターを動かせるか（`pointer` の機能は、契約のバージョン1の途中で足した）。
pub(super) fn pointer_available() -> bool {
    has(&["pointer"])
}

pub(super) fn motion(x: i32, y: i32) -> std::io::Result<()> {
    call("Pointer", &(f64::from(x), f64::from(y)))
        .map(drop)
        .map_err(std::io::Error::other)
}

/// ボタン（1が左）を押すか離す。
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

/// 一覧の1件。知らない鍵は読み飛ばし、要る鍵が無いものと最小化したものは除く。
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
        pressed.push(keysym);
        key(keysym, true)
    });
    if result.is_ok() {
        std::thread::sleep(hold);
    }
    // 押したキーは、途中で失敗しても、離すのに1つ失敗しても、すべて離す（押したままにしない）。
    let mut released = Ok(());
    for &keysym in pressed.iter().rev() {
        let next = key(keysym, false);
        if released.is_ok() {
            released = next;
        }
    }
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
    fn only_the_shells_own_connection_is_trusted_as_the_agent() {
        assert_eq!(trusted(":1.20", ":1.20").as_deref(), Some(":1.20"));
        assert_eq!(trusted(":1.99", ":1.20"), None);
    }

    #[test]
    fn the_contract_has_the_methods_called_here() {
        let xml = include_str!("../../agents/interface.xml");
        assert!(xml.contains(r#"<interface name="@BUS@.Agent1">"#));
        // ここで送る値と受け取る値の型（入力、出力の順）。
        let methods = [
            ("Describe", "", "usas"),
            ("Windows", "", "aa{sv}"),
            ("Activate", "u", "b"),
            ("Key", "ub", ""),
            ("Pointer", "dd", ""),
            ("Button", "ub", ""),
        ];
        for (method, inputs, outputs) in methods {
            let start = xml
                .find(&format!(r#"<method name="{method}">"#))
                .unwrap_or_else(|| panic!("{method}"));
            let body = &xml[start..start + xml[start..].find("</method>").unwrap()];
            let types = |direction: &str| -> String {
                body.split("<arg ")
                    .skip(1)
                    .filter(|arg| arg.contains(&format!(r#"direction="{direction}""#)))
                    .map(|arg| {
                        arg.split(r#"type=""#)
                            .nth(1)
                            .unwrap()
                            .split('"')
                            .next()
                            .unwrap()
                    })
                    .collect()
            };
            assert_eq!(
                (types("in"), types("out")),
                (inputs.into(), outputs.into()),
                "{method}"
            );
        }
        let extension = include_str!("../../agents/gnome/extension.js");
        assert!(extension.contains("const NAME = '@BUS@.Agent';"));
        assert!(extension.contains("const PATH = `/${NAME.replaceAll('.', '/')}`;"));
        assert_eq!(agent_name(), "app.Unnamed.Agent");
        assert!(extension.contains(&format!("const VERSION = {VERSION};")));
    }
}
