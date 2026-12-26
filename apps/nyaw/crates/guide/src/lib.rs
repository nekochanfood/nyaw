//! 層4: 操作ガイド。コントローラーのレンダリング画像（[`controller`]）に、操作部分を円で囲み、テールで説明と結ぶ。
//! 画像とボタンの位置はリポジトリルートの `assets/renders`（ビルドに埋め込む）。機種の判定は入力層（`input::Controller`）。
//! 詳細は `AGENT.md`。

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use design::animation::Motion;
use design::{Theme, font_size, spacing};
use gpui::{
    App, Hsla, Image, ImageFormat, IntoElement, PathBuilder, Pixels, Point, RenderOnce,
    SharedString, Window, canvas, div, img, point, prelude::*, px, rgba,
};
use kernel::Hand;
pub use kernel::subsystems::input::{Control, Controller, Model};

/// 画像の一辺（px）。ボタンの座標はこの大きさの画像の上の値。
pub const IMAGE_PX: f32 = 1024.0;

/// ボタン1つ（`assets/renders/buttons/<手>/<名前>.json` の `buttons`）。座標は画像の px。
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Part {
    pub id: String,
    pub x: f32,
    pub y: f32,
    /// 画像上でボタンが占める半径。隠れている要素は0。
    #[serde(default)]
    pub radius: f32,
    /// 正面から見えるか（トリガーなど裏側の部品は見えない）。
    pub visible: bool,
}

#[derive(serde::Deserialize)]
struct Coordinates {
    width: f32,
}

#[derive(serde::Deserialize)]
struct Sheet {
    coordinates: Coordinates,
    buttons: Vec<Part>,
}

/// 埋め込んだ画像とボタンの表: (手, レンダーモデル名, PNG, JSON)。
macro_rules! assets {
    ($($side:literal $name:literal),* $(,)?) => {
        &[$((
            $side,
            $name,
            include_bytes!(concat!("../../../../../assets/renders/", $side, "/", $name, ".png")),
            include_str!(concat!("../../../../../assets/renders/buttons/", $side, "/", $name, ".json")),
        )),*]
    };
}

type Asset = (&'static str, &'static str, &'static [u8], &'static str);

const ASSETS: &[Asset] = assets![
    "left" "frame_controller_left",
    "left" "oculus_cv1_controller_left",
    "left" "oculus_quest2_controller_left",
    "left" "oculus_quest_plus_controller_left",
    "left" "oculus_quest_pro_controller_left",
    "left" "oculus_rifts_controller_left",
    "left" "pico_4_controller_left",
    "left" "pico_4_ultra_controller_left",
    "left" "valve_controller_knu_1_0_left",
    "left" "vive_focus3_controller_left",
    "left" "vr_controller_vive_1_5",
    "right" "frame_controller_right",
    "right" "oculus_cv1_controller_right",
    "right" "oculus_quest2_controller_right",
    "right" "oculus_quest_plus_controller_right",
    "right" "oculus_quest_pro_controller_right",
    "right" "oculus_rifts_controller_right",
    "right" "pico_4_controller_right",
    "right" "pico_4_ultra_controller_right",
    "right" "valve_controller_knu_1_0_right",
    "right" "vive_focus3_controller_right",
    "right" "vr_controller_vive_1_5",
];

/// 読み込んだ画像と表（使うときに1度だけ。デコードは GPUI のアセットがバックグラウンドで行う）。
static LOADED: [OnceLock<(Arc<Image>, Vec<Part>)>; ASSETS.len()] =
    [const { OnceLock::new() }; ASSETS.len()];

fn asset(model: Model, hand: Hand) -> &'static (Arc<Image>, Vec<Part>) {
    let side = match hand {
        Hand::Left => "left",
        Hand::Right => "right",
    };
    let name = model.render_model(hand);
    let i = ASSETS
        .iter()
        .position(|a| a.0 == side && a.1 == name)
        .unwrap_or_else(|| panic!("no render for {side}/{name}"));
    LOADED[i].get_or_init(|| {
        let (_, _, png, json) = ASSETS[i];
        let sheet: Sheet = serde_json::from_str(json).expect("assets/renders/buttons JSON");
        assert_eq!(
            sheet.coordinates.width, IMAGE_PX,
            "assets/renders/buttons の座標の大きさ"
        );
        (
            Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())),
            sheet.buttons,
        )
    })
}

/// `model` の `hand` のすべてのボタン。
pub fn sheet(model: Model, hand: Hand) -> &'static [Part] {
    &asset(model, hand).1
}

/// `model` の `hand` のボタンのうち、部品名 `part`（`grip` なら Vive の `grip_left` / `grip_right` も）に当たるもの。
pub fn parts(model: Model, hand: Hand, part: &str) -> Vec<Part> {
    sheet(model, hand)
        .iter()
        .filter(|p| {
            p.id == part
                || p.id
                    .strip_prefix(part)
                    .is_some_and(|s| matches!(s, "_left" | "_right"))
        })
        .cloned()
        .collect()
}

/// 操作の名前（表示用）。
pub fn control_name(cx: &App, control: Control) -> SharedString {
    match control {
        Control::Select => i18n::t(cx, "guide.control.select"),
        Control::Grab => i18n::t(cx, "guide.control.grab"),
        Control::Menu => i18n::t(cx, "guide.control.menu"),
        Control::Shortcut => i18n::t(cx, "guide.control.shortcut"),
        Control::Scroll => i18n::t(cx, "guide.control.scroll"),
        Control::RightClick => i18n::t(cx, "guide.control.right_click"),
        Control::MiddleClick => i18n::t(cx, "guide.control.middle_click"),
    }
}

