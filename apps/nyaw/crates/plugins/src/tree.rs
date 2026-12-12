//! 描画木: プラグインの `render` が返すテーブルを検査して [`Node`] にし、`design` の部品で描く。
//! プラグインの値は実行時には型が保証されないので、ここで種類・属性・大きさを確かめる。

use std::sync::Arc;

use design::components::{self, Variant};
use design::{Theme, font_size, icons, spacing};
use gpui::{
    AnyElement, App, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, RenderImage, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder, px, rgba,
};
use mlua::{Function, Table, Value};

/// 1 つの木の部品の数の上限と、入れ子の深さの上限。
const MAX_NODES: usize = 2000;
const MAX_DEPTH: usize = 32;
/// 1 つの文字列の属性の長さの上限と、木の文字列の合計の上限（バイト）。
const MAX_STRING: usize = 4096;
const MAX_BYTES: usize = 256 << 10;
/// 大きさの属性（`width`、`size`）の上限（px）。
const MAX_LENGTH: f64 = 4096.0;
/// 文字盤の図形の、中心からの距離の上限（半径に対する割合）。
const MAX_REACH: f64 = 4.0;
/// `ui.progress` のトラックの太さと、押せる範囲の高さ（px）。
const PROGRESS_BAR_PX: f32 = 6.0;
const PROGRESS_HIT_PX: f32 = 32.0;
/// `ui.image` の `dim` で画像に重ねる、背景の色の濃さ（0..=255）。
const DIM: u32 = 0x8c;
/// `glass` のボタンを押したときなどに付く背景の濃さ。画像の上でも見えるよう、反対のテーマの色を使う。
const GLASS_OPACITY: f32 = 0.125;

/// 並べる部品の、横（`row`）または縦（`column`）と直交する向きの揃え方と、並べる向きの詰め方。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Start,
    Center,
    End,
    /// 詰め方だけ: 両端に寄せて間を空ける。
    Between,
}

/// 部品の中で使うテーマ（背景の画像の明暗に合わせるとき）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Light,
    Dark,
}

/// `ui.image` で出せる画像（`media:` は `media` の権限が要る）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageSource {
    /// 再生中のメディアのジャケット。
    Art,
    /// ジャケットをぼかした背景。
    Backdrop,
    /// 再生中のアプリのアイコン。
    AppIcon,
}

impl ImageSource {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "media:art" => ImageSource::Art,
            "media:backdrop" => ImageSource::Backdrop,
            "media:app-icon" => ImageSource::AppIcon,
            _ => return None,
        })
    }
}

/// 描くときに `ui.image` へ渡す画像（無いものは `None`）。
#[derive(Default, Clone)]
pub struct Images {
    pub art: Option<Arc<RenderImage>>,
    pub backdrop: Option<Arc<RenderImage>>,
    pub app_icon: Option<Arc<RenderImage>>,
}

impl Images {
    fn get(&self, source: ImageSource) -> Option<Arc<RenderImage>> {
        match source {
            ImageSource::Art => self.art.clone(),
            ImageSource::Backdrop => self.backdrop.clone(),
            ImageSource::AppIcon => self.app_icon.clone(),
        }
    }
}

#[derive(Debug)]
pub enum Node {
    Stack {
        row: bool,
        gap: f32,
        children: Vec<Node>,
        /// 並べる向きと直交する向きの揃え方と、並べる向きの詰め方。
        align: Option<Align>,
        justify: Option<Align>,
        /// 親の大きさいっぱいに広げる。
        fill: bool,
        padding: f32,
        width: Option<f32>,
        tone: Option<Tone>,
    },
    /// 子を重ねる（後の子ほど手前）。子はどれも重ねる範囲いっぱいに広がる。
    Layers {
        children: Vec<Node>,
        tone: Option<Tone>,
    },
    Text {
        /// テストが `debug_selector` で探すための名前（任意）。
        id: Option<String>,
        text: String,
        size: f32,
        bold: bool,
        color: Color,
        /// 収まらなければ末尾を省く。
        truncate: bool,
        max_width: Option<f32>,
    },
    Image {
        src: ImageSource,
        /// 一辺の長さ。省くと、親の大きさいっぱいに広げて切り抜く。
        size: Option<f32>,
        rounded: bool,
        /// 文字が読めるよう、背景の色を重ねて暗く（明るく）する。
        dim: bool,
        /// 画像が無いときに代わりに出すアイコン（省くと何も出さない）。
        fallback: Option<&'static design::Icon>,
        /// 角の丸みと代わりのアイコンの大きさに掛ける倍率（文字盤を縮めて描くとき。ページでは 1）。
        scale: f32,
    },
    /// 進み具合のバー。`on_seek` があれば、押した位置（0..=1）を渡す。
    Progress {
        id: String,
        value: f32,
        on_seek: Option<Function>,
    },
    Icon {
        icon: &'static design::Icon,
        size: f32,
        color: Color,
    },
    Button {
        id: String,
        label: String,
        icon: Option<&'static design::Icon>,
        /// アイコンの代わりに出す画像（無ければ `icon`）。
        image: Option<ImageSource>,
        variant: Variant,
        /// `glass`: 画像の上に置くゴーストのボタン。
        glass: bool,
        tooltip: Option<String>,
        disabled: bool,
        on_press: Option<Function>,
    },
    Switch {
        id: String,
        on: bool,
        on_change: Option<Function>,
    },
    Slider {
        id: String,
        value: f32,
        on_change: Option<Function>,
    },
    /// 文字の入力欄。値はプラグインが持ち、打つたびに新しい値を `on_change` に渡す（描き直すと、渡した値が出る）。
    Input {
        id: String,
        value: String,
        placeholder: Option<String>,
        /// 打った文字を伏せて出す（パスワード）。
        secret: bool,
        on_change: Option<Function>,
        /// Enter を押したとき、今の値を渡す。
        on_submit: Option<Function>,
    },
    /// 文字盤の図形（文字盤でだけ使える）。文字盤全体（`ui.layers` の中なら、その範囲）に重ねて描く。
    Shape {
        shape: Shape,
        color: Color,
        /// 不透明度（0〜1）。
        opacity: f32,
        /// 太さと半径に掛ける倍率（文字盤を縮めて描くとき）。
        scale: f32,
    },
}

