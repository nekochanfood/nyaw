//! 読み込んだ JSON。モデルを組み立てるときと、エクスプレッションがほかの層を参照するときに読む。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;

use crate::model::ShapeProp;
use crate::text::Fonts;
use crate::value::Prop;
use crate::{Error, expression::Program};

/// JSON と、そこから読んだ値の控え。控えは、値の JSON のアドレスで引く（JSON は [`Arc`] の中で動かない）。
#[derive(Debug)]
pub(crate) struct Doc {
    pub(crate) json: Value,
    pub(crate) frame_rate: f64,
    pub(crate) fonts: OnceLock<Arc<Fonts>>,
    props: Cache<Prop>,
    paths: Cache<ShapeProp>,
    programs: Cache<Program>,
    /// エクスプレッションの付いた値の、ファイルの中での番号。アドレスで引く。
    order: HashMap<usize, u64>,
}

type Cache<T> = Mutex<HashMap<usize, Arc<T>>>;

fn cached<T>(
    cache: &Cache<T>,
    v: &Value,
    read: impl FnOnce() -> Result<T, Error>,
) -> Result<Arc<T>, Error> {
    let key = std::ptr::from_ref(v) as usize;
    let lock = || cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = lock().get(&key) {
        return Ok(found.clone());
    }
    let read = Arc::new(read()?);
    lock().insert(key, read.clone());
    Ok(read)
}

/// 層の場所。`comp` は素材の並びでの番号（なければ合成の全体）、`layer` は層の並びでの番号。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scope {
    pub(crate) comp: Option<usize>,
    pub(crate) layer: usize,
}

/// 読んでいる場所。
#[derive(Clone, Copy)]
pub(crate) struct Cx<'a> {
    pub(crate) doc: &'a Arc<Doc>,
    pub(crate) scope: Scope,
}

impl Doc {
    pub(crate) fn new(mut json: Value, frame_rate: f64) -> Self {
        tame(&mut json);
        fill_slots(&mut json);
        upgrade(&mut json);
        let mut order = HashMap::new();
        number(&json, &mut order);
        Doc {
            json,
            frame_rate,
            fonts: OnceLock::new(),
            props: Cache::default(),
            paths: Cache::default(),
            programs: Cache::default(),
            order,
        }
    }

    /// アドレスが `at` の値の番号。乱数を値ごとに変えるのに使う（アドレスは、読み込むたびに変わる）。
    pub(crate) fn order(&self, at: usize) -> u64 {
        self.order.get(&at).copied().unwrap_or(0)
    }

    /// 層の並びを持つ JSON（合成の全体か、素材）。
    pub(crate) fn comp(&self, comp: Option<usize>) -> Option<&Value> {
        match comp {
            Some(n) => self.json.get("assets")?.get(n),
            None => Some(&self.json),
        }
    }