/// 操作で何が起きるか（表示用）。
pub fn control_detail(cx: &App, control: Control) -> SharedString {
    match control {
        Control::Select => i18n::t(cx, "guide.detail.select"),
        Control::Grab => i18n::t(cx, "guide.detail.grab"),
        Control::Menu => i18n::t(cx, "guide.detail.menu"),
        Control::Shortcut => i18n::t(cx, "guide.detail.shortcut"),
        Control::Scroll => i18n::t(cx, "guide.detail.scroll"),
        Control::RightClick => i18n::t(cx, "guide.detail.right_click"),
        Control::MiddleClick => i18n::t(cx, "guide.detail.middle_click"),
    }
}

/// 部品の名前（表示用。表に無い部品は ID を大文字にしたもの）。
pub fn part_name(cx: &App, part: &str) -> SharedString {
    match part {
        "trigger" => i18n::t(cx, "guide.part.trigger"),
        "grip" | "grip_left" | "grip_right" => i18n::t(cx, "guide.part.grip"),
        "thumbstick" => i18n::t(cx, "guide.part.thumbstick"),
        "trackpad" => i18n::t(cx, "guide.part.trackpad"),
        "menu" => i18n::t(cx, "guide.part.menu"),
        "system" => i18n::t(cx, "guide.part.system"),
        "bumper" => i18n::t(cx, "guide.part.bumper"),
        "view" => i18n::t(cx, "guide.part.view"),
        "dpad_up" => i18n::t(cx, "guide.part.dpad_up"),
        "dpad_down" => i18n::t(cx, "guide.part.dpad_down"),
        "dpad_left" => i18n::t(cx, "guide.part.dpad_left"),
        "dpad_right" => i18n::t(cx, "guide.part.dpad_right"),
        other => other.replace('_', " ").to_uppercase().into(),
    }
}

/// `controller` の `hand` で割り当てのある操作ごとの説明（画像に部品のある操作だけ）。ラベルの ID は `guide-<操作>`。
pub fn bindings(cx: &App, controller: Controller, hand: Hand) -> Vec<(Control, Callout)> {
    Control::ALL
        .into_iter()
        .filter_map(|control| {
            let found: Vec<&'static str> = controller
                .parts(control, hand)
                .into_iter()
                .filter(|p| !parts(controller.model, hand, p).is_empty())
                .collect();
            if found.is_empty() {
                return None;
            }
            let names: Vec<SharedString> = found.iter().map(|p| part_name(cx, p)).collect();
            Some((
                control,
                Callout {
                    id: format!("guide-{}", control_id(control)).into(),
                    parts: found,
                    title: control_name(cx, control),
                    detail: Some(names.join(" / ").into()),
                },
            ))
        })
        .collect()
}

/// 操作の ID（`debug_selector` 用）。
pub fn control_id(control: Control) -> &'static str {
    match control {
        Control::Select => "select",
        Control::Grab => "grab",
        Control::Menu => "menu",
        Control::Shortcut => "shortcut",
        Control::Scroll => "scroll",
        Control::RightClick => "right-click",
        Control::MiddleClick => "middle-click",
    }
}

/// 説明1つ: 囲む部品（[`Controller::parts`]）と、テールの先に出す見出し・説明文。
#[derive(Debug, Clone)]
pub struct Callout {
    /// 説明ラベルの `debug_selector`。
    pub id: SharedString,
    pub parts: Vec<&'static str>,
    pub title: SharedString,
    pub detail: Option<SharedString>,
}

/// コントローラーの画像と説明。`controller(model, hand).size(px(400.)).callouts(..)`。
#[derive(IntoElement)]
pub struct ControllerGuide {
    model: Model,
    hand: Hand,
    size: Pixels,
    callouts: Vec<Callout>,
    focus: Option<usize>,
}

pub fn controller(model: Model, hand: Hand) -> ControllerGuide {
    ControllerGuide {
        model,
        hand,
        size: px(400.0),
        callouts: Vec::new(),
        focus: None,
    }
}

impl ControllerGuide {
    /// 画像の一辺。説明の列は左右に [`GUTTER`] の割合ずつ足す。
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn callouts(mut self, callouts: Vec<Callout>) -> Self {
        self.callouts = callouts;
        self
    }

    /// 強調する説明（ほかは薄くする）。`None` ならすべて同じ強さ。
    pub fn focus(mut self, focus: Option<usize>) -> Self {
        self.focus = focus;
        self
    }
}

