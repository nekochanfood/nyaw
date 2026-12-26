//! エクスプレッションの評価。After Effects のオブジェクト（層、変形、シェイプ、エフェクトなど）と、
//! 組み込みの関数を、読み込んだ JSON から引いて計算する。
//!
//! 読み込むときに数フレーム分を試しに評価し、できないものは [`Error::Unsupported`] にする。再生中に失敗したフレームは、
//! 書き出したときの値で描く。終わらない式を書いた素材でも止まるように、計算の回数と入れ子の深さには上限がある。

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use kurbo::{Affine, Rect, Shape as _};
use serde_json::Value;

use crate::Error;
use crate::doc::{Cx, Doc, Scope};
use crate::matrix::Matrix;
use crate::model::{self, Shape, ShapeProp, Transform};
use crate::render::glyph_scene;
use crate::script::{self, Expr as Syntax, Function, Statement};
use crate::text::Text;
use crate::value::{Prop, cubic_bezier, nth};

/// 1 回の評価で計算する式の数の上限。
const MOST_STEPS: u32 = 200_000;
/// ほかの値のエクスプレッションの分も含めた、入れ子の深さの上限。1 は、スタックの 220 バイトほどにあたる（合わせて 800 KB）。
const DEEPEST: u32 = 3_600;
/// 入れ子の 1 段で増える深さ。使うスタックの量を測って決めた。
const EVAL: u32 = 5;
const BLOCK: u32 = 3;
const CALL: u32 = 12;
const REFER: u32 = 22;
const MEASURE: u32 = 500;
/// 配列と文字列の長さの上限。
const LONGEST: usize = 100_000;
/// 配列を入れ子にできる深さの上限。
const NESTED: u32 = 32;
/// どこからでも呼べる関数（[`Eval::builtin`]）と、関数を持つオブジェクト。
const FUNCTIONS: &[&str] = &[
    "Math",
    "$bm_sum",
    "sum",
    "add",
    "$bm_sub",
    "sub",
    "$bm_mul",
    "mul",
    "$bm_div",
    "div",
    "$bm_mod",
    "mod",
    "$bm_neg",
    "$bm_isInstanceOfArray",
    "clamp",
    "linear",
    "ease",
    "easeIn",
    "easeOut",
    "length",
    "normalize",
    "dot",
    "cross",
    "lookAt",
    "degreesToRadians",
    "degrees_to_radians",
    "radiansToDegrees",
    "radians_to_degrees",
    "timeToFrames",
    "framesToTime",
    "posterizeTime",
    "rgbToHsl",
    "hslToRgb",
    "seedRandom",
    "random",
    "gaussRandom",
    "noise",
    "comp",
    "createPath",
    "String",
    "Number",
    "parseFloat",
    "parseInt",
    "Boolean",
    "isNaN",
];
/// 層の範囲を 1 回調べるのに使う計算の回数。
const MEASURE_STEPS: usize = 1_000;

thread_local! {
    /// 層の範囲を調べている間の、残りの計算の回数と、入れ子の深さ。調べるために読み直した層の式も、
    /// 調べ始めた式と同じ数から引く。
    static SHARED: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

type Result<T> = std::result::Result<T, String>;

/// 読んだエクスプレッション。
#[derive(Debug)]
pub(crate) struct Program(Vec<Statement>);

impl Program {
    pub(crate) fn parse(source: &str) -> std::result::Result<Self, Error> {
        script::parse(source).map(Program).map_err(unsupported)
    }
}

fn unsupported(why: String) -> Error {
    Error::Unsupported(format!("エクスプレッション（{why}）"))
}

/// 書き出したときの値。
#[derive(Clone, Debug)]
enum Base {
    Number(Arc<Prop>),
    Path(Arc<ShapeProp>),
    Text(String),
}

/// 値に付いたエクスプレッション。
#[derive(Clone, Debug)]
pub(crate) struct Expr {
    doc: Arc<Doc>,
    program: Arc<Program>,
    scope: Scope,
    base: Base,
    /// 値の JSON のアドレス。
    at: usize,
}

/// 評価している途中の値。自分自身や、互いを参照する値は、途中の値をもう一度評価せず、書き出したときの値で読む
/// （lottie-web と同じ）。
#[derive(Clone, Copy)]
struct Open<'a> {
    at: usize,
    outer: Option<&'a Open<'a>>,
}

fn address(v: &Value) -> usize {
    std::ptr::from_ref(v) as usize
}

impl Expr {
    fn new(cx: Cx, v: &Value, source: &str, base: Base) -> std::result::Result<Self, Error> {
        let expr = Expr {
            doc: cx.doc.clone(),
            program: Arc::new(Program::parse(source)?),
            scope: cx.scope,
            base,
            at: address(v),
        };
        // 使えない機能を、描く前に見つける
        let layer = cx.doc.layer(cx.scope);
        let time = |name: &str, d: f64| {
            let own = layer.and_then(|l| l.get(name)?.as_f64());
            own.or(cx.doc.json.get(name).and_then(Value::as_f64))
                .unwrap_or(d)
        };
        let (from, to) = (time("ip", 0.), time("op", 0.));
        for frame in [from, (from + to) / 2., (to - 1.).max(from)] {
            expr.check(frame).map_err(unsupported)?;
        }
        Ok(expr)
    }

    pub(crate) fn number(
        cx: Cx,
        v: &Value,
        source: &str,
        base: Prop,
    ) -> std::result::Result<Self, Error> {
        Self::new(cx, v, source, Base::Number(Arc::new(base)))
    }

    pub(crate) fn path(
        cx: Cx,
        v: &Value,
        source: &str,
        base: ShapeProp,
    ) -> std::result::Result<Self, Error> {
        Self::new(cx, v, source, Base::Path(Arc::new(base)))
    }

    pub(crate) fn text(
        cx: Cx,
        v: &Value,
        source: &str,
        base: String,
    ) -> std::result::Result<Self, Error> {
        Self::new(cx, v, source, Base::Text(base))
    }

    /// `frame` で評価する。
    fn run<T>(
        &self,
        frame: f64,
        read: impl for<'a> FnOnce(Machine<'a>, &'a Program) -> Result<T>,
    ) -> Result<T> {
        let shared = SHARED.get();
        let (left, depth) = shared.unwrap_or((MOST_STEPS, 0));
        let steps = Cell::new(left);
        let open = Open {
            at: self.at,
            outer: None,
        };
        let mut machine = Machine::new(&self.doc, self.scope, frame, &self.base, &steps, open);
        machine.depth = depth;
        let out = read(machine, &self.program);
        if shared.is_some() {
            SHARED.set(Some((steps.get(), depth)));
        }
        out
    }

    fn check(&self, frame: f64) -> Result<()> {
        match &self.base {
            Base::Number(_) => self.run(frame, |m, p| m.numbers(p)).map(drop),
            Base::Path(_) => self.run(frame, |m, p| m.shape(p)).map(drop),
            Base::Text(_) => self.run(frame, |m, p| m.string(p)).map(drop),
        }
    }

    pub(crate) fn numbers(&self, frame: f64) -> Vec<f64> {
        (self.run(frame, |m, p| m.numbers(p))).unwrap_or_else(|_| match &self.base {
            Base::Number(base) => base.at(frame),
            _ => Vec::new(),
        })
    }

    pub(crate) fn shape(&self, frame: f64) -> Shape {
        (self.run(frame, |m, p| m.shape(p))).unwrap_or_else(|_| match &self.base {
            Base::Path(base) => base.at(frame),
            _ => Shape::default(),
        })
    }

    pub(crate) fn string(&self, frame: f64) -> String {
        (self.run(frame, |m, p| m.string(p))).unwrap_or_else(|_| match &self.base {
            Base::Text(base) => base.clone(),
            _ => String::new(),
        })
    }
}

/// 時間で変わる値への参照。`json` がなければ、エクスプレッションの付いた値そのもの。
#[derive(Clone, Copy, Debug)]
struct Property<'a> {
    json: Option<&'a Value>,
    scope: Scope,
}

/// JSON の中の物の種類。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Transform,
    /// シェイプの項目の並び。
    Items,
    Item,
    Effects,
    Effect,
    Masks,
    Mask,
    Text,
}

