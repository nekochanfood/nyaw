//! テキストの層。文字の形は、JSON に書き出してある形（`chars`）か、呼び出し側が渡すフォントのファイルから作る。
//! 文字は 1 つずつ並べる（合字や、文字の組による詰めはしない。lottie-web と同じ）。

use std::collections::HashMap;
use std::sync::Arc;

use kurbo::{Affine, BezPath, ParamCurve, Point};
use serde_json::Value;

use crate::doc::Cx;
use crate::expression::Expr;
use crate::matrix::Matrix;
use crate::model::{self, Item, Mask, Transform, skewed};
use crate::value::{Prop, cubic_bezier, nth, time};
use crate::{Error, Resource};

/// 文字の形の元。
#[derive(Debug, Default)]
pub(crate) struct Fonts {
    list: Vec<Font>,
    /// 書き出してある文字の形。文字、書体、フォントの順の組で引く。
    chars: HashMap<(String, String, String), Glyph>,
}

#[derive(Debug)]
struct Font {
    name: String,
    family: String,
    style: String,
    /// 文字の大きさを 100 としたときの、並び線から上端までの高さ。
    ascent: f64,
    file: Option<Vec<u8>>,
}

/// 書き出してある 1 文字。大きさ 100 での形で持つ。
#[derive(Debug)]
struct Glyph {
    width: f64,
    kind: GlyphKind,
}

#[derive(Debug)]
enum GlyphKind {
    Shapes(Vec<Item>),
    Comp(Box<GlyphComp>),
}

/// アニメーションする文字。
#[derive(Debug)]
pub(crate) struct GlyphComp {
    pub(crate) id: String,
    pub(crate) transform: Transform,
    pub(crate) start: f64,
    pub(crate) stretch: f64,
}