/// 説明の列の幅（画像の一辺に対する割合）。
pub const GUTTER: f32 = 0.5;
/// 説明ラベルの高さ（px）。ラベルどうしはこれ以上離す。列に入りきらなければ詰め、説明文を省略する（[`TITLE_ONLY_H`] 未満）。
const LABEL_H: f32 = 52.0;
const LABEL_GAP: f32 = 16.0;
/// ラベルの見出し（操作の名前）と説明文（部品の名前）の間（px）。
const LABEL_LINE_GAP: f32 = 4.0;
/// テールの始まりとラベルの文字の間（px）。
const LABEL_TAIL_GAP: f32 = spacing::SM;
const TITLE_ONLY_H: f32 = 44.0;
/// 円をボタンの縁からどれだけ離すか（表示の px）。線の太さ（[`RING_W`]）を引いても隙間が残り、ボタンの形と刻印が見える。
const RING_PAD: f32 = 9.0;
const RING_W: f32 = 3.0;
/// 小さく写るボタンでも、円の内側に収める最小の半径（表示の px）。
const RING_MIN: f32 = 7.0;
/// 握り全体のような大きな部品でも画像を覆わないよう、ボタンの半径をこれ（画像の px）で打ち切る。
const RING_MAX: f32 = 110.0;

/// 円1つ（表示の px。部品が見えないときは無い）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    pub center: Point<f32>,
    pub radius: f32,
}

/// 説明1つの配置（表示の px、左上が原点）。
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// 左の列か。
    pub left: bool,
    /// ラベルの縦の中心と高さ。
    pub y: f32,
    pub h: f32,
    /// 部品ごとの、円（見えない部品は `None`）とテールの終点（円の縁、見えない部品は中心）。
    pub targets: Vec<(Option<Ring>, Point<f32>)>,
}

/// 画像の一辺 `size`（px）のときの説明の配置。部品が1つも無い説明は `None`。
/// ラベルは部品の高さに置き、重なる分だけ下へ（下端を越えたら上へ）ずらす。左右は部品が画像のどちら側かで決め、
/// 片側に偏る分は中央寄りの部品から反対側へ回して、左右の数の差を1以内にする。
pub fn layout(model: Model, hand: Hand, size: f32, callouts: &[Callout]) -> Vec<Option<Placed>> {
    let scale = size / IMAGE_PX;
    let gutter = size * GUTTER;
    let mut placed: Vec<Option<Placed>> = callouts
        .iter()
        .map(|c| {
            let found: Vec<Part> = c.parts.iter().flat_map(|p| parts(model, hand, p)).collect();
            if found.is_empty() {
                return None;
            }
            let n = found.len() as f32;
            let x = found.iter().map(|p| p.x).sum::<f32>() / n * scale;
            let y = found.iter().map(|p| p.y).sum::<f32>() / n * scale;
            let targets = found
                .iter()
                .map(|p| {
                    let center = point(gutter + p.x * scale, p.y * scale);
                    let radius = (p.radius.min(RING_MAX) * scale).max(RING_MIN) + RING_PAD;
                    (p.visible.then_some(Ring { center, radius }), center)
                })
                .collect();
            Some(Placed {
                left: x < size / 2.0,
                y,
                h: LABEL_H,
                targets,
            })
        })
        .collect();
    // 片側に偏っていれば、中央寄りの部品のラベルから反対側へ回す（部品の x は円の中心から）。
    let step = LABEL_H + LABEL_GAP;
    let x_of =
        |p: &Placed| p.targets.iter().map(|(_, c)| c.x).sum::<f32>() / p.targets.len() as f32;
    for left in [true, false] {
        loop {
            let count = |side: bool| placed.iter().flatten().filter(|p| p.left == side).count();
            if count(left) <= count(!left) + 1 {
                break;
            }
            let inner = placed
                .iter_mut()
                .flatten()
                .filter(|p| p.left == left)
                .max_by(|a, b| {
                    let (a, b) = (x_of(a), x_of(b));
                    if left {
                        a.total_cmp(&b)
                    } else {
                        b.total_cmp(&a)
                    }
                })
                .expect("column is not empty");
            inner.left = !left;
        }
    }
    for left in [true, false] {
        let mut column: Vec<&mut Placed> = placed
            .iter_mut()
            .flatten()
            .filter(|p| p.left == left)
            .collect();
        column.sort_by(|a, b| a.y.total_cmp(&b.y));
        // それでも入らなければ、ラベルを低くして詰める。
        let step = step.min(size / column.len().max(1) as f32);
        let h = step - LABEL_GAP;
        let mut floor = h / 2.0;
        for p in column.iter_mut() {
            p.h = h;
            p.y = p.y.max(floor);
            floor = p.y + step;
        }
        let mut ceiling = size - h / 2.0;
        for p in column.iter_mut().rev() {
            p.y = p.y.min(ceiling);
            ceiling = p.y - step;
        }
    }
    // テールはラベルの脇から画像の余白（折れ点）まで水平に出て、そこから円の縁（見えない部品は中心）へ向かう。
    for p in placed.iter_mut().flatten() {
        let bend = elbow(p, size);
        for (ring, end) in &mut p.targets {
            *end = edge(*ring, *end, bend);
        }
    }
    placed
}

/// テールの折れ点（画像の余白の中、ラベルと同じ高さ）。
fn elbow(p: &Placed, size: f32) -> Point<f32> {
    let gutter = size * GUTTER;
    let x = if p.left {
        gutter + ELBOW_INSET
    } else {
        gutter + size - ELBOW_INSET
    };
    point(x, p.y)
}

/// 折れ点を画像の端からどれだけ内側に置くか（px）。画像の余白（5%）に収まる。
const ELBOW_INSET: f32 = 8.0;