/// 文字盤の図形（[`design::dial::Pen`] で描く）。方向は 12 時から時計回りの周の割合、中心からの距離は半径に対する割合、
/// 太さと半径は文字盤の座標（400px 四方）での px。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// 方向 `turn` の、中心からの距離 `from`〜`to` の線（針や目盛り）。
    Hand {
        turn: f32,
        from: f32,
        to: f32,
        width: f32,
        rounded: bool,
    },
    /// 方向 `turn`・距離 `reach` を中心とする円。
    Dot { turn: f32, reach: f32, radius: f32 },
    /// 距離 `reach` の円周の、方向 `from` から `to` までの円弧（進み具合のリング）。
    Arc {
        from: f32,
        to: f32,
        reach: f32,
        width: f32,
        rounded: bool,
    },
}

/// 文字とアイコンの色（テーマの役割）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Color {
    NeutralText,
    NeutralTextLow,
    AccentText,
    DangerText,
    /// 塗りのアクセントカラー（文字盤の秒針など）。
    AccentSolid,
}

impl Color {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "neutral_text" => Color::NeutralText,
            "neutral_text_low" => Color::NeutralTextLow,
            "accent_text" => Color::AccentText,
            "danger_text" => Color::DangerText,
            "accent_solid" => Color::AccentSolid,
            _ => return None,
        })
    }

    fn of(self, t: &Theme) -> u32 {
        match self {
            Color::NeutralText => t.neutral_text,
            Color::NeutralTextLow => t.neutral_text_low,
            Color::AccentText => t.accent_text,
            Color::DangerText => t.danger_text,
            Color::AccentSolid => t.accent_solid,
        }
    }
}

/// プラグインが名前で選べるアイコン。ここに書いたものだけがバイナリに入る（`design` の build_icons.rs）。
pub const ICONS: &[(&str, &design::Icon)] = &[
    ("app-window", &icons::APP_WINDOW),
    ("arrow-clockwise", &icons::ARROW_CLOCKWISE),
    ("bell", &icons::BELL),
    ("broadcast", &icons::BROADCAST),
    ("camera", &icons::CAMERA),
    ("caret-left", &icons::CARET_LEFT),
    ("caret-right", &icons::CARET_RIGHT),
    ("check", &icons::CHECK),
    ("clock", &icons::CLOCK),
    ("gear", &icons::GEAR),
    ("heart", &icons::HEART),
    ("house", &icons::HOUSE),
    ("info", &icons::INFO),
    ("link", &icons::LINK),
    ("microphone", &icons::MICROPHONE),
    ("minus", &icons::MINUS),
    ("music-note", &icons::MUSIC_NOTE),
    ("music-notes", &icons::MUSIC_NOTES),
    ("palette", &icons::PALETTE),
    ("pause", &icons::PAUSE),
    ("play", &icons::PLAY),
    ("playlist", &icons::PLAYLIST),
    ("plus", &icons::PLUS),
    ("puzzle-piece", &icons::PUZZLE_PIECE),
    ("qr-code", &icons::QR_CODE),
    ("record", &icons::RECORD),
    ("skip-back", &icons::SKIP_BACK),
    ("skip-forward", &icons::SKIP_FORWARD),
    ("speaker-high", &icons::SPEAKER_HIGH),
    ("star", &icons::STAR),
    ("timer", &icons::TIMER),
    ("video-camera", &icons::VIDEO_CAMERA),
    ("warning", &icons::WARNING),
    ("x", &icons::X),
];

pub(crate) fn icon(name: &str) -> Result<&'static design::Icon, String> {
    ICONS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, i)| *i)
        .ok_or_else(|| format!("unknown icon {name:?}"))
}