/// 計算の途中の値。
#[derive(Clone, Debug)]
enum Val<'a> {
    Undefined,
    Number(f64),
    Bool(bool),
    Text(String),
    List(Vec<Val<'a>>),
    Dict(Vec<(String, Val<'a>)>),
    Function(&'a Function),
    /// 組み込みの関数。2 つ目は、ドットの前にあった値。
    Builtin(String, Box<Val<'a>>),
    Comp(Option<usize>),
    Layer(Scope),
    Object(Kind, Scope, &'a Value),
    Property(Property<'a>),
    Path(Property<'a>),
    Shape(Shape),
}

fn list<'a>(v: impl IntoIterator<Item = f64>) -> Val<'a> {
    Val::List(v.into_iter().map(Val::Number).collect())
}

/// 値の大きさ（数 1 つを 1 とする）。
fn weight(v: &Val, deep: u32) -> Result<usize> {
    let inner: &mut dyn Iterator<Item = &Val> = match v {
        Val::List(list) => &mut list.iter(),
        Val::Dict(dict) => &mut dict.iter().map(|(_, v)| v),
        Val::Builtin(_, on) => &mut std::iter::once(&**on),
        Val::Text(t) if t.len() > LONGEST => return Err("文字列が長すぎる".into()),
        Val::Text(t) => return Ok(1 + t.len() / 32),
        Val::Shape(shape) => return Ok(1 + shape.v.len() * 3),
        _ => return Ok(1),
    };
    if deep == 0 {
        return Err("配列の入れ子が深すぎる".into());
    }
    let mut sum = 1;
    for v in inner {
        sum += weight(v, deep - 1)?;
        if sum > LONGEST {
            return Err("配列が長すぎる".into());
        }
    }
    Ok(sum)
}

/// 配列の `at` 番目。なければ `undefined`。
fn element<'a>(list: &[Val<'a>], at: f64) -> Val<'a> {
    let found = (at >= 0. && at.fract() == 0.).then(|| list.get(at as usize));
    found.flatten().cloned().unwrap_or(Val::Undefined)
}

/// 1 つの数なら数、組なら配列にする。
fn tuple<'a>(v: Vec<f64>) -> Val<'a> {
    match v[..] {
        [one] => Val::Number(one),
        _ => list(v),
    }
}

/// 文を実行した後の進み方。
enum Flow<'a> {
    Next,
    Break,
    Continue,
    Return(Val<'a>),
}

struct Machine<'a> {
    doc: &'a Arc<Doc>,
    scope: Scope,
    frame: f64,
    base: &'a Base,
    /// 変数。最後が、実行中の関数のもの。
    vars: Vec<HashMap<String, Val<'a>>>,
    /// 最後に計算した文の値。
    last: Val<'a>,
    steps: &'a Cell<u32>,
    depth: u32,
    open: Open<'a>,
    /// 乱数の種と、引いた回数。
    seed: u64,
    drawn: u64,
    /// 乱数の列を、時刻によって変えない。
    still: bool,
}

impl<'a> Machine<'a> {
    fn new(
        doc: &'a Arc<Doc>,
        scope: Scope,
        frame: f64,
        base: &'a Base,
        steps: &'a Cell<u32>,
        open: Open<'a>,
    ) -> Self {
        Machine {
            doc,
            scope,
            frame,
            base,
            vars: vec![HashMap::new()],
            last: Val::Undefined,
            steps,
            depth: 0,
            open,
            seed: scramble(doc.order(open.at)),
            drawn: 0,
            still: false,
        }
    }

    /// 最後まで実行した値。Bodymovin は、結果を `$bm_rt` に入れる。
    fn run(&mut self, program: &'a Program) -> Result<Val<'a>> {
        if let Flow::Return(v) = self.block(&program.0)? {
            return Ok(v);
        }
        let result = self.vars[0].remove("$bm_rt");
        Ok(result.unwrap_or_else(|| std::mem::replace(&mut self.last, Val::Undefined)))
    }

    fn numbers(mut self, program: &'a Program) -> Result<Vec<f64>> {
        let out = self.run(program)?;
        let mut out = self.vector(&out)?;
        if out.iter().any(|v| !v.is_finite()) {
            return Err("数にならない結果".into());
        }
        // 成分の足りない結果は、書き出したときの値で補う
        if let Base::Number(base) = self.base {
            let base = base.at(self.frame);
            out.extend(base.iter().skip(out.len()));
        }
        Ok(out)
    }

    fn shape(mut self, program: &'a Program) -> Result<Shape> {
        match self.run(program)? {
            Val::Shape(shape) => Ok(shape),
            Val::Path(path) => self.shape_of(path, self.frame),
            _ => Err("パスにならない結果".into()),
        }
    }

    fn string(mut self, program: &'a Program) -> Result<String> {
        let out = self.run(program)?;
        self.text(&out)
    }

    fn time(&self) -> f64 {
        self.frame / self.doc.frame_rate
    }

    // ---- 値の変換

    /// 参照を、今の値にする。
    fn plain(&self, v: Val<'a>) -> Result<Val<'a>> {
        Ok(match v {
            Val::Property(p) => tuple(self.value_of(p, self.frame)?),
            Val::Object(Kind::Text, _, json) => Val::Text(self.source_text(json)),
            other => other,
        })
    }

    fn number(&self, v: &Val<'a>) -> Result<f64> {
        Ok(match v {
            Val::Number(n) => *n,
            Val::Bool(b) => f64::from(*b),
            Val::Text(t) => whole_number(t),
            Val::Undefined => f64::NAN,
            Val::List(list) => match list.first() {
                Some(first) => self.number(first)?,
                None => 0.,
            },
            Val::Property(p) => nth(&self.value_of(*p, self.frame)?, 0, f64::NAN),
            _ => return Err("数でない値の計算".into()),
        })
    }

    fn vector(&self, v: &Val<'a>) -> Result<Vec<f64>> {
        match v {
            Val::List(list) => list.iter().map(|v| self.number(v)).collect(),
            Val::Property(p) => self.value_of(*p, self.frame),
            other => Ok(vec![self.number(other)?]),
        }
    }

    fn text(&self, v: &Val<'a>) -> Result<String> {
        Ok(match self.plain(v.clone())? {
            Val::Text(t) => t,
            Val::Number(n) => number_text(n),
            Val::Bool(b) => b.to_string(),
            Val::Undefined => "undefined".into(),
            Val::List(list) => self.joined(&list, ",")?,
            _ => return Err("文字列にならない値".into()),
        })
    }

    /// 成分をつないだ文字列。値のない成分は、空にする。
    fn joined(&self, list: &[Val<'a>], by: &str) -> Result<String> {
        if by.len().saturating_mul(list.len()) > LONGEST {
            return Err("文字列が長すぎる".into());
        }
        let parts = list.iter().map(|v| match v {
            Val::Undefined => Ok(String::new()),
            v => self.text(v),
        });
        Ok(parts.collect::<Result<Vec<_>>>()?.join(by))
    }

    fn truth(&self, v: &Val<'a>) -> Result<bool> {
        Ok(match v {
            Val::Undefined => false,
            Val::Bool(b) => *b,
            Val::Number(n) => *n != 0. && !n.is_nan(),
            Val::Text(t) => !t.is_empty(),
            Val::Property(_) => {
                let plain = self.plain(v.clone())?;
                self.truth(&plain)?
            }
            _ => true,
        })
    }

    // ---- 値の参照

    fn raw(&self, p: Property<'a>) -> Result<Arc<Prop>> {
        match (p.json, self.base) {
            (Some(json), _) => self.doc.prop(json).map_err(|e| e.to_string()),
            (None, Base::Number(base)) => Ok(base.clone()),
            _ => Err("数でない値の参照".into()),
        }
    }

    /// `frame` での値。ほかの値なら、そのエクスプレッションも評価する。
    fn value_of(&self, p: Property<'a>, frame: f64) -> Result<Vec<f64>> {
        let raw = self.raw(p)?;
        let Some((json, program)) = self.program(p) else {
            return Ok(raw.at(frame));
        };
        let base = Base::Number(raw);
        let program = program.map_err(|e| e.to_string())?;
        self.nested(json, p.scope, frame, &base)?.numbers(&program)
    }

    fn shape_of(&self, p: Property<'a>, frame: f64) -> Result<Shape> {
        let raw = self.raw_path(p)?;
        let Some((json, program)) = self.program(p) else {
            return Ok(raw.at(frame));
        };
        let base = Base::Path(raw);
        let program = program.map_err(|e| e.to_string())?;
        self.nested(json, p.scope, frame, &base)?.shape(&program)
    }

    fn raw_path(&self, p: Property<'a>) -> Result<Arc<ShapeProp>> {
        match (p.json, self.base) {
            (Some(json), _) => self.doc.path(json).map_err(|e| e.to_string()),
            (None, Base::Path(base)) => Ok(base.clone()),
            _ => Err("パスでない値の参照".into()),
        }
    }

    /// 参照する値に付いたエクスプレッション。評価している途中の値なら `None`。
    fn program(
        &self,
        p: Property<'a>,
    ) -> Option<(&'a Value, std::result::Result<Arc<Program>, Error>)> {
        let json = p.json?;
        let mut open = Some(&self.open);
        while let Some(one) = open {
            if one.at == address(json) {
                return None;
            }
            open = one.outer;
        }
        Some((json, self.doc.program(json)?))
    }

    /// ほかの値のエクスプレッションを評価する機械。計算の回数と深さは、呼んだ側と合わせて数える。
    fn nested<'b>(
        &'b self,
        json: &Value,
        scope: Scope,
        frame: f64,
        base: &'b Base,
    ) -> Result<Machine<'b>> {
        let depth = self.deeper(REFER)?;
        let open = Open {
            at: address(json),
            outer: Some(&self.open),
        };
        let mut machine = Machine::new(self.doc, scope, frame, base, self.steps, open);
        machine.depth = depth;
        Ok(machine)
    }

    /// 今より `by` だけ深くしたときの深さ。
    fn deeper(&self, by: u32) -> Result<u32> {
        let depth = self.depth + by;
        match depth > DEEPEST {
            true => Err("入れ子が深すぎる".into()),
            false => Ok(depth),
        }
    }

    fn source_text(&self, json: &Value) -> String {
        let keys = json["d"]["k"].as_array();
        let at = |k: &&Value| k["t"].as_f64().unwrap_or(0.) <= self.frame;
        let key = keys.and_then(|keys| keys.iter().take_while(at).last().or(keys.first()));
        let text = key.and_then(|k| k["s"]["t"].as_str());
        text.unwrap_or_default().to_owned()
    }

    fn layer(&self, scope: Scope) -> Result<&'a Value> {
        self.doc
            .layer(scope)
            .ok_or_else(|| "層の参照が正しくない".into())
    }

    /// 合成 `comp` の、名前か番号が `which` の層。
    fn find_layer(&self, comp: Option<usize>, which: &Val<'a>) -> Result<Val<'a>> {
        let layers = self.doc.layers(comp);
        let found = match which {
            Val::Layer(scope) => Some(scope.layer),
            Val::Text(name) => layers
                .iter()
                .position(|l| l["nm"].as_str() == Some(name.as_str())),
            other => {
                let ind = self.number(other)?;
                layers.iter().position(|l| l["ind"].as_f64() == Some(ind))
            }
        };
        let layer = found.ok_or("参照する層がない")?;
        Ok(Val::Layer(Scope { comp, layer }))
    }

    // ---- 実行

    fn step(&self) -> Result<()> {
        self.pay(1)
    }

    /// 計算の回数を `cost` だけ使う。
    fn pay(&self, cost: usize) -> Result<()> {
        let left = self.steps.get() as usize;
        self.steps.set(left.saturating_sub(cost) as u32);
        match left < cost {
            true => Err("計算が長すぎる".into()),
            false => Ok(()),
        }
    }

    fn block(&mut self, body: &'a [Statement]) -> Result<Flow<'a>> {
        let depth = self.depth;
        self.depth = self.deeper(BLOCK)?;
        let mut flow = Ok(Flow::Next);
        for statement in body {
            flow = self.statement(statement);
            if !matches!(flow, Ok(Flow::Next)) {
                break;
            }
        }
        self.depth = depth;
        flow
    }

    fn statement(&mut self, statement: &'a Statement) -> Result<Flow<'a>> {
        self.step()?;
        match statement {
            Statement::Expr(e) => self.last = self.eval(e)?,
            Statement::Declare(list) => {
                for (name, value) in list {
                    let value = match value {
                        Some(e) => self.eval(e)?,
                        // 値のない宣言は、もうある変数を消さない
                        None => match self.top().get(name) {
                            Some(_) => continue,
                            None => Val::Undefined,
                        },
                    };
                    self.top().insert(name.clone(), value);
                }
            }
            Statement::Function(name, f) => {
                self.top().insert(name.clone(), Val::Function(f));
            }
            Statement::If(test, then, other) => {
                let test = self.eval(test)?;
                return match self.truth(&test)? {
                    true => self.block(then),
                    false => self.block(other),
                };
            }
            Statement::Loop {
                test,
                step,
                body,
                after,
            } => {
                let mut first = *after;
                loop {
                    self.step()?;
                    if let Some(test) = test.as_ref().filter(|_| !std::mem::take(&mut first)) {
                        let test = self.eval(test)?;
                        if !self.truth(&test)? {
                            break;
                        }
                    }
                    match self.block(body)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        done => return Ok(done),
                    }
                    if let Some(step) = step {
                        self.eval(step)?;
                    }
                }
            }
            Statement::Block(body) => return self.block(body),
            Statement::Try(body, other) => {
                // 途中で失敗した関数の変数を残さない
                let frames = self.vars.len();
                match self.block(body) {
                    Ok(flow) => return Ok(flow),
                    Err(e) if self.steps.get() == 0 => return Err(e),
                    Err(_) => {
                        self.vars.truncate(frames);
                        return self.block(other);
                    }
                }
            }
            Statement::Return(value) => {
                let value = match value {
                    Some(e) => self.eval(e)?,
                    None => Val::Undefined,
                };
                return Ok(Flow::Return(value));
            }
            Statement::Break => return Ok(Flow::Break),
            Statement::Continue => return Ok(Flow::Continue),
        }
        Ok(Flow::Next)
    }

    fn top(&mut self) -> &mut HashMap<String, Val<'a>> {
        if self.vars.is_empty() {
            self.vars.push(HashMap::new());
        }
        let last = self.vars.len() - 1;
        &mut self.vars[last]
    }

    fn eval(&mut self, e: &'a Syntax) -> Result<Val<'a>> {
        self.step()?;
        let depth = self.depth;
        self.depth = self.deeper(EVAL)?;
        let out = self.eval_inner(e);
        self.depth = depth;
        // 大きな値を作るか写すのにかかる分も、計算の回数に数える
        let out = out?;
        self.pay(weight(&out, NESTED)? / 16)?;
        Ok(out)
    }

    fn eval_inner(&mut self, e: &'a Syntax) -> Result<Val<'a>> {
        Ok(match e {
            Syntax::Number(n) => Val::Number(*n),
            Syntax::Text(t) => Val::Text(t.clone()),
            Syntax::Function(f) => Val::Function(f),
            Syntax::Name(name) => self.name(name)?,
            Syntax::List(items) => {
                let items: Result<Vec<_>> = items
                    .iter()
                    .map(|e| {
                        let v = self.eval(e)?;
                        self.plain(v)
                    })
                    .collect();
                Val::List(items?)
            }
            Syntax::Dict(items) => {
                let items: Result<Vec<_>> = items
                    .iter()
                    .map(|(k, e)| Ok((k.clone(), self.eval(e)?)))
                    .collect();
                Val::Dict(items?)
            }
            Syntax::Unary(mark, e) => {
                let v = match (self.eval(e), &**e) {
                    // 宣言していない名前も、`typeof` では読める
                    (Err(_), Syntax::Name(_)) if *mark == "typeof" => Val::Undefined,
                    (v, _) => v?,
                };
                let v = self.plain(v)?;
                match *mark {
                    "!" => Val::Bool(!self.truth(&v)?),
                    "+" => Val::Number(self.number(&v)?),
                    "typeof" => Val::Text(
                        match v {
                            Val::Undefined => "undefined",
                            Val::Number(_) => "number",
                            Val::Bool(_) => "boolean",
                            Val::Text(_) => "string",
                            Val::Function(_) | Val::Builtin(..) => "function",
                            _ => "object",
                        }
                        .into(),
                    ),
                    _ => self.scaled(&v, -1.)?,
                }
            }
            Syntax::Binary(mark, a, b) => {
                let a = self.eval(a)?;
                match *mark {
                    "&&" if !self.truth(&a)? => a,
                    "||" if self.truth(&a)? => a,
                    "&&" | "||" | "," => self.eval(b)?,
                    _ => {
                        let b = self.eval(b)?;
                        self.binary(mark, a, b)?
                    }
                }
            }
            Syntax::Choose(test, yes, no) => {
                let test = self.eval(test)?;
                let e = if self.truth(&test)? { yes } else { no };
                self.eval(e)?
            }
            // 変数の配列は、全体を写さずに、長さや成分だけを読む
            Syntax::Member(of, name) if name == "length" && self.holds_list(of) => {
                self.list_of(of, |list| Val::Number(list.len() as f64))?
            }
            Syntax::Index(of, at) if self.holds_list(of) => {
                let at = self.eval(at)?;
                let at = self.number(&at)?;
                self.list_of(of, |list| element(list, at))?
            }
            Syntax::Member(of, name) => {
                let of = self.eval(of)?;
                self.member(of, name)?
            }
            Syntax::Index(of, at) => {
                let (of, at) = (self.eval(of)?, self.eval(at)?);
                self.index(of, at)?
            }
            Syntax::Call(of, args) => {
                // 変数の配列への追加は、その変数を書き換える
                if let Syntax::Member(target, method) = &**of
                    && let (Syntax::Name(name), "push") = (&**target, method.as_str())
                {
                    let mut items = self.args(args)?;
                    let Some(Val::List(list)) = self.find(name) else {
                        return Err("配列でないものへの追加".into());
                    };
                    list.append(&mut items);
                    let len = list.len();
                    if len > LONGEST {
                        return Err("配列が長すぎる".into());
                    }
                    return Ok(Val::Number(len as f64));
                }
                let of = self.eval(of)?;
                let args = self.args(args)?;
                self.call(of, args)?
            }
            Syntax::Assign(target, how, value) => {
                let mut value = self.eval(value)?;
                if let Some(mark) = how {
                    let old = self.eval(target)?;
                    value = self.binary(mark, old, value)?;
                }
                self.assign(target, value.clone())?;
                value
            }
            Syntax::Step(target, by, before) => {
                let old = self.eval(target)?;
                let old = self.number(&old)?;
                self.assign(target, Val::Number(old + by))?;
                Val::Number(if *before { old } else { old + by })
            }
        })
    }

    fn args(&mut self, args: &'a [Syntax]) -> Result<Vec<Val<'a>>> {
        args.iter().map(|e| self.eval(e)).collect()
    }

    /// 配列の入った変数の名前か。
    fn holds_list(&mut self, e: &Syntax) -> bool {
        self.list_of(e, |_| ()).is_ok()
    }

    /// 配列の入った変数 `e` から読む。
    fn list_of<T>(&mut self, e: &Syntax, read: impl FnOnce(&[Val<'a>]) -> T) -> Result<T> {
        let found = match e {
            Syntax::Name(name) => self.find(name),
            _ => None,
        };
        match found {
            Some(Val::List(list)) => Ok(read(list)),
            _ => Err("配列でない値".into()),
        }
    }

    /// 変数。関数の中からは、外の変数も見える。
    fn find(&mut self, name: &str) -> Option<&mut Val<'a>> {
        let last = self.vars.len() - 1;
        let at = if self.vars[last].contains_key(name) {
            last
        } else {
            0
        };
        self.vars[at].get_mut(name)
    }

    fn assign(&mut self, target: &'a Syntax, value: Val<'a>) -> Result<()> {
        match target {
            Syntax::Name(name) => {
                match self.find(name) {
                    Some(slot) => *slot = value,
                    None => {
                        self.vars[0].insert(name.clone(), value);
                    }
                }
                Ok(())
            }
            Syntax::Index(of, at) => {
                let Syntax::Name(name) = &**of else {
                    return Err("入れ子の配列への代入".into());
                };
                let at = self.eval(at)?;
                let at = self.number(&at)?;
                let value = self.plain(value)?;
                // 値を写した変数への代入では、まず写しを配列にする
                if let Some(Val::Property(p)) = self.find(name).cloned() {
                    let copy = list(self.value_of(p, self.frame)?);
                    self.find(name).into_iter().for_each(|v| *v = copy.clone());
                }
                let Some(Val::List(list)) = self.find(name) else {
                    return Err("配列でないものへの代入".into());
                };
                if !(0. ..LONGEST as f64).contains(&at) {
                    return Err("配列の外への代入".into());
                }
                let at = at as usize;
                let grown = (at + 1).saturating_sub(list.len());
                if grown > 0 {
                    list.resize(at + 1, Val::Undefined);
                }
                list[at] = value;
                self.pay(grown / 16)
            }
            Syntax::Member(of, key) => {
                let Syntax::Name(name) = &**of else {
                    return Err("入れ子のオブジェクトへの代入".into());
                };
                let Some(Val::Dict(dict)) = self.find(name) else {
                    return Err("オブジェクトでないものへの代入".into());
                };
                match dict.iter_mut().find(|(k, _)| k == key) {
                    Some((_, slot)) => *slot = value,
                    None => dict.push((key.clone(), value)),
                }
                Ok(())
            }
            _ => Err("代入できない式".into()),
        }
    }

    // ---- 計算

    fn scaled(&self, v: &Val<'a>, by: f64) -> Result<Val<'a>> {
        Ok(match v {
            Val::List(_) => list(self.vector(v)?.into_iter().map(|v| v * by)),
            other => Val::Number(self.number(other)? * by),
        })
    }

    fn binary(&self, mark: &str, a: Val<'a>, b: Val<'a>) -> Result<Val<'a>> {
        let (a, b) = (self.plain(a)?, self.plain(b)?);
        let (many_a, many_b) = (matches!(a, Val::List(_)), matches!(b, Val::List(_)));
        Ok(match mark {
            "+" if matches!(a, Val::Text(_)) || matches!(b, Val::Text(_)) => {
                let text = self.text(&a)? + &self.text(&b)?;
                if text.len() > LONGEST {
                    return Err("文字列が長すぎる".into());
                }
                Val::Text(text)
            }
            "+" | "-" if many_a || many_b => {
                let sign = if mark == "+" { 1. } else { -1. };
                let (x, y) = (self.vector(&a)?, self.vector(&b)?);
                let len = x.len().max(y.len());
                // 数と配列の足し算は、最初の成分にだけ足す
                list((0..len).map(|k| nth(&x, k, 0.) + sign * nth(&y, k, 0.)))
            }
            "*" if many_a => self.scaled(&a, self.number(&b)?)?,
            "*" if many_b => self.scaled(&b, self.number(&a)?)?,
            "/" if many_a => self.scaled(&a, 1. / self.number(&b)?)?,
            "===" | "!==" => Val::Bool(self.identical(&a, &b)? == (mark == "===")),
            "==" | "!=" => Val::Bool(self.same(&a, &b)? == (mark == "==")),
            _ => {
                if let (Val::Text(x), Val::Text(y)) = (&a, &b) {
                    match mark {
                        "<" => return Ok(Val::Bool(x < y)),
                        ">" => return Ok(Val::Bool(x > y)),
                        _ => {}
                    }
                }
                let (x, y) = (self.number(&a)?, self.number(&b)?);
                match mark {
                    "+" => Val::Number(x + y),
                    "-" => Val::Number(x - y),
                    "*" => Val::Number(x * y),
                    "/" => Val::Number(x / y),
                    "%" => Val::Number(x % y),
                    "**" => Val::Number(x.powf(y)),
                    "<" => Val::Bool(x < y),
                    ">" => Val::Bool(x > y),
                    "<=" => Val::Bool(x <= y),
                    ">=" => Val::Bool(x >= y),
                    _ => return Err(format!("計算 {mark}")),
                }
            }
        })
    }

    /// 種類も値も等しい。種類の違う値は、数にすると同じでも等しくない。
    fn identical(&self, a: &Val<'a>, b: &Val<'a>) -> Result<bool> {
        let alike = std::mem::discriminant(a) == std::mem::discriminant(b);
        Ok(alike && self.same(a, b)?)
    }

    fn same(&self, a: &Val<'a>, b: &Val<'a>) -> Result<bool> {
        Ok(match (a, b) {
            (Val::Undefined, Val::Undefined) => true,
            (Val::Undefined, _) | (_, Val::Undefined) => false,
            (Val::Text(a), Val::Text(b)) => a == b,
            (Val::Layer(a), Val::Layer(b)) => a == b,
            (Val::List(_), Val::List(_)) => self.vector(a)? == self.vector(b)?,
            _ => self.number(a)? == self.number(b)?,
        })
    }

    // ---- 名前と、その中身

    fn own(&self) -> Val<'a> {
        let own = Property {
            json: None,
            scope: self.scope,
        };
        match self.base {
            Base::Number(_) => Val::Property(own),
            Base::Path(_) => Val::Path(own),
            Base::Text(text) => Val::Text(text.clone()),
        }
    }

    fn name(&mut self, name: &str) -> Result<Val<'a>> {
        if let Some(found) = self.find(name) {
            return Ok(found.clone());
        }
        Ok(match name {
            "undefined" | "null" => Val::Undefined,
            "true" => Val::Bool(true),
            "false" => Val::Bool(false),
            "Infinity" => Val::Number(f64::INFINITY),
            "NaN" => Val::Number(f64::NAN),
            "time" => Val::Number(self.time()),
            "value" => {
                let own = self.own();
                self.plain(own)?
            }
            "thisProperty" => self.own(),
            "thisLayer" => Val::Layer(self.scope),
            "thisComp" => Val::Comp(self.scope.comp),
            "$bm_transform" => self.member(Val::Layer(self.scope), "transform")?,
            // 値そのものの項目
            "velocity" | "speed" | "numKeys" | "loopIn" | "loopOut" | "loopInDuration"
            | "loopOutDuration" | "loop_in" | "loop_out" | "wiggle" | "smooth" | "valueAtTime"
            | "velocityAtTime" | "speedAtTime" | "key" | "nearestKey" | "temporalWiggle" => {
                let own = self.own();
                self.member(own, name)?
            }
            // 層の項目
            "transform" | "content" | "effect" | "mask" | "text" | "anchorPoint" | "position"
            | "scale" | "rotation" | "opacity" | "index" | "name" | "width" | "height"
            | "inPoint" | "outPoint" | "startTime" | "parent" | "hasParent" | "active"
            | "enabled" | "toComp" | "fromComp" | "toWorld" | "fromWorld" | "fromCompToSurface"
            | "sourceRectAtTime" => self.member(Val::Layer(self.scope), name)?,
            _ if FUNCTIONS.contains(&name) => {
                Val::Builtin(name.to_owned(), Box::new(Val::Undefined))
            }
            // JavaScript と同じく、宣言していない名前を読むと失敗する（`try` で受けられる）
            _ => return Err(format!("名前 {name}")),
        })
    }

    /// `of` の、名前 `name` の中身。
    fn member(&mut self, of: Val<'a>, name: &str) -> Result<Val<'a>> {
        let missing = || Err(format!("項目 {name}"));
        let method = |of: Val<'a>| Ok(Val::Builtin(name.to_owned(), Box::new(of)));
        match of {
            Val::Dict(dict) => {
                let found = dict.into_iter().find(|(k, _)| k == name);
                Ok(found.map_or(Val::Undefined, |(_, v)| v))
            }
            Val::Builtin(math, _) if math == "Math" => Ok(match name {
                "PI" => Val::Number(std::f64::consts::PI),
                "E" => Val::Number(std::f64::consts::E),
                "SQRT2" => Val::Number(std::f64::consts::SQRT_2),
                "LN2" => Val::Number(std::f64::consts::LN_2),
                "LN10" => Val::Number(std::f64::consts::LN_10),
                _ => Val::Builtin(format!("Math.{name}"), Box::new(Val::Undefined)),
            }),
            Val::Comp(comp) => {
                let json = self.doc.comp(comp).ok_or("合成の参照が正しくない")?;
                // 素材に大きさなどがなければ、合成の全体のものを使う
                let num = |key: &str| {
                    let own = json[key].as_f64();
                    own.or(self.doc.json[key].as_f64()).unwrap_or(0.)
                };
                Ok(match name {
                    "layer" => return method(Val::Comp(comp)),
                    "width" => Val::Number(num("w")),
                    "height" => Val::Number(num("h")),
                    "duration" => Val::Number((num("op") - num("ip")) / self.doc.frame_rate),
                    "frameDuration" => Val::Number(1. / self.doc.frame_rate),
                    "displayStartTime" => Val::Number(0.),
                    "numLayers" => Val::Number(self.doc.layers(comp).len() as f64),
                    "pixelAspect" => Val::Number(1.),
                    "name" => Val::Text(json["nm"].as_str().unwrap_or_default().to_owned()),
                    _ => return missing(),
                })
            }
            Val::Layer(scope) => self.layer_member(scope, name),
            Val::Object(kind, scope, json) => self.object_member(kind, scope, json, name),
            Val::Property(p) => match name {
                "value" => Ok(tuple(self.value_of(p, self.frame)?)),
                "velocity" => Ok(tuple(self.velocity(p, self.frame)?)),
                "speed" => Ok(Val::Number(norm(&self.velocity(p, self.frame)?))),
                "numKeys" => Ok(Val::Number(self.raw(p)?.keys().len() as f64)),
                "length" => Ok(Val::Number(self.value_of(p, self.frame)?.len() as f64)),
                _ => method(of),
            },
            Val::Path(p) => match name {
                "path" | "value" => Ok(Val::Path(p)),
                "numKeys" => Ok(Val::Number(self.key_times(&of)?.len() as f64)),
                _ => method(of),
            },
            Val::List(ref list) if name == "length" => Ok(Val::Number(list.len() as f64)),
            Val::Text(ref t) if name == "length" => {
                Ok(Val::Number(t.encode_utf16().count() as f64))
            }
            // `sourceText.value` は、文字列そのもの
            Val::Text(_) if name == "value" => Ok(of),
            Val::Undefined => Err(format!("ない値の項目 {name}")),
            other => method(other),
        }
    }

    fn layer_member(&mut self, scope: Scope, name: &str) -> Result<Val<'a>> {
        let json = self.layer(scope)?;
        let object = |kind: Kind, key: &str| match json.get(key) {
            Some(found) => Ok(Val::Object(kind, scope, found)),
            None => Err(format!("層に {name} がない")),
        };
        let seconds =
            |key: &str| Val::Number(json[key].as_f64().unwrap_or(0.) / self.doc.frame_rate);
        let size = |own: &str, solid: &str| {
            let size = json[solid].as_f64().or(json[own].as_f64()).or_else(|| {
                let assets = self.doc.json["assets"].as_array()?;
                let id = json["refId"].as_str()?;
                let asset = assets.iter().find(|a| a["id"].as_str() == Some(id))?;
                asset[own].as_f64()
            });
            Val::Number(size.unwrap_or(0.))
        };
        Ok(match name {
            "transform" | "ADBE Transform Group" | "Transform" => object(Kind::Transform, "ks")?,
            "content" | "Contents" | "ADBE Root Vectors Group" => object(Kind::Items, "shapes")?,
            "effect" | "Effects" | "ADBE Effect Parade" => object(Kind::Effects, "ef")?,
            "mask" | "Masks" | "ADBE Mask Parade" => object(Kind::Masks, "masksProperties")?,
            "text" | "Text" | "ADBE Text Properties" => object(Kind::Text, "t")?,
            "anchorPoint" | "position" | "scale" | "rotation" | "opacity" | "orientation"
            | "xRotation" | "yRotation" | "zRotation" => {
                let transform = object(Kind::Transform, "ks")?;
                self.member(transform, name)?
            }
            "timeRemap" => match json.get("tm") {
                Some(_) => self.property(scope, json, "tm")?,
                None => return Err("層に timeRemap がない".into()),
            },
            "index" => Val::Number(json["ind"].as_f64().unwrap_or(scope.layer as f64 + 1.)),
            "name" => Val::Text(json["nm"].as_str().unwrap_or_default().to_owned()),
            "width" => size("w", "sw"),
            "height" => size("h", "sh"),
            "inPoint" => seconds("ip"),
            "outPoint" => seconds("op"),
            "startTime" => seconds("st"),
            "active" => {
                let within = |key: &str, d: f64| json[key].as_f64().unwrap_or(d);
                let on = (within("ip", f64::MIN)..within("op", f64::MAX)).contains(&self.frame);
                Val::Bool(on && json["hd"].as_bool() != Some(true))
            }
            "enabled" => Val::Bool(json["hd"].as_bool() != Some(true)),
            "hasParent" => Val::Bool(json.get("parent").is_some()),
            "parent" => match json["parent"].as_f64() {
                Some(ind) => self.find_layer(scope.comp, &Val::Number(ind))?,
                None => Val::Undefined,
            },
            "source" => match json["refId"].as_str() {
                Some(id) => {
                    let assets = self.doc.json["assets"].as_array();
                    let mut assets = assets.map_or(&[][..], Vec::as_slice).iter();
                    let at = assets.position(|a| a["id"].as_str() == Some(id));
                    Val::Comp(Some(at.ok_or("参照する合成がない")?))
                }
                None => return Err("層に source がない".into()),
            },
            _ => Val::Builtin(name.to_owned(), Box::new(Val::Layer(scope))),
        })
    }

    /// JSON `of` の値 `key`。
    fn property(&self, scope: Scope, of: &'a Value, key: &str) -> Result<Val<'a>> {
        let json = of.get(key).ok_or_else(|| format!("値 {key} がない"))?;
        Ok(Val::Property(Property {
            json: Some(json),
            scope,
        }))
    }

    fn object_member(
        &mut self,
        kind: Kind,
        scope: Scope,
        json: &'a Value,
        name: &str,
    ) -> Result<Val<'a>> {
        // 「ADBE Vector Rect Size」のような内部の名前も、最後の語で見分ける
        let short: String = (name.replace("ADBE", "").replace("Vector", ""))
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        let ty = json["ty"].as_str().unwrap_or_default();
        if name == "name" {
            let own = json["nm"].as_str().unwrap_or_default();
            return Ok(Val::Text(own.to_owned()));
        }
        let key = match kind {
            Kind::Transform => {
                let split = json["p"]["s"].as_bool() == Some(true);
                match short.as_str() {
                    "xposition" | "position0" if split => {
                        return self.property(scope, &json["p"], "x");
                    }
                    "yposition" | "position1" if split => {
                        return self.property(scope, &json["p"], "y");
                    }
                    "zposition" | "position2" if split => {
                        return self.property(scope, &json["p"], "z");
                    }
                    "position" if split => {
                        let axes: Result<Vec<f64>> = (["x", "y", "z"].iter())
                            .filter(|axis| json["p"].get(axis).is_some())
                            .map(|axis| {
                                let v = self.property(scope, &json["p"], axis)?;
                                self.number(&v)
                            })
                            .collect();
                        return Ok(list(axes?));
                    }
                    "xposition" | "yposition" | "zposition" => {
                        let all = self.property(scope, json, "p")?;
                        let at = ["xposition", "yposition"].iter().position(|n| *n == short);
                        return self.index(all, Val::Number(at.unwrap_or(2) as f64));
                    }
                    "anchorpoint" | "anchor" => "a",
                    "position" => "p",
                    "scale" => "s",
                    // 3 次元の層では、z の回転が別の名前になる
                    "rotation" | "zrotation" | "rotationz" | "rotatez"
                        if json.get("rz").is_some() =>
                    {
                        "rz"
                    }
                    "rotation" | "zrotation" | "rotationz" | "rotatez" => "r",
                    "xrotation" | "rotationx" | "rotatex" => "rx",
                    "yrotation" | "rotationy" | "rotatey" => "ry",
                    "orientation" => "or",
                    "opacity" => "o",
                    "skew" => "sk",
                    "skewaxis" => "sa",
                    "startopacity" => "so",
                    "endopacity" => "eo",
                    _ => return Err(format!("変形の項目 {name}")),
                }
            }
            Kind::Item => match (ty, short.as_str()) {
                ("gr", "content" | "contents" | "sgroup") => {
                    return Ok(Val::Object(Kind::Items, scope, &json["it"]));
                }
                ("gr", "transform" | "transformgroup") => {
                    let items = json["it"].as_array().ok_or("グループに中身がない")?;
                    let own = items.iter().find(|i| i["ty"].as_str() == Some("tr"));
                    return Ok(Val::Object(
                        Kind::Transform,
                        scope,
                        own.ok_or("グループに変形がない")?,
                    ));
                }
                ("rp", "transform" | "transformgroup") => {
                    return Ok(Val::Object(Kind::Transform, scope, &json["tr"]));
                }
                ("sh", "path" | "shape") => {
                    return Ok(Val::Path(Property {
                        json: Some(json.get("ks").ok_or("パスに形がない")?),
                        scope,
                    }));
                }
                ("el" | "rc", "size" | "rectsize" | "ellipsesize") => "s",
                (
                    "el" | "rc" | "sr",
                    "position" | "rectposition" | "ellipseposition" | "starposition",
                ) => "p",
                ("rc", "roundness" | "rectroundness") => "r",
                ("sr", "points" | "starpoints") => "pt",
                ("sr", "rotation" | "starrotation") => "r",
                ("sr", "outerradius" | "starouterradius") => "or",
                ("sr", "outerroundness" | "starouterroundness") => "os",
                ("sr", "innerradius" | "starinnerradius") => "ir",
                ("sr", "innerroundness" | "starinnerroundness") => "is",
                ("fl" | "st", "color" | "fillcolor" | "strokecolor") => "c",
                ("fl" | "st" | "gf" | "gs", "opacity" | "fillopacity" | "strokeopacity") => "o",
                ("st" | "gs", "strokewidth" | "width") => "w",
                ("gf" | "gs", "startpoint" | "gradstartpt") => "s",
                ("gf" | "gs", "endpoint" | "gradendpt") => "e",
                ("tm", "start" | "trimstart") => "s",
                ("tm", "end" | "trimend") => "e",
                ("tm" | "rp", "offset" | "trimoffset" | "repeateroffset") => "o",
                ("rd", "radius" | "roundcornerradius") => "r",
                ("rp", "copies" | "repeatercopies") => "c",
                ("pb" | "op", "amount") => "a",
                _ => return Err(format!("シェイプの項目 {name}")),
            },
            Kind::Mask => match short.as_str() {
                "maskpath" | "path" | "maskshape" => {
                    return Ok(Val::Path(Property {
                        json: Some(json.get("pt").ok_or("マスクに形がない")?),
                        scope,
                    }));
                }
                "maskopacity" | "opacity" => "o",
                "maskexpansion" | "expansion" | "maskoffset" => "x",
                _ => return Err(format!("マスクの項目 {name}")),
            },
            Kind::Text => {
                return match name {
                    "sourceText" | "Source Text" | "ADBE Text Document" | "value" => {
                        Ok(Val::Text(self.source_text(json)))
                    }
                    _ => Ok(Val::Builtin(
                        name.to_owned(),
                        Box::new(Val::Text(self.source_text(json))),
                    )),
                };
            }
            Kind::Items | Kind::Effects | Kind::Masks if name == "numProperties" => {
                return Ok(Val::Number(json.as_array().map_or(0, Vec::len) as f64));
            }
            // `content("a").content("b")` の 2 つ目は、同じ並びから探す
            Kind::Items if name == "content" => return Ok(Val::Object(kind, scope, json)),
            _ => return Err(format!("項目 {name}")),
        };
        self.property(scope, json, key)
    }

    /// `of[at]` と、`of(at)` のうち中身を名前か番号で引くもの。
    fn index(&mut self, of: Val<'a>, at: Val<'a>) -> Result<Val<'a>> {
        match self.plain(of)? {
            Val::List(list) => Ok(element(&list, self.number(&at)?)),
            // 1 次元の値も、配列として読まれることがある
            Val::Number(n) => Ok(match self.number(&at)? {
                0. => Val::Number(n),
                _ => Val::Undefined,
            }),
            Val::Text(t) => {
                let at = self.number(&at)?;
                let c = (at >= 0.).then(|| t.chars().nth(at as usize)).flatten();
                Ok(c.map_or(Val::Undefined, |c| Val::Text(c.into())))
            }
            Val::Dict(dict) => {
                let key = self.text(&at)?;
                self.member(Val::Dict(dict), &key)
            }
            _ => Err("配列でないものの成分".into()),
        }
    }

    /// 並び `json` の中の、名前か番号（1 から）が `which` の項目。
    fn child(&self, json: &'a Value, which: &Val<'a>) -> Result<&'a Value> {
        let items = json.as_array().map_or(&[][..], Vec::as_slice);
        let found = match which {
            Val::Text(name) => {
                let named = |key: &str| {
                    items
                        .iter()
                        .find(|i| i[key].as_str() == Some(name.as_str()))
                };
                named("nm").or_else(|| named("mn"))
            }
            other => {
                let n = self.number(other)?;
                (n >= 1.).then(|| items.get(n as usize - 1)).flatten()
            }
        };
        found.ok_or_else(|| match which {
            Val::Text(name) => format!("参照する項目「{name}」がない"),
            _ => "参照する項目がない".into(),
        })
    }

    fn call(&mut self, of: Val<'a>, args: Vec<Val<'a>>) -> Result<Val<'a>> {
        let first = args.first().cloned().unwrap_or(Val::Undefined);
        match of {
            Val::Function(f) => {
                let depth = self.depth;
                self.depth = self.deeper(CALL)?;
                let mut args = args.into_iter();
                let own = (f.params.iter())
                    .map(|p| (p.clone(), args.next().unwrap_or(Val::Undefined)))
                    .collect();
                self.vars.push(own);
                let flow = self.block(&f.body);
                self.vars.pop();
                self.depth = depth;
                match flow? {
                    Flow::Return(v) => Ok(v),
                    _ => Ok(Val::Undefined),
                }
            }
            Val::Builtin(name, on) => self.builtin(&name, *on, args),
            Val::Layer(scope) => {
                let name = self.text(&first)?;
                self.layer_member(scope, &name)
            }
            Val::Object(Kind::Items, scope, json) => {
                Ok(Val::Object(Kind::Item, scope, self.child(json, &first)?))
            }
            Val::Object(Kind::Masks, scope, json) => {
                Ok(Val::Object(Kind::Mask, scope, self.child(json, &first)?))
            }
            Val::Object(Kind::Effects, scope, json) => {
                Ok(Val::Object(Kind::Effect, scope, self.child(json, &first)?))
            }
            Val::Object(Kind::Effect, scope, json) => {
                let param = self.child(json.get("ef").unwrap_or(&Value::Null), &first)?;
                // 層を選ぶ値は、その層になる
                if param["ty"].as_i64() == Some(10) {
                    let ind = Val::Number(param["v"]["k"].as_f64().unwrap_or(0.));
                    return self.find_layer(scope.comp, &ind);
                }
                self.property(scope, param, "v")
            }
            Val::Object(kind @ (Kind::Item | Kind::Transform | Kind::Mask), scope, json) => {
                // グループの中身は、名前でも引ける
                if kind == Kind::Item
                    && let Some(items) = json.get("it")
                    && let Ok(found) = self.child(items, &first)
                    && found["ty"].as_str() != Some("tr")
                {
                    return Ok(Val::Object(Kind::Item, scope, found));
                }
                let name = self.text(&first)?;
                self.object_member(kind, scope, json, &name)
            }
            _ => Err("呼び出せない値".into()),
        }
    }

    // ---- 組み込みの関数

    fn builtin(&mut self, name: &str, on: Val<'a>, args: Vec<Val<'a>>) -> Result<Val<'a>> {
        let arg = |n: usize| args.get(n).cloned().unwrap_or(Val::Undefined);
        let given = |n: usize| !matches!(args.get(n), None | Some(Val::Undefined));
        let number = |n: usize, d: f64| match given(n) {
            true => self.number(&args[n]),
            false => Ok(d),
        };
        match &on {
            Val::Undefined => {}
            Val::Comp(comp) if name == "layer" => {
                let found = self.find_layer(*comp, &self.plain(arg(0))?)?;
                // 2 つ目の引数は、見つけた層からの並びのずれ
                let Val::Layer(scope) = found else {
                    return Ok(found);
                };
                let layer = scope.layer as f64 + number(1, 0.)?;
                if layer < 0. || layer >= self.doc.layers(*comp).len() as f64 {
                    return Err("参照する層がない".into());
                }
                return Ok(Val::Layer(Scope {
                    layer: layer as usize,
                    ..scope
                }));
            }
            Val::Layer(scope) => return self.layer_method(*scope, name, &args),
            Val::Property(p) => {
                if let Some(out) = self.property_method(*p, name, &args)? {
                    return Ok(out);
                }
                // 数と配列の関数は、今の値に対して呼ぶ
                let value = tuple(self.value_of(*p, self.frame)?);
                return self.value_method(value, name, &args);
            }
            Val::Path(p) => return self.path_method(*p, name, &args),
            _ => return self.value_method(on, name, &args),
        }
        if let Some(name) = name.strip_prefix("Math.") {
            return self.math(name, &args);
        }
        let vector = |n: usize| self.vector(&args.get(n).cloned().unwrap_or(Val::Undefined));
        Ok(match name {
            "$bm_sum" | "sum" | "add" => self.binary("+", arg(0), arg(1))?,
            "$bm_sub" | "sub" => self.binary("-", arg(0), arg(1))?,
            "$bm_mul" | "mul" => self.binary("*", arg(0), arg(1))?,
            "$bm_div" | "div" => self.binary("/", arg(0), arg(1))?,
            "$bm_mod" | "mod" => self.binary("%", arg(0), arg(1))?,
            "$bm_neg" => self.scaled(&self.plain(arg(0))?, -1.)?,
            "$bm_isInstanceOfArray" => Val::Bool(matches!(self.plain(arg(0))?, Val::List(_))),
            "clamp" => {
                let (a, b) = (number(1, f64::MIN)?, number(2, f64::MAX)?);
                let v = vector(0)?;
                tuple(
                    v.into_iter()
                        .map(|v| v.max(a.min(b)).min(a.max(b)))
                        .collect(),
                )
            }
            "linear" | "ease" | "easeIn" | "easeOut" => {
                let t = number(0, 0.)?;
                // 範囲を省くと、0 から 1 になる
                let (from, to, a, b) = match given(3) {
                    true => (number(1, 0.)?, number(2, 1.)?, vector(3)?, vector(4)?),
                    false => (0., 1., vector(1)?, vector(2)?),
                };
                let (from, to, a, b) = if to < from {
                    (to, from, b, a)
                } else {
                    (from, to, a, b)
                };
                let u = if to > from {
                    ((t - from) / (to - from)).clamp(0., 1.)
                } else {
                    f64::from(t > from)
                };
                let u = match name {
                    "ease" => cubic_bezier([0.33, 0., 0.667, 1.], u),
                    "easeIn" => cubic_bezier([0.333, 0., 0.833, 0.833], u),
                    "easeOut" => cubic_bezier([0.167, 0.167, 0.667, 1.], u),
                    _ => u,
                };
                tuple((a.iter().zip(&b)).map(|(a, b)| a + (b - a) * u).collect())
            }
            "length" => {
                let (a, b) = (vector(0)?, if given(1) { vector(1)? } else { Vec::new() });
                Val::Number(norm(&difference(&a, &b)))
            }
            "normalize" => {
                let v = vector(0)?;
                let long = norm(&v);
                list(v.into_iter().map(|v| v / long))
            }
            "dot" => Val::Number(vector(0)?.iter().zip(&vector(1)?).map(|(a, b)| a * b).sum()),
            "cross" => {
                let (a, b) = (vector(0)?, vector(1)?);
                let get = |v: &[f64], k: usize| nth(v, k % 3, 0.);
                list(
                    (0..3)
                        .map(|k| get(&a, k + 1) * get(&b, k + 2) - get(&a, k + 2) * get(&b, k + 1)),
                )
            }
            "lookAt" => {
                let d = difference(&vector(1)?, &vector(0)?);
                let [x, y, z] = [0, 1, 2].map(|k| nth(&d, k, 0.));
                let pitch = x.atan2(y.hypot(z)).to_degrees();
                list([-y.atan2(z).to_degrees(), pitch, 0.])
            }
            "degreesToRadians" | "degrees_to_radians" => Val::Number(number(0, 0.)?.to_radians()),
            "radiansToDegrees" | "radians_to_degrees" => Val::Number(number(0, 0.)?.to_degrees()),
            "timeToFrames" => {
                Val::Number(number(0, self.time())? * number(1, self.doc.frame_rate)?)
            }
            "framesToTime" => Val::Number(number(0, 0.)? / number(1, self.doc.frame_rate)?),
            "posterizeTime" => {
                let rate = number(0, 0.)?;
                if rate > 0. {
                    self.frame = (self.time() * rate).floor() / rate * self.doc.frame_rate;
                }
                Val::Undefined
            }
            "rgbToHsl" => {
                let v = vector(0)?;
                let hsl = crate::pixels::hsl([0, 1, 2].map(|k| nth(&v, k, 0.) as f32));
                list(hsl.map(f64::from).into_iter().chain([nth(&v, 3, 1.)]))
            }
            "hslToRgb" => {
                let v = vector(0)?;
                let [h, s, l] = [0, 1, 2].map(|k| nth(&v, k, 0.));
                let part = |n: f64| {
                    let k = (n + h * 12.).rem_euclid(12.);
                    l - s * l.min(1. - l) * (k - 3.).min(9. - k).clamp(-1., 1.)
                };
                list([part(0.), part(8.), part(4.), nth(&v, 3, 1.)])
            }
            "seedRandom" => {
                let seed = number(0, 0.)? as i64 as u64;
                self.still = given(1) && self.truth(&arg(1))?;
                self.seed = scramble(self.seed ^ seed);
                self.drawn = 0;
                Val::Undefined
            }
            "random" | "gaussRandom" => {
                let (low, high) = match (given(0), given(1)) {
                    (_, true) => (vector(0)?, vector(1)?),
                    (true, false) => (Vec::new(), vector(0)?),
                    _ => (Vec::new(), vec![1.]),
                };
                let out = (high.iter().enumerate())
                    .map(|(k, high)| {
                        let mut u = self.random();
                        if name == "gaussRandom" {
                            // 9 割が範囲に入る正規分布
                            let v = self.random();
                            let r =
                                (-2. * (1. - u).ln()).sqrt() * (v * std::f64::consts::TAU).cos();
                            u = 0.5 + r / 3.29;
                        }
                        let low = nth(&low, k, 0.);
                        low + (high - low) * u
                    })
                    .collect();
                tuple(out)
            }
            "noise" => {
                let v = vector(0)?;
                let seed = v
                    .iter()
                    .skip(1)
                    .fold(self.seed, |s, v| scramble(s ^ v.to_bits()));
                Val::Number(smooth_noise(seed, nth(&v, 0, 0.)))
            }
            "comp" => {
                let name = self.text(&arg(0))?;
                let assets = self.doc.json["assets"].as_array();
                let named = |a: &&Value, key: &str| a[key].as_str() == Some(name.as_str());
                let mut found = None;
                for (n, asset) in assets.into_iter().flatten().enumerate() {
                    if named(&asset, "nm") || named(&asset, "id") {
                        found = Some(n);
                        break;
                    }
                }
                if found.is_none() && self.doc.json["nm"].as_str() != Some(name.as_str()) {
                    return Err(format!("参照する合成「{name}」がない"));
                }
                Val::Comp(found)
            }
            "createPath" => {
                let points = |n: usize| -> Result<Vec<[f64; 2]>> {
                    match args.get(n) {
                        Some(Val::List(list)) => (list.iter())
                            .map(|p| {
                                let p = self.vector(p)?;
                                Ok([nth(&p, 0, 0.), nth(&p, 1, 0.)])
                            })
                            .collect(),
                        _ => Ok(Vec::new()),
                    }
                };
                let (v, mut i, mut o) = (points(0)?, points(1)?, points(2)?);
                i.resize(v.len(), [0.; 2]);
                o.resize(v.len(), [0.; 2]);
                let closed = !given(3) || self.truth(&arg(3))?;
                Val::Shape(Shape { closed, v, i, o })
            }
            "String" => Val::Text(self.text(&arg(0))?),
            "Number" | "parseFloat" | "parseInt" => {
                if name == "parseInt" && number(1, 10.)? != 10. {
                    return Err("10 進でない parseInt".into());
                }
                let v = self.plain(arg(0))?;
                let v = match (&v, name) {
                    (Val::Text(t), "parseFloat") => leading_number(t),
                    // 整数の部分だけを読む
                    (Val::Text(t), "parseInt") => {
                        leading_number(t.split(['.', 'e', 'E']).next().unwrap_or_default())
                    }
                    _ => self.number(&v)?,
                };
                Val::Number(if name == "parseInt" { v.trunc() } else { v })
            }
            "Boolean" => Val::Bool(self.truth(&arg(0))?),
            "isNaN" => Val::Bool(number(0, f64::NAN)?.is_nan()),
            _ => return Err(format!("名前 {name}")),
        })
    }

    fn random(&mut self) -> f64 {
        self.drawn += 1;
        // `posterizeTime` で時刻を粗くすると、乱数もその間は変わらない
        let moment = if self.still { 0 } else { self.frame.to_bits() };
        unit(scramble(
            self.seed ^ scramble(moment ^ scramble(self.drawn)),
        ))
    }

    fn math(&mut self, name: &str, args: &[Val<'a>]) -> Result<Val<'a>> {
        let all: Result<Vec<f64>> = args.iter().map(|v| self.number(v)).collect();
        let all = all?;
        let x = nth(&all, 0, f64::NAN);
        Ok(Val::Number(match name {
            "abs" => x.abs(),
            "floor" => x.floor(),
            "ceil" => x.ceil(),
            // JavaScript の丸めは、半分を大きい方へ寄せる
            "round" => (x + 0.5).floor(),
            "trunc" => x.trunc(),
            "sign" => {
                if x == 0. {
                    0.
                } else {
                    x.signum()
                }
            }
            "sqrt" => x.sqrt(),
            "cbrt" => x.cbrt(),
            "exp" => x.exp(),
            "log" => x.ln(),
            "log2" => x.log2(),
            "log10" => x.log10(),
            "sin" => x.sin(),
            "cos" => x.cos(),
            "tan" => x.tan(),
            "asin" => x.asin(),
            "acos" => x.acos(),
            "atan" => x.atan(),
            "sinh" => x.sinh(),
            "cosh" => x.cosh(),
            "tanh" => x.tanh(),
            "atan2" => x.atan2(nth(&all, 1, f64::NAN)),
            "pow" => x.powf(nth(&all, 1, f64::NAN)),
            "hypot" => norm(&all),
            "min" => all.iter().copied().fold(f64::INFINITY, f64::min),
            "max" => all.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "random" => self.random(),
            _ => return Err(format!("関数 Math.{name}")),
        }))
    }

    /// 数、文字列、配列の関数。
    fn value_method(&mut self, on: Val<'a>, name: &str, args: &[Val<'a>]) -> Result<Val<'a>> {
        let arg = |n: usize| args.get(n).cloned().unwrap_or(Val::Undefined);
        let missing = || Err(format!("関数 {name}"));
        // 負の番号は、終わりから数える
        let place = |n: usize, len: usize, d: usize| -> Result<usize> {
            Ok(match args.get(n) {
                None | Some(Val::Undefined) => d,
                Some(v) => match self.number(v)? {
                    v if v < 0. => (len as f64 + v).max(0.) as usize,
                    v => (v as usize).min(len),
                },
            })
        };
        // 終わりから数えない番号。負の番号は、範囲の外になる
        let inside = |n: usize, d: usize| -> Result<Option<usize>> {
            Ok(match args.get(n) {
                None | Some(Val::Undefined) => Some(d),
                Some(v) => match self.number(v)? {
                    v if v <= -1. => None,
                    v => Some(v as usize),
                },
            })
        };
        Ok(match &on {
            Val::Number(n) => match name {
                "toFixed" => Val::Text(fixed(*n, place(0, 100, 0)?)),
                "toString" => Val::Text(match args.first() {
                    None | Some(Val::Undefined) => number_text(*n),
                    Some(radix) => in_radix(*n, self.number(radix)?)
                        .ok_or("小数か大きすぎる数を、10 進でない文字列にする toString")?,
                }),
                "valueOf" => on,
                _ => return missing(),
            },
            Val::Text(text) => {
                let chars: Vec<char> = text.chars().collect();
                let part = |a: usize, b: usize| Val::Text(chars[a.min(b)..b].iter().collect());
                let len = chars.len();
                match name {
                    "toUpperCase" => Val::Text(text.to_uppercase()),
                    "toLowerCase" => Val::Text(text.to_lowercase()),
                    "trim" => Val::Text(text.trim().to_owned()),
                    "toString" | "valueOf" => on,
                    "charAt" => {
                        let c = inside(0, 0)?.and_then(|at| chars.get(at));
                        Val::Text(c.map_or(String::new(), |c| (*c).into()))
                    }
                    "charCodeAt" => {
                        let c = inside(0, 0)?.and_then(|at| chars.get(at));
                        let code = c.map(|c| f64::from(c.encode_utf16(&mut [0; 2])[0]));
                        Val::Number(code.unwrap_or(f64::NAN))
                    }
                    "substr" => {
                        let (from, long) = (place(0, len, 0)?, inside(1, len)?.unwrap_or(0));
                        part(from, from.saturating_add(long).min(len))
                    }
                    "substring" => {
                        let (a, b) = (inside(0, 0)?.unwrap_or(0), inside(1, len)?.unwrap_or(0));
                        part(a.min(b).min(len), a.max(b).min(len))
                    }
                    "slice" => part(place(0, len, 0)?, place(1, len, len)?),
                    "indexOf" => {
                        let (what, from) = (self.text(&arg(0))?, inside(1, 0)?.unwrap_or(0));
                        let from: usize = chars.iter().take(from).map(|c| c.len_utf8()).sum();
                        let at = text[from..].find(&what);
                        let at = at.map(|at| text[..from + at].chars().count());
                        Val::Number(at.map_or(-1., |n| n as f64))
                    }
                    "includes" => Val::Bool(text.contains(&self.text(&arg(0))?)),
                    "replace" => {
                        Val::Text(text.replacen(&self.text(&arg(0))?, &self.text(&arg(1))?, 1))
                    }
                    "split" => {
                        if args.len() != 1 {
                            return Err("引数が 1 つでない split".into());
                        }
                        let by = self.text(&arg(0))?;
                        Val::List(match by.is_empty() {
                            true => chars.iter().map(|c| Val::Text((*c).into())).collect(),
                            false => text.split(&by).map(|t| Val::Text(t.to_owned())).collect(),
                        })
                    }
                    "padStart" => {
                        let long = place(0, LONGEST, 0)?;
                        let fill = match args.get(1) {
                            Some(v) => self.text(v)?,
                            None => " ".into(),
                        };
                        let fill = fill.chars().cycle().take(long.saturating_sub(len));
                        Val::Text(fill.chain(text.chars()).collect())
                    }
                    _ => return missing(),
                }
            }
            Val::List(items) => match name {
                "join" => {
                    let by = match args.first() {
                        Some(v) => self.text(v)?,
                        None => ",".into(),
                    };
                    Val::Text(self.joined(items, &by)?)
                }
                "slice" => {
                    let len = items.len();
                    let (a, b) = (place(0, len, 0)?, place(1, len, len)?);
                    Val::List(items[a.min(b)..b].to_vec())
                }
                "concat" => {
                    let mut out = items.clone();
                    for v in args {
                        match v {
                            Val::List(more) => out.extend(more.clone()),
                            one => out.push(one.clone()),
                        }
                    }
                    if out.len() > LONGEST {
                        return Err("配列が長すぎる".into());
                    }
                    Val::List(out)
                }
                "toString" => Val::Text(self.joined(items, ",")?),
                "reverse" => Val::List(items.iter().rev().cloned().collect()),
                "indexOf" => {
                    let (what, from) = (self.plain(arg(0))?, place(1, items.len(), 0)?);
                    let mut at = -1.;
                    for (n, v) in items.iter().enumerate() {
                        if n >= from && self.identical(v, &what)? {
                            at = n as f64;
                            break;
                        }
                    }
                    Val::Number(at)
                }
                "map" | "filter" | "forEach" | "reduce" => {
                    let f = arg(0);
                    let mut out = Vec::new();
                    let mut sum = arg(1);
                    for (n, v) in items.iter().enumerate() {
                        let own = vec![v.clone(), Val::Number(n as f64)];
                        if name == "reduce" {
                            sum = match (n, args.len()) {
                                (0, 1) => v.clone(),
                                _ => self.call(f.clone(), [vec![sum], own].concat())?,
                            };
                            continue;
                        }
                        let result = self.call(f.clone(), own)?;
                        if name == "map" {
                            out.push(result);
                        } else if self.truth(&result)? {
                            out.push(v.clone());
                        }
                    }
                    match name {
                        "reduce" => sum,
                        "forEach" => Val::Undefined,
                        _ => Val::List(out),
                    }
                }
                _ => return missing(),
            },
            _ => return missing(),
        })
    }

    // ---- 時間で変わる値の関数

    fn velocity(&self, p: Property<'a>, frame: f64) -> Result<Vec<f64>> {
        const STEP: f64 = 0.001;
        let raw = self.raw(p)?;
        let back = frame - STEP * self.doc.frame_rate;
        let moved = difference(&raw.at(frame), &raw.at(back));
        Ok(moved.into_iter().map(|v| v / STEP).collect())
    }

    /// キーフレームの時刻（フレーム）。
    fn key_times(&self, of: &Val<'a>) -> Result<Vec<f64>> {
        Ok(match of {
            Val::Property(p) => self.raw(*p)?.keys().iter().map(|k| k.t).collect(),
            Val::Path(p) => match &*self.raw_path(*p)? {
                ShapeProp::Keyed(keys) => keys.iter().map(|k| k.t).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        })
    }

    fn property_method(
        &mut self,
        p: Property<'a>,
        name: &str,
        args: &[Val<'a>],
    ) -> Result<Option<Val<'a>>> {
        let rate = self.doc.frame_rate;
        let number = |n: usize, d: f64| match args.get(n) {
            None | Some(Val::Undefined) => Ok(d),
            Some(v) => self.number(v),
        };
        let raw = self.raw(p)?;
        Ok(Some(match name {
            "valueAtTime" => {
                let frame = number(0, self.time())? * rate;
                // 自分の値は、エクスプレッションを掛ける前のもの
                tuple(match p.json {
                    None => raw.at(frame),
                    Some(_) => self.value_of(p, frame)?,
                })
            }
            "velocityAtTime" => tuple(self.velocity(p, number(0, self.time())? * rate)?),
            "speedAtTime" => Val::Number(norm(&self.velocity(p, number(0, self.time())? * rate)?)),
            "key" => {
                let n = number(0, 1.)?;
                let key = (n >= 1.).then(|| raw.keys().get(n as usize - 1)).flatten();
                let key = key.ok_or("参照するキーフレームがない")?;
                Val::Dict(vec![
                    ("index".into(), Val::Number(n)),
                    ("time".into(), Val::Number(key.t / rate)),
                    ("value".into(), tuple(key.s.clone())),
                ])
            }
            "nearestKey" => self.nearest(&Val::Property(p), number(0, self.time())? * rate)?,
            "loopIn" | "loop_in" | "loopOut" | "loop_out" | "loopInDuration"
            | "loopOutDuration" => {
                let Some(turn) = self.turn(&Val::Property(p), name, args)? else {
                    return Ok(Some(tuple(raw.at(self.frame))));
                };
                let mut out = raw.at(turn.frame);
                let ends = difference(&raw.at(turn.to), &raw.at(turn.from));
                (out.iter_mut().zip(ends)).for_each(|(v, d)| *v += d * turn.shift);
                if let Some((at, over)) = turn.along {
                    // 端での速さのまま進む
                    let near = at + if turn.shift_in { 0.001 } else { -0.001 };
                    let slope = difference(&raw.at(at), &raw.at(near));
                    let scale = over / 0.001;
                    (out.iter_mut().zip(slope)).for_each(|(v, d)| *v += d * scale);
                }
                tuple(out)
            }
            "smooth" => {
                let (width, samples) = (number(0, 0.4)?, number(1, 5.)?.clamp(1., 1000.) as usize);
                if samples < 2 {
                    return Ok(Some(tuple(raw.at(self.frame))));
                }
                let mut sum: Vec<f64> = Vec::new();
                for n in 0..samples {
                    let at = self.time() - width / 2. + width * n as f64 / (samples - 1) as f64;
                    let v = raw.at(at * rate);
                    sum.resize(v.len(), 0.);
                    (sum.iter_mut().zip(v)).for_each(|(s, v)| *s += v);
                }
                tuple(sum.into_iter().map(|v| v / samples as f64).collect())
            }
            "wiggle" | "temporalWiggle" => {
                let (freq, amp) = (number(0, 1.)?, number(1, 1.)?);
                let octaves = number(2, 1.)?.clamp(1., 10.) as u32;
                let (fade, time) = (number(3, 0.5)?, number(4, self.time())?);
                let sway = |seed: u64| -> f64 {
                    let one = |n: u32| {
                        let grow = f64::from(1 << n);
                        smooth_noise(scramble(seed ^ u64::from(n)), time * freq * grow)
                            * fade.powi(n as i32)
                    };
                    (0..octaves).map(one).sum::<f64>() * amp
                };
                // なめらかに動くよう、種は時刻によらない
                let seed = self.seed;
                if name == "temporalWiggle" {
                    return Ok(Some(tuple(raw.at(self.frame + sway(seed) * rate))));
                }
                let base = raw.at(self.frame);
                let sway = |k: usize| sway(scramble(seed.wrapping_add(k as u64)));
                tuple(base.iter().enumerate().map(|(k, v)| v + sway(k)).collect())
            }
            _ => return Ok(None),
        }))
    }

    /// `frame` にいちばん近いキーフレーム。
    fn nearest(&self, of: &Val<'a>, frame: f64) -> Result<Val<'a>> {
        let times = self.key_times(of)?;
        let near = (times.iter().enumerate())
            .min_by(|a, b| (a.1 - frame).abs().total_cmp(&(b.1 - frame).abs()));
        let (index, time) = near.map_or((0., 0.), |(n, t)| (n as f64 + 1., *t));
        Ok(Val::Dict(vec![
            ("index".into(), Val::Number(index)),
            ("time".into(), Val::Number(time / self.doc.frame_rate)),
        ]))
    }

    /// 繰り返しで読む時刻。繰り返す範囲の外でなければ `None`。
    fn turn(&self, of: &Val<'a>, name: &str, args: &[Val<'a>]) -> Result<Option<Turn>> {
        let times = self.key_times(of)?;
        let (Some(first), Some(last)) = (times.first(), times.last()) else {
            return Ok(None);
        };
        let how = match args.first() {
            None | Some(Val::Undefined) => String::new(),
            Some(v) => self.text(v)?.to_lowercase(),
        };
        let given = match args.get(1) {
            None | Some(Val::Undefined) => 0.,
            Some(v) => self.number(v)?,
        };
        let inward = name.to_lowercase().replace('_', "").starts_with("loopin");
        let layer = self.doc.layer(self.scope);
        let edge = |key: &str, d: f64| layer.and_then(|l| l[key].as_f64()).unwrap_or(d);
        // 繰り返す範囲。キーフレームの間の数か、秒で指定する
        let (from, to) = if name.ends_with("Duration") {
            let long = given * self.doc.frame_rate;
            match (inward, long > 0.) {
                (true, true) => (*first, first + long),
                (true, false) => (*first, edge("op", *last)),
                (false, true) => (last - long, *last),
                (false, false) => (edge("ip", *first), *last),
            }
        } else {
            let count = match given as usize {
                0 => times.len() - 1,
                n => n.min(times.len() - 1),
            };
            match inward {
                true => (*first, times[count]),
                false => (times[times.len() - 1 - count], *last),
            }
        };
        let frame = self.frame;
        let outside = if inward { frame < from } else { frame > to };
        if !outside || to <= from {
            return Ok(None);
        }
        let mut turn = Turn {
            frame: from + (frame - from).rem_euclid(to - from),
            from,
            to,
            shift: 0.,
            along: None,
            shift_in: inward,
        };
        let times = ((frame - from) / (to - from)).floor();
        match how.as_str() {
            "pingpong" if times.rem_euclid(2.) == 1. => turn.frame = from + to - turn.frame,
            "offset" => turn.shift = times,
            "continue" => {
                let at = if inward { from } else { to };
                turn.frame = at;
                turn.along = Some((at, (frame - at).abs()));
            }
            _ => {}
        }
        Ok(Some(turn))
    }

    fn path_method(&mut self, p: Property<'a>, name: &str, args: &[Val<'a>]) -> Result<Val<'a>> {
        let raw = self.raw_path(p)?;
        let at = |n: usize| match args.get(n) {
            None | Some(Val::Undefined) => Ok(self.frame),
            Some(v) => Ok::<_, String>(self.number(v)? * self.doc.frame_rate),
        };
        let read = |frame: f64| match p.json {
            None => Ok(raw.at(frame)),
            Some(_) => self.shape_of(p, frame),
        };
        let points = |v: Vec<[f64; 2]>| Val::List(v.into_iter().map(list).collect());
        Ok(match name {
            "valueAtTime" => Val::Shape(read(at(0)?)?),
            "points" => points(read(at(0)?)?.v),
            "inTangents" => points(read(at(0)?)?.i),
            "outTangents" => points(read(at(0)?)?.o),
            "isClosed" => Val::Bool(read(at(0)?)?.closed),
            "nearestKey" => self.nearest(&Val::Path(p), at(0)?)?,
            "key" => {
                let n = args.first().map_or(Ok(1.), |v| self.number(v))?;
                let times = self.key_times(&Val::Path(p))?;
                let time = (n >= 1.).then(|| times.get(n as usize - 1)).flatten();
                let time = time.ok_or("参照するキーフレームがない")?;
                Val::Dict(vec![
                    ("index".into(), Val::Number(n)),
                    ("time".into(), Val::Number(time / self.doc.frame_rate)),
                ])
            }
            "loopIn" | "loopOut" | "loop_in" | "loop_out" | "loopInDuration"
            | "loopOutDuration" => {
                let turn = self.turn(&Val::Path(p), name, args)?;
                Val::Shape(raw.at(turn.map_or(self.frame, |t| t.frame)))
            }
            _ => return Err(format!("パスの関数 {name}")),
        })
    }

    // ---- 層の座標

    fn layer_method(&mut self, scope: Scope, name: &str, args: &[Val<'a>]) -> Result<Val<'a>> {
        let time = |n: usize| match args.get(n) {
            None | Some(Val::Undefined) => Ok(self.frame),
            Some(v) => Ok::<_, String>(self.number(v)? * self.doc.frame_rate),
        };
        match name {
            "toComp" | "toWorld" | "fromComp" | "fromWorld" | "fromCompToSurface" => {
                let p = self.vector(args.first().unwrap_or(&Val::Undefined))?;
                let mut m = self.placed(scope, time(1)?)?;
                if name.starts_with("from") {
                    m = m.inverse().ok_or("つぶれた層の座標")?;
                }
                // JSON の z は、変形の中では逆向きになる
                let [x, y, z] = m.apply([nth(&p, 0, 0.), nth(&p, 1, 0.), -nth(&p, 2, 0.)]);
                Ok(list([x, y, -z].into_iter().take(p.len().clamp(2, 3))))
            }
            "sourceRectAtTime" => {
                let r = self.source_rect(scope, time(0)?)?;
                Ok(Val::Dict(vec![
                    ("top".into(), Val::Number(r.y0)),
                    ("left".into(), Val::Number(r.x0)),
                    ("width".into(), Val::Number(r.width())),
                    ("height".into(), Val::Number(r.height())),
                ]))
            }
            _ => Err(format!("層の関数 {name}")),
        }
    }

    /// 層の座標から、合成の座標への変形。
    fn placed(&self, scope: Scope, frame: f64) -> Result<Matrix> {
        let mut m = Matrix::IDENTITY;
        let mut at = Some(scope);
        let layers = self.doc.layers(scope.comp);
        for _ in 0..=layers.len() {
            let Some(scope) = at else { return Ok(m) };
            let layer = self.layer(scope)?;
            let ks = layer.get("ks").ok_or("層に変形がない")?;
            // 値はこの場で求めて、止まった変形として組み立てる
            let mut fixed = serde_json::Map::new();
            for (key, v) in ks.as_object().into_iter().flatten() {
                let read = |v: &'a Value| -> Result<Value> {
                    let p = Property {
                        json: Some(v),
                        scope,
                    };
                    Ok(serde_json::json!({ "k": self.value_of(p, frame)? }))
                };
                if v["s"].as_bool() == Some(true) {
                    let mut axes = serde_json::Map::new();
                    axes.insert("s".into(), true.into());
                    for axis in ["x", "y", "z"] {
                        if let Some(v) = v.get(axis) {
                            axes.insert(axis.into(), read(v)?);
                        }
                    }
                    fixed.insert(key.clone(), axes.into());
                } else if v.get("k").is_some() {
                    fixed.insert(key.clone(), read(v)?);
                }
            }
            let cx = Cx {
                doc: self.doc,
                scope,
            };
            let own = Transform::parse(cx, &fixed.into()).map_err(|e| e.to_string())?;
            m = m.then(own.space(frame));
            at = layer["parent"].as_f64().and_then(|ind| {
                let layer = layers.iter().position(|l| l["ind"].as_f64() == Some(ind))?;
                Some(Scope { layer, ..scope })
            });
        }
        Err("層の親が輪になっている".into())
    }

    /// 層の中身の範囲（層の座標）。
    fn source_rect(&self, scope: Scope, frame: f64) -> Result<Rect> {
        thread_local! {
            /// 範囲を調べている層の数。範囲を使う値が自分の範囲を変えていると、調べ終わらない。
            static OPEN: Cell<u32> = const { Cell::new(0) };
        }
        if OPEN.get() > 2 {
            return Err("sourceRectAtTime の参照が輪になっている".into());
        }
        self.pay(MEASURE_STEPS)?;
        let depth = self.deeper(MEASURE)?;
        let outer = SHARED.replace(Some((self.steps.get(), depth)));
        OPEN.set(OPEN.get() + 1);
        let out = self.source_rect_inner(scope, frame);
        OPEN.set(OPEN.get() - 1);
        let (left, _) = SHARED.replace(outer).unwrap_or_default();
        self.steps.set(left);
        out
    }

    fn source_rect_inner(&self, scope: Scope, frame: f64) -> Result<Rect> {
        let layer = self.layer(scope)?;
        let of = |key: &str| layer[key].as_f64().unwrap_or(0.);
        let cx = Cx {
            doc: self.doc,
            scope,
        };
        let paths = match layer["ty"].as_i64() {
            Some(1) => return Ok(Rect::new(0., 0., of("sw"), of("sh"))),
            Some(0) => return Ok(Rect::new(0., 0., of("w"), of("h"))),
            Some(4) => {
                let items = model::items(cx, &layer["shapes"]).map_err(|e| e.to_string())?;
                crate::scene::build(&items, frame, Affine::IDENTITY).paths
            }
            Some(5) => {
                let fonts = self.doc.fonts.get().cloned().unwrap_or_default();
                let text = Text::parse(cx, &layer["t"], fonts).map_err(|e| e.to_string())?;
                (text.letters(frame, &[]).iter())
                    .flat_map(|letter| {
                        let glyph = letter.place * Affine::scale(letter.scale);
                        glyph_scene(letter, frame, letter.place, glyph).paths
                    })
                    .collect()
            }
            _ => return Err("この種類の層の sourceRectAtTime".into()),
        };
        let own = (paths.iter().filter(|p| !p.elements().is_empty())).map(|p| p.bounding_box());
        Ok(own.reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO))
    }
}

/// 繰り返しで読む時刻と、足す値。
struct Turn {
    frame: f64,
    from: f64,
    to: f64,
    /// 範囲の両端の値の差を足す回数。
    shift: f64,
    /// 端の時刻と、そこから離れたフレーム数。
    along: Option<(f64, f64)>,
    shift_in: bool,
}

fn norm(v: &[f64]) -> f64 {
    v.iter().map(|v| v * v).sum::<f64>().sqrt()
}

fn difference(a: &[f64], b: &[f64]) -> Vec<f64> {
    (0..a.len().max(b.len()))
        .map(|k| nth(a, k, 0.) - nth(b, k, 0.))
        .collect()
}

/// JavaScript と同じ、数の文字列。
fn number_text(n: f64) -> String {
    match () {
        _ if n.is_nan() => "NaN".into(),
        _ if n == 0. => "0".into(),
        _ if n.is_infinite() => (if n > 0. { "Infinity" } else { "-Infinity" }).into(),
        // 桁の多い数は、指数で書く
        _ if n.abs() >= 1e21 => format!("{n:e}").replace('e', "e+"),
        _ if n.abs() < 1e-6 => format!("{n:e}"),
        _ => n.to_string(),
    }
}

/// JavaScript の `toFixed` と同じ、小数点以下を `digits` 桁にした文字列。
fn fixed(n: f64, digits: usize) -> String {
    if !n.is_finite() || n.abs() >= 1e21 {
        return number_text(n);
    }
    // ちょうど真ん中の数は、0 から遠い方に丸める（Rust の書式は、偶数の方に丸める）。
    // 2 進数の小数がちょうど真ん中になるのは、2 の `digits + 1` 乗を掛けて奇数になるとき
    let halves = n.abs() * 2f64.powi(digits as i32 + 1);
    let n = match halves % 2. == 1. {
        true => n.abs().next_up().copysign(n),
        false => n + 0.,
    };
    format!("{n:.digits$}")
}

/// 整数を `radix` 進数で書いた文字列。小数と、正確に表せない数は `None`。
fn in_radix(n: f64, radix: f64) -> Option<String> {
    let whole = |v: f64, most: f64| (v.fract() == 0. && v.abs() <= most).then_some(v as i64);
    let (mut left, radix) = (whole(n, 9e15)?.unsigned_abs(), whole(radix, 36.)? as u32);
    let mut out = Vec::new();
    loop {
        // 2 より小さい基数では書けない
        let digit = left.checked_rem(u64::from(radix)).filter(|_| radix >= 2)?;
        out.push(char::from_digit(digit as u32, radix)?);
        left /= u64::from(radix);
        if left == 0 {
            break;
        }
    }
    out.extend((n < 0.).then_some('-'));
    Some(out.into_iter().rev().collect())
}

/// 文字列の全体を数として読む（JavaScript の `Number`）。
fn whole_number(text: &str) -> f64 {
    match text.trim() {
        "" => 0.,
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        // Rust は「inf」「nan」なども読む
        t if t.contains(|c: char| c.is_alphabetic() && !matches!(c, 'e' | 'E')) => {
            let hex = t.strip_prefix("0x").or(t.strip_prefix("0X"));
            let hex = hex.and_then(|t| u64::from_str_radix(t, 16).ok());
            hex.map_or(f64::NAN, |n| n as f64)
        }
        t => t.parse().unwrap_or(f64::NAN),
    }
}

/// 文字列の先頭の数。
fn leading_number(text: &str) -> f64 {
    let text = text.trim();
    let digits = |from: usize| {
        let rest = &text[from..];
        from + rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len())
    };
    let mut end = digits(usize::from(text.starts_with(['-', '+'])));
    if text[end..].starts_with('.') {
        end = digits(end + 1);
    }
    // 指数は、数字が続くときだけ読む
    let sign = usize::from(
        text[end..]
            .get(1..)
            .is_some_and(|t| t.starts_with(['-', '+'])),
    );
    if text[end..].starts_with(['e', 'E']) && digits(end + 1 + sign) > end + 1 + sign {
        end = digits(end + 1 + sign);
    }
    text[..end].parse().unwrap_or(f64::NAN)
}

/// 値をかき混ぜる（SplitMix64）。
fn scramble(v: u64) -> u64 {
    let v = v.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    v ^ (v >> 31)
}

/// 0 以上 1 未満にする。
fn unit(v: u64) -> f64 {
    (v >> 11) as f64 / (1u64 << 53) as f64
}

/// なめらかに変わる乱数（-1〜1）。整数の所で値が決まり、その間を補う。
fn smooth_noise(seed: u64, x: f64) -> f64 {
    let at = |n: f64| unit(scramble(seed ^ scramble(n as i64 as u64))) * 2. - 1.;
    let (n, u) = (x.floor(), x - x.floor());
    let u = u * u * (3. - 2. * u);
    at(n) + (at(n + 1.) - at(n)) * u
}

#[cfg(test)]
mod tests;