/// 円の縁のうち `from` に向いた点（円が無ければ中心）。
fn edge(ring: Option<Ring>, center: Point<f32>, from: Point<f32>) -> Point<f32> {
    let Some(r) = ring else { return center };
    let (dx, dy) = (from.x - center.x, from.y - center.y);
    let d = (dx * dx + dy * dy).sqrt().max(1e-3);
    point(center.x + dx / d * r.radius, center.y + dy / d * r.radius)
}

impl RenderOnce for ControllerGuide {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let size = f32::from(self.size);
        let gutter = size * GUTTER;
        let placed = layout(self.model, self.hand, size, &self.callouts);
        // ラベルの無い側の列は空けない（画像とラベルをまとめた幅で中央に寄せられるように）。配置は左の列がある前提なので、
        // 左の列が無ければ左へ `gutter` だけずらす。
        let side = |left: bool| placed.iter().flatten().any(|p| p.left == left);
        let (left_w, right_w) = (
            if side(true) { gutter } else { 0.0 },
            if side(false) { gutter } else { 0.0 },
        );
        let dx = left_w - gutter;
        let shift = |p: Point<f32>| point(p.x + dx, p.y);
        let width = left_w + size + right_w;
        let accent = Hsla::from(rgba(theme.accent_solid));
        let strength = |i: usize| match self.focus {
            Some(f) if f != i => 0.3,
            _ => 1.0,
        };
        // テール（線）は1枚のキャンバスに描画する。見えない部品へは破線。
        // (強さ, ラベルの脇, 折れ点, [(見えない部品か, 終点)])
        type Tail = (f32, Point<f32>, Point<f32>, Vec<(bool, Point<f32>)>);
        let tails: Vec<Tail> = placed
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let p = p.as_ref()?;
                let x = if p.left {
                    left_w - spacing::SM
                } else {
                    left_w + size + spacing::SM
                };
                Some((
                    strength(i),
                    point(x, p.y),
                    shift(elbow(p, size)),
                    p.targets
                        .iter()
                        .map(|(ring, end)| (ring.is_none(), shift(*end)))
                        .collect(),
                ))
            })
            .collect();
        let lines = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let at = |p: Point<f32>| bounds.origin + point(px(p.x), px(p.y));
                for (alpha, start, elbow, targets) in &tails {
                    let (color, elbow) = (accent.opacity(*alpha), *elbow);
                    let mut lead = PathBuilder::stroke(px(2.0));
                    lead.move_to(at(*start));
                    lead.line_to(at(elbow));
                    if let Ok(path) = lead.build() {
                        window.paint_path(path, color);
                    }
                    for (hidden, end) in targets {
                        let mut tail = PathBuilder::stroke(px(2.0));
                        if *hidden {
                            tail = tail.dash_array(&[px(5.0), px(4.0)]);
                        }
                        tail.move_to(at(elbow));
                        tail.line_to(at(*end));
                        if let Ok(path) = tail.build() {
                            window.paint_path(path, color);
                        }
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let (image, _) = asset(self.model, self.hand);
        let mut root = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(self.size)
            .child(
                img(image.clone())
                    .absolute()
                    .left(px(left_w))
                    .top_0()
                    .size(self.size),
            )
            .child(lines);
        for (i, (callout, p)) in self.callouts.iter().zip(&placed).enumerate() {
            let Some(p) = p else { continue };
            let alpha = strength(i);
            for (ring, _) in &p.targets {
                let Some(r) = ring else { continue };
                // ボタンの縁から離した円。UI の角丸はスーパーエリプスなので、円に戻す。
                let id = format!("{}-ring", callout.id);
                let (c, d) = (shift(r.center), 2.0 * r.radius);
                root = root.child(
                    div()
                        .debug_selector(move || id.clone())
                        .absolute()
                        .left(px(c.x - r.radius))
                        .top(px(c.y - r.radius))
                        .size(px(d))
                        .rounded_full()
                        .circular_corners()
                        .border(px(RING_W))
                        .border_color(accent.opacity(alpha)),
                );
            }
            // ラベルは背景に直接置く文字だけ（背景・枠は付けない）。画像の側へ寄せる。強調するラベルの見出しはアクセント色。
            let id = callout.id.clone();
            let label = div()
                .debug_selector(move || id.to_string())
                .absolute()
                .top(px(p.y - p.h / 2.0))
                .h(px(p.h))
                .max_w(px(gutter - 2.0 * spacing::SM - LABEL_TAIL_GAP))
                .when(p.left, |d| {
                    d.right(px(width - left_w + spacing::SM + LABEL_TAIL_GAP))
                })
                .when(!p.left, |d| {
                    d.left(px(left_w + size + spacing::SM + LABEL_TAIL_GAP))
                })
                .opacity(alpha)
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(LABEL_LINE_GAP))
                .when(p.left, |d| d.items_end())
                .child(
                    div()
                        .text_size(px(font_size::MD))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(if self.focus == Some(i) {
                            accent
                        } else {
                            rgba(theme.neutral_text).into()
                        })
                        .truncate()
                        .child(callout.title.clone()),
                )
                .children(
                    callout
                        .detail
                        .clone()
                        .filter(|_| p.h >= TITLE_ONLY_H)
                        .map(|d| {
                            div()
                                .text_size(px(font_size::SM))
                                .text_color(rgba(theme.neutral_text_low))
                                .truncate()
                                .child(d)
                        }),
                );
            root = root.child(label);
        }
        root
    }
}