fn text_size(name: &str) -> Option<f32> {
    Some(match name {
        "sm" => font_size::SM,
        "md" => font_size::MD,
        "lg" => font_size::LG,
        "xl" => 32.0,
        "xxl" => 48.0,
        _ => return None,
    })
}

fn gap(name: &str) -> Option<f32> {
    Some(match name {
        "none" => 0.0,
        "xs" => spacing::XS,
        "sm" => spacing::SM,
        "md" => spacing::MD,
        "lg" => spacing::LG,
        "xl" => spacing::XL,
        _ => return None,
    })
}

struct Parser {
    nodes: usize,
    bytes: usize,
    /// 文字盤の木。操作を受け付ける部品と、大きさが決まっている部品（進み具合のバー）を拒む。
    face: bool,
    /// 次に読む部品の親が、図形を置ける所か（文字盤の一番外か `ui.layers`）。図形は親いっぱいに重ねて描くので、
    /// 子の大きさで大きさが決まる `ui.column` や `ui.row` の中では、文字盤を覆えない。
    shapes_here: bool,
}

impl Node {
    /// 大きさ（間隔、余白、幅、文字、画像、アイコン）を `k` 倍にする。文字盤を描く大きさに合わせるのに使う。
    pub fn scale(&mut self, k: f32) {
        match self {
            Node::Stack {
                gap,
                padding,
                width,
                children,
                ..
            } => {
                *gap *= k;
                *padding *= k;
                if let Some(w) = width {
                    *w *= k;
                }
                children.iter_mut().for_each(|c| c.scale(k));
            }
            Node::Layers { children, .. } => children.iter_mut().for_each(|c| c.scale(k)),
            Node::Text {
                size, max_width, ..
            } => {
                *size *= k;
                if let Some(w) = max_width {
                    *w *= k;
                }
            }
            Node::Image { size, scale, .. } => {
                if let Some(s) = size {
                    *s *= k;
                }
                *scale *= k;
            }
            Node::Icon { size, .. } => *size *= k,
            Node::Shape { scale, .. } => *scale *= k,
            Node::Progress { .. }
            | Node::Button { .. }
            | Node::Switch { .. }
            | Node::Slider { .. }
            | Node::Input { .. } => {}
        }
    }

    /// 木の中の入力欄の ID（ページが、入力欄ごとのフォーカスを描く前に用意するため）。
    pub fn input_ids(&self, out: &mut Vec<String>) {
        match self {
            Node::Stack { children, .. } | Node::Layers { children, .. } => {
                children.iter().for_each(|c| c.input_ids(out));
            }
            Node::Input { id, .. } => out.push(id.clone()),
            _ => {}
        }
    }

    /// `render` の戻り値を検査する。誤りは、どの部品のどの属性かを示す文にする。
    pub fn parse(value: Value) -> Result<Node, String> {
        Parser {
            nodes: 0,
            bytes: 0,
            face: false,
            shapes_here: false,
        }
        .node(value, 0)
    }

    /// 文字盤の `render` の戻り値を検査する（[`Self::parse`] と同じ。ただし操作を受け付ける部品と進み具合のバーは使えない）。
    pub fn parse_face(value: Value) -> Result<Node, String> {
        Parser {
            nodes: 0,
            bytes: 0,
            face: true,
            shapes_here: true,
        }
        .node(value, 0)
    }
}

