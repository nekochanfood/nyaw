//! 描画木: プラグインの `render` が返すテーブルを検査して [`Node`] にし、`design` の部品で描く。
//! プラグインの値は実行時には型が保証されないので、ここで種類・属性・大きさを確かめる。

use design::components::{self, Variant};
use design::{Theme, font_size, icons, spacing};
use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, rgba,
};
use mlua::{Function, Table, Value};

/// 1 つの木の部品の数の上限と、入れ子の深さの上限。
const MAX_NODES: usize = 2000;
const MAX_DEPTH: usize = 32;
/// 1 つの文字列の属性の長さの上限と、木の文字列の合計の上限（バイト）。
const MAX_STRING: usize = 4096;
const MAX_BYTES: usize = 256 << 10;

#[derive(Debug)]
pub enum Node {
    Stack {
        row: bool,
        gap: f32,
        children: Vec<Node>,
    },
    Text {
        /// テストが `debug_selector` で探すための名前（任意）。
        id: Option<String>,
        text: String,
        size: f32,
        bold: bool,
        color: Color,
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
        variant: Variant,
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
}

/// 文字とアイコンの色（テーマの役割）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Color {
    NeutralText,
    NeutralTextLow,
    AccentText,
    DangerText,
}

impl Color {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "neutral_text" => Color::NeutralText,
            "neutral_text_low" => Color::NeutralTextLow,
            "accent_text" => Color::AccentText,
            "danger_text" => Color::DangerText,
            _ => return None,
        })
    }

    fn of(self, t: &Theme) -> u32 {
        match self {
            Color::NeutralText => t.neutral_text,
            Color::NeutralTextLow => t.neutral_text_low,
            Color::AccentText => t.accent_text,
            Color::DangerText => t.danger_text,
        }
    }
}

/// プラグインが名前で選べるアイコン。ここに書いたものだけがバイナリに入る（`design` の build_icons.rs）。
pub const ICONS: &[(&str, &design::Icon)] = &[
    ("arrow-clockwise", &icons::ARROW_CLOCKWISE),
    ("bell", &icons::BELL),
    ("broadcast", &icons::BROADCAST),
    ("camera", &icons::CAMERA),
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
}

impl Node {
    /// `render` の戻り値を検査する。誤りは、どの部品のどの属性かを示す文にする。
    pub fn parse(value: Value) -> Result<Node, String> {
        Parser { nodes: 0, bytes: 0 }.node(value, 0)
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
        let k = kind.as_str();
        Ok(match k {
            "column" | "row" => {
                let mut children = Vec::new();
                for i in 1.. {
                    let child: Value = t.raw_get(i).map_err(|e| format!("{k}: {e}"))?;
                    if child.is_nil() {
                        break;
                    }
                    children.push(self.node(child, depth + 1)?);
                }
                Node::Stack {
                    row: k == "row",
                    gap: self.choice(&t, k, "gap", gap)?.unwrap_or(spacing::MD),
                    children,
                }
            }
            "text" => Node::Text {
                id: self.string(&t, "id", k)?,
                text: self.string(&t, "text", k)?.unwrap_or_default(),
                size: self
                    .choice(&t, k, "size", text_size)?
                    .unwrap_or(font_size::MD),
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
            "icon" => Node::Icon {
                icon: icon(&self.string(&t, "name", k)?.unwrap_or_default())?,
                size: self
                    .choice(&t, k, "size", text_size)?
                    .unwrap_or(font_size::LG),
                color: self
                    .choice(&t, k, "color", Color::parse)?
                    .unwrap_or(Color::NeutralText),
            },
            "button" => Node::Button {
                id: self.id(&t, k)?,
                label: self
                    .string(&t, "label", k)?
                    .ok_or("button: label is required")?,
                icon: self.string(&t, "icon", k)?.map(|n| icon(&n)).transpose()?,
                variant: self
                    .choice(&t, k, "variant", |v| {
                        Some(match v {
                            "default" => Variant::Default,
                            "primary" => Variant::Primary,
                            "danger" => Variant::Danger,
                            "ghost" => Variant::Ghost,
                            _ => return None,
                        })
                    })?
                    .unwrap_or(Variant::Default),
                disabled: flag(&t, "disabled", k)?,
                on_press: function(&t, "on_press", k)?,
            },
            "switch" => Node::Switch {
                id: self.id(&t, k)?,
                on: flag(&t, "on", k)?,
                on_change: function(&t, "on_change", k)?,
            },
            "slider" => {
                let value = match raw(&t, "value", k)? {
                    Value::Nil => 0.0,
                    Value::Integer(i) => i as f64,
                    Value::Number(n) => n,
                    _ => return Err(format!("{k}: value has the wrong type")),
                };
                if !value.is_finite() {
                    return Err("slider: value must be a finite number".into());
                }
                Node::Slider {
                    id: self.id(&t, k)?,
                    value: value.clamp(0.0, 1.0) as f32,
                    on_change: function(&t, "on_change", k)?,
                }
            }
            _ => return Err(format!("unknown ui element kind {kind:?}")),
        })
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

/// 部品の操作を受け取る（押下、切り替え、値の変化）。
pub trait Handler: Clone + 'static {
    fn call(&self, f: &Function, args: Value, window: &mut Window, cx: &mut App);
}

/// [`Node`] を GPUI の要素にする。
pub fn element(node: Node, theme: &Theme, handler: &impl Handler) -> AnyElement {
    match node {
        Node::Stack { row, gap, children } => {
            let base = if row {
                div().flex().flex_row().items_center()
            } else {
                div().flex().flex_col()
            };
            base.gap(px(gap))
                .children(children.into_iter().map(|c| element(c, theme, handler)))
                .into_any_element()
        }
        Node::Text {
            id,
            text,
            size,
            bold,
            color,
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
                .when_some(id, |d, id| d.debug_selector(move || id))
                .child(text)
                .into_any_element()
        }
        Node::Icon { icon, size, color } => design::icon(icon)
            .size(px(size))
            .color(rgba(color.of(theme)))
            .into_any_element(),
        Node::Button {
            id,
            label,
            icon,
            variant,
            disabled,
            on_press,
        } => {
            let mut b = match icon {
                Some(glyph) => components::content_button(theme, id, variant)
                    .child(design::icon(glyph).size(px(font_size::LG)))
                    .child(label),
                None => components::button(theme, id, label, variant),
            };
            if disabled {
                b = b.disabled();
            } else if let Some(f) = on_press {
                let h = handler.clone();
                b = b.on_click(move |_, window, cx| h.call(&f, Value::Nil, window, cx));
            }
            b.into_any_element()
        }
        Node::Switch { id, on, on_change } => {
            let mut s = components::switch(theme, id, on);
            if let Some(f) = on_change {
                let h = handler.clone();
                s = s.on_click(move |_, window, cx| h.call(&f, Value::Boolean(!on), window, cx));
            }
            s.into_any_element()
        }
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
    }
}

#[cfg(test)]
mod tests;