/// 寄って映すとき、顔（[`face`]）の幅・高さを枠のこの割合までにする（小さい方の倍率に合わせる）。
const FACE_W: f32 = 0.42;
const FACE_H: f32 = 0.55;
/// 顔の中心を置く高さ（枠の高さに対する割合）。下の握りは枠の下で切れる。
const FACE_Y: f32 = 0.5;

/// 顔: 見えるボタン（握りを除く）をすべて囲む枠（画像の px。左上と右下）。機種ごとにボタンの並ぶ広さが違うので、
/// 寄って映すときの倍率をここから決める（[`framing`]）。
pub fn face(model: Model, hand: Hand) -> (Point<f32>, Point<f32>) {
    let face = sheet(model, hand)
        .iter()
        .filter(|p| p.visible && !p.id.starts_with("grip"));
    face.fold(
        (point(f32::MAX, f32::MAX), point(f32::MIN, f32::MIN)),
        |(lo, hi), p| {
            (
                point(lo.x.min(p.x - p.radius), lo.y.min(p.y - p.radius)),
                point(hi.x.max(p.x + p.radius), hi.y.max(p.y + p.radius)),
            )
        },
    )
}

/// 幅 `w`・高さ `h`（px）の枠に寄って映すときの、画像の一辺と左上（枠の px）。顔を枠の横中央・[`FACE_Y`] の高さに置く。
pub fn framing(model: Model, hand: Hand, w: f32, h: f32) -> (f32, Point<f32>) {
    let (lo, hi) = face(model, hand);
    let s = (w * FACE_W / (hi.x - lo.x)).min(h * FACE_H / (hi.y - lo.y));
    let center = point((lo.x + hi.x) / 2.0 * s, (lo.y + hi.y) / 2.0 * s);
    (
        IMAGE_PX * s,
        point(w / 2.0 - center.x, h * FACE_Y - center.y),
    )
}

/// ダブルタップの1周期（秒）と、2つの波紋の始まり。
const TAP_PERIOD: f32 = 1.8;
const TAPS: [f32; 2] = [0.0, 0.3];
/// 押す: 波紋がボタンを囲む円の大きさで透明から現れ、内へ沈みながら濃くなる時間（秒）と、沈む割合。
const PRESS: f32 = 0.16;
const PRESS_DEPTH: f32 = 0.15;
/// 離す: 沈んだ波紋が外へ広がりきって消える時間（秒）と、広がる大きさ（ボタンを囲む円の半径に対する増分）。
const RIPPLE: f32 = 0.8;
const RIPPLE_GROW: f32 = 0.6;
/// 波紋の線の太さ（px）。
const RIPPLE_W: f32 = 5.0;
/// 登場: 待つ時間（秒。ページの遷移を待つ）、下から上がってくる時間（秒）と距離（枠の高さに対する割合）。
const ENTER_DELAY: f32 = 0.15;
const ENTER: f32 = 0.6;

/// 動きを止めている間は0になる、待つ時間と上がってくる時間（秒）。
fn enter_delay() -> f32 {
    design::animation::scaled((ENTER_DELAY * 1000.0) as u64) as f32 / 1000.0
}
fn enter_len() -> f32 {
    design::animation::scaled((ENTER * 1000.0) as u64) as f32 / 1000.0
}
const ENTER_RISE: f32 = 0.12;

/// 時刻 `t`（秒）が、周期の中で波紋の出ていない合間なら、次の周期の波紋が始まるまでの秒。
fn rest(t: f32) -> Option<f32> {
    let t = t.rem_euclid(TAP_PERIOD);
    // 境界の丸めがずれないよう、[`double_tap`] と同じ引き算で比べる。
    (t - TAPS[1] >= PRESS + RIPPLE).then_some(TAP_PERIOD - t)
}

/// 周期の中の時刻 `t`（秒）での波紋（大きさ・濃さ。大きさ1がボタンを囲む円。出ていなければ濃さ0）。
/// 押すと透明から現れつつ内へ沈み（[`PRESS`]）、離すと外へ広がり、広がる間は濃いまま終わり際に消える（[`RIPPLE`]）。
pub fn double_tap(t: f32) -> [(f32, f32); 2] {
    let t = t.rem_euclid(TAP_PERIOD);
    // イージングは animation に集約する（減速して止まる・加速して消える）。
    let out = |k: f32| Motion::Enter.ease(k);
    TAPS.map(|at| {
        let dt = t - at;
        if (0.0..PRESS).contains(&dt) {
            let k = dt / PRESS;
            (1.0 - PRESS_DEPTH * out(k), out(k))
        } else if (PRESS..PRESS + RIPPLE).contains(&dt) {
            let k = (dt - PRESS) / RIPPLE;
            (
                1.0 - PRESS_DEPTH + (PRESS_DEPTH + RIPPLE_GROW) * out(k),
                1.0 - Motion::Exit.ease(k),
            )
        } else {
            (1.0, 0.0)
        }
    })
}

/// 登場の進み具合（0〜1）。`elapsed` は [`Zoom::enter`] からの秒。待ってから減速しつつ上がる（`Motion::Enter`）。
pub fn entrance(elapsed: f32) -> f32 {
    let rise = Duration::from_secs_f32((elapsed - enter_delay()).max(0.0));
    Motion::Enter.ease(design::animation::progress(rise, (ENTER * 1000.0) as u64).clamp(0.0, 1.0))
}