// 属性はメタメソッドを呼ばずに読む（`raw_get`）。`__index` を呼ぶと、時間の上限の外でプラグインのコードが動くため。
impl Parser {
    fn node(&mut self, value: Value, depth: usize) -> Result<Node, String> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(format!("more than {MAX_NODES} ui elements"));
        }
        if depth > MAX_DEPTH {
            return Err(format!("ui elements nested deeper than {MAX_DEPTH}"));
        }
        let Value::Table(t) = value else {
            return Err(format!("expected a ui element, got {}", value.type_name()));
        };
        let kind = self
            .string(&t, "kind", "element")?
            .ok_or("ui element without kind")?;
        if self.face && matches!(kind.as_str(), "progress" | "button" | "switch" | "slider") {
            return Err(format!("{kind} cannot be used in a watch face"));
        }
        let shapes_here = std::mem::replace(&mut self.shapes_here, false);
        if matches!(kind.as_str(), "hand" | "dot" | "arc") {
            if !self.face {
                return Err(format!("{kind} can only be used in a watch face"));
            }
            if !shapes_here {
                return Err(format!(
                    "{kind} must be returned by render or placed directly in ui.layers"
                ));
            }
        }
        let k = kind.as_str();
        Ok(match k {
            "column" | "row" => Node::Stack {
                row: k == "row",
                gap: self.choice(&t, k, "gap", gap)?.unwrap_or(spacing::MD),
                children: self.children(&t, k, depth)?,
                align: self.choice(&t, k, "align", align)?,
                justify: self.choice(&t, k, "justify", justify)?,
                fill: flag(&t, "fill", k)?,
                padding: self.choice(&t, k, "padding", gap)?.unwrap_or(0.0),
                width: length(&t, "width", k)?,
                tone: self.choice(&t, k, "theme", tone)?,
            },
            "layers" => Node::Layers {
                children: self.children(&t, k, depth)?,
                tone: self.choice(&t, k, "theme", tone)?,
            },
            "image" => Node::Image {
                src: self
                    .choice(&t, k, "src", ImageSource::parse)?
                    .ok_or("image: src is required")?,
                size: length(&t, "size", k)?,
                rounded: flag(&t, "rounded", k)?,
                dim: flag(&t, "dim", k)?,
                fallback: self
                    .string(&t, "fallback", k)?
                    .map(|n| icon(&n))
                    .transpose()?,
                scale: 1.0,
            },
            "progress" => Node::Progress {
                id: self.id(&t, k)?,
                value: fraction(&t, k)?,
                on_seek: function(&t, "on_seek", k)?,
            },
            "text" => Node::Text {
                truncate: flag(&t, "truncate", k)?,
                max_width: length(&t, "max_width", k)?,
                id: self.string(&t, "id", k)?,
                text: self.string(&t, "text", k)?.unwrap_or_default(),
                size: match raw(&t, "size", k)? {
                    // 文字盤は大きな数字を使うので、名前のほかに px でも書ける。
                    Value::Integer(_) | Value::Number(_) => length(&t, "size", k)?.unwrap_or(0.0),
                    _ => self
                        .choice(&t, k, "size", text_size)?
                        .unwrap_or(font_size::MD),
                },
                bold: self
                    .choice(&t, k, "weight", |w| match w {
                        "normal" => Some(false),
                        "bold" => Some(true),
                        _ => None,
                    })?
                    .unwrap_or(false),
                color: self
                    .choice(&t, k, "color", Color::parse)?
                    .unwrap_or(Color::NeutralText),
            },
            "hand" | "dot" | "arc" => {
                // 方向は 1 周の中へ、距離は半径の 4 倍までに収める（大きな値は座標の計算で有限でなくなるため）。
                let turn = |key: &str, or: f64| -> Result<f32, String> {
                    Ok(number(&t, key, k)?.unwrap_or(or).rem_euclid(1.0) as f32)
                };
                let reach = |key: &str, or: f64| -> Result<f32, String> {
                    Ok(number(&t, key, k)?
                        .unwrap_or(or)
                        .clamp(-MAX_REACH, MAX_REACH) as f32)
                };
                let width = length(&t, "width", k)?.unwrap_or(4.0);
                let rounded = flag(&t, "rounded", k)?;
                let shape = match k {
                    "hand" => Shape::Hand {
                        turn: turn("turn", 0.0)?,
                        from: reach("from", 0.0)?,
                        to: reach("to", 1.0)?,
                        width,
                        rounded,
                    },
                    "dot" => Shape::Dot {
                        turn: turn("turn", 0.0)?,
                        reach: reach("reach", 0.0)?,
                        radius: length(&t, "radius", k)?.unwrap_or(4.0),
                    },
                    _ => {
                        // 円弧は始まりを 1 周の中へ、長さを 0〜1 周に収める。
                        let from = number(&t, "from", k)?.unwrap_or(0.0);
                        let span = number(&t, "to", k)?.unwrap_or(1.0) - from;
                        let from = from.rem_euclid(1.0);
                        Shape::Arc {
                            from: from as f32,
                            to: (from + span.clamp(0.0, 1.0)) as f32,
                            reach: reach("reach", 1.0)?,
                            width,
                            rounded,
                        }
                    }
                };
                Node::Shape {
                    shape,
                    color: self
                        .choice(&t, k, "color", Color::parse)?
                        .unwrap_or(Color::NeutralText),
                    opacity: number(&t, "opacity", k)?.map_or(1.0, |n| n.clamp(0.0, 1.0) as f32),
                    scale: 1.0,
                }
            }
            "icon" => Node::Icon {
                icon: icon(&self.string(&t, "name", k)?.unwrap_or_default())?,
                size: self
                    .choice(&t, k, "size", text_size)?
                    .unwrap_or(font_size::LG),
                color: self
                    .choice(&t, k, "color", Color::parse)?
                    .unwrap_or(Color::NeutralText),
            },
            "button" => {
                let (variant, glass) = self
                    .choice(&t, k, "variant", |v| {
                        Some(match v {
                            "default" => (Variant::Default, false),
                            "primary" => (Variant::Primary, false),
                            "danger" => (Variant::Danger, false),
                            "ghost" => (Variant::Ghost, false),
                            "glass" => (Variant::Ghost, true),
                            _ => return None,
                        })
                    })?
                    .unwrap_or((Variant::Default, false));
                let label = self.string(&t, "label", k)?.unwrap_or_default();
                let icon = self.string(&t, "icon", k)?.map(|n| icon(&n)).transpose()?;
                let image = self.choice(&t, k, "image", ImageSource::parse)?;
                if label.is_empty() && icon.is_none() && image.is_none() {
                    return Err("button: label or icon is required".into());
                }
                Node::Button {
                    id: self.id(&t, k)?,
                    label,
                    icon,
                    image,
                    variant,
                    glass,
                    tooltip: self.string(&t, "tooltip", k)?,
                    disabled: flag(&t, "disabled", k)?,
                    on_press: function(&t, "on_press", k)?,
                }
            }
            "switch" => Node::Switch {
                id: self.id(&t, k)?,
                on: flag(&t, "on", k)?,
                on_change: function(&t, "on_change", k)?,
            },
            "slider" => Node::Slider {
                id: self.id(&t, k)?,
                value: fraction(&t, k)?,
                on_change: function(&t, "on_change", k)?,
            },
            "input" => {
                let value = self.string(&t, "value", k)?.unwrap_or_default();
                if value.len() > MAX_INPUT {
                    return Err(format!("{k}: value is longer than {MAX_INPUT} bytes"));
                }
                Node::Input {
                    id: self.id(&t, k)?,
                    value,
                    placeholder: self.string(&t, "placeholder", k)?,
                    secret: flag(&t, "secret", k)?,
                    on_change: function(&t, "on_change", k)?,
                    on_submit: function(&t, "on_submit", k)?,
                }
            }
            _ => return Err(format!("unknown ui element kind {kind:?}")),
        })
    }

    /// 配列の部分（子の部品）。
    fn children(&mut self, t: &Table, kind: &str, depth: usize) -> Result<Vec<Node>, String> {
        let mut children = Vec::new();
        for i in 1.. {
            let child: Value = t.raw_get(i).map_err(|e| format!("{kind}: {e}"))?;
            if child.is_nil() {
                break;
            }
            self.shapes_here = kind == "layers";
            children.push(self.node(child, depth + 1)?);
        }
        Ok(children)
    }

    /// 文字列の属性。Rust に写す前に、1 つの長さと木の合計の長さを確かめる（同じ長い文字列を多くの部品で使い回せるため）。
    fn string(&mut self, t: &Table, key: &str, kind: &str) -> Result<Option<String>, String> {
        let s = match raw(t, key, kind)? {
            Value::Nil => return Ok(None),
            Value::String(s) => s,
            _ => return Err(format!("{kind}: {key} has the wrong type")),
        };
        let len = s.as_bytes().len();
        if len > MAX_STRING {
            return Err(format!("{kind}: {key} is longer than {MAX_STRING} bytes"));
        }
        self.bytes += len;
        if self.bytes > MAX_BYTES {
            return Err(format!(
                "the ui elements hold more than {MAX_BYTES} bytes of text"
            ));
        }
        s.to_str()
            .map(|s| Some(s.to_string()))
            .map_err(|_| format!("{kind}: {key} is not UTF-8"))
    }

    /// 名前で選ぶ属性（`size = "lg"` など）。
    fn choice<T>(
        &mut self,
        t: &Table,
        kind: &str,
        key: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, String> {
        match self.string(t, key, kind)? {
            None => Ok(None),
            Some(name) => parse(&name)
                .map(Some)
                .ok_or_else(|| format!("{kind}: unknown {key} {name:?}")),
        }
    }

    /// 操作できる部品の ID。テストが `debug_selector` で探すのに使う。
    fn id(&mut self, t: &Table, kind: &str) -> Result<String, String> {
        let id = self
            .string(t, "id", kind)?
            .ok_or_else(|| format!("{kind}: id is required"))?;
        if id.is_empty() || id.len() > 64 {
            return Err(format!("{kind}: id must be 1 to 64 bytes"));
        }
        Ok(id)
    }
}