    pub(crate) fn layers(&self, comp: Option<usize>) -> &[Value] {
        self.comp(comp)
            .and_then(|c| c.get("layers")?.as_array())
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn layer(&self, scope: Scope) -> Option<&Value> {
        self.layers(scope.comp).get(scope.layer)
    }

    /// エクスプレッションを除いた値。
    pub(crate) fn prop(&self, v: &Value) -> Result<Arc<Prop>, Error> {
        cached(&self.props, v, || Prop::raw(v))
    }

    pub(crate) fn path(&self, v: &Value) -> Result<Arc<ShapeProp>, Error> {
        cached(&self.paths, v, || ShapeProp::raw(v))
    }

    /// 値の JSON `v` に付いたエクスプレッション。
    pub(crate) fn program(&self, v: &Value) -> Option<Result<Arc<Program>, Error>> {
        let source = v.get("x")?.as_str()?;
        Some(cached(&self.programs, v, || Program::parse(source)))
    }
}

/// エクスプレッションの付いた値に、並びの順の番号を付ける。
fn number(v: &Value, out: &mut HashMap<usize, u64>) {
    if v.get("x").is_some_and(Value::is_string) {
        out.insert(std::ptr::from_ref(v) as usize, out.len() as u64 + 1);
    }
    match v {
        Value::Array(list) => list.iter().for_each(|v| number(v, out)),
        Value::Object(o) => o.values().for_each(|v| number(v, out)),
        _ => {}
    }
}

/// 大きすぎる数を抑える。線を分けきれない大きさの座標などを書いた素材でも、描き終わるようにする。
fn tame(v: &mut Value) {
    const MOST: f64 = 1e7;
    /// 層を指す番号。変えると、別の層を指す。
    const NUMBERS: [&str; 3] = ["ind", "parent", "tp"];
    match v {
        Value::Number(n) => {
            if let Some(n) = n.as_f64().filter(|n| n.abs() > MOST) {
                *v = n.clamp(-MOST, MOST).into();
            }
        }
        Value::Array(list) => list.iter_mut().for_each(tame),
        // 層を選ぶ、エフェクトの値
        Value::Object(o) if o.get("ty").and_then(Value::as_i64) == Some(10) => {}
        Value::Object(o) => (o.iter_mut())
            .filter(|(key, _)| !NUMBERS.contains(&key.as_str()))
            .for_each(|(_, v)| tame(v)),
        _ => {}
    }
}

/// スロットの番号（`sid`）を持つ値を、ファイルの末尾にまとめてある値（`slots`）で置き換える。
fn fill_slots(root: &mut Value) {
    fn visit(v: &mut Value, slots: &serde_json::Map<String, Value>) {
        match v {
            Value::Array(list) => list.iter_mut().for_each(|v| visit(v, slots)),
            Value::Object(o) => {
                let slot = o
                    .get("sid")
                    .and_then(|id| slots.get(id.as_str()?)?.get("p")?.as_object());
                if let Some(slot) = slot {
                    o.extend(slot.clone());
                } else {
                    o.values_mut().for_each(|v| visit(v, slots));
                }
            }
            _ => {}
        }
    }
    let slots = root.get_mut("slots").map(Value::take);
    if let Some(Value::Object(slots)) = slots {
        visit(root, &slots);
    }
}

/// 古い書き出し元（Bodymovin）の書き方を、今の書き方に直す。
fn upgrade(root: &mut Value) {
    let version: Vec<u64> = (root.get("v").and_then(Value::as_str))
        .map(|v| v.split('.').map_while(|n| n.parse().ok()).collect())
        .unwrap_or_default();
    let before = |v: [u64; 3]| version.len() == 3 && version[..] < v[..];
    let (bytes, closed) = (before([4, 1, 9]), before([4, 4, 18]));
    if !bytes && !closed {
        return;
    }
    /// キーフレームの値（`s`、`e`）か、静止値に `f` を掛ける。
    fn values(prop: Option<&mut Value>, f: &dyn Fn(&mut Value)) {
        let Some(k) = prop.and_then(|p| p.get_mut("k")) else {
            return;
        };
        match k.as_array_mut() {
            Some(keys) if keys.iter().any(Value::is_object) => {
                for key in keys {
                    ["s", "e"]
                        .iter()
                        .for_each(|n| key.get_mut(n).into_iter().for_each(f));
                }
            }
            _ => f(k),
        }
    }
    let to_unit = |v: &mut Value| {
        for c in v.as_array_mut().into_iter().flatten() {
            *c = (c.as_f64().unwrap_or(0.) / 255.).into();
        }
    };
    let close = |owner: &mut Value, flag: &str, path: &str| {
        let flag = owner.get(flag).cloned().unwrap_or(false.into());
        values(owner.get_mut(path), &|v| {
            let shape = match v.is_array() {
                true => v.get_mut(0),
                false => Some(v),
            };
            if let Some(Value::Object(shape)) = shape {
                shape.insert("c".into(), flag.clone());
            }
        });
    };
    fn visit(v: &mut Value, f: &dyn Fn(&mut Value)) {
        f(v);
        match v {
            Value::Array(list) => list.iter_mut().for_each(|v| visit(v, f)),
            Value::Object(o) => o.values_mut().for_each(|v| visit(v, f)),
            _ => {}
        }
    }
    visit(root, &|v| {
        let ty = v.get("ty").and_then(Value::as_str).unwrap_or("").to_owned();
        if bytes && matches!(ty.as_str(), "fl" | "st") {
            values(v.get_mut("c"), &to_unit);
        }
        if closed && ty == "sh" {
            close(v, "closed", "ks");
        }
        if closed && v.get("mode").is_some() && v.get("pt").is_some() {
            close(v, "cl", "pt");
        }
    });
}