/// コントローラーを寄って映し、部品 `parts` をダブルタップの波紋（2つずつ、押すと沈み、離すと広がって消える）で示す。
/// 常に出ている円は無い（ボタンと刻印を隠さない）。`enter` を渡すと、その時刻から下から上がりつつ現れ、上がりきってから波紋を出す。
/// `zoom(model, hand).size(w, h).parts(vec!["x"]).fade(px(160.)).enter(Some(at))`。枠の外は切る。
#[derive(IntoElement)]
pub struct Zoom {
    model: Model,
    hand: Hand,
    w: f32,
    h: f32,
    parts: Vec<&'static str>,
    fade: f32,
    edges: f32,
    enter: Option<std::time::Instant>,
}

pub fn zoom(model: Model, hand: Hand) -> Zoom {
    Zoom {
        model,
        hand,
        w: 400.0,
        h: 400.0,
        parts: Vec::new(),
        fade: 0.0,
        edges: 0.0,
        enter: None,
    }
}

impl Zoom {
    pub fn size(mut self, w: Pixels, h: Pixels) -> Self {
        (self.w, self.h) = (f32::from(w), f32::from(h));
        self
    }

    /// 示す部品（[`Controller::parts`]）。画像に無い部品は示さない。
    pub fn parts(mut self, parts: Vec<&'static str>) -> Self {
        self.parts = parts;
        self
    }

    /// 枠の上端からこの高さ（px）で、画像を背景（パネルの背景色）へフェードする。上に重なる文字と干渉させない。
    pub fn fade(mut self, fade: Pixels) -> Self {
        self.fade = f32::from(fade);
        self
    }

    /// 枠の四辺をこの幅（px）で背景色へフェードする（画像が枠で急に途切れて見えないように）。上端は [`Self::fade`] と広い方。
    pub fn edges(mut self, edges: Pixels) -> Self {
        self.edges = f32::from(edges);
        self
    }

    /// 現れ始める時刻（[`design::drive::now`] の時計）。`None` なら最初から出ている。
    pub fn enter(mut self, at: Option<std::time::Instant>) -> Self {
        self.enter = at;
        self
    }
}

/// 登場の無いときの波紋の時刻の起点（周期の位相をそろえるだけなので、最初に描いた時刻でよい）。
static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();

impl RenderOnce for Zoom {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::current(cx);
        let accent = Hsla::from(rgba(theme.accent_solid));
        let (size, at) = framing(self.model, self.hand, self.w, self.h);
        let scale = size / IMAGE_PX;
        let (image, _) = asset(self.model, self.hand);
        let now = design::drive::now();
        // 波紋は上がりきってから。
        let (shown, t) = match self.enter {
            Some(at) => {
                let elapsed = now.saturating_duration_since(at).as_secs_f32();
                (entrance(elapsed), elapsed - enter_delay() - enter_len())
            }
            None => (
                1.0,
                now.duration_since(*EPOCH.get_or_init(|| now)).as_secs_f32(),
            ),
        };
        // 動きを止めている間は、波紋は出さない。
        let still = design::animation::reduced();
        let ripples = double_tap(t).map(|(g, a)| (g, if t < 0.0 || still { 0.0 } else { a }));
        let found: Vec<Part> = self
            .parts
            .iter()
            .flat_map(|p| parts(self.model, self.hand, p))
            .filter(|p| p.visible)
            .collect();
        // 登場の間は毎フレーム、波紋は装飾の頻度で描き、波紋の出ない合間は次の波紋まで描かない。
        if shown < 1.0 {
            design::drive::keep_drawing(window, cx);
        } else if !found.is_empty() && !still {
            match rest(t) {
                Some(rest) => {
                    design::drive::draw_at(now + Duration::from_secs_f32(rest), window, cx)
                }
                None => design::drive::keep_drawing_decor(window, cx),
            }
        }
        let circle = |c: Point<f32>, r: f32, w: f32, color: Hsla| {
            div()
                .absolute()
                .left(px(c.x - r))
                .top(px(c.y - r))
                .size(px(2.0 * r))
                .rounded_full()
                .circular_corners()
                .border(px(w))
                .border_color(color)
        };
        let bg = Hsla::from(rgba(theme.background));
        div()
            .relative()
            .flex_none()
            .w(px(self.w))
            .h(px(self.h))
            .overflow_hidden()
            .child(
                // 画像と波紋は一緒に上がってくる（フェードの帯は枠に留まる）。
                div()
                    .absolute()
                    .left_0()
                    .top(px((1.0 - shown) * ENTER_RISE * self.h))
                    .size_full()
                    .opacity(shown)
                    .child(
                        img(image.clone())
                            .absolute()
                            .left(px(at.x))
                            .top(px(at.y))
                            .size(px(size)),
                    )
                    .children(found.iter().flat_map(|p| {
                        let c = point(at.x + p.x * scale, at.y + p.y * scale);
                        let r = (p.radius.min(RING_MAX) * scale).max(RING_MIN) + RING_PAD;
                        let waves = ripples
                            .iter()
                            .filter(|(_, a)| *a > 0.0)
                            .map(|&(grow, a)| circle(c, r * grow, RIPPLE_W, accent.opacity(a)))
                            .collect::<Vec<_>>();
                        // 示す部品の位置（見えない。テストが場所を確認する）。
                        let id = format!("zoom-ring-{}", p.id);
                        let anchor =
                            circle(c, r, 0.0, accent.opacity(0.0)).debug_selector(move || id);
                        waves.into_iter().chain([anchor])
                    })),
            )
            .children(fades(bg, self.fade.max(self.edges), self.edges))
    }
}