fn align(name: &str) -> Option<Align> {
    Some(match name {
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        _ => return None,
    })
}

fn justify(name: &str) -> Option<Align> {
    match name {
        "between" => Some(Align::Between),
        _ => align(name),
    }
}

fn tone(name: &str) -> Option<Tone> {
    Some(match name {
        "light" => Tone::Light,
        "dark" => Tone::Dark,
        _ => return None,
    })
}

fn number(t: &Table, key: &str, kind: &str) -> Result<Option<f64>, String> {
    let n = match raw(t, key, kind)? {
        Value::Nil => return Ok(None),
        Value::Integer(i) => i as f64,
        Value::Number(n) => n,
        _ => return Err(format!("{kind}: {key} has the wrong type")),
    };
    if !n.is_finite() {
        return Err(format!("{kind}: {key} must be a finite number"));
    }
    Ok(Some(n))
}

/// 大きさの属性（px。0 から [`MAX_LENGTH`] に収める）。
fn length(t: &Table, key: &str, kind: &str) -> Result<Option<f32>, String> {
    Ok(number(t, key, kind)?.map(|n| n.clamp(0.0, MAX_LENGTH) as f32))
}

/// `value` の属性（0..=1 に収める）。
fn fraction(t: &Table, kind: &str) -> Result<f32, String> {
    Ok(number(t, "value", kind)?.unwrap_or(0.0).clamp(0.0, 1.0) as f32)
}

