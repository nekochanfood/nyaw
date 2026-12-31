//! UI ツリー: プラグインの `render` が返すテーブルを検査して [`Node`] にし、`design` のコンポーネントで描画する。
//! プラグインの値は実行時に型が保証されないため、ここで種類・属性・サイズを確認する。

use std::sync::Arc;

use design::components::{self, Variant};
use design::dial::{Bend, Pen, Text, fade, mix};
use design::{Theme, font_size, icons, spacing};
use gpui::{
    AnyElement, App, Bounds, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, RenderImage, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder, px, rgba,
};
use mlua::{Function, Table, Value};

/// 1つのツリーの要素数上限と、入れ子の深さ上限。
const MAX_NODES: usize = 2000;
const MAX_DEPTH: usize = 32;
/// 1つの文字列属性の長さ上限と、ツリーの文字列合計上限（バイト）。
const MAX_STRING: usize = 4096;
const MAX_BYTES: usize = 256 << 10;
/// 大きさの属性（`width`、`size`）の上限（px）。
const MAX_LENGTH: f64 = 4096.0;
/// 文字盤の図形の、中心からの距離の上限（半径に対する割合）。
const MAX_REACH: f64 = 4.0;
/// 1つのツリーの図形（`ui.path`、`ui.pixels`）が持てる点の数の上限。
const MAX_POINTS: usize = 20_000;
/// `ui.progress` のトラックの太さと、押せる範囲の高さ（px）。
const PROGRESS_BAR_PX: f32 = 6.0;
const PROGRESS_HIT_PX: f32 = 32.0;
/// `ui.image` の `dim` で画像に重ねる、背景の色の濃さ（0..=255）。
const DIM: u32 = 0x8c;
/// `glass` のボタンを押したときなどに付く背景の濃さ。画像の上でも見えるよう、反対のテーマの色を使う。
const GLASS_OPACITY: f32 = 0.125;
/// 直径を決めた丸いボタンの、glass のときの背景の不透明度。
const SIZED_GLASS_OPACITY: f32 = 0.25;

/// 並べる要素の、横（`row`）または縦（`column`）と直交する向きの揃え方と、並べる向きの配置方法。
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

#[derive(Debug, Clone)]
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
        /// 横に並べる親の、残りの幅いっぱいに広げる。
        grow: bool,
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
        weight: FontWeight,
        color: Ink,
        /// 不透明度（0〜1）。
        opacity: f32,
        /// 文字の大きさに対する行の高さ（省くと既定）。
        line_height: Option<f32>,
        /// 収まらなければ末尾を省く。
        truncate: bool,
        max_width: Option<f32>,
    },
    Image {
        src: ImageSource,
        /// 一辺の長さ。省くと、親の大きさいっぱいに広げて切り抜く。
        size: Option<f32>,
        /// 広げたとき、円にする（手首の画面）。
        circle: bool,
        rounded: bool,
        /// 文字が読めるよう、背景の色を重ねて暗く（明るく）する。
        dim: bool,
        /// 画像が無いときに代わりに出すアイコン（省くと何も出さない）。
        fallback: Option<&'static design::Icon>,
        /// 角丸と代替アイコンのサイズに掛ける倍率（文字盤を縮小描画するとき。ページでは1）。
        scale: f32,
    },
    /// 進み具合のバー。`on_seek` があれば、押した位置（0..=1）を渡す。
    Progress {
        id: String,
        value: f32,
        on_seek: Option<Function>,
    },
    /// 読み込み中などに回るリング。
    Spinner { size: f32 },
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
        /// 押した後のように、背景を出したままにする。
        selected: bool,
        /// 直径を決めた丸いボタン（アイコンだけのもの）と、そのアイコンの大きさ。
        size: Option<f32>,
        icon_size: Option<f32>,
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
        /// シークバー用の見た目（[`components::Slider::seek`]）。
        seek: bool,
        on_change: Option<Function>,
        on_release: Option<Function>,
    },
    /// 文字の入力欄。値はプラグインが持ち、入力のたびに新しい値を `on_change` に渡す（再描画すると渡した値が出る）。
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
    /// 文字盤の図形（文字盤でのみ使用可能）。文字盤全体（`ui.layers` 内なら、その範囲）に重ねて描画する。
    Shape(Drawing),
}