/// 1 文字の形。
pub(crate) enum Outline<'a> {
    Items(&'a [Item]),
    Path(BezPath),
    Comp(&'a GlyphComp),
}

impl Fonts {
    pub(crate) fn read(cx: Cx, load: &dyn Fn(Resource) -> Option<Vec<u8>>) -> Result<Self, Error> {
        let root = &cx.doc.json;
        let text = |v: &Value, name: &str| {
            v.get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let num = |v: &Value, name: &str, d: f64| v.get(name).and_then(Value::as_f64).unwrap_or(d);
        let mut chars = HashMap::new();
        for c in root
            .get("chars")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let data = c.get("data").unwrap_or(&Value::Null);
            let kind = match data.get("refId").and_then(Value::as_str) {
                Some(id) => GlyphKind::Comp(Box::new(GlyphComp {
                    id: id.to_owned(),
                    transform: Transform::parse(cx, data.get("ks").unwrap_or(&Value::Null))?,
                    start: num(data, "st", 0.),
                    stretch: Some(num(data, "sr", 1.))
                        .filter(|sr| *sr > 0.)
                        .unwrap_or(1.),
                })),
                None => GlyphKind::Shapes(match data.get("shapes") {
                    Some(shapes) => model::items(cx, shapes)?,
                    None => Vec::new(),
                }),
            };
            let width = num(c, "w", 0.);
            chars.insert(
                (text(c, "ch"), text(c, "style"), text(c, "fFamily")),
                Glyph { width, kind },
            );
        }
        let fonts = root.get("fonts").and_then(|f| f.get("list")?.as_array());
        let list = fonts
            .into_iter()
            .flatten()
            .map(|f| {
                let (family, style) = (text(f, "fFamily"), text(f, "fStyle"));
                let file = match chars.is_empty() {
                    true => load(Resource::Font {
                        family: &family,
                        style: &style,
                        path: &text(f, "fPath"),
                    }),
                    false => None,
                };
                Font {
                    name: text(f, "fName"),
                    ascent: num(f, "ascent", 75.),
                    family,
                    style,
                    file: file.filter(|file| ttf_parser::Face::parse(file, 0).is_ok()),
                }
            })
            .collect();
        Ok(Fonts { list, chars })
    }

    /// `font` 番目のフォントの文字 `c` の、大きさ 100 での幅と形。
    fn glyph(&self, font: usize, c: &str) -> Option<(f64, Outline<'_>)> {
        let font = &self.list[font];
        if let Some(file) = &font.file {
            let face = ttf_parser::Face::parse(file, 0).ok()?;
            let id = face.glyph_index(c.chars().next()?)?;
            let scale = 100. / f64::from(face.units_per_em());
            let mut pen = Pen(BezPath::new());
            // 空白には形がない
            face.outline_glyph(id, &mut pen);
            let width = f64::from(face.glyph_hor_advance(id).unwrap_or(0)) * scale;
            let path = Affine::scale_non_uniform(scale, -scale) * pen.0;
            return Some((width, Outline::Path(path)));
        }
        // ponytail: 探すたびに文字列を写す。1 フレームに数百文字を描くようになったら、文字の番号で引く
        let key = (c.to_owned(), font.style.clone(), font.family.clone());
        let glyph = self.chars.get(&key)?;
        let outline = match &glyph.kind {
            GlyphKind::Shapes(items) => Outline::Items(items),
            GlyphKind::Comp(comp) => Outline::Comp(comp),
        };
        Some((glyph.width, outline))
    }
}

/// フォントの輪郭を受け取る。
struct Pen(BezPath);

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to((x1, y1), (x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.curve_to((x1, y1), (x2, y2), (x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

/// 文字の書式。キーフレームで切り替わり、補間はしない。
#[derive(Clone, Debug)]
struct Document {
    text: String,
    font: usize,
    size: f64,
    line_height: f64,
    fill: Option<[f64; 3]>,
    stroke: Option<([f64; 3], f64)>,
    /// 線を塗りの手前に描く。
    stroke_over: bool,
    justify: i64,
    caps: i64,
    /// 文字の間に足す長さ（文字の大きさの 1/1000）。
    tracking: f64,
    /// 並び線から上へずらす長さ。
    shift: f64,
    /// 折り返す枠の大きさ。
    wrap: Option<(f64, f64)>,
    position: Option<(f64, f64)>,
}

impl Document {
    fn parse(v: &Value, fonts: &Fonts) -> Result<Self, Error> {
        let num = |name: &str| v.get(name).and_then(Value::as_f64);
        let list = |name: &str| -> Option<Vec<f64>> {
            let list = v.get(name)?.as_array()?;
            Some(list.iter().filter_map(Value::as_f64).collect())
        };
        let rgb = |name: &str| {
            let c = list(name)?;
            (c.len() >= 3).then(|| [c[0], c[1], c[2]])
        };
        let pair = |name: &str| list(name).filter(|v| v.len() >= 2).map(|v| (v[0], v[1]));
        let name = v.get("f").and_then(Value::as_str).unwrap_or_default();
        let font = (fonts.list.iter())
            .position(|f| f.name == name)
            .ok_or(Error::Format("テキストのフォントが fonts にない"))?;
        let size = num("s").unwrap_or(10.);
        Ok(Document {
            text: v
                .get("t")
                .map(|t| t.as_str().map_or_else(|| t.to_string(), str::to_owned))
                .unwrap_or_default(),
            font,
            size,
            line_height: num("lh").filter(|h| *h > 0.).unwrap_or(size * 1.2),
            fill: rgb("fc"),
            stroke: rgb("sc").map(|c| (c, num("sw").unwrap_or(1.))),
            stroke_over: v.get("of").and_then(Value::as_bool) != Some(false),
            justify: v.get("j").and_then(Value::as_i64).unwrap_or(0),
            caps: v.get("ca").and_then(Value::as_i64).unwrap_or(0),
            tracking: num("tr").unwrap_or(0.),
            shift: num("ls").unwrap_or(0.),
            wrap: pair("sz"),
            position: pair("ps"),
        })
    }
}

/// アニメーターが値を変える文字の範囲。
#[derive(Clone, Debug)]
struct Selector {
    start: Prop,
    end: Prop,
    offset: Prop,
    ease_high: Prop,
    ease_low: Prop,
    smooth: Prop,
    amount: Prop,
    shape: i64,
    /// 範囲を割合（%）ではなく文字の番号で表す。
    by_index: bool,
    /// 数える単位（1 は文字、2 は空白を除く文字、3 は単語、4 は行）。
    based: i64,
    shuffled: bool,
}

/// 文字の書式と変形を、選んだ範囲だけ変えるもの。
#[derive(Clone, Debug)]
struct Animator {
    selector: Selector,
    /// 変える項目（JSON の名前）と値。
    style: HashMap<String, Prop>,
}

/// アニメーターで変えられる項目。
const STYLES: [&str; 25] = [
    "r", "rx", "ry", "rz", "sk", "sa", "s", "a", "o", "p", "sw", "sc", "sh", "ss", "sb", "so",
    "fc", "fh", "fs", "fb", "fo", "t", "bl", "ls", "nm",
];

impl Animator {
    fn parse(cx: Cx, v: &Value) -> Result<Self, Error> {
        let s = v.get("s").unwrap_or(&Value::Null);
        let int = |name: &str, d: i64| s.get(name).and_then(Value::as_i64).unwrap_or(d);
        if int("t", 0) == 1 {
            return Err(Error::Unsupported(
                "テキストの範囲を選ぶエクスプレッション".into(),
            ));
        }
        let or = |name: &str, d: f64| match s.get(name) {
            Some(p) => Prop::parse(cx, p),
            None => Ok(Prop::fixed([d])),
        };
        let mut style = HashMap::new();
        for (name, value) in v.get("a").and_then(Value::as_object).into_iter().flatten() {
            if !STYLES.contains(&name.as_str()) {
                return Err(Error::Unsupported(format!("テキストのアニメーター {name}")));
            }
            if value.is_object() {
                style.insert(name.clone(), Prop::parse(cx, value)?);
            }
        }
        Ok(Animator {
            selector: Selector {
                start: or("s", 0.)?,
                end: or("e", 100.)?,
                offset: or("o", 0.)?,
                ease_high: or("xe", 0.)?,
                ease_low: or("ne", 0.)?,
                smooth: or("sm", 100.)?,
                amount: or("a", 100.)?,
                shape: int("sh", 1),
                by_index: int("r", 1) == 2,
                based: int("b", 1),
                shuffled: int("rn", 0) == 1,
            },
            style,
        })
    }
}

impl Selector {
    /// 全部で `total` 個のうち `n` 番目に、値をどれだけ（0〜1）掛けるか。
    fn weight(&self, frame: f64, n: usize, total: usize) -> f64 {
        let unit = if self.by_index {
            1.
        } else {
            total as f64 / 100.
        };
        let o = self.offset.scalar(frame) * unit;
        let (s, e) = (
            self.start.scalar(frame) * unit + o,
            self.end.scalar(frame) * unit + o,
        );
        let (s, e) = (s.min(e), s.max(e));
        let n = n as f64;
        let ramp = || ((0.5 + n - s) / (e - s)).clamp(0., 1.);
        let within = || (n + 0.5 - s).clamp(0., e - s);
        let raw = match self.shape {
            2 if e == s => f64::from(n >= e),
            2 => ramp(),
            3 if e == s => f64::from(n < e),
            3 => 1. - ramp(),
            4..=6 if e == s => 0.,
            4 => 1. - (2. * ramp() - 1.).abs(),
            5 => {
                let half = (e - s) / 2.;
                (1. - ((within() - half) / half).powi(2)).max(0.).sqrt()
            }
            6 => (1. - (std::f64::consts::TAU * within() / (e - s)).cos()) / 2.,
            _ if n < s.floor() => 0.,
            _ if n < s => (e.min(1.) - (s - n)).clamp(0., 1.),
            _ => (e - n).clamp(0., 1.),
        };
        let (low, high) = (
            self.ease_low.scalar(frame) / 100.,
            self.ease_high.scalar(frame) / 100.,
        );
        let curve = [
            low.max(0.),
            (-low).max(0.),
            1. - high.max(0.),
            1. + high.min(0.),
        ];
        let mut share = cubic_bezier(curve, raw);
        let smooth = self.smooth.scalar(frame) / 100.;
        if smooth != 1. {
            let from = 0.5 - smooth * 0.5;
            share = match share < from {
                true => 0.,
                false => ((share - from) / smooth.max(1e-8)).min(1.),
            };
        }
        share * self.amount.scalar(frame) / 100.
    }
}

/// 文字を並べる線。
#[derive(Clone, Debug)]
struct Follow {
    /// 線にするマスクの番号。
    mask: usize,
    first: Prop,
    last: Prop,
    reverse: Prop,
    justify: Prop,
    perpendicular: Prop,
}

#[derive(Clone, Debug)]
pub(crate) struct Text {
    pub(crate) fonts: Arc<Fonts>,
    documents: Vec<(f64, Document)>,
    /// 文字列を決めるエクスプレッション。
    source: Option<Box<Expr>>,
    animators: Vec<Animator>,
    follow: Option<Follow>,
    /// 変形の中心を、まとまりの幅と高さに対してずらす割合（%）。
    align: Prop,
    /// 変形の中心を決めるまとまり（1 は文字、2 は単語、3 は行、4 は全体）。
    grouping: i64,
}

impl Text {
    pub(crate) fn parse(cx: Cx, v: &Value, fonts: Arc<Fonts>) -> Result<Self, Error> {
        let d = v.get("d").ok_or(Error::Format("テキストに d がない"))?;
        let documents = match d.get("k").and_then(Value::as_array) {
            Some(keys) => keys
                .iter()
                .map(|key| {
                    let s = key.get("s").ok_or(Error::Format("テキストに s がない"))?;
                    Ok((time(key).unwrap_or(0.), Document::parse(s, &fonts)?))
                })
                .collect::<Result<Vec<_>, Error>>()?,
            // 古い書き出し元は、キーフレームにせずに書く
            None => vec![(0., Document::parse(d, &fonts)?)],
        };
        let first = documents
            .first()
            .ok_or(Error::Format("テキストのキーフレームが空"))?;
        let source = match d.get("x").and_then(Value::as_str) {
            Some(x) => Some(Box::new(Expr::text(cx, d, x, first.1.text.clone())?)),
            None => None,
        };
        for (_, document) in documents.iter().filter(|_| source.is_none()) {
            for (c, _) in clusters(document) {
                if !c.starts_with(char::is_whitespace)
                    && !is_break(&c)
                    && fonts.glyph(document.font, &c).is_none()
                {
                    let font = &fonts.list[document.font].name;
                    return Err(Error::Unsupported(format!(
                        "形のない文字「{c}」（フォント {font}）"
                    )));
                }
            }
        }
        // 文字を並べる線の値は、数だけが書かれていることもある
        let follow = match v.get("p").filter(|p| p.get("m").is_some()) {
            Some(p) => {
                let or = |name: &str| match p.get(name) {
                    Some(v) => Prop::parse(cx, v),
                    None => Ok(Prop::fixed([0.])),
                };
                Some(Follow {
                    mask: p["m"].as_u64().unwrap_or(0) as usize,
                    first: or("f")?,
                    last: or("l")?,
                    reverse: or("r")?,
                    justify: or("a")?,
                    perpendicular: or("p")?,
                })
            }
            None => None,
        };
        let m = v.get("m").unwrap_or(&Value::Null);
        Ok(Text {
            fonts,
            documents,
            source,
            animators: (v.get("a").and_then(Value::as_array).into_iter().flatten())
                .map(|a| Animator::parse(cx, a))
                .collect::<Result<_, _>>()?,
            follow,
            align: match m.get("a") {
                Some(a) => Prop::parse(cx, a)?,
                None => Prop::fixed([0., 0.]),
            },
            grouping: m.get("g").and_then(Value::as_i64).unwrap_or(1),
        })
    }
}

/// 改行（Lottie では CR か ETX）。
fn is_break(c: &str) -> bool {
    matches!(c, "\r" | "\n" | "\u{3}")
}

/// 文字列を、1 つの文字として扱うまとまりに分ける。2 つ目は、文字の大きさに掛ける倍率（小型の大文字）。
fn clusters(document: &Document) -> Vec<(String, f64)> {
    let regional = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let attached = |c: char| {
        matches!(c,
            '\u{300}'..='\u{36F}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{E0020}'..='\u{E007F}' | '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}'
            | '\u{93E}'..='\u{94F}' | '\u{951}'..='\u{957}' | '\u{962}' | '\u{963}')
    };
    let mut out: Vec<(String, f64)> = Vec::new();
    for c in document.text.chars() {
        if let Some((last, _)) = out.last_mut() {
            let flag = regional(c) && last.chars().count() == 1 && last.starts_with(regional);
            if attached(c) || flag || last.ends_with('\u{200D}') {
                last.push(c);
                continue;
            }
        }
        let small = document.caps == 2 && c.is_lowercase();
        let text = match small || document.caps == 1 {
            true => c.to_uppercase().collect(),
            false => c.to_string(),
        };
        out.push((text, if small { 0.8 } else { 1. }));
    }
    out
}

/// 並べる途中の 1 文字。
struct Slot {
    text: String,
    scale: f64,
    width: f64,
    line: usize,
    newline: bool,
    /// 変形の中心を決めるまとまりの、番号、幅、後ろに続く長さと、まとまりの始まりからの距離。
    group: usize,
    group_width: f64,
    extra: f64,
    before: f64,
    /// アニメーターごとの、数える単位での番号。
    counts: Vec<usize>,
}

/// 置く場所の決まった 1 文字。
pub(crate) struct Letter<'a> {
    pub(crate) outline: Outline<'a>,
    /// 大きさ 100 での形に掛ける倍率。
    pub(crate) scale: f64,
    /// 文字の座標から、層の座標への変形。
    pub(crate) place: Affine,
    pub(crate) opacity: f64,
    pub(crate) fill: Option<[f64; 4]>,
    pub(crate) stroke: Option<([f64; 4], f64)>,
    pub(crate) stroke_over: bool,
    /// ぼかす幅（層の座標での標準偏差）。
    pub(crate) blur: f64,
}

/// 並べた文字の行。
struct Lines {
    slots: Vec<Slot>,
    widths: Vec<f64>,
    /// 数える単位の総数（アニメーターごと）。
    totals: Vec<usize>,
}

impl Text {
    /// 文字の形として使うプリコンポと、使う回数。
    pub(crate) fn comps(&self) -> Vec<(&str, f64)> {
        // 式で決める文字列には、どの文字も現れうる
        if self.source.is_some() {
            let all = self.fonts.chars.values().filter_map(|g| match &g.kind {
                GlyphKind::Comp(comp) => Some((comp.id.as_str(), 1.)),
                GlyphKind::Shapes(_) => None,
            });
            return all.collect();
        }
        let mut most: HashMap<&str, f64> = HashMap::new();
        for (_, document) in &self.documents {
            let mut own: HashMap<&str, f64> = HashMap::new();
            for (c, _) in clusters(document) {
                if let Some((_, Outline::Comp(comp))) = self.fonts.glyph(document.font, &c) {
                    *own.entry(&comp.id).or_default() += 1.;
                }
            }
            for (id, count) in own {
                let most = most.entry(id).or_default();
                *most = most.max(count);
            }
        }
        most.into_iter().collect()
    }

    fn document(&self, frame: f64) -> Document {
        let next = self.documents.partition_point(|(t, _)| *t <= frame);
        let mut document = self.documents[next.saturating_sub(1)].1.clone();
        if let Some(source) = &self.source {
            document.text = source.string(frame);
        }
        document
    }

    /// 折り返しを入れた文字の並び。
    fn wrapped(&self, d: &Document) -> Vec<(String, f64)> {
        let text = clusters(d);
        let Some((limit, _)) = d.wrap else {
            return text;
        };
        let spacing = d.tracking / 1000. * d.size;
        let mut out: Vec<(String, f64)> = Vec::with_capacity(text.len());
        // `space` は、行の最後の空白の、`text` と `out` での番号
        let (mut width, mut space, mut n) = (0., None, 0);
        while let Some((c, scale)) = text.get(n) {
            let len = self.fonts.glyph(d.font, c).map_or(0., |g| g.0) * d.size / 100. * scale;
            if is_break(c) {
                (width, space) = (0., None);
            } else if c != " " && width + len > limit && width > 0. {
                // 最後の空白か、なければこの文字の前で改行し、その後から並べ直す
                if let Some((from, to)) = space {
                    n = from + 1;
                    out.truncate(to);
                }
                out.push(("\r".into(), 1.));
                (width, space) = (0., None);
                continue;
            } else {
                if c == " " {
                    space = Some((n, out.len()));
                }
                width += len + spacing;
            }
            out.push((c.clone(), *scale));
            n += 1;
        }
        out
    }

    fn lines(&self, d: &Document) -> Lines {
        let spacing = d.tracking / 1000. * d.size;
        let mut slots: Vec<Slot> = Vec::new();
        let (mut widths, mut width, mut spaces) = (Vec::new(), -spacing, 0.);
        let text = self.wrapped(d);
        let last = text.len().saturating_sub(1);
        // まとまりの途中の幅と、その最初の文字
        let (mut size, mut first, mut group) = (0., 0, 0);
        for (n, (c, scale)) in text.into_iter().enumerate() {
            let newline = is_break(&c);
            let len = match newline {
                true => 0.,
                false => self.fonts.glyph(d.font, &c).map_or(0., |g| g.0) * d.size / 100. * scale,
            };
            let line = widths.len();
            if newline {
                widths.push(width);
                (width, spaces) = (-2. * spacing, 0.);
            }
            if c == " " {
                spaces += len + spacing;
            } else {
                width += len + spacing + spaces;
                spaces = 0.;
            }
            let ends = match self.grouping {
                2 => newline || c == " " || n == last,
                3 => newline || n == last,
                4 => n == last,
                _ => true,
            };
            let joined = matches!(self.grouping, 2..=4);
            slots.push(Slot {
                text: if newline { String::new() } else { c },
                scale,
                width: len,
                line,
                newline,
                group,
                group_width: len,
                extra: 0.,
                before: size,
                counts: Vec::new(),
            });
            if joined {
                size += len;
            }
            if self.grouping == 4 && newline {
                size = 0.;
            }
            if ends {
                if joined {
                    let blank = newline || slots[n].text == " ";
                    let whole = if blank { size - len } else { size };
                    for slot in &mut slots[first..=n] {
                        (slot.group_width, slot.extra, slot.group) = (whole, len, group);
                    }
                }
                (first, size) = (n + 1, 0.);
                group += 1;
            }
        }
        widths.push(width);
        if self.grouping == 4 {
            let widest = widths.iter().copied().fold(0., f64::max);
            slots.iter_mut().for_each(|s| s.group_width = widest);
        }
        let mut totals = Vec::new();
        for (seed, animator) in self.animators.iter().enumerate() {
            let mut count = 0;
            for slot in &mut slots {
                slot.counts.push(count);
                let blank = slot.text == " ";
                let step = match animator.selector.based {
                    2 => !slot.newline && !blank,
                    3 => slot.newline || blank,
                    4 => slot.newline,
                    _ => !slot.newline,
                };
                count += usize::from(step);
            }
            // 単語と行は、区切りの後ろにも 1 つある
            let open = slots.last().is_some_and(|s| !s.newline && s.text != " ");
            if matches!(animator.selector.based, 3 | 4) && open {
                count += 1;
            }
            if animator.selector.shuffled {
                let order = shuffled(count, seed);
                for slot in &mut slots {
                    let own = slot.counts[seed].min(count.saturating_sub(1));
                    slot.counts[seed] = order.get(own).copied().unwrap_or(0);
                }
            }
            totals.push(count);
        }
        Lines {
            slots,
            widths,
            totals,
        }
    }

    /// `frame` での文字の並び。`masks` は、同じ層のマスク（文字を並べる線に使う）。
    pub(crate) fn letters(&self, frame: f64, masks: &[Mask]) -> Vec<Letter<'_>> {
        let d = self.document(frame);
        let Lines {
            slots,
            widths,
            totals,
        } = self.lines(&d);
        let align = self.align.point(frame);
        let track = (self.follow.as_ref())
            .and_then(|f| Some((f, Track::new(f, masks.get(f.mask)?, frame)?)));
        let spacing = d.tracking / 1000. * d.size;
        let rise = d.size * 1.2 * 0.714;
        let widest = widths.iter().copied().fold(f64::MIN, f64::max);
        let box_width = d.wrap.map_or(widest, |(w, _)| w);
        let left = match (d.wrap, d.justify) {
            (None, 1) => -widest,
            (None, 2) => -widest / 2.,
            _ => 0.,
        };
        let weight = |slot: &Slot, k: usize| {
            self.animators[k]
                .selector
                .weight(frame, slot.counts[k], totals[k])
        };
        // アニメーターの値と、その文字に掛ける割合
        let values = |slot: &Slot, name: &str| -> Vec<(Vec<f64>, f64)> {
            (self.animators.iter().enumerate())
                .filter_map(|(k, a)| Some((a.style.get(name)?.at(frame), weight(slot, k))))
                .filter(|(_, share)| *share != 0.)
                .collect()
        };
        let sum = |slot: &Slot, name: &str| -> f64 {
            (values(slot, name).iter())
                .map(|(v, w)| nth(v, 0, 0.) * w)
                .sum()
        };
        // 字間のアニメーターで伸びた長さの分、中央と右に揃えた行をずらす
        let mut grown = vec![0.; widths.len()];
        let mut started = vec![false; widths.len()];
        for slot in slots.iter().filter(|s| !s.newline) {
            if std::mem::replace(&mut started[slot.line], true) || d.justify != 0 {
                grown[slot.line] += sum(slot, "t");
            }
        }
        let start = track.as_ref().map_or(0., |(f, _)| f.first.scalar(frame));
        let (mut x, mut y, mut along) = (0., 0., start);
        let (mut line, mut group, mut first_line) = (usize::MAX, usize::MAX, true);
        let mut out = Vec::new();
        for (n, slot) in slots.iter().enumerate() {
            if slot.newline {
                x = 0.;
                // 1 行目の後だけ 1 広いのは、lottie-web と同じ
                y += d.line_height + if first_line { 1. } else { 0. };
                if let Some(next) = slots.get(n + 1) {
                    y += (values(next, "ls").iter())
                        .map(|(v, w)| nth(v, 1, nth(v, 0, 0.)) * w)
                        .sum::<f64>();
                }
                (along, first_line) = (start, false);
                continue;
            }
            let mut m = Matrix::IDENTITY;
            let shift = align.x * slot.group_width * 0.005;
            let mut spot = None;
            if let Some((f, track)) = &track {
                if line != slot.line {
                    let rest = track.length - widths[slot.line];
                    along += match d.justify {
                        1 => rest,
                        2 => rest / 2.,
                        _ => 0.,
                    };
                    line = slot.line;
                }
                if group != slot.group {
                    along += slots.get(group).map_or(0., |s| s.extra) + slot.group_width / 2.;
                    group = slot.group;
                }
                along += shift;
                if f.justify.scalar(frame) != 0. {
                    let ends = [&slots[0], &slots[slots.len() - 1]].map(|s| s.group_width / 2.);
                    let rest = track.length + f.last.scalar(frame) - start - ends[0] - ends[1];
                    along = start + ends[0] + rest * group as f64 / (slots.len().max(2) - 1) as f64;
                }
                let ahead = sum(slot, "p") + sum(slot, "a");
                spot = Some(track.at(along + ahead));
            }
            let center = slot.group_width / 2. - slot.before;
            m = m.translate([-center - shift, -align.y * rise * 0.01, 0.]);
            let tracked = sum(slot, "t");
            if x != 0. || d.justify != 0 {
                if track.is_some() {
                    along += tracked;
                } else {
                    x += tracked;
                }
            }
            for (a, w) in values(slot, "a") {
                m = m.translate([-nth(&a, 0, 0.) * w, -nth(&a, 1, 0.) * w, nth(&a, 2, 0.) * w]);
            }
            for (s, w) in values(slot, "s") {
                let grow = |k: usize| 1. + (nth(&s, k, 100.) / 100. - 1.) * w;
                m = m.scale([grow(0), grow(1), 1.]);
            }
            let (mut opacity, mut alphas) = (1., [1., 1.]);
            let mut stroke_width = d.stroke.map_or(0., |s| s.1);
            let mut colors = [d.fill, d.stroke.map(|s| s.0)];
            for (k, animator) in self.animators.iter().enumerate() {
                let w = weight(slot, k);
                if w == 0. {
                    continue;
                }
                let get = |name: &str| animator.style.get(name).map(|p| p.at(frame));
                let one = |name: &str| get(name).map(|v| nth(&v, 0, 0.));
                if let Some(skew) = one("sk") {
                    m = m.then(skewed(skew * w, one("sa").unwrap_or(0.) * w).into());
                }
                let turn = |name: &str| one(name).unwrap_or(0.).to_radians() * w;
                m = m
                    .rotate_z(-turn("r") - turn("rz"))
                    .rotate_y(turn("ry"))
                    .rotate_x(turn("rx"));
                // 割合を 2 回掛けるのは、lottie-web と同じ
                if let Some(o) = one("o") {
                    opacity += (o / 100. * w - opacity) * w;
                }
                stroke_width += one("sw").unwrap_or(0.) * w;
                for (part, names) in [
                    ["fc", "fh", "fs", "fb", "fo"],
                    ["sc", "sh", "ss", "sb", "so"],
                ]
                .into_iter()
                .enumerate()
                {
                    if let (Some(to), None) = (get(names[0]), colors[part]) {
                        // 色のない塗りと線は、アニメーターの色で現れる
                        colors[part] = Some(std::array::from_fn(|k| nth(&to, k, 0.)));
                    } else if let (Some(to), Some(c)) = (get(names[0]), &mut colors[part]) {
                        (0..3).for_each(|k| c[k] += (nth(&to, k, 0.) - c[k]) * w);
                    }
                    let [hue, saturation, value] =
                        [(names[1], 360.), (names[2], 100.), (names[3], 100.)]
                            .map(|(name, unit)| one(name).unwrap_or(0.) / unit * w);
                    if let Some(c) = &mut colors[part]
                        && (hue != 0. || saturation != 0. || value != 0.)
                    {
                        *c = shift_hsv(*c, hue, saturation, value);
                    }
                    if let Some(o) = one(names[4]) {
                        alphas[part] += (o / 100. - alphas[part]) * w;
                    }
                }
            }
            for (p, w) in values(slot, "p") {
                let across = if spot.is_some() { 0. } else { nth(&p, 0, 0.) };
                m = m.translate([across * w, nth(&p, 1, 0.) * w, -nth(&p, 2, 0.) * w]);
            }
            m = m.translate([0., -d.shift + align.y * rise * 0.01, 0.]);
            if let (Some((f, _)), Some((at, angle))) = (&track, spot) {
                m = m.translate([0., y, 0.]);
                if f.perpendicular.scalar(frame) != 0. {
                    m = m.rotate_z(-angle);
                }
                m = m.translate([at.x, at.y, 0.]);
                along -= shift;
                if slots.get(n + 1).is_some_and(|next| next.group != group) {
                    along += slot.group_width / 2. + spacing;
                }
            } else {
                let slack = box_width - widths[slot.line];
                let (indent, stretch) = self.justify(&d, &slots, slot.line, slack, widths.len());
                let indent = indent
                    + match d.justify {
                        1 => -grown[slot.line],
                        2 => -grown[slot.line] / 2.,
                        _ => 0.,
                    };
                let (px, py) = d.position.unwrap_or_default();
                let ascent = match d.position {
                    Some(_) => self.fonts.list[d.font].ascent * d.size / 100.,
                    None => 0.,
                };
                m = m.translate([x + px + left + indent + center + shift, y + py + ascent, 0.]);
                x += slot.width + spacing;
                if slot.text == " " {
                    x += stretch;
                }
            }
            let Some((_, outline)) = self.fonts.glyph(d.font, &slot.text) else {
                continue;
            };
            let paint = |part: usize| {
                let c: Option<[f64; 3]> = colors[part];
                c.map(|[r, g, b]| [r, g, b, alphas[part].clamp(0., 1.)])
            };
            out.push(Letter {
                outline,
                scale: d.size / 100. * slot.scale,
                place: m.flat(),
                opacity: opacity.clamp(0., 1.),
                fill: paint(0),
                stroke: paint(1).map(|c| (c, stroke_width)).filter(|(_, w)| *w > 0.),
                stroke_over: d.stroke_over,
                blur: sum(slot, "bl").max(0.) * crate::effect::BLUR,
            });
        }
        out
    }

    /// 枠の中での揃え方。行の左端の位置と、空白 1 つを広げる長さ。
    fn justify(
        &self,
        d: &Document,
        slots: &[Slot],
        line: usize,
        slack: f64,
        lines: usize,
    ) -> (f64, f64) {
        // 段落の最後の行は、両端に揃えない
        let last = line + 1 == lines;
        match d.justify {
            1 => (slack, 0.),
            2 => (slack / 2., 0.),
            3..=6 if d.wrap.is_some() => {
                if last && d.justify != 6 {
                    let indent = match d.justify {
                        4 => slack,
                        5 => slack / 2.,
                        _ => 0.,
                    };
                    return (indent, 0.);
                }
                let row = || slots.iter().filter(|s| s.line == line && !s.newline);
                // 行の終わりの空白は、幅に数えていない
                let trailing = row().rev().take_while(|s| s.text == " ").count();
                let blanks = row().filter(|s| s.text == " ").count() - trailing;
                match blanks {
                    0 => (0., 0.),
                    n => (0., slack / n as f64),
                }
            }
            _ => (0., 0.),
        }
    }
}

/// 0 から `count` までを並べ替えたもの。毎回同じ順にする（フレームごとに変わらないように）。
fn shuffled(count: usize, seed: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let mut state = seed as u64 ^ 0x9E37_79B9_7F4A_7C15;
    for n in (1..count).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        order.swap(n, (state >> 33) as usize % (n + 1));
    }
    order
}

/// 色相、彩度、明度（どれも 0〜1）を足す。
fn shift_hsv([r, g, b]: [f64; 3], hue: f64, saturation: f64, value: f64) -> [f64; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = match () {
        _ if d == 0. => 0.,
        _ if max == r => (g - b) / d,
        _ if max == g => (b - r) / d + 2.,
        _ => (r - g) / d + 4.,
    } / 6.;
    let s = if max == 0. { 0. } else { d / max };
    let h = (h + hue).rem_euclid(1.) * 6.;
    let (s, v) = ((s + saturation).clamp(0., 1.), (max + value).clamp(0., 1.));
    [5., 3., 1.].map(|n: f64| {
        let k = (n + h).rem_euclid(6.);
        v - v * s * k.min(4. - k).clamp(0., 1.)
    })
}

/// 文字を並べる線を、折れ線にしたもの。
struct Track {
    points: Vec<(f64, Point)>,
    length: f64,
    closed: bool,
}

impl Track {
    fn new(follow: &Follow, mask: &Mask, frame: f64) -> Option<Self> {
        const STEPS: usize = 64;
        let shape = mask.path.at(frame);
        let mut path = shape.to_bez();
        if follow.reverse.scalar(frame) != 0. {
            path = crate::modify::reverse(&path);
        }
        let mut points: Vec<(f64, Point)> = Vec::new();
        let mut length = 0.;
        for segment in path.segments() {
            for n in 0..=STEPS {
                let p = segment.eval(n as f64 / STEPS as f64);
                if let Some((_, last)) = points.last() {
                    if last.distance(p) == 0. {
                        continue;
                    }
                    length += last.distance(p);
                }
                points.push((length, p));
            }
        }
        (points.len() > 1).then_some(Track {
            points,
            length,
            closed: shape.closed,
        })
    }

    /// 始点から `along` 進んだ点と、そこで進む向き（ラジアン）。端より先は、端の向きのまま延ばす。
    fn at(&self, along: f64) -> (Point, f64) {
        let along = match self.closed {
            true => along.rem_euclid(self.length),
            false => along,
        };
        let next = self.points.partition_point(|(len, _)| *len <= along);
        let next = next.clamp(1, self.points.len() - 1);
        let ((l0, p0), (l1, p1)) = (self.points[next - 1], self.points[next]);
        let p = p0 + (p1 - p0) * ((along - l0) / (l1 - l0));
        (p, (p1 - p0).atan2())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 色相を 1/3 周ずつ回すと、赤、緑、青の値が入れ替わる。0 と 1 周では変わらない。
    #[test]
    fn hues_rotate_every_color() {
        let steps = || (0..=4).map(|n| f64::from(n) / 4.);
        for r in steps() {
            for (g, b) in steps().flat_map(|g| steps().map(move |b| (g, b))) {
                for (hue, want) in [
                    (0., [r, g, b]),
                    (1., [r, g, b]),
                    (1. / 3., [b, r, g]),
                    (-1. / 3., [g, b, r]),
                ] {
                    let got = shift_hsv([r, g, b], hue, 0., 0.);
                    let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9);
                    assert!(near, "{:?} {hue}: {got:?}", [r, g, b]);
                }
            }
        }
    }
}