fn raw(t: &Table, key: &str, kind: &str) -> Result<Value, String> {
    t.raw_get(key).map_err(|e| format!("{kind}: {key}: {e}"))
}

/// 真偽の属性。真偽と nil だけを受け付ける（mlua の変換は、どの値も真偽にするため）。
fn flag(t: &Table, key: &str, kind: &str) -> Result<bool, String> {
    match raw(t, key, kind)? {
        Value::Nil => Ok(false),
        Value::Boolean(b) => Ok(b),
        _ => Err(format!("{kind}: {key} has the wrong type")),
    }
}

fn function(t: &Table, key: &str, kind: &str) -> Result<Option<Function>, String> {
    match raw(t, key, kind)? {
        Value::Nil => Ok(None),
        Value::Function(f) => Ok(Some(f)),
        _ => Err(format!("{kind}: {key} has the wrong type")),
    }
}

/// 入力欄の値の長さの上限（バイト）。
pub const MAX_INPUT: usize = 1024;

/// 部品の操作を受け取る（押下、切り替え、値の変化）。
pub trait Handler: Clone + 'static {
    fn call(&self, f: &Function, args: Value, window: &mut Window, cx: &mut App);
    /// 文字列を渡して呼ぶ（入力欄。Luau の文字列は VM で作るので、呼ぶ側に任せる）。
    fn call_text(&self, f: &Function, text: String, window: &mut Window, cx: &mut App);
    /// 入力欄 `id` のフォーカス（用意していなければ `None`。入力欄は操作できない）。
    fn focus(&self, id: &str) -> Option<FocusHandle>;
    /// 入力欄を押したとき: フォーカスを移し、仮想キーボードを出す。
    fn edit(&self, focus: &FocusHandle, window: &mut Window, cx: &mut App);
}

/// [`Node`] を GPUI の要素にする。`images` は `ui.image` に出す画像。
pub fn element(node: Node, theme: &Theme, handler: &impl Handler, images: &Images) -> AnyElement {
    build(node, theme, handler, images, false)
}