/// 文字盤の図形1つと、その塗り方。
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub shape: Shape,
    pub ink: Ink,
    /// 不透明度（0〜1）。
    pub opacity: f32,
    /// 太さと半径に掛ける倍率（文字盤を縮めて描くとき）。
    pub scale: f32,
}

/// 文字盤の図形（[`design::dial::Pen`] で描画する）。方向は12時から時計回りの周の割合、中心からの距離は半径に対する割合、
/// 太さと半径は文字盤の座標（400px 四方）での px。
#[derive(Debug, Clone, PartialEq)]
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
    /// 中心から距離 `reach` までの、方向 `from` から `to` までの扇形。
    Sector { from: f32, to: f32, reach: f32 },
    /// 輪郭の中を塗る。逆向きに回る輪郭は穴になる（[`Pen::shape`]）。
    Path(Vec<Vec<(f32, f32)>>),
    /// 一辺 `size` の正方形の点の並び（`#` が点。[`Pen::dots`]）。
    Pixels {
        turn: f32,
        reach: f32,
        rows: Vec<String>,
        size: f32,
    },
    /// 太い数字1つ（[`Pen::digit`]）。
    Digit {
        digit: usize,
        at: (f32, f32),
        height: f32,
    },
    /// 位置、回転、曲げ方を決めて置く文字。
    Label(Label),
    /// 文字盤の全体を塗る、上端・中央・下端の色の縦のグラデーション。
    Backdrop([Ink; 3]),
}

/// `ui.label` の文字（[`Text`]。フォントと色は描くときに決める）。
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub text: String,
    pub font: LabelFont,
    pub weight: FontWeight,
    pub size: f32,
    pub turn: f32,
    pub reach: f32,
    pub spin: f32,
    pub bend: Bend,
    /// 位置を、文字の中央ではなく左端に合わせる。
    pub start: bool,
}

/// `ui.label` で選べるフォント。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LabelFont {
    /// 画面の本文のフォント。
    Body,
    Mono,
    Serif,
    Engraved,
}

/// 文字盤の図形の色。文字盤の背景はテーマによらず黒なので、テーマの役割のほかに生の色も使える。2色を混ぜることもできる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    from: Base,
    to: Base,
    at: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Base {
    Role(Color),
    /// `accent_solid` の上に載せる文字の色。
    OnAccent,
    /// `0xRRGGBBff`
    Rgb(u32),
}

impl Base {
    fn parse(name: &str) -> Option<Self> {
        if name == "on_accent" {
            return Some(Base::OnAccent);
        }
        let Some(hex) = name.strip_prefix('#') else {
            return Color::parse(name).map(Base::Role);
        };
        let ok = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        let rgb = ok.then(|| u32::from_str_radix(hex, 16).ok())??;
        Some(Base::Rgb(rgb << 8 | 0xff))
    }

    fn of(self, t: &Theme) -> u32 {
        match self {
            Base::Role(c) => c.of(t),
            Base::OnAccent => t.on_accent,
            Base::Rgb(rgb) => rgb,
        }
    }
}

impl Ink {
    fn one(base: Base) -> Self {
        Self {
            from: base,
            to: base,
            at: 0.0,
        }
    }

    pub fn of(self, t: &Theme) -> u32 {
        let from = self.from.of(t);
        if self.at == 0.0 {
            return from;
        }
        mix(from >> 8, self.to.of(t) >> 8, self.at) << 8 | 0xff
    }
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

/// プラグインが名前で選べるアイコン。ここに書いたものは `design` の `icons/used.txt` にも追加する。
pub const ICONS: &[(&str, &design::Icon)] = &[
    ("app-window", &icons::APP_WINDOW),
    ("arrow-clockwise", &icons::ARROW_CLOCKWISE),
    ("arrow-square-out", &icons::ARROW_SQUARE_OUT),
    ("bell", &icons::BELL),
    ("broadcast", &icons::BROADCAST),
    ("camera", &icons::CAMERA),
    ("caret-left", &icons::CARET_LEFT),
    ("caret-right", &icons::CARET_RIGHT),
    ("check", &icons::CHECK),
    ("clock", &icons::CLOCK),
    ("copy", &icons::COPY),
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
    /// 読んだ図形の点の数。
    points: usize,
    surface: Surface,
    /// 次に読む要素の親が図形を置ける場所か（文字盤と手首の画面の、最上位か `ui.layers`）。図形は親いっぱいに重ねて描画するため、
    /// 子要素のサイズで大きさが決まる `ui.column` や `ui.row` の中では文字盤を覆えない。
    shapes_here: bool,
}

/// 木を描く場所。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Surface {
    /// ページ。図形を置けない。
    Page,
    /// 文字盤。操作を受け付ける部品と、大きさが決まっている部品（進み具合のバー）を拒む。
    Face,
    /// 手首の画面。左右の動きは画面の切り替えに使うので、横へ動かす部品と、フォーカスの要る入力欄を拒む。
    Screen,
    /// HUD（`nyaw.hud`）。1行の細い面なので、入力欄を拒む。
    Hud,
}