/// 枠の上端を `top`、ほかの三辺を `edges` の幅（px）で、背景色 `bg` へフェードする帯（幅0の辺には置かない）。
fn fades(bg: Hsla, top: f32, edges: f32) -> Vec<gpui::Div> {
    // (グラデーションの向き（度。背景色の側から）, 辺に沿って置く帯)
    let band = |angle: f32, d: gpui::Div| {
        d.absolute().bg(gpui::linear_gradient(
            angle,
            gpui::linear_color_stop(bg, 0.0),
            gpui::linear_color_stop(bg.opacity(0.0), 1.0),
        ))
    };
    let mut out = Vec::new();
    if top > 0.0 {
        out.push(band(180.0, div().top_0().left_0().w_full().h(px(top))));
    }
    if edges > 0.0 {
        out.push(band(0.0, div().bottom_0().left_0().w_full().h(px(edges))));
        out.push(band(90.0, div().top_0().left_0().h_full().w(px(edges))));
        out.push(band(270.0, div().top_0().right_0().h_full().w(px(edges))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どの機種・手にも画像とボタンの表があり、表は読める。
    #[test]
    fn every_model_has_a_render() {
        for model in Model::ALL {
            for hand in [Hand::Left, Hand::Right] {
                let (image, parts) = asset(model, hand);
                assert!(!image.bytes().is_empty());
                assert!(parts.iter().any(|p| p.visible), "{model:?} {hand:?}");
            }
        }
    }

    /// 既定の割り当ての操作は、どの機種でも画像の部品に当たる（メニューは右手。Steam Frame の左手には Touch のボタンが無い）。
    #[test]
    fn default_bindings_point_at_parts() {
        for model in Model::ALL {
            let c = Controller::of(model);
            for hand in [Hand::Left, Hand::Right] {
                let menu = (hand == Hand::Right).then_some(Control::Menu);
                for control in [Control::Select, Control::Grab, Control::Scroll]
                    .into_iter()
                    .chain(menu)
                {
                    let found = c
                        .parts(control, hand)
                        .iter()
                        .flat_map(|p| parts(model, hand, p))
                        .count();
                    assert!(found > 0, "{model:?} {hand:?} {control:?}");
                }
            }
        }
    }

    fn callout(id: &'static str, parts: &[&'static str]) -> Callout {
        Callout {
            id: id.into(),
            parts: parts.to_vec(),
            title: id.into(),
            detail: None,
        }
    }

    /// ラベルは重ならず画像の高さに収まり、見える部品は円で、隠れた部品（トリガー）は円を持たない。円はボタンより大きい。
    #[test]
    fn layout_rings_visible_parts_and_stacks_labels() {
        let size = 400.0;
        let all = [
            "trigger",
            "grip",
            "a",
            "b",
            "thumbstick",
            "system",
            "x",
            "y",
            "menu",
        ];
        let callouts: Vec<_> = all.iter().map(|p| callout(p, &[p])).collect();
        for model in Model::ALL {
            for hand in [Hand::Left, Hand::Right] {
                let placed = layout(model, hand, size, &callouts);
                for left in [true, false] {
                    let mut ys: Vec<f32> = placed
                        .iter()
                        .flatten()
                        .filter(|p| p.left == left)
                        .map(|p| p.y)
                        .collect();
                    ys.sort_by(f32::total_cmp);
                    for w in ys.windows(2) {
                        assert!(w[1] - w[0] >= TITLE_ONLY_H, "{model:?} {hand:?} {ys:?}");
                    }
                    let h = TITLE_ONLY_H / 2.0 - 0.01;
                    assert!(ys.iter().all(|y| *y >= h && *y <= size - h), "{ys:?}");
                }
                for (c, p) in callouts.iter().zip(&placed) {
                    let Some(p) = p else { continue };
                    for ((ring, _), part) in p
                        .targets
                        .iter()
                        .zip(c.parts.iter().flat_map(|id| parts(model, hand, id)))
                    {
                        assert_eq!(ring.is_some(), part.visible, "{model:?} {}", part.id);
                        if let Some(r) = ring {
                            assert!(
                                r.radius - RING_W > part.radius.min(RING_MAX) * size / IMAGE_PX
                            );
                        }
                    }
                }
                let trigger = placed[0].as_ref().unwrap();
                assert!(trigger.targets.iter().all(|(r, _)| r.is_none()));
            }
        }
    }

    /// ラベルは左右どちらかに偏らない（左右の数の差は1以内）。部品が片側に寄っている機種でも、中央寄りの部品から反対側へ回す。
    #[test]
    fn labels_are_balanced_between_the_sides() {
        let all = ["trigger", "grip", "a", "b", "thumbstick", "system", "menu"];
        for n in 1..=all.len() {
            let callouts: Vec<_> = all[..n].iter().map(|p| callout(p, &[p])).collect();
            for model in Model::ALL {
                for hand in [Hand::Left, Hand::Right] {
                    let placed = layout(model, hand, 240.0, &callouts);
                    let count =
                        |left: bool| placed.iter().flatten().filter(|p| p.left == left).count();
                    assert!(
                        count(true).abs_diff(count(false)) <= 1,
                        "{model:?} {hand:?} {n}: {} {}",
                        count(true),
                        count(false)
                    );
                }
            }
        }
    }

    /// 寄って映すと、どの機種も顔（握り以外の見えるボタン）が枠の中に収まり、枠の幅か高さの割合いっぱいになる。
    /// ボタンの並ぶ広さが違うので、機種ごとに倍率が変わる。
    #[test]
    fn framing_fits_each_face_into_the_box() {
        let (w, h) = (1152.0, 560.0);
        let mut scales = Vec::new();
        for model in Model::ALL {
            for hand in [Hand::Left, Hand::Right] {
                let (size, at) = framing(model, hand, w, h);
                let s = size / IMAGE_PX;
                let (lo, hi) = face(model, hand);
                let (lo, hi) = (
                    point(at.x + lo.x * s, at.y + lo.y * s),
                    point(at.x + hi.x * s, at.y + hi.y * s),
                );
                assert!(
                    lo.x >= 0.0 && lo.y >= 0.0 && hi.x <= w && hi.y <= h,
                    "{model:?} {hand:?}"
                );
                let full = ((hi.x - lo.x) / (w * FACE_W)).max((hi.y - lo.y) / (h * FACE_H));
                assert!((full - 1.0).abs() < 1e-3, "{model:?} {hand:?} {full}");
                assert!(((lo.x + hi.x) / 2.0 - w / 2.0).abs() < 1e-2);
                scales.push(s);
            }
        }
        let (min, max) = scales
            .iter()
            .fold((f32::MAX, 0f32), |(a, b), s| (a.min(*s), b.max(*s)));
        assert!(max > min * 1.3, "機種ごとに寄り方が違う: {min} {max}");
    }

    /// ダブルタップ: 周期ごとに波紋が2つ、押すと沈みながら現れ、離すと外へ広がって消える。2つ目のあとは何も出ずに待つ。
    #[test]
    fn double_tap_ripples_twice_then_rests() {
        for (i, at) in TAPS.into_iter().enumerate() {
            // 押す: 透明から濃くなりつつ、円より内へ沈む。
            let press: Vec<(f32, f32)> = (0..5)
                .map(|n| double_tap(at + PRESS * n as f32 / 5.0)[i])
                .collect();
            assert_eq!(press[0], (1.0, 0.0), "いきなり出ない");
            assert!(
                press.windows(2).all(|w| w[1].0 < w[0].0 && w[1].1 > w[0].1),
                "{press:?}"
            );
            // 離す: 外へ広がり、広がる間は濃い。
            let sizes: Vec<f32> = (0..8)
                .map(|n| double_tap(at + PRESS + RIPPLE * n as f32 / 8.0)[i].0)
                .collect();
            assert!(
                sizes.windows(2).all(|w| w[1] > w[0]) && sizes[7] > 1.0,
                "{sizes:?}"
            );
            assert!(
                double_tap(at + PRESS + RIPPLE * 0.5)[i].1 > 0.5,
                "広がる間は濃い"
            );
        }
        assert!(double_tap(TAP_PERIOD - 0.1).iter().all(|(_, a)| *a == 0.0));
        let both = double_tap(0.4);
        assert!(both.iter().all(|(_, a)| *a > 0.0), "{both:?}");
        let (a, b) = (double_tap(0.1)[0], double_tap(0.1 + TAP_PERIOD)[0]);
        assert!((a.0 - b.0).abs() < 1e-4, "繰り返す");
    }

    /// 合間と判定した時刻から次の波紋の始まりまで、波紋は一度も出ない。波紋が出ている間は合間ではない。
    #[test]
    fn rest_covers_only_the_time_without_ripples() {
        let visible = |t: f32| double_tap(t).iter().any(|(_, a)| *a > 0.0);
        let (mut rests, mut shown) = (0, 0);
        for n in 0..720 {
            let t = n as f32 * 0.005;
            if let Some(rest) = rest(t) {
                rests += 1;
                assert!((0..20).all(|k| !visible(t + rest * k as f32 / 20.0)), "{t}");
                assert!(visible(t + rest + 0.05), "{t}: the next ripple starts");
            }
            if visible(t) {
                shown += 1;
                assert_eq!(rest(t), None, "{t}");
            }
        }
        assert!(rests > 0 && shown > 0);
    }

    /// 登場: 少し待ってから、減速しつつ現れきる。
    /// 動きを止めている間は、待たずに上がりきった状態から始まり、波紋もすぐに始まる。
    #[test]
    fn reduced_motion_enters_at_once() {
        design::animation::set_reduced(true);
        assert_eq!(entrance(0.0), 1.0);
        assert_eq!((enter_delay(), enter_len()), (0.0, 0.0));
    }

    #[test]
    fn entrance_waits_then_eases_in() {
        assert_eq!(entrance(0.0), 0.0);
        assert_eq!(entrance(ENTER_DELAY), 0.0);
        let mid = entrance(ENTER_DELAY + ENTER / 2.0);
        assert!(mid > 0.5 && mid < 1.0, "{mid}");
        assert_eq!(entrance(ENTER_DELAY + ENTER), 1.0);
        assert_eq!(entrance(10.0), 1.0);
    }
}