/// `in_row` は親が横に並べるか（進み具合のバーの広げ方に使う）。
fn build(
    node: Node,
    theme: &Theme,
    handler: &impl Handler,
    images: &Images,
    in_row: bool,
) -> AnyElement {
    let row_parent = matches!(node, Node::Stack { row: true, .. });
    let children = |children: Vec<Node>, theme: &Theme| -> Vec<AnyElement> {
        (children.into_iter())
            .map(|c| build(c, theme, handler, images, row_parent))
            .collect()
    };
    match node {
        Node::Stack {
            row,
            gap,
            children: nodes,
            align,
            justify,
            fill,
            padding,
            width,
            tone,
        } => {
            let theme = &toned(theme, tone);
            let base = if row {
                div().flex().flex_row().items_center()
            } else {
                div().flex().flex_col()
            };
            base.gap(px(gap))
                .p(px(padding))
                .when(fill, |d| d.size_full())
                .when_some(width, |d, w| d.w(px(w)))
                .when_some(align, |d, a| match a {
                    Align::Start | Align::Between => d.items_start(),
                    Align::Center => d.items_center(),
                    Align::End => d.items_end(),
                })
                .when_some(justify, |d, j| match j {
                    Align::Start => d.justify_start(),
                    Align::Center => d.justify_center(),
                    Align::End => d.justify_end(),
                    Align::Between => d.justify_between(),
                })
                .children(children(nodes, theme))
                .into_any_element()
        }
        Node::Layers {
            children: nodes,
            tone,
        } => {
            let theme = &toned(theme, tone);
            div()
                .relative()
                .size_full()
                .children(
                    children(nodes, theme)
                        .into_iter()
                        .map(|c| div().absolute().inset_0().child(c)),
                )
                .into_any_element()
        }
        Node::Text {
            id,
            text,
            size,
            bold,
            color,
            truncate,
            max_width,
        } => {
            let weight = if bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            };
            div()
                .text_size(px(size))
                .font_weight(weight)
                .text_color(rgba(color.of(theme)))
                .when(truncate, |d| d.min_w_0().truncate())
                .when_some(max_width, |d, w| d.max_w(px(w)))
                .when_some(id, |d, id| d.debug_selector(move || id))
                .child(text)
                .into_any_element()
        }
        Node::Shape {
            shape,
            color,
            opacity,
            scale,
        } => {
            let color = design::dial::fade(color.of(theme), opacity);
            let paint = gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let pen = &mut design::dial::Pen::new(window, bounds, scale);
                    match shape {
                        Shape::Hand {
                            turn,
                            from,
                            to,
                            width,
                            rounded: true,
                        } => pen.rounded_spoke(turn, from, to, width, color),
                        Shape::Hand {
                            turn,
                            from,
                            to,
                            width,
                            ..
                        } => pen.spoke(turn, from, to, width, color),
                        Shape::Dot {
                            turn,
                            reach,
                            radius,
                        } => pen.disc(turn, reach, radius, color),
                        Shape::Arc {
                            from,
                            to,
                            reach,
                            width,
                            rounded: true,
                        } => pen.rounded_arc(from, to, reach, width, color),
                        Shape::Arc {
                            from,
                            to,
                            reach,
                            width,
                            ..
                        } => pen.arc(from, to, reach, width, color),
                    }
                },
            );
            // 文字盤（`ui.layers` の中なら、その範囲）の外には描かない（選ぶ画面で隣の文字盤に重ならないように）。
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(paint.size_full())
                .into_any_element()
        }
        Node::Icon { icon, size, color } => design::icon(icon)
            .size(px(size))
            .color(rgba(color.of(theme)))
            .into_any_element(),
        Node::Image {
            src,
            size,
            rounded,
            dim,
            fallback,
            scale,
        } => {
            // 広げた画像は、ページの角に合わせて丸める。
            let radius = px(scale
                * match (rounded, size) {
                    (false, _) => 0.0,
                    (true, Some(_)) => design::radius::LG,
                    (true, None) => design::radius::XL,
                });
            let sized = |d: gpui::Div| match size {
                Some(s) => d.size(px(s)),
                None => d.size_full(),
            };
            let picture = match (images.get(src), fallback) {
                (Some(image), _) => {
                    let i = img(image)
                        .debug_selector(move || format!("image-{src:?}"))
                        .rounded(radius);
                    match size {
                        Some(s) => i.size(px(s)),
                        // `img` は縦横比を画像のものにするため、`size_full` だけでは高さが幅から決まり、箱からはみ出す
                        // （はみ出した下の角は箱で四角く切られ、角丸が見えない）。四辺を箱に合わせて大きさを決める。
                        None => i
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover),
                    }
                    .into_any_element()
                }
                (None, Some(glyph)) => sized(div())
                    .rounded(radius)
                    .bg(rgba(theme.control))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        design::icon(glyph)
                            .size(px(48.0 * scale))
                            .color(rgba(theme.neutral_text)),
                    )
                    .into_any_element(),
                (None, None) => sized(div()).into_any_element(),
            };
            // 広げた画像（`Cover`）は箱からはみ出して描かれるので、箱で切り抜く。
            sized(div().relative().overflow_hidden())
                .child(picture)
                .when(dim, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radius)
                            .bg(rgba(theme.background & !0xff | DIM)),
                    )
                })
                .into_any_element()
        }
        Node::Progress { id, value, on_seek } => {
            let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
            let measured = bounds.clone();
            div()
                .id(gpui::SharedString::from(id.clone()))
                .debug_selector(move || id)
                // 横に並べると残りの幅、縦に並べると親の幅いっぱいに広がる。縦に並べたときに `flex_1` を付けると、
                // 残りの高さまで広がってしまう。
                .when(in_row, |d| d.flex_1())
                .when(!in_row, |d| d.w_full())
                .min_w_0()
                .h(px(PROGRESS_HIT_PX))
                .relative()
                .flex()
                .items_center()
                .child(
                    gpui::canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(PROGRESS_BAR_PX))
                        .rounded(px(design::radius::FULL))
                        .bg(rgba(theme.neutral_text_low & !0xff | 0x55))
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(value))
                                .rounded(px(design::radius::FULL))
                                .bg(rgba(theme.neutral_text)),
                        ),
                )
                .when_some(on_seek, |d, f| {
                    let h = handler.clone();
                    d.on_mouse_down(gpui::MouseButton::Left, move |e, window, cx| {
                        let b = bounds.get();
                        let at =
                            f32::from(e.position.x - b.origin.x) / f32::from(b.size.width).max(1.0);
                        h.call(&f, Value::Number(at.clamp(0.0, 1.0) as f64), window, cx);
                    })
                })
                .into_any_element()
        }
        Node::Button {
            id,
            label,
            icon,
            image,
            variant,
            glass,
            tooltip,
            disabled,
            on_press,
        } => {
            let picture = match (image.and_then(|i| images.get(i)), icon) {
                // 文字も画像も無いアイコンだけのボタンは、丸いボタンにする（ツールチップで何のボタンかを示す）。
                (None, Some(glyph)) if label.is_empty() => {
                    let mut b = components::icon_button(
                        theme,
                        id,
                        glyph,
                        tooltip.unwrap_or_default(),
                        variant,
                    );
                    if glass {
                        b = glass_button(b, theme);
                    }
                    if disabled {
                        b = b.disabled();
                    } else if let Some(f) = on_press {
                        let h = handler.clone();
                        b = b.on_click(move |_, window, cx| h.call(&f, Value::Nil, window, cx));
                    }
                    return b.into_any_element();
                }
                (Some(image), _) => Some(img(image).size(px(font_size::LG)).into_any_element()),
                (None, Some(glyph)) => Some(
                    design::icon(glyph)
                        .size(px(font_size::LG))
                        .into_any_element(),
                ),
                (None, None) => None,
            };
            let mut b = match (picture, label.is_empty()) {
                (Some(picture), _) => components::content_button(theme, id, variant)
                    .child(picture)
                    .when(!label.is_empty(), |b| b.child(label)),
                (None, _) => components::button(theme, id, label, variant),
            };
            if glass {
                b = glass_button(b, theme);
            }
            if let Some(tooltip) = tooltip {
                b = b.tooltip(tooltip);
            }
            if disabled {
                b = b.disabled();
            } else if let Some(f) = on_press {
                let h = handler.clone();
                b = b.on_click(move |_, window, cx| h.call(&f, Value::Nil, window, cx));
            }
            b.into_any_element()
        }
        Node::Switch { id, on, on_change } => match on_change {
            // 押しても変わらないスイッチは、音を出さない。
            None => components::switch_display(theme, id, on).into_any_element(),
            Some(f) => {
                let h = handler.clone();
                components::switch(theme, id, on)
                    .on_click(move |_, window, cx| h.call(&f, Value::Boolean(!on), window, cx))
                    .into_any_element()
            }
        },
        Node::Slider {
            id,
            value,
            on_change,
        } => {
            let h = handler.clone();
            components::slider(theme, id, value, move |v, window, cx| {
                if let Some(f) = &on_change {
                    h.call(f, Value::Number(v as f64), window, cx);
                }
            })
            .into_any_element()
        }
        Node::Input {
            id,
            value,
            placeholder,
            secret,
            on_change,
            on_submit,
        } => input(
            theme,
            handler,
            id,
            value,
            placeholder,
            secret,
            on_change,
            on_submit,
        ),
    }
}