impl Surface {
    /// この場所に置けない部品 `kind` なら、場所の名前（エラーに書く）。
    fn refuses(self, kind: &str) -> Option<&'static str> {
        let (refused, name): (&[&str], _) = match self {
            Self::Page => (&[], ""),
            Self::Face => (&["progress", "button", "switch", "slider"], "watch face"),
            Self::Screen => (&["progress", "slider", "input"], "watch screen"),
            Self::Hud => (&["input"], "HUD"),
        };
        refused.contains(&kind).then_some(name)
    }
}

/// HUD の内容（`nyaw.hud.open` に渡した関数の戻り値）。
#[derive(Debug, Clone)]
pub struct HudContent {
    /// 内容の種類。替わると、フェードと伸び縮みでつなぐ。
    pub key: String,
    /// 面の幅（px）。省くと内容に合わせる。
    pub width: Option<f32>,
    /// 指して操作するものがある（頭の小さな動きに付いてこないようにする）。無ければ、レーザーが素通りする。
    pub pointable: bool,
    /// 前の内容をフェードで消してから出す。
    pub fade: bool,
    /// 上から並べる面の内容。最後のものが、前の内容から替わる。
    pub rows: Vec<Node>,
}

/// HUD に並べられる面の数。
const MAX_HUD_ROWS: usize = 3;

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
            Node::Icon { size, .. } | Node::Spinner { size } => *size *= k,
            Node::Shape(drawing) => drawing.scale *= k,
            Node::Button {
                size, icon_size, ..
            } if size.is_some() => {
                for s in size.iter_mut().chain(icon_size) {
                    *s *= k;
                }
            }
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
        Self::parse_on(Surface::Page, value)
    }

    fn parse_on(surface: Surface, value: Value) -> Result<Node, String> {
        Parser::on(surface).node(value, 0)
    }

    /// HUD の内容を検査する。
    pub fn parse_hud(value: Value) -> Result<HudContent, String> {
        const K: &str = "hud";
        let Value::Table(t) = value else {
            return Err(format!(
                "expected the HUD content, got {}",
                value.type_name()
            ));
        };
        let mut parser = Parser::on(Surface::Hud);
        let content = HudContent {
            key: parser.string(&t, "key", K)?.unwrap_or_default(),
            width: length(&t, "width", K)?,
            pointable: flag(&t, "pointable", K)?,
            fade: !matches!(raw(&t, "fade", K)?, Value::Boolean(false)),
            rows: parser.children(&t, K, 0)?,
        };
        let rows = content.rows.len();
        if rows == 0 || rows > MAX_HUD_ROWS || rows > 1 && content.width.is_none() {
            return Err(format!(
                "a HUD has 1 to {MAX_HUD_ROWS} rows, and needs a width for more than one"
            ));
        }
        Ok(content)
    }

    /// 文字盤の `render` の戻り値を検査する（[`Self::parse`] と同じ。ただし操作を受け付ける部品と進み具合のバーは使えない）。
    pub fn parse_face(value: Value) -> Result<Node, String> {
        Self::parse_on(Surface::Face, value)
    }

    /// 手首の画面の `render` の戻り値を検査する（文字盤と同じ図形と、ボタンを使える）。
    pub fn parse_screen(value: Value) -> Result<Node, String> {
        Self::parse_on(Surface::Screen, value)
    }
}