/// 入力欄に出す文字: 空なら `placeholder`、伏せるなら値の文字数だけの `•`、そうでなければ値。
fn shown_text(value: &str, placeholder: Option<String>, secret: bool) -> String {
    if value.is_empty() {
        placeholder.unwrap_or_default()
    } else if secret {
        "•".repeat(value.chars().count())
    } else {
        value.to_string()
    }
}

/// 文字の入力欄。押すとフォーカスを移して仮想キーボードを出し、打った文字で値を変えて `on_change` に渡す。
#[allow(clippy::too_many_arguments)]
fn input(
    theme: &Theme,
    handler: &impl Handler,
    id: String,
    value: String,
    placeholder: Option<String>,
    secret: bool,
    on_change: Option<Function>,
    on_submit: Option<Function>,
) -> AnyElement {
    let empty = value.is_empty();
    let shown = shown_text(&value, placeholder, secret);
    let mut field = div()
        .id(gpui::SharedString::from(id.clone()))
        .debug_selector({
            let id = id.clone();
            move || id
        })
        .h(px(components::NAV_BAR_HEIGHT - 2.0 * spacing::SM))
        .flex()
        .items_center()
        .px(px(spacing::LG))
        .rounded(px(design::radius::FULL))
        .bg(rgba(theme.control))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(empty, |d| d.text_color(rgba(theme.neutral_text_low)))
                .child(shown),
        );
    if let Some(focus) = handler.focus(&id) {
        let h = handler.clone();
        let target = focus.clone();
        field = field
            .track_focus(&focus)
            .on_click(move |_, window, cx| h.edit(&target, window, cx));
        let h = handler.clone();
        field = field.on_key_down(move |event: &KeyDownEvent, window, cx| {
            let modifiers = &event.keystroke.modifiers;
            if modifiers.control || modifiers.platform {
                return;
            }
            let mut next = value.clone();
            match event.keystroke.key.as_str() {
                "backspace" => {
                    next.pop();
                }
                "enter" => {
                    if let Some(f) = &on_submit {
                        h.call_text(f, value.clone(), window, cx);
                    }
                    return;
                }
                "tab" | "escape" => return,
                _ => match &event.keystroke.key_char {
                    Some(text) if next.len() + text.len() <= MAX_INPUT => next.push_str(text),
                    _ => return,
                },
            }
            if let Some(f) = &on_change {
                h.call_text(f, next, window, cx);
            }
        });
    }
    field.into_any_element()
}

/// 背景の画像の上に置くボタン: 画像に埋もれないよう、反対のテーマの色を薄く敷く。
fn glass_button(b: components::Button, theme: &Theme) -> components::Button {
    let contrast = if *theme == Theme::LIGHT {
        Theme::DARK
    } else {
        Theme::LIGHT
    };
    b.ghost_background(&contrast)
        .background_opacity(GLASS_OPACITY)
}

/// `tone` を指定した部品の中で使うテーマ。
fn toned(theme: &Theme, tone: Option<Tone>) -> Theme {
    match tone {
        Some(Tone::Light) => Theme::LIGHT,
        Some(Tone::Dark) => Theme::DARK,
        None => *theme,
    }
}

#[cfg(test)]
mod tests;