// 属性はメタメソッドを呼ばずに読む（`raw_get`）。`__index` を呼ぶと、時間の上限の外でプラグインのコードが動くため。
impl Parser {
    fn on(surface: Surface) -> Self {
        Self {
            nodes: 0,
            bytes: 0,
            points: 0,
            surface,
            shapes_here: matches!(surface, Surface::Face | Surface::Screen),
        }
    }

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
        if let Some(place) = self.surface.refuses(&kind) {
            return Err(format!("{kind} cannot be used in a {place}"));
        }
        let shapes_here = std::mem::replace(&mut self.shapes_here, false);
        if SHAPES.contains(&kind.as_str()) {
            if matches!(self.surface, Surface::Page | Surface::Hud) {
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
                gap: match raw(&t, "gap", k)? {
                    Value::Integer(_) | Value::Number(_) => length(&t, "gap", k)?.unwrap_or(0.0),
                    _ => self.choice(&t, k, "gap", gap)?.unwrap_or(spacing::MD),
                },
                children: self.children(&t, k, depth)?,
                align: self.choice(&t, k, "align", align)?,
                justify: self.choice(&t, k, "justify", justify)?,
                fill: flag(&t, "fill", k)?,
                padding: self.choice(&t, k, "padding", gap)?.unwrap_or(0.0),
                width: length(&t, "width", k)?,
                grow: flag(&t, "grow", k)?,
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
                circle: self.surface == Surface::Screen,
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
                weight: self
                    .choice(&t, k, "weight", |w| match w {
                        "normal" => Some(FontWeight::NORMAL),
                        "medium" => Some(FontWeight::MEDIUM),
                        "bold" => Some(FontWeight::BOLD),
                        _ => None,
                    })?
                    .unwrap_or(FontWeight::NORMAL),
                // ページではテーマの役割だけを使い、背景の黒い文字盤と手首の画面では、図形と同じ色も使える。
                color: match self.surface {
                    Surface::Page | Surface::Hud => {
                        let role = self.choice(&t, k, "color", Color::parse)?;
                        role.map(|c| Ink::one(Base::Role(c)))
                    }
                    Surface::Face | Surface::Screen => self.ink(&t, k, "color")?,
                }
                .unwrap_or(Ink::one(Base::Role(Color::NeutralText))),
                opacity: number(&t, "opacity", k)?.unwrap_or(1.0).clamp(0.0, 1.0) as f32,
                line_height: number(&t, "line_height", k)?.map(|n| n.clamp(0.5, 4.0) as f32),
            },
            _ if SHAPES.contains(&k) => Node::Shape(self.shape(&t, k)?),
            "spinner" => Node::Spinner {
                size: length(&t, "size", k)?.unwrap_or(font_size::LG),
            },
            "icon" => Node::Icon {
                icon: icon(&self.string(&t, "name", k)?.unwrap_or_default())?,
                size: match raw(&t, "size", k)? {
                    Value::Integer(_) | Value::Number(_) => length(&t, "size", k)?.unwrap_or(0.0),
                    _ => self
                        .choice(&t, k, "size", text_size)?
                        .unwrap_or(font_size::LG),
                },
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
                let size = length(&t, "size", k)?;
                if size.is_some() && (!label.is_empty() || icon.is_none() || image.is_some()) {
                    return Err("button: size needs an icon without a label or image".into());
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
                    selected: flag(&t, "selected", k)?,
                    size,
                    icon_size: length(&t, "icon_size", k)?,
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
                seek: self
                    .choice(&t, k, "variant", |v| match v {
                        "default" => Some(false),
                        "seek" => Some(true),
                        _ => None,
                    })?
                    .unwrap_or(false),
                on_change: function(&t, "on_change", k)?,
                on_release: function(&t, "on_release", k)?,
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

    /// 文字盤の図形（[`SHAPES`]）。
    fn shape(&mut self, t: &Table, k: &str) -> Result<Drawing, String> {
        // 方向は1周内へ、距離は半径の4倍までに収める（大きな値は座標計算で有限でなくなるため）。
        let turn = |key: &str| -> Result<f32, String> {
            Ok(number(t, key, k)?.unwrap_or(0.0).rem_euclid(1.0) as f32)
        };
        let reach = |key: &str, or: f64| -> Result<f32, String> {
            Ok(within(number(t, key, k)?.unwrap_or(or)))
        };
        // 円弧と扇形は始点を1周内へ、長さを0〜1周に収める。
        let sweep = || -> Result<(f32, f32), String> {
            let from = number(t, "from", k)?.unwrap_or(0.0);
            let span = number(t, "to", k)?.unwrap_or(1.0) - from;
            let from = from.rem_euclid(1.0);
            Ok((from as f32, (from + span.clamp(0.0, 1.0)) as f32))
        };
        let shape = match k {
            "hand" => Shape::Hand {
                turn: turn("turn")?,
                from: reach("from", 0.0)?,
                to: reach("to", 1.0)?,
                width: length(t, "width", k)?.unwrap_or(4.0),
                rounded: flag(t, "rounded", k)?,
            },
            "dot" => Shape::Dot {
                turn: turn("turn")?,
                reach: reach("reach", 0.0)?,
                radius: length(t, "radius", k)?.unwrap_or(4.0),
            },
            "arc" => {
                let (from, to) = sweep()?;
                Shape::Arc {
                    from,
                    to,
                    reach: reach("reach", 1.0)?,
                    width: length(t, "width", k)?.unwrap_or(4.0),
                    rounded: flag(t, "rounded", k)?,
                }
            }
            "sector" => {
                let (from, to) = sweep()?;
                Shape::Sector {
                    from,
                    to,
                    reach: reach("reach", 1.0)?,
                }
            }
            "path" => Shape::Path(self.contours(t, k)?),
            "pixels" => Shape::Pixels {
                turn: turn("turn")?,
                reach: reach("reach", 0.0)?,
                rows: self.rows(t, k)?,
                size: length(t, "size", k)?.unwrap_or(4.0),
            },
            "digit" => {
                let digit = number(t, "digit", k)?.ok_or("digit: digit is required")?;
                if digit.fract() != 0.0 || !(0.0..10.0).contains(&digit) {
                    return Err("digit: digit must be an integer from 0 to 9".into());
                }
                Shape::Digit {
                    digit: digit as usize,
                    at: (reach("x", 0.0)?, reach("y", 0.0)?),
                    height: reach("height", 0.5)?.max(0.0),
                }
            }
            "label" => Shape::Label(self.label(t, k)?),
            _ => {
                let mut ink = |key: &str| {
                    (self.ink(t, k, key)?).ok_or_else(|| format!("{k}: {key} is required"))
                };
                Shape::Backdrop([ink("top")?, ink("middle")?, ink("bottom")?])
            }
        };
        Ok(Drawing {
            shape,
            ink: (self.ink(t, k, "color")?).unwrap_or(Ink::one(Base::Role(Color::NeutralText))),
            opacity: number(t, "opacity", k)?.map_or(1.0, |n| n.clamp(0.0, 1.0) as f32),
            scale: 1.0,
        })
    }

    /// 図形の色: 役割の名前、`#rrggbb`、または2色を混ぜる `{ from, to, at }`。
    fn ink(&mut self, t: &Table, kind: &str, key: &str) -> Result<Option<Ink>, String> {
        let Value::Table(blend) = raw(t, key, kind)? else {
            return Ok(self.choice(t, kind, key, Base::parse)?.map(Ink::one));
        };
        let mut base = |end: &str| {
            (self.choice(&blend, key, end, Base::parse)?)
                .ok_or_else(|| format!("{kind}: {key}.{end} is required"))
        };
        Ok(Some(Ink {
            from: base("from")?,
            to: base("to")?,
            at: number(&blend, "at", key)?.unwrap_or(0.0).clamp(0.0, 1.0) as f32,
        }))
    }

    /// `ui.path` の輪郭（`{ x1, y1, x2, y2, ... }` の並び）。
    fn contours(&mut self, t: &Table, kind: &str) -> Result<Vec<Vec<(f32, f32)>>, String> {
        let Value::Table(contours) = raw(t, "contours", kind)? else {
            return Err(format!("{kind}: contours must be an array of point arrays"));
        };
        let mut out = Vec::new();
        for i in 1..=contours.raw_len() {
            let Value::Table(points) = item(&contours, i, kind)? else {
                return Err(format!("{kind}: contours must be an array of point arrays"));
            };
            let len = points.raw_len();
            if len % 2 != 0 {
                return Err(format!("{kind}: a contour must hold pairs of x and y"));
            }
            self.count_points(len / 2, kind)?;
            let at = |i: usize| match item(&points, i, kind)? {
                Value::Integer(n) => Ok(within(n as f64)),
                Value::Number(n) if n.is_finite() => Ok(within(n)),
                _ => Err(format!("{kind}: points must be finite numbers")),
            };
            let pairs = (1..=len).step_by(2).map(|i| Ok((at(i)?, at(i + 1)?)));
            out.push(pairs.collect::<Result<_, String>>()?);
        }
        Ok(out)
    }

    /// `ui.pixels` の行（`#` が点、空白が隙間）。
    fn rows(&mut self, t: &Table, kind: &str) -> Result<Vec<String>, String> {
        let Value::Table(rows) = raw(t, "rows", kind)? else {
            return Err(format!("{kind}: rows must be an array of strings"));
        };
        let mut out = Vec::new();
        for i in 1..=rows.raw_len() {
            let row = match item(&rows, i, kind)? {
                Value::String(s) if s.as_bytes().iter().all(|b| matches!(b, b'#' | b' ')) => s,
                _ => return Err(format!("{kind}: rows may only hold '#' and spaces")),
            };
            self.count_points(row.as_bytes().len().max(1), kind)?;
            out.push(row.to_string_lossy());
        }
        Ok(out)
    }

    fn count_points(&mut self, points: usize, kind: &str) -> Result<(), String> {
        self.points += points;
        if self.points > MAX_POINTS {
            return Err(format!("{kind}: more than {MAX_POINTS} points"));
        }
        Ok(())
    }

    fn label(&mut self, t: &Table, k: &str) -> Result<Label, String> {
        let at = |key: &str| Ok::<_, String>(number(t, key, k)?.map(within));
        // 位置は、方向と距離か、中心を原点とする `x` と `y` で決める。
        let (turn, reach) = match (at("x")?, at("y")?) {
            (None, None) => (
                number(t, "turn", k)?.unwrap_or(0.0).rem_euclid(1.0) as f32,
                at("reach")?.unwrap_or(0.0),
            ),
            (x, y) => Text::polar(x.unwrap_or(0.0), y.unwrap_or(0.0)),
        };
        Ok(Label {
            text: self.string(t, "text", k)?.unwrap_or_default(),
            font: (self.choice(t, k, "font", |f| {
                Some(match f {
                    "mono" => LabelFont::Mono,
                    "serif" => LabelFont::Serif,
                    "engraved" => LabelFont::Engraved,
                    _ => return None,
                })
            })?)
            .unwrap_or(LabelFont::Body),
            weight: (self.choice(t, k, "weight", |w| {
                Some(match w {
                    "normal" => FontWeight::NORMAL,
                    "medium" => FontWeight::MEDIUM,
                    "bold" => FontWeight::BOLD,
                    _ => return None,
                })
            })?)
            .unwrap_or(FontWeight::NORMAL),
            size: length(t, "size", k)?.unwrap_or(font_size::MD),
            turn,
            reach,
            spin: number(t, "spin", k)?.unwrap_or(0.0).rem_euclid(1.0) as f32,
            bend: (self.choice(t, k, "bend", |b| {
                Some(match b {
                    "over" => Bend::Over,
                    "under" => Bend::Under,
                    _ => return None,
                })
            })?)
            .unwrap_or(Bend::None),
            start: (self.choice(t, k, "anchor", |a| match a {
                "start" => Some(true),
                "center" => Some(false),
                _ => None,
            })?)
            .unwrap_or(false),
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

    /// 文字列の属性。Rust へコピーする前に、1要素の長さとツリー全体の合計長を確認する（同じ長い文字列を多数の要素で再利用できるため）。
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

/// 文字盤でだけ使える図形の種類。
const SHAPES: [&str; 9] = [
    "hand", "dot", "arc", "sector", "path", "pixels", "digit", "label", "backdrop",
];

/// 中心からの距離や座標を [`MAX_REACH`] に収める。
fn within(n: f64) -> f32 {
    n.clamp(-MAX_REACH, MAX_REACH) as f32
}

/// 配列 `t` の `i` 番目。
fn item(t: &Table, i: usize, kind: &str) -> Result<Value, String> {
    t.raw_get(i).map_err(|e| format!("{kind}: {e}"))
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

/// 大きさの属性（px。0から [`MAX_LENGTH`] に収める）。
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

/// 真偽値の属性。真偽値と `nil` のみ受け付ける（`mlua` の変換はあらゆる値を真偽値にするため）。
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
    /// 入力欄を押したとき: フォーカスを移し、仮想キーボードを出す。`secret` は伏せて出す欄。
    fn edit(&self, focus: &FocusHandle, secret: bool, window: &mut Window, cx: &mut App);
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
            grow,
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
                .when(grow, |d| d.flex_1().min_w_0())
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
            // 続けて並ぶ図形は、1つのサーフェスにまとめて描く（目盛りや星のように数が多くても、要素は増えない）。
            let mut layers = Vec::new();
            let mut shapes = Vec::new();
            for node in nodes {
                match node {
                    Node::Shape(drawing) => shapes.push(drawing),
                    node => {
                        if !shapes.is_empty() {
                            layers.push(canvas(std::mem::take(&mut shapes), theme));
                        }
                        layers.push(build(node, theme, handler, images, false));
                    }
                }
            }
            if !shapes.is_empty() {
                layers.push(canvas(shapes, theme));
            }
            let layers = layers.into_iter();
            div()
                .relative()
                .size_full()
                .children(layers.map(|c| div().absolute().inset_0().child(c)))
                .into_any_element()
        }
        Node::Text {
            id,
            text,
            size,
            weight,
            color,
            opacity,
            line_height,
            truncate,
            max_width,
        } => div()
            .text_size(px(size))
            .font_weight(weight)
            .text_color(rgba(fade(color.of(theme), opacity)))
            .when_some(line_height, |d, h| d.line_height(px(size * h)))
            .when(truncate, |d| d.min_w_0().truncate())
            .when_some(max_width, |d, w| d.max_w(px(w)))
            .when_some(id, |d, id| d.debug_selector(move || id))
            .child(text)
            .into_any_element(),
        Node::Shape(drawing) => canvas(vec![drawing], theme),
        Node::Spinner { size } => components::spinner(theme, size).into_any_element(),
        Node::Icon { icon, size, color } => design::icon(icon)
            .size(px(size))
            .color(rgba(color.of(theme)))
            .into_any_element(),
        Node::Image {
            src,
            size,
            circle,
            rounded,
            dim,
            fallback,
            scale,
        } => {
            // 広げた画像は、ページの角か、手首の画面の円に合わせて丸める。
            let circle = circle && size.is_none();
            let radius = px(scale
                * match (rounded, size) {
                    _ if circle => crate::FACE_SIZE / 2.0,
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
                        .rounded(radius)
                        .when(circle, |i| i.circular_corners());
                    match size {
                        Some(s) => i.size(px(s)),
                        // `img` は画像の縦横比を維持するため、`size_full` だけでは高さが幅から決まりコンテナからはみ出す
                        // （はみ出した下の角はコンテナで四角く切られ、角丸が見えない）。四辺をコンテナに合わせて大きさを決める。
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
            // 広げた画像（`Cover`）はコンテナからはみ出して描画されるため、コンテナでクリッピングする。
            sized(div().relative().overflow_hidden())
                .child(picture)
                .when(dim, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radius)
                            .when(circle, |d| d.circular_corners())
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
            selected,
            size,
            icon_size,
            on_press,
        } => {
            let picture = match (image.and_then(|i| images.get(i)), icon) {
                // 文字も画像も無いアイコンだけのボタンは、丸いボタンにする（ツールチップで何のボタンかを示す）。
                (None, Some(glyph)) if label.is_empty() => {
                    let tooltip = tooltip.unwrap_or_default();
                    let mut b = match size {
                        None => components::icon_button(theme, id, glyph, tooltip, variant),
                        Some(d) => components::round_button(theme, id, tooltip, variant)
                            .size(px(d))
                            .circular_corners()
                            .child(
                                design::icon(glyph)
                                    .weight(design::Weight::Bold)
                                    .size(px(icon_size.unwrap_or(d / 2.0))),
                            ),
                    };
                    if glass {
                        b = glass_button(b, theme);
                    }
                    if size.is_some() {
                        // 小さな画面で押せる所が分かるよう、背景を濃くする（glass とゴーストだけに働く）。
                        b = b.background_opacity(SIZED_GLASS_OPACITY);
                    }
                    b = b.selected(selected);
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
            b = b.selected(selected);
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
            seek,
            on_change,
            on_release,
        } => {
            let notify = |f: Option<Function>| {
                let h = handler.clone();
                move |v: f32, window: &mut Window, cx: &mut App| {
                    if let Some(f) = &f {
                        h.call(f, Value::Number(v as f64), window, cx);
                    }
                }
            };
            let slider = components::slider(theme, id, value, notify(on_change))
                .on_release(notify(on_release));
            if !seek {
                return slider.into_any_element();
            }
            // `ui.progress` と同じく、横に並べると残りの幅、縦に並べると親の幅いっぱいに広がる。
            div()
                .when(in_row, |d| d.flex_1())
                .when(!in_row, |d| d.w_full())
                .min_w_0()
                .child(slider.seek(theme))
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

/// 図形 `drawings` を、下から順に1つのサーフェスに描く。
fn canvas(drawings: Vec<Drawing>, theme: &Theme) -> AnyElement {
    let theme = *theme;
    let paint = gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            for drawing in drawings {
                drawing.paint(&theme, bounds, window, cx);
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

impl Drawing {
    fn paint(self, theme: &Theme, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let color = fade(self.ink.of(theme), self.opacity);
        let pen = &mut Pen::new(window, bounds, self.scale);
        match self.shape {
            Shape::Hand {
                turn,
                from,
                to,
                width,
                rounded,
            } => match rounded {
                true => pen.rounded_spoke(turn, from, to, width, color),
                false => pen.spoke(turn, from, to, width, color),
            },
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
                rounded,
            } => match rounded {
                true => pen.rounded_arc(from, to, reach, width, color),
                false => pen.arc(from, to, reach, width, color),
            },
            Shape::Sector { from, to, reach } => pen.sector(from, to, reach, color),
            Shape::Path(contours) => pen.shape(&contours, color),
            Shape::Pixels {
                turn,
                reach,
                rows,
                size,
            } => {
                let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
                pen.dots(turn, reach, &rows, size, color);
            }
            Shape::Digit { digit, at, height } => pen.digit(digit, at, height, color),
            Shape::Backdrop(colors) => pen.backdrop(colors.map(|c| c.of(theme))),
            Shape::Label(label) => {
                let font = match label.font {
                    LabelFont::Body => design::font::font(),
                    LabelFont::Mono => design::font::mono(),
                    LabelFont::Serif => design::font::serif(),
                    LabelFont::Engraved => design::font::engraved(),
                };
                let text = Text {
                    font: gpui::Font {
                        weight: label.weight,
                        ..font
                    },
                    turn: label.turn,
                    reach: label.reach,
                    spin: label.spin,
                    bend: label.bend,
                    start: label.start,
                    ..Text::new(label.text, label.size, label.weight, color)
                };
                text.paint(bounds, self.scale, window, cx);
            }
        }
    }
}

/// 入力欄に出す値。伏せるなら、値の文字数だけの `•` にする。
fn shown_text(value: &str, secret: bool) -> String {
    if secret {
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
    let focus = handler.focus(&id);
    let shown = ui::keyboard::field_text(
        shown_text(&value, secret),
        placeholder.unwrap_or_default(),
        focus.as_ref(),
    )
    .theme(theme)
    .secret(secret);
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
        .child(shown);
    if let Some(focus) = focus {
        let h = handler.clone();
        let target = focus.clone();
        field = field
            .track_focus(&focus)
            .on_click(move |_, window, cx| h.edit(&target, secret, window, cx));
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
    b.ghost_background(&theme.opposite())
        .background_opacity(GLASS_OPACITY)
}

/// `tone` を指定した部品の中で使うテーマ。
pub(crate) fn toned(theme: &Theme, tone: Option<Tone>) -> Theme {
    match tone {
        Some(Tone::Light) => Theme::LIGHT,
        Some(Tone::Dark) => Theme::DARK,
        None => *theme,
    }
}

#[cfg(test)]
mod tests;
