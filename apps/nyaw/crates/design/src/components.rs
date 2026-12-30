//! Components: 役割（[`Theme`]）と Constants のみで構成する UI 部品。色の直接指定は行わない。
//! 部品は `on_click` 等をそのまま付与できる（`Styled` / `InteractiveElement` を内部の `Stateful<Div>` に委譲）。
//! ホバー・押下の色は [`duration_ms::NORMAL`] かけて OKLab 空間で補間する（[`Motion`] が有効な場合のみ）。

use std::time::Instant;

use gpui::{
    App, Bounds, ContentMask, Div, FontWeight, Hsla, InteractiveElement, Interactivity,
    IntoElement, MouseButton, Pixels, Point, RenderOnce, Rgba, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, anchored, canvas, deferred, div,
    fill, point, prelude::*, px, rgba, size,
};
use palette::{FromColor, Mix, Oklab, Srgb, color_difference::Wcag21RelativeContrast};

mod carousel;
mod color;
mod layer;
mod markdown;
mod navigation;
mod reorder;
mod scrollbar;
mod shaped_button;
pub mod slide;
mod slider;
mod tooltip;
mod wizard;
pub use carousel::{Carousel, Place, Shape, arc, carousel};
pub use color::{accent_row, accent_sliders, swatch};
pub use layer::layer;
pub use markdown::markdown;
pub use navigation::{Navigation, navigation};
pub use reorder::{HOLD as REORDER_HOLD, reorder_list};
pub use scrollbar::{Elastic, Scroll, Scrollbars, claim_scroll, elastic, free_scroll, scrollbars};
pub use shaped_button::{ShapedButton, rounded_contains, rounded_corners, shaped_button};
pub use slider::{Slider, slider};
pub use tooltip::*;
pub use wizard::{
    WIZARD_CONTENT, WIZARD_MARGIN, Wizard, wizard_back, wizard_icon, wizard_next,
    wizard_next_muted, wizard_panel, wizard_step, wizard_welcome, wizard_welcome_revealing,
};

#[cfg(test)]
use crate::duration_ms;
use crate::{Theme, font_size, radius, spacing};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    /// 既定。カード上に配置する前提の無彩色。ダークではカードよりわずかに明るく、ライトではわずかに暗い。
    Default,
    Primary,
    Danger,
    /// カードではなく背景（[`panel`] の地）に直接配置する場合。背景から浮くよう、背景との差分を取った無彩色。
    OnBackground,
    /// 背景のないボタン（画像上に配置する操作等）。通常は透明で、ホバー・押下時のみ背景色が付く。
    Ghost,
    /// キーボードの地（`key_deck`）に配置する場合。キーと同じ色（`key*`）で、キーと並んで浮く。
    Key,
}

/// 色の遷移: `from` から `to` へ `start` 時点から遷移中。`start` が `None` なら静止状態。
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Fade {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) start: Option<Instant>,
    /// `to` がどの状態の色か（0: 通常、1: ホバー、2: 押下）。
    pub(crate) state: usize,
}

impl Fade {
    /// 遷移せずに `color` を表示する。
    pub(crate) fn rest(color: u32, state: usize) -> Self {
        Fade {
            from: color,
            to: color,
            start: None,
            state,
        }
    }

    /// 目標を状態 `state` の色 `to` にする。目標が変わったら現在の色から遷移を開始し直す（`animated` でなければ即座に変える）。
    /// ただし、状態が同じままテーマの切り替え中（`theme_fading`）に変わったなら、テーマの補間で色が動いているだけなので、
    /// 目標だけを差し替える。毎フレームリセットすると周囲の色より遅れて変わる。
    pub(crate) fn toward(
        self,
        state: usize,
        to: u32,
        now: Instant,
        animated: bool,
        theme_fading: bool,
    ) -> Self {
        if !animated {
            Fade::rest(to, state)
        } else if self.state == state && (self.to == to || theme_fading) {
            Fade { to, ..self }
        } else if self.to == to {
            Fade { state, ..self }
        } else {
            Fade {
                from: self.at(now).0,
                to,
                start: Some(now),
                state,
            }
        }
    }

    /// 現在の色と、遷移が継続中かどうか。
    pub(crate) fn at(&self, now: Instant) -> (u32, bool) {
        let Some(start) = self.start else {
            return (self.to, false);
        };
        let t = crate::animation::Motion::Control.progress(now.saturating_duration_since(start));
        if t >= 1.0 {
            return (self.to, false);
        }
        (
            mix(
                self.from,
                self.to,
                crate::animation::Motion::Control.ease(t),
            ),
            true,
        )
    }
}

/// マテリアルの状態（0: 通常、1: ホバー、2: 押下）を色の遷移と同じ時間・曲線で補間する。
#[derive(Clone, Copy, PartialEq)]
struct StateFade {
    from: f32,
    to: f32,
    start: Option<Instant>,
}

impl StateFade {
    fn rest(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: None,
        }
    }

    fn toward(self, to: f32, now: Instant, animated: bool) -> Self {
        if !animated {
            return Self::rest(to);
        }
        if self.to == to {
            return self;
        }
        let from = self.at(now).0;
        Self {
            from,
            to,
            start: Some(now),
        }
    }

    fn at(&self, now: Instant) -> (f32, bool) {
        let Some(start) = self.start else {
            return (self.to, false);
        };
        let t = crate::animation::Motion::Control.progress(now.saturating_duration_since(start));
        if t >= 1.0 {
            return (self.to, false);
        }
        (
            self.from + (self.to - self.from) * crate::animation::Motion::Control.ease(t),
            true,
        )
    }
}

/// 不透明な背景に前景色を重ねたときのコントラスト比（WCAG）。
fn contrast(ink: Hsla, background: Rgba) -> f32 {
    let rgb = |c: Rgba| Srgb::new(c.r, c.g, c.b);
    rgb(background.blend(ink.into())).relative_contrast(rgb(background))
}

/// 背景色の遷移中に表示する前景色（文字・アイコン）。
///
/// 遷移先の背景色との組み合わせではコントラストが保たれる色でも、遷移中の背景色では保たれないため、
/// `target` が今の背景に対して 3:1 以上（太字の大きい文字の要件）か、`shown` より強い
/// コントラストになるまでは `shown` を保つ。ただし次の場合は判定せず `target` を表示する。
///
/// - 遷移が終わったとき（`settled`）。
/// - 背景が半透明なとき。背後の色が分からないため、背景色だけからコントラストを判定できない。
/// - Ghost のとき。画像など未知の背景上に置かれるボタンで、合成後の背景色をここでは求められない。
///   背景色の RGB を不透明色として判定すると、背景が変わった後も古い前景色が残ってしまう。
fn ink_to_show(target: Hsla, shown: Hsla, background: Rgba, settled: bool, ghost: bool) -> Hsla {
    if ghost || settled || background.a < 1.0 || target == shown {
        return target;
    }
    let ratio = contrast(target, background);
    if ratio >= 3.0 || ratio > contrast(shown, background) {
        target
    } else {
        shown
    }
}

/// 0xRRGGBBAA のアルファ値に `opacity`（0..=1）を乗算する。
fn scale_alpha(color: u32, opacity: f32) -> u32 {
    let alpha = ((color & 0xff) as f32 * opacity).round() as u32;
    color & !0xff | alpha
}

/// 0xRRGGBBAA を OKLab 空間で混色する（アルファは線形補間）。`t` は0〜1に収め、NaN は0（`a` のまま）として扱う。
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    let lab = |c: u32| -> Oklab {
        let s: Srgb<f32> = Srgb::<u8>::from(c >> 8).into_format();
        Oklab::from_color(s)
    };
    let m = lab(a).mix(lab(b), t);
    let s: Srgb<u8> = Srgb::from_color(m).into_format();
    let alpha = ((a & 0xff) as f32 + ((b & 0xff) as f32 - (a & 0xff) as f32) * t).round() as u32;
    u32::from(s.red) << 24 | u32::from(s.green) << 16 | u32::from(s.blue) << 8 | alpha
}

#[derive(Clone, Copy)]
struct State {
    pointer: Pointer,
    fade: Fade,
    mat: StateFade,
    /// 今表示している前景色（文字・アイコン）。背景色の遷移中は、切り替え先の色と比べて
    /// 背景色とのコントラストが保てる間は切り替えない（[`Button::render`]）。
    ink: Hsla,
    /// 押下位置（ウィンドウ座標）と時刻。波紋エフェクトの起点。
    ripple: Option<(Point<Pixels>, Instant)>,
}

/// 波紋の `elapsed_ms` 時点の（半径, 不透明度 0..=255）。`reach` は起点から最遠の角までの距離。完了していれば `None`。
/// 半径は ease-out で拡大し、不透明度は線形に減衰する。
fn ripple_frame(elapsed_ms: f32, reach: f32) -> Option<(f32, u8)> {
    let t = crate::animation::Motion::Ripple
        .progress(std::time::Duration::from_secs_f32(elapsed_ms / 1000.0));
    if !(0.0..1.0).contains(&t) {
        return None;
    }
    Some((
        reach * crate::animation::Motion::Ripple.ease(t),
        (RIPPLE_ALPHA * (1.0 - t)) as u8,
    ))
}

/// 角丸を幅・高さの半分以内にクランプする（CSS と同様、過大な角丸は縮小される）。[左上, 右上, 右下, 左下]。
fn clamp_corners(c: [f32; 4], width: f32, height: f32) -> [f32; 4] {
    let max = (width.min(height) / 2.0).max(0.0);
    c.map(|r| r.clamp(0.0, max))
}

/// 半径 `r` の角丸において、辺から `d` の高さの水平線が角丸により内側へ食い込む長さ。`d >= r` なら0。
fn corner_inset(r: f32, d: f32) -> f32 {
    if d >= r {
        return 0.0;
    }
    r - (r * r - (r - d) * (r - d)).sqrt()
}

/// 波紋の初期不透明度（0..=255）。
const RIPPLE_ALPHA: f32 = 64.0;

#[derive(Clone, Copy, Default)]
struct Pointer {
    hovered: bool,
    pressed: bool,
}

/// ボタンの高さと左右パディング（文字 `font_size::MD` に対して高さ ≒ 2.8 倍、左右 ≒ 1.7 倍）。最小タッチ領域（48px）を下回らない。
pub const BUTTON_HEIGHT: f32 = 54.0;
const BUTTON_PADDING: f32 = 32.0;

/// 押せるボタン。`id` はそのまま `debug_selector` にもなる。
#[derive(IntoElement)]
pub struct Button {
    id: SharedString,
    base: Stateful<Div>,
    surface_style: crate::Surface,
    rest: u32,
    hover: u32,
    active: u32,
    /// 波紋の色（文字色と同一）。
    ink: u32,
    ripple: bool,
    /// ホバー効果音を抑制する（行のように、内部の要素がホバー演出を代行する場合）。
    quiet: bool,
    /// [`Variant::Ghost`] であるか（[`Button::background_opacity`] と [`Button::ghost_background`] は Ghost にのみ作用する）。
    ghost: bool,
    /// [`Variant::Ghost`] のホバー・押下の背景の不透明度（0..=1）。
    background_opacity: f32,
    /// ホバー時にカーソル付近に表示するツールチップ（[`Tooltips`]）。
    tooltip: Option<SharedString>,
    /// 無効状態（[`disabled_button`]）。押下時の効果音も抑制する。
    disabled: bool,
    /// ホバー・押下の色を、ボタンの背景の代わりに付ける丸（[`choice`]）。子要素の最後に置く。
    mark: Option<ChoiceMark>,
    /// 背景色・波紋に加えてマテリアルの状態も固定する（[`Self::still`]）。
    still: bool,
}

impl Button {
    /// テーマが `secondary` を指定している場合だけ面を切り替える。指定がなければ従来のバリアントを保つ。
    pub fn secondary(self, theme: &Theme) -> Self {
        self.surface(theme, theme.surfaces.secondary)
    }

    /// テーマがマテリアルを指定した場合だけ、その面に切り替える。指定がなければ従来の見た目を保つ。
    pub fn surface(mut self, theme: &Theme, surface: crate::Surface) -> Self {
        if surface.material.is_some() {
            self.surface_style = surface;
            self.ghost = false;
            self.rest = theme.neutral_solid;
            self.hover = theme.neutral_solid_hover;
            self.active = theme.neutral_solid;
            self.ink = theme.neutral_base;
            self.base = self.base.text_color(rgba(self.ink));
        }
        self
    }

    /// 波紋エフェクト（押下位置から広がる効果）を無効にする。既定では有効。
    pub fn no_ripple(mut self) -> Self {
        self.ripple = false;
        self
    }

    /// 押せないボタンにする。ホバー・押下で色は変わらず、波紋も効果音も出ない。子要素を薄く表示する。押せない理由は
    /// ツールチップ（[`Self::tooltip`]）で伝える。押下時の処理は付与しない。
    pub fn disabled(self) -> Self {
        let mut b = inert(self);
        b.disabled = true;
        b.base = b.base.opacity(DISABLED_OPACITY);
        b
    }

    /// ホバー時にカーソル付近にツールチップを表示する。アイコンのみのボタン等、外観だけでは意味が伝わりにくいものに付与する。
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// [`Variant::Ghost`] のホバー・押下時の背景不透明度（0..=1。範囲外はクランプ）。未指定時は100%。
    /// 通常時は透明のため影響しない。Ghost 以外の種類では効果なし。要素全体の `opacity`（文字や子要素も影響を受ける）とは別。
    pub fn background_opacity(mut self, opacity: f32) -> Self {
        self.background_opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    /// [`Variant::Ghost`] のホバー・押下の背景色を `theme` のものに差し替える。背景が現在のテーマと同じ明るさで
    /// ボタンが背景に埋もれる場合に、反対のテーマ（ライト上ならダーク、ダーク上ならライト）の色を渡す。Ghost 以外では効果なし。
    pub fn ghost_background(mut self, theme: &Theme) -> Self {
        if self.ghost {
            self.hover = theme.control_on_background_hover;
            self.active = theme.control_on_background_active;
        }
        self
    }

    /// 通常・ホバー・押下の背景色（[`Button::background_opacity`] 適用済み）。
    fn colors(&self) -> (u32, u32, u32) {
        let scale = |c| {
            if self.ghost {
                scale_alpha(c, self.background_opacity)
            } else {
                c
            }
        };
        (scale(self.rest), scale(self.hover), scale(self.active))
    }

    /// ホバー・押下で背景色を変えず、波紋も抑制する（内部にボタンを含むカード用。背景色の変化により内部ボタンが埋もれるのを防ぐ）。
    /// クリック可能であることとホバー効果音はそのまま維持する。
    pub fn still(mut self) -> Self {
        (self.hover, self.active, self.ripple) = (self.rest, self.rest, false);
        self.still = true;
        self
    }

    /// [`Variant::Ghost`] と同じく、通常時の背景を透明にし、ホバー・押下でだけ `hover`・`active` の色を付ける（カードの上など、
    /// Ghost の既定の色が合わない場所用）。通常時の色は、ホバー色の不透明度を0にしたものにする（別の色の透明にすると、
    /// 背景の出入りの途中で色相がずれる）。
    fn into_ghost(mut self, theme: &Theme, hover: u32, active: u32) -> Self {
        (self.rest, self.hover, self.active) = (hover & !0xff, hover, active);
        self.surface_style = theme.surfaces.row;
        self.ghost = true;
        self
    }

    /// トグルボタンが有効状態のときの外観（通常時の色を押下色に変更する）。
    pub fn selected(mut self, selected: bool) -> Self {
        if selected {
            self.rest = self.active;
        }
        self
    }
}

pub fn button(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    variant: Variant,
) -> Button {
    let mut b = base_button(theme, id.into(), variant);
    b.base = b.base.px(px(BUTTON_PADDING)).child(label.into());
    b
}

/// 押せないボタン（[`Button::disabled`]）の子要素の不透明度。
pub const DISABLED_OPACITY: f32 = 0.4;

/// 無効化ボタン: 現在の状態（「設定中」等）をボタンの位置に表示する。既定では塗りのない枠線のみのカプセルに、
/// チェックマークと文字（`neutral-text-low`）を配置する（テーマが `button` にマテリアルを指定した場合は塗りのある面になる）。ホバー・押下で色は変わらず、波紋も効果音も出ない。地・カードのどちらにも配置可能。
pub fn disabled_button(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Button {
    let variant = if theme.surfaces.button.material.is_some() {
        Variant::Default
    } else {
        Variant::Ghost
    };
    let mut b = inert(base_button(theme, id.into(), variant));
    b.disabled = true;
    let check = crate::icon(&crate::icons::CHECK)
        .weight(crate::Weight::Bold)
        .size(px(font_size::MD));
    b.base = b
        .base
        .px(px(BUTTON_PADDING))
        .gap(px(spacing::SM))
        .border_1()
        .border_color(rgba(theme.neutral_border))
        .text_color(rgba(theme.neutral_text_low))
        .child(check)
        .child(label.into());
    b
}

/// アイコンのみの丸型ボタン。外観だけでは意味が伝わりにくいため、ツールチップを必須とする。
pub fn icon_button(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    tooltip: impl Into<SharedString>,
    variant: Variant,
) -> Button {
    round_button(theme, id, tooltip, variant).child(
        crate::icon(glyph)
            .weight(crate::Weight::Bold)
            .size(px(font_size::LG)),
    )
}

/// 入力欄の内側に置くクリアボタン。欄の背景と重なっても影を二重にしないよう、アイコンの面指定を外す。
pub fn field_clear_button(theme: &Theme, id: &'static str, tip: impl Into<SharedString>) -> Button {
    let mut field = *theme;
    field.surfaces.icon = Default::default();
    icon_button(&field, id, &crate::icons::X, tip, Variant::Ghost)
}

/// コンテンツのない横長ボタン（文字ボタンと同じ高さ・角丸・状態色。左右パディングは控えめ）。子要素（アイコンと文字等）は呼び出し側が追加する。
pub fn content_button(theme: &Theme, id: impl Into<SharedString>, variant: Variant) -> Button {
    let mut b = base_button(theme, id.into(), variant);
    b.base = b.base.px(px(spacing::LG)).gap(px(spacing::SM));
    b
}

/// コンテンツのない丸型ボタン（アイコンボタンと同じ寸法・状態色・必須ツールチップ）。子要素（アプリアイコンの画像等）は呼び出し側が追加する。
pub fn round_button(
    theme: &Theme,
    id: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    variant: Variant,
) -> Button {
    let mut b = base_button(theme, id.into(), variant).tooltip(tooltip);
    b.surface_style = theme.surfaces.icon;
    if b.ghost && b.surface_style.material.is_some() {
        b.ghost = false;
        b.rest = theme.card;
    }
    b.base = b.base.w(px(BUTTON_HEIGHT));
    b
}

/// Twemoji の丸型ボタン。アイコンボタンと同じ寸法・状態色・必須ツールチップを持つ。
pub fn emoji_button(
    theme: &Theme,
    id: &'static str,
    glyph: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    variant: Variant,
) -> Button {
    let mut b = base_button(theme, id.into(), variant).tooltip(tooltip);
    b.base = b
        .base
        .w(px(BUTTON_HEIGHT))
        .child(crate::emoji(glyph).size(px(font_size::LG)));
    b
}

/// 高さ・角丸・色・文字のみを設定したボタンの基底。子要素と横幅は呼び出し側が追加する。
fn base_button(theme: &Theme, id: SharedString, variant: Variant) -> Button {
    let (bg, hover, active, fg) = match variant {
        Variant::Default => (
            theme.control,
            theme.control_hover,
            theme.control_active,
            theme.neutral_text,
        ),
        Variant::Primary => (
            theme.accent_solid,
            theme.accent_solid_hover,
            theme.accent_solid_active,
            theme.on_accent,
        ),
        Variant::Danger => (
            theme.danger_solid,
            theme.danger_solid_hover,
            theme.danger_solid_active,
            theme.on_danger,
        ),
        Variant::OnBackground => (
            theme.control_on_background,
            theme.control_on_background_hover,
            theme.control_on_background_active,
            theme.neutral_text,
        ),
        Variant::Key => (
            theme.key,
            theme.key_hover,
            theme.key_active,
            theme.neutral_text,
        ),
        Variant::Ghost => (
            theme.control_on_background_hover & !0xff,
            theme.control_on_background_hover,
            theme.control_on_background_active,
            theme.neutral_text,
        ),
    };
    let selector = id.clone();
    let base = div()
        .id(id.clone())
        .debug_selector(move || selector.to_string())
        .h(px(BUTTON_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::FULL))
        .text_size(px(font_size::MD))
        // 太字の 18.66px 以上は WCAG の「大きい文字」（コントラスト比 3:1 で可）。ボタン文字色の検証はこの前提に基づく。
        .font_weight(FontWeight::BOLD)
        .text_color(rgba(fg));
    Button {
        id,
        base,
        surface_style: if matches!(variant, Variant::Ghost) {
            theme.surfaces.row
        } else {
            theme.surfaces.button
        },
        rest: bg,
        hover,
        active,
        ink: fg,
        ripple: true,
        still: false,
        quiet: false,
        ghost: matches!(variant, Variant::Ghost),
        background_opacity: 1.0,
        tooltip: None,
        disabled: false,
        mark: None,
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Button {}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.base.extend(elements)
    }
}

impl RenderOnce for Button {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (rest, hover, active) = self.colors();
        let target_ink = self
            .base
            .text_style()
            .color
            .unwrap_or_else(|| rgba(self.ink).into());
        let state = window.use_keyed_state(self.id.clone(), cx, move |_, _| State {
            pointer: Pointer::default(),
            fade: Fade::rest(rest, 0),
            mat: StateFade::rest(0.0),
            ink: target_ink,
            ripple: None,
        });
        let State {
            pointer: p,
            fade: f,
            mat: m,
            ripple,
            ink: shown_ink,
        } = *state.read(cx);
        let (at, target) = if p.pressed {
            (2, active)
        } else if p.hovered {
            (1, hover)
        } else {
            (0, rest)
        };

        let now = crate::drive::now();
        let animated = crate::drive::animated(cx);
        let next = f.toward(at, target, now, animated, Theme::fading(cx));
        if next != f {
            state.update(cx, |s, _| s.fade = next);
        }
        let (color, moving) = next.at(now);
        let target_mat = if self.disabled || self.still {
            0.0
        } else if p.pressed {
            2.0
        } else if p.hovered {
            1.0
        } else {
            0.0
        };
        let next_mat = m.toward(target_mat, now, animated && !self.still);
        if next_mat != m {
            state.update(cx, |s, _| s.mat = next_mat);
        }
        let (material_state, mat_moving) = next_mat.at(now);
        if moving || mat_moving {
            keep_drawing(window, cx);
        }

        // 前景色（文字・アイコン）は、背景色の遷移中に切り替え先の色へ即座に変えない
        // （[`ink_to_show`]。Ghost と半透明の背景では保持判定を行わない）。
        let background = rgba(color);
        let ink = ink_to_show(
            target_ink,
            shown_ink,
            background,
            color == target,
            self.ghost,
        );
        if ink != shown_ink {
            state.update(cx, |s, _| s.ink = ink);
        }

        // ポインターの状態を更新し再描画を要求する。
        let press = state.clone();
        // ツールチップの所有者。このボタンが描画されなくなり状態が破棄されると、要求も消滅する。
        let owner = state.clone().into_any().downgrade();
        let set = move |hovered: Option<bool>, pressed: Option<bool>| {
            let state = state.clone();
            move |window: &mut Window, cx: &mut App| {
                state.update(cx, |s, _| {
                    let p = &mut s.pointer;
                    if let Some(h) = hovered {
                        p.hovered = h;
                        if !h {
                            p.pressed = false;
                        }
                    }
                    if let Some(d) = pressed {
                        p.pressed = d;
                    }
                });
                window.refresh();
            }
        };
        let enabled = self.ripple && animated;
        let (over, leave) = (set(Some(true), None), set(Some(false), None));
        let (id, tip, quiet) = (self.id, self.tooltip.clone(), self.quiet);
        let disabled = self.disabled;
        let (down, up) = (set(None, Some(true)), set(None, Some(false)));
        let up_out = set(None, Some(false));
        if let Some(radius) = self.surface_style.radius {
            self.base = self.base.rounded(px(radius as f32));
        }
        // ボタンごとに異なる角丸（`rounded*` で上書き済みのものを含む）。未指定の角は0。
        let rem = window.rem_size();
        let corners = {
            let c = &self.base.style().corner_radii;
            let px_of =
                |l: Option<gpui::AbsoluteLength>| l.map_or(0.0, |l| f32::from(l.to_pixels(rem)));
            [
                px_of(c.top_left),
                px_of(c.top_right),
                px_of(c.bottom_right),
                px_of(c.bottom_left),
            ]
        };
        let wave = ripple.filter(|_| enabled).and_then(|(origin, start)| {
            let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
            ripple_frame(ms, 0.0)?;
            keep_drawing(window, cx);
            Some(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let (dx, dy) = (
                            (origin.x - b.left())
                                .abs()
                                .max((origin.x - b.right()).abs()),
                            (origin.y - b.top())
                                .abs()
                                .max((origin.y - b.bottom()).abs()),
                        );
                        let reach = f32::from(dx).hypot(f32::from(dy));
                        let ms = crate::drive::now()
                            .saturating_duration_since(start)
                            .as_secs_f32()
                            * 1000.0;
                        let Some((r, a)) = ripple_frame(ms, reach) else {
                            return;
                        };
                        let circle = Bounds::new(
                            point(origin.x - px(r), origin.y - px(r)),
                            size(px(r * 2.0), px(r * 2.0)),
                        );
                        let quad =
                            fill(circle, ink.alpha(f32::from(a) / 255.0)).corner_radii(px(r));
                        // 角丸でクリッピングする。GPUI のマスクは矩形のみのため、角丸部分は 1px 幅の帯に分割し
                        // 帯ごとに角丸内側をマスクとして描画し、中間の矩形部分は一括描画する。
                        let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
                        let [tl, tr, br, bl] = clamp_corners(corners, width, height);
                        let (top, bottom) = (tl.max(tr), bl.max(br));
                        let at = |x: f32, y: f32, w: f32, h: f32| {
                            Bounds::new(b.origin + point(px(x), px(y)), size(px(w), px(h)))
                        };
                        let mut paint = |mask: Bounds<Pixels>| {
                            w.with_content_mask(Some(ContentMask::from_bounds(mask)), |w| {
                                w.paint_quad(quad.clone())
                            })
                        };
                        paint(at(0.0, top, width, height - top - bottom));
                        for i in 0..top.ceil() as u32 {
                            let (l, r) = (
                                corner_inset(tl, i as f32 + 0.5),
                                corner_inset(tr, i as f32 + 0.5),
                            );
                            paint(at(l, i as f32, width - l - r, 1.0));
                        }
                        for i in 0..bottom.ceil() as u32 {
                            let (l, r) = (
                                corner_inset(bl, i as f32 + 0.5),
                                corner_inset(br, i as f32 + 0.5),
                            );
                            paint(at(l, height - 1.0 - i as f32, width - l - r, 1.0));
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
        });
        let base = match self.mark {
            Some(mark) => {
                let mark = mark.view(format!("{id}-mark"), color, p.pressed, window, cx);
                self.base.child(mark)
            }
            None if self.ghost && self.surface_style.material.is_some() && background.a > 0.0 => {
                self.surface_style.apply(self.base, color, material_state)
            }
            None if !self.ghost && background.a == 1.0 => {
                self.surface_style.apply(self.base, color, material_state)
            }
            None => self.base.bg(background),
        };
        // 案内が強調するボタンなら、範囲を書き込む（`spot`）。
        let spot = crate::spot::mark(id.clone(), px(corners[0]), cx);
        // GPUI の on_hover はウィンドウにつき一つのため、マウス移動ごとに要求を更新する。
        let (move_id, move_tip, move_owner) = (id.clone(), tip.clone(), owner.clone());
        base.text_color(ink)
            .children(wave)
            .children(spot)
            .on_mouse_move(move |_, w, cx| {
                if !quiet {
                    crate::cue::hover(&move_id, w, cx);
                }
                if let Some(tip) = &move_tip {
                    hover_tooltip(
                        move_id.clone(),
                        tip.clone(),
                        move_owner.clone(),
                        true,
                        w,
                        cx,
                    );
                }
            })
            .on_hover(move |h, w, cx| {
                if *h && !quiet {
                    crate::cue::hover(&id, w, cx);
                }
                if let Some(tip) = &tip {
                    hover_tooltip(id.clone(), tip.clone(), owner.clone(), *h, w, cx);
                }
                if *h { over(w, cx) } else { leave(w, cx) }
            })
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                if !disabled {
                    crate::cue::emit(crate::cue::Cue::Click, w, cx);
                }
                if enabled {
                    press.update(cx, |s, _| {
                        s.ripple = Some((e.position, crate::drive::now()))
                    });
                }
                down(w, cx)
            })
            .on_mouse_up(MouseButton::Left, move |_, w, cx| up(w, cx))
            .on_mouse_up_out(MouseButton::Left, move |_, w, cx| up_out(w, cx))
    }
}

pub use crate::drive::keep_drawing;

/// プログレスリング: 一辺 `size` px・太さ `stroke` px の円弧。溝（`groove`）の上に、上から時計回りに `progress`（0〜1）
/// 分だけアクセント色で描画する。コンテンツ（残り時間等）は呼び出し側が `relative` の親で重ねる。
pub fn progress_ring(theme: &Theme, size: f32, stroke: f32, progress: f32) -> impl IntoElement {
    progress_outline(theme, size, stroke, Progress::Fraction(progress), 2.0)
}

pub enum Progress {
    Fraction(f32),
    Spinner,
}

/// アイコンボタンの輪郭に沿って進捗を表示する。
pub fn button_progress(theme: &Theme, stroke: f32, progress: Progress) -> impl IntoElement {
    let n = if crate::corner::ENABLED {
        crate::corner::SUPERELLIPSE.exp2()
    } else {
        2.0
    };
    progress_outline(theme, BUTTON_HEIGHT, stroke, progress, n)
}

fn outline_point(angle: f32, n: f32) -> (f32, f32) {
    let (y, x) = angle.sin_cos();
    if n == 2.0 {
        return (x, y);
    }
    let scale = (x.abs().powf(n) + y.abs().powf(n)).powf(-1.0 / n);
    (x * scale, y * scale)
}

fn progress_outline(
    theme: &Theme,
    size: f32,
    stroke: f32,
    progress: Progress,
    n: f32,
) -> impl IntoElement {
    let (track, fill) = (theme.groove, theme.accent_solid);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (from, length) = match progress {
                Progress::Fraction(p) if p.is_finite() => (0.0, p.clamp(0.0, 1.0)),
                Progress::Fraction(_) => (0.0, 0.0),
                Progress::Spinner => (spinner_turns(crate::drive::now()), SPINNER_ARC),
            };
            let center = bounds.center();
            let r = (bounds.size.width.min(bounds.size.height) - px(stroke)) / 2.0;
            // 円弧を折れ線で近似する（180° 超の弧での方向誤りを回避）。
            let arc = |start: f32, to: f32| {
                let mut path = gpui::PathBuilder::stroke(px(stroke));
                let steps = (to * 96.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let a = (start + to * i as f32 / steps as f32) * std::f32::consts::TAU
                        - std::f32::consts::FRAC_PI_2;
                    let (x, y) = outline_point(a, n);
                    let p = point(center.x + r * x, center.y + r * y);
                    if i == 0 {
                        path.move_to(p)
                    } else {
                        path.line_to(p)
                    }
                }
                path.build().ok()
            };
            if let Some(path) = arc(0.0, 1.0) {
                window.paint_path(path, rgba(track));
            }
            if length > 0.0
                && let Some(path) = arc(from, length)
            {
                window.paint_path(path, rgba(fill));
            }
        },
    )
    .flex_none()
    .size(px(size))
}

/// 読み込み中スピナー。一辺 `size` px の溝（`groove`）の上を、1/4周の丸端弧（`accent_solid`）が0.5秒で1周する。
/// ciel / website_V3 のスピナーと同一形状（半径20・線幅6・弧は周の1/4）および速度。時刻は全部品で共通のため、
/// 複数配置しても同じ角度で回転する。
pub fn spinner(theme: &Theme, size: f32) -> impl IntoElement {
    let (track, fill) = (theme.groove, theme.accent_solid);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            crate::drive::keep_drawing_decor(window, cx);
            let side = f32::from(bounds.size.width.min(bounds.size.height));
            let scale = side / SPINNER_VIEW;
            let stroke = px(SPINNER_STROKE * scale);
            let r = px(SPINNER_RADIUS * scale);
            let center = bounds.center();
            let turns = spinner_turns(crate::drive::now());
            // 円弧を折れ線で近似する（progress_ring と同様）。`from` は始点、`len` は長さ（いずれも周の割合）。
            let arc = |from: f32, len: f32| {
                let mut path = gpui::PathBuilder::stroke(stroke);
                let steps = (len * 96.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let a = (from + len * i as f32 / steps as f32) * std::f32::consts::TAU;
                    let p = point(center.x + r * a.cos(), center.y + r * a.sin());
                    if i == 0 {
                        path.move_to(p)
                    } else {
                        path.line_to(p)
                    }
                }
                path.build().ok()
            };
            if let Some(path) = arc(0.0, 1.0) {
                window.paint_path(path, rgba(track));
            }
            // 弧は真上（-90°）から時計回りに描画する。丸端は線の両端に半円を付加して生成する。
            let start = turns - 0.25;
            if let Some(path) = arc(start, SPINNER_ARC) {
                window.paint_path(path, rgba(fill));
            }
            for turn in [start, start + SPINNER_ARC] {
                let a = turn * std::f32::consts::TAU;
                let cap = point(center.x + r * a.cos(), center.y + r * a.sin());
                let rad = stroke / 2.0;
                let mut path = gpui::PathBuilder::fill();
                path.move_to(point(cap.x + rad, cap.y));
                for i in 1..=24 {
                    let t = i as f32 / 24.0 * std::f32::consts::TAU;
                    path.line_to(point(cap.x + rad * t.cos(), cap.y + rad * t.sin()));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgba(fill));
                }
            }
        },
    )
    .flex_none()
    .size(px(size))
}

/// ciel の SVG（`viewBox="0 0 50 50"`, `r=20`, `stroke-width=6`, `stroke-dasharray="31.4 94.2"`）由来の寸法。
const SPINNER_VIEW: f32 = 50.0;
const SPINNER_RADIUS: f32 = 20.0;
const SPINNER_STROKE: f32 = 6.0;
/// 弧の長さ（周に対する割合）。31.4 / (31.4 + 94.2) = 1/4。
const SPINNER_ARC: f32 = 0.25;
/// 一周に要する時間（ms）。
const SPINNER_PERIOD_MS: u128 = 500;

/// 時刻 `now` における回転量（周の割合 0..1）。等速（linear）。
fn spinner_turns(now: Instant) -> f32 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let origin = *ORIGIN.get_or_init(|| now);
    let ms = now.saturating_duration_since(origin).as_millis() % SPINNER_PERIOD_MS;
    ms as f32 / SPINNER_PERIOD_MS as f32
}

/// ステータス画面: 上下左右中央に「アイコン・タイトル・（任意）理由・（任意）ボタン」を縦に配置する。読み込み中は [`spinner`]、
/// エラーは X アイコンを `icon` に渡す。パネル全体を使用する（[`card_panel`]）。
pub fn status_screen(
    theme: &Theme,
    icon: impl IntoElement,
    title: impl IntoElement,
    reason: Option<SharedString>,
    action: Option<gpui::AnyElement>,
) -> Div {
    card_panel(theme)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(spacing::LG))
        .p(px(spacing::XL))
        .child(icon)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(spacing::XS))
                .text_center()
                .child(div().font_weight(FontWeight::BOLD).child(title))
                .children(
                    reason
                        .map(|reason| div().text_color(rgba(theme.neutral_text_low)).child(reason)),
                ),
        )
        .children(action)
}

/// [`status_screen`] 上に配置するアイコン。一辺 `size` px の枠内に、[`spinner`] の外径と同じ視覚的サイズで
/// グリフを描画する。Phosphor のグリフは枠の 208/256 しか使わないため、その分拡大して枠サイズは維持する
/// （スピナーと入れ替わってもレイアウトがずれない）。
pub fn status_icon(glyph: &'static crate::Icon, size: f32) -> impl IntoElement {
    let ring = (2.0 * SPINNER_RADIUS + SPINNER_STROKE) / SPINNER_VIEW;
    let drawn = size * ring / (208.0 / 256.0);
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(div().flex_none().child(crate::icon(glyph).size(px(drawn))))
}

/// オン / オフのスイッチ。押下時の処理は呼び出し側が `on_click` で付与する。ボタンと同じく、指したときと押したときに
/// 効果音（[`crate::cue`]）を要求する（音を出さない見た目だけのものは [`switch_display`]）。
///
/// 形はスライダー（[`slider()`]）のハンドルにそろえて黄金比で決める。
/// - ノブはスライダーのハンドルと同じ、高さ 20px、幅は高さの黄金比倍の、端が半円の横長。
/// - ノブが動く範囲（全体からノブの周りの余白を除いた部分）の幅は、ノブの幅の黄金比倍。`φ² = φ + 1` のため、
///   移動距離はノブの高さと等しい。
/// - ノブは `{id}-knob` で指せる。
pub fn switch(theme: &Theme, id: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let id: SharedString = id.into();
    let (move_id, hover_id) = (id.clone(), id.clone());
    switch_display(theme, id, on)
        .on_mouse_move(move |_, w, cx| crate::cue::hover(&move_id, w, cx))
        .on_hover(move |h, w, cx| {
            if *h {
                crate::cue::hover(&hover_id, w, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, |_, w, cx| {
            crate::cue::emit(crate::cue::Cue::Click, w, cx)
        })
}

/// 効果音を出さない [`switch`]（見た目は同じ）。行全体が押せるボタンの中（[`switch_item`]。音は行が出す）や、押しても
/// 変わらないスイッチに使う。
pub fn switch_display(theme: &Theme, id: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    use std::f32::consts::GOLDEN_RATIO;
    let pad = 2.0;
    let knob = (slider::HANDLE_WIDTH, slider::HANDLE);
    let lane = knob.0 * GOLDEN_RATIO;
    let (w, h) = (lane + pad * 2.0, knob.1 + pad * 2.0);
    let id: SharedString = id.into();
    let knob = SwitchKnob {
        id: format!("{id}-knob").into(),
        on,
        size: knob,
        // ノブの移動距離。
        travel: lane - knob.0,
        pad,
        track: (theme.groove, theme.accent_solid),
        track_style: theme.surfaces.track,
        knob_style: theme.surfaces.knob,
        knob_color: (theme.card, theme.on_accent),
    };
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .w(px(w))
        .h(px(h))
        .rounded(px(radius::FULL))
        .relative()
        .child(knob)
}

/// [`switch`] のノブ。オンオフの切り替え時に `Motion::Toggle` でスライドする（オーバーシュートなし）。
#[derive(IntoElement)]
struct SwitchKnob {
    id: SharedString,
    on: bool,
    /// ノブの (幅, 高さ)。
    size: (f32, f32),
    travel: f32,
    /// ノブ外側のパディング。
    pad: f32,
    /// 背景色（オフ, オン）。
    track: (u32, u32),
    /// ノブ色（オフ, オン）。
    knob_color: (u32, u32),
    track_style: crate::Surface,
    knob_style: crate::Surface,
}

impl RenderOnce for SwitchKnob {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::animation::{Motion as Kind, Transition};
        let now = crate::drive::now();
        let animated = crate::drive::animated(cx);
        let to = if self.on { 1.0 } else { 0.0 };
        let selector = self.id.clone();
        let state = window.use_keyed_state(self.id, cx, move |_, _| Transition::rest(to));
        state.update(cx, |t, _| t.go(to, Kind::Toggle, now, animated));
        let (at, moving) = state.read(cx).at(now);
        if moving {
            keep_drawing(window, cx);
        }
        let at = at.clamp(0.0, 1.0);
        let c = |(off, on): (u32, u32)| mix(off, on, at);
        // 背景はスイッチ全体に敷き、ノブと同じ進行度で色が遷移する。
        div()
            .flex()
            .items_center()
            .absolute()
            .inset_0()
            .px(px(self.pad))
            .rounded(px(radius::FULL))
            .map(|d| self.track_style.apply(d, c(self.track), 0.0))
            .child(
                div()
                    .debug_selector(move || selector.to_string())
                    .flex_none()
                    .w(px(self.size.0))
                    .h(px(self.size.1))
                    .rounded(px(radius::FULL))
                    // 既定のスーパーエリプスではなく、スライダーのハンドルと同じ半円の端にする。
                    .circular_corners()
                    .map(|d| self.knob_style.apply(d, c(self.knob_color), 0.0))
                    .ml(px(self.travel * at)),
            )
    }
}

impl Theme {
    /// バーと文字盤の操作部品は外側の角丸を外し、ボタンの面を `icon` スロットに揃える。
    pub fn for_bar(mut self) -> Self {
        self.surfaces.icon.radius = None;
        self.surfaces.button = self.surfaces.icon;
        self
    }
}

impl crate::Surfaces {
    pub fn panel_radius(self) -> f32 {
        self.panel.radius.map_or(radius::XL, f32::from)
    }
}

impl crate::Surface {
    pub fn apply<T: Styled>(self, face: T, color: u32, state: f32) -> T {
        let face = if let Some(role) = self.material {
            face.bg(gpui::material(rgba(color), role, state, rgba(self.accent)))
        } else {
            face.bg(rgba(color))
        };
        self.apply_shape(face)
    }

    /// 角丸と落ち影だけを適用する（面の塗りは変更しない）。
    pub fn apply_shape<T: Styled>(self, mut face: T) -> T {
        if let Some(radius) = self.radius {
            face = face.rounded(px(radius as f32));
        }
        if let Some(shadow) = self.box_shadow() {
            face = face.shadow(shadow);
        }
        face
    }

    pub fn box_shadow(self) -> Option<Vec<gpui::BoxShadow>> {
        self.shadow.map(|(ink, y, blur)| {
            vec![gpui::BoxShadow {
                color: rgba(ink).into(),
                offset: point(px(0.), px(y as f32)),
                blur_radius: px(blur as f32),
                spread_radius: px(0.),
                inset: false,
            }]
        })
    }
}

pub use crate::PANEL_MARGIN;
use crate::PANEL_SHADOW_BLUR;

/// パネル基底の配置: ウィンドウの縁から [`PANEL_MARGIN`] 内側を埋め、その余白に影を描画する。
/// サイズは `absolute` と `inset` で決定されるため、呼び出し側は `.relative()` や `.size_full()` で上書きしない
/// （`absolute` のままで、内部の `absolute` 子要素の基準点となる）。
fn panel_base(div: Div) -> Div {
    div.absolute()
        .inset(px(PANEL_MARGIN))
        .shadow(panel_shadow())
}

/// パネルの影（オフセットなしで四方へ拡散）。
fn panel_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: gpui::hsla(0.0, 0.0, 0.0, 0.4),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(PANEL_SHADOW_BLUR),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// 背景の上に置いた面を浮かせる影と、面の外側に沿う 1px の縁（`outline` の色）。面の色が背景に近いときに輪郭を
/// 見せる。影なのでレイアウトは変えない（広がりと余白で切れることは design の AGENT.md を参照）。
pub fn raised_shadow(outline: u32) -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.35),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(8.0),
            spread_radius: px(0.0),
            inset: false,
        },
        gpui::BoxShadow {
            color: gpui::rgba(outline).into(),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(1.0),
            inset: false,
        },
    ]
}

/// パネル全体の背景。角丸 `XL`、内部との間隔 `MD`（12）のため、内部カードの角丸は同心の `XL − MD = LG`。
/// カードを複数配置する画面でのみ使用し、コンテンツは [`card`] に入れる。カードが1枚なら [`card_panel`]。
pub fn panel(theme: &Theme) -> Div {
    panel_base(div())
        .p(px(spacing::MD))
        .rounded(px(radius::XL))
        .map(|d| theme.surfaces.panel.apply(d, theme.background, 0.0))
        .text_color(rgba(theme.neutral_text))
}

/// 背景（[`panel`]）の上に配置するカード。要素は原則としてカード内に配置する。
pub fn card(theme: &Theme) -> Div {
    div()
        .rounded(px(radius::LG))
        .map(|d| theme.surfaces.card.apply(d, theme.card, 0.0))
        .text_color(rgba(theme.neutral_text))
}

/// 子要素の幅に収まるカードパネル（[`card_panel`] の、ウィンドウ全体に広がらない版）。配置は呼び出し側が決定する。
pub fn card_panel_fit(theme: &Theme) -> Div {
    panel_face(theme, theme.surfaces.card)
}

fn panel_face(theme: &Theme, surface: crate::Surface) -> Div {
    div()
        .text_color(rgba(theme.neutral_text))
        .rounded(px(radius::XL))
        .shadow(panel_shadow())
        .map(|d| surface.apply(d, theme.card, 0.0))
}

/// カード1枚のみの画面: 背景（[`panel`]）を敷かず、カードがパネル全体を占める。角丸はパネルの `XL`。
pub fn card_panel(theme: &Theme) -> Div {
    card_panel_fit(theme).absolute().inset(px(PANEL_MARGIN))
}

/// キーボードの下地のパネル。`deck` の指定だけを適用し、`card` の指定を重ねない。
pub fn deck_panel(theme: &Theme) -> Div {
    div()
        .text_color(rgba(theme.neutral_text))
        .rounded(px(radius::XL))
        .shadow(panel_shadow())
        .map(|d| theme.surfaces.deck.apply(d, theme.key_deck, 0.0))
        .absolute()
        .inset(px(PANEL_MARGIN))
}

pub fn dialog_panel(theme: &Theme) -> Div {
    panel_face(theme, theme.surfaces.dialog)
        .absolute()
        .inset(px(PANEL_MARGIN))
}

/// ナビゲーションバーの高さ（ボタン + 上下 `SM`）。カプセル形のため、ボタン（`FULL`）の角丸はバーの角丸と同心。
pub const NAV_BAR_HEIGHT: f32 = BUTTON_HEIGHT + 2.0 * spacing::SM;

/// 1行の HUD（アイコンと短い文言のカプセル。高さは [`NAV_BAR_HEIGHT`]）の、アイコンの大きさと、アイコンを中央に置く
/// 正方形の枠の一辺（px）。枠はカプセルの端から `SM` 内側に置く。アイコンだけのときは、カプセルが円になる。
pub const HUD_ICON: f32 = 28.0;
pub const HUD_MARK: f32 = NAV_BAR_HEIGHT - 2.0 * spacing::SM;
/// 枠の中でアイコンの左右に残る幅（px）。枠の右に文言を続けて置くと、これがアイコンと文言の間隔になる。文言の右にも
/// 同じ幅を足して、カプセルの左右の余白（これと `SM` の和）をそろえる。
pub const HUD_GAP: f32 = (HUD_MARK - HUD_ICON) / 2.0;
/// 1行の HUD の、頭から見た1ラジアンあたりの px。1m あたりの px は「これ ÷ 頭からの距離（m）」にし、距離の違う
/// HUD でも文字やアイコンを同じ大きさに見せる。QR コードのガイド（1200px/m、約 0.985m 先）に合わせた値。
pub const HUD_PX_PER_RAD: f32 = 1182.0;

/// 非ホバー時のナビゲーションバー（丸い線）の幅（バーに対する割合）と高さ（px）。
const NAV_LINE_WIDTH: f32 = 0.4;
const NAV_LINE_HEIGHT: f32 = spacing::MD;

/// [`nav_bar`] のタイトル。[`Self::on_click`] を指定すると押せる Ghost ボタン（id は `nav-title`、右に `caret-up-down`）になる。
pub struct NavTitle {
    text: SharedString,
    on_click: Option<Box<ClickHandler>>,
}

type ClickHandler = dyn Fn(&gpui::ClickEvent, &mut Window, &mut App);

impl NavTitle {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            on_click: None,
        }
    }

    /// タイトルを押せるボタンにする。
    pub fn on_click(
        mut self,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }
}

/// ナビゲーションバー: パネル下部に配置し、パネルを操作する帯。左端に `leading` のボタン、その右にタイトル（左寄せ）、
/// 右端に閉じるボタン（アイコンのみ、
/// id は `nav-close`）。`minimize` 指定時は最小化ボタン（マイナス、id は `nav-minimize`）に差し替わる。
/// カード1枚の帯で角丸 `FULL`。押下時の処理（閉じる・最小化）は `on_close` で受け取る。
/// ボタンはすべて右寄せ: `trailing`（パネル固有の操作）は閉じるボタンの左に、指定順で左から配置する。
/// バーはウィンドウ縁から [`PANEL_MARGIN`] 内側に配置し（影の余白）、高さは [`NAV_BAR_HEIGHT`]。
///
/// `open`（0〜1）は展開度。0（非ホバー時）はボタンもタイトルも表示しない丸い線で、バー上端に寄せる。
/// 展開時はまず線がバーの上下中央へ降り、そこを中心に上下左右へ広がる（縮小時は逆に、縮んでから上がる）。
/// 配置アンカー（バー上端の左右中央。所有者に付与・先頭からの距離で拡大に使用）とは別に、
/// 展開アンカー（バーの中心）を持つ。子要素はバー内に配置してバーと連動し、展開後半で不透明度のみで出現する。
#[allow(clippy::too_many_arguments)]
pub fn nav_bar(
    theme: &Theme,
    open: f32,
    title: NavTitle,
    minimize: bool,
    close_tooltip: impl Into<SharedString>,
    on_close: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    leading: Vec<Button>,
    trailing: Vec<Button>,
) -> Div {
    let theme = &theme.for_bar();
    let pill = |mut b: Button| {
        b.surface_style.radius = None;
        b.rounded(px(radius::FULL))
    };
    let (close_id, close_glyph) = if minimize {
        ("nav-minimize", &crate::icons::MINUS)
    } else {
        ("nav-close", &crate::icons::X)
    };
    // 前半で移動し、後半で展開する。各区間内も ease-in-out を適用し、つなぎ目で急変しないようにする。
    const MOVE_END: f32 = 0.35;
    let smooth = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let open = open.clamp(0.0, 1.0);
    let moved = smooth(open / MOVE_END);
    let grown = smooth((open - MOVE_END) / (1.0 - MOVE_END));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let height = lerp(NAV_LINE_HEIGHT, NAV_BAR_HEIGHT, grown);
    // 展開の中心（バーの上下中央）。移動前は、線の上端がバーの上端に位置するまで上方へオフセットする。
    let center_offset = lerp(-(NAV_BAR_HEIGHT - NAV_LINE_HEIGHT) / 2.0, 0.0, moved);
    // タイトルはバー左寄せ。長い場合もボタンに重ならないよう、右にボタン分の余白を確保して省略する。
    let buttons = (1 + trailing.len()) as f32 * (BUTTON_HEIGHT + spacing::SM) + spacing::SM;
    // タイトルはボタンの形で、右端のボタンと同じく縁から `SM`（左端にボタンがあれば、その右に `SM` 空けて続ける）。
    // 押せないタイトルも背景のないまま左右の余白を同じにし、文字の位置を揃える（左端にボタンがなければ縁から `XL`）。
    let title = match title.on_click {
        Some(on_click) => div()
            .flex_1()
            .min_w_0()
            .flex()
            .child({
                // 背景のないボタン: 通常は文字だけで、ホバー・押下時に背景が付く。ホバー・押下の色は、カードの上に置くバーの
                // ほかのボタン（`Default`）と同じにする（`Ghost` の色は、背景の上に置くものでカードの上では1段ずれる）。
                content_button(theme, "nav-title", Variant::Default)
                    .into_ghost(theme, theme.control_hover, theme.control_active)
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(title.text))
                    .child(crate::icon(&crate::icons::CARET_UP_DOWN).size(px(font_size::MD)))
                    .on_click(on_click)
            })
            .into_any_element(),
        None => div()
            .flex_1()
            .min_w_0()
            .px(px(spacing::LG))
            .truncate()
            .text_size(px(font_size::MD))
            .font_weight(FontWeight::BOLD)
            .child(title.text)
            .into_any_element(),
    };
    div().absolute().inset(px(PANEL_MARGIN)).child(
        div()
            .absolute()
            .top(px(center_offset))
            .left_0()
            .w_full()
            .h(px(NAV_BAR_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .child(
                card(theme)
                    // 縮小時の線はダークテーマでも暗い背景に埋もれないようライトの色で描画し、展開に伴い現テーマの色へ遷移する。
                    .map(|d| {
                        theme
                            .surfaces
                            .card
                            .apply(d, mix(Theme::LIGHT.card, theme.card, grown), 0.0)
                    })
                    .relative()
                    .shadow(panel_shadow())
                    .rounded(px(radius::FULL))
                    .w(gpui::relative(lerp(NAV_LINE_WIDTH, 1.0, grown)))
                    .h(px(height))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .opacity((grown * 2.0 - 1.0).clamp(0.0, 1.0))
                            .flex()
                            .items_center()
                            .pl(px(spacing::SM))
                            .pr(px(buttons))
                            .text_color(rgba(theme.neutral_text))
                            .gap(px(spacing::SM))
                            .children(leading.into_iter().map(pill))
                            .child(title)
                            .child(
                                div()
                                    .absolute()
                                    .top(px((height - BUTTON_HEIGHT) / 2.0))
                                    .right(px(spacing::SM))
                                    .flex()
                                    .gap(px(spacing::SM))
                                    .children(trailing.into_iter().map(pill))
                                    .child(
                                        icon_button(
                                            theme,
                                            close_id,
                                            close_glyph,
                                            close_tooltip,
                                            Variant::Default,
                                        )
                                        .secondary(theme)
                                        .on_click(on_close),
                                    ),
                            ),
                    ),
            ),
    )
}

/// リスト行: 左にアイコンと文字、右に `>`。[`list`] のカード内に並べる前提で、静止時は透明、
/// ホバー・押下で `control-hover` / `control-active` に変化する（区切り線とカードの角丸は [`list`] が付与する）。
/// 選択中の行は `.selected(true)`（押下色を維持）。高さはボタンと同一。
pub fn list_item(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
) -> Button {
    menu_item(theme, id, glyph, label).child(
        crate::icon(&crate::icons::CARET_RIGHT)
            .size(px(font_size::MD))
            .color(rgba(theme.neutral_text_low)),
    )
}

/// [`list_item`] の `>` の左に、今の値を表示する版。
pub fn list_item_with_value(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> Button {
    menu_item(theme, id, glyph, label)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(rgba(theme.neutral_text_low))
                .child(value.into()),
        )
        .child(
            crate::icon(&crate::icons::CARET_RIGHT)
                .size(px(font_size::MD))
                .color(rgba(theme.neutral_text_low)),
        )
}

/// メニュー行: リスト行（[`list_item`]）と同一だが、右の `>` がない（その場で実行する項目。遷移を伴うリストではない）。
pub fn menu_item(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
) -> Button {
    let glyph = crate::icon(glyph).size(px(font_size::LG));
    menu_item_with(theme, id, glyph, label.into())
}

/// [`menu_item`] の先頭に任意の要素（アプリアイコンの画像など）を置く版。大きさは呼び出し側が `font_size::LG` に合わせる。
/// 文字も任意の要素（名前と説明の2行など）にできる。
pub fn menu_item_with(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: impl IntoElement,
    label: impl IntoElement,
) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Default).into_ghost(
        theme,
        theme.control_hover,
        theme.control_active,
    );
    b.base = b
        .base
        .w_full()
        .justify_start()
        .gap(px(spacing::MD))
        .px(px(spacing::LG))
        .rounded(px(0.0))
        // 行は文字主体のボタンではないため太字にしない（文字サイズは本文と同じ `MD`）。
        .font_weight(FontWeight::NORMAL)
        .child(glyph)
        .child(div().flex_1().min_w_0().truncate().child(label));
    b
}

/// タイル: 押下可能なカード。グリッドに配置する（ダッシュボードのソース・クイック設定）。背景（[`panel`]）に直接配置し、
/// 静止時はカードと同色、ホバー・押下で `control-hover` / `control-active`。有効トグルは `.selected(true)`。
/// コンテンツは縦に中央揃えで積む。サイズと子要素（アイコン・文字）は呼び出し側が追加する。
pub fn tile(theme: &Theme, id: impl Into<SharedString>) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Default);
    b.surface_style = theme.surfaces.icon;
    (b.rest, b.hover, b.active) = (theme.card, theme.control_hover, theme.control_active);
    b.base = b
        .base
        .flex_col()
        .gap(px(spacing::SM))
        .p(px(spacing::MD))
        .rounded(px(radius::LG))
        .font_weight(FontWeight::NORMAL);
    b
}

/// 選択肢（[`choice`]）の下に付ける、選択中かどうかの丸の直径（px）。
const CHOICE_MARK: f32 = 24.0;

/// 選択肢（[`choice`]）の、選択中かどうかの丸。選ぶとアクセント色の円が中央から広がってチェックが現れ、外すと縮んで消える。
struct ChoiceMark {
    theme: Theme,
    selected: bool,
}

impl ChoiceMark {
    /// `hover` はボタンのホバー・押下の色（不透明度がホバーの進み具合）。
    fn view(self, id: String, hover: u32, pressed: bool, window: &mut Window, cx: &mut App) -> Div {
        use crate::animation::{Motion as Kind, Transition};
        let Self { theme, selected } = self;
        let now = crate::drive::now();
        let animated = crate::drive::animated(cx);
        let to = f32::from(u8::from(selected));
        let state = window.use_keyed_state(SharedString::from(id), cx, |_, _| Transition::rest(to));
        let kind = if selected { Kind::Pop } else { Kind::Exit };
        state.update(cx, |t, _| t.go(to, kind, now, animated));
        let (at, moving) = state.read(cx).at(now);
        if moving {
            keep_drawing(window, cx);
        }
        let circle = |size: f32| {
            div()
                .flex_none()
                .size(px(size))
                .rounded(px(radius::FULL))
                .circular_corners()
                .flex()
                .items_center()
                .justify_center()
        };
        let accent = if pressed {
            theme.accent_solid_active
        } else {
            theme.accent_solid_hover
        };
        let accent = mix(theme.accent_solid, accent, (hover & 0xff) as f32 / 255.0);
        // 広がるときは少し行き過ぎてから収まる。枠は、円に覆われるまでに消す。
        let shown = at.clamp(0.0, 1.0);
        circle(CHOICE_MARK)
            .border_2()
            .border_color(rgba(scale_alpha(theme.neutral_text_low, 1.0 - shown)))
            .bg(rgba(scale_alpha(hover, 1.0 - shown)))
            .when(at > 0.0, |d| {
                let check = crate::icon(&crate::icons::CHECK)
                    .weight(crate::Weight::Bold)
                    .size(px(font_size::SM * at))
                    .color(rgba(theme.on_accent));
                d.child(circle(CHOICE_MARK * at).bg(rgba(accent)).child(check))
            })
    }
}

/// 選択肢: 複数の中から1つ選ぶときの1つ。図 `graphic`、名前、選択中かどうかの丸を縦に並べる。[`choice_grid`] のカードに
/// 並べる前提で、背景は付けない。選択中の丸はアクセント色で塗ってチェックを入れ、ほかは枠だけにする（色の差異のみに依存しない）。
/// 押せる範囲は全体だが、ホバー・押下で色が変わるのは丸だけで、波紋も出さない。名前は折り返さず、収まらなければ省略する。
pub fn choice(
    theme: &Theme,
    id: impl Into<SharedString>,
    selected: bool,
    graphic: impl IntoElement,
    label: impl Into<SharedString>,
) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Default)
        .into_ghost(theme, theme.control_hover, theme.control_active)
        .no_ripple();
    b.mark = Some(ChoiceMark {
        theme: *theme,
        selected,
    });
    b.base = b
        .base
        .h_auto()
        .flex_col()
        .gap(px(spacing::SM))
        .p(px(spacing::MD))
        .rounded(px(radius::MD))
        .font_weight(FontWeight::NORMAL)
        .child(graphic)
        .child(div().w_full().text_center().truncate().child(label.into()));
    b
}

/// 選択肢（[`choice`]）を1枚のカードに `columns` 列で並べる（幅は均等）。
pub fn choice_grid(theme: &Theme, columns: u16, choices: impl IntoIterator<Item = Button>) -> Div {
    card(theme)
        .grid()
        .grid_cols(columns)
        .gap(px(spacing::SM))
        .p(px(spacing::SM))
        .children(choices.into_iter().map(|c| c.w_full()))
}

/// 背景上に配置するタイル（アプリ一覧のアプリ等）: [`tile`] と同様に縦配置だが、カード背景を敷かず、ホバー・押下時のみ
/// 色が付く（通常時は透明）。
pub fn ghost_tile(theme: &Theme, id: impl Into<SharedString>) -> Button {
    tile(theme, id).into_ghost(
        theme,
        theme.control_on_background_hover,
        theme.control_on_background_active,
    )
}

/// サイドバー行の左端インジケーター（選択行のみ）の高さと幅（px）。
pub const SIDEBAR_INDICATOR: (f32, f32) = (24.0, 4.0);
/// インジケーターと行左端の間隔。行の背景（丸い端）内に収め、アイコンとも `MD` 離す。
pub const SIDEBAR_INDICATOR_INSET: f32 = spacing::SM;

/// サイドバー行: 左にアイコンと文字。サイドバーの背景（`sidebar`）上に配置する前提で、通常時は透明、
/// ホバー・押下で `control-on-background-*`。
/// 選択行（`selected`）は文字が `neutral-text`（ダークでは白。左端インジケーターは [`sidebar`] が行ごとに描画・アニメーション）。非選択行は
/// `neutral-text-low`（選択行より薄いが、背景とのコントラスト比 4.5 を維持）。高さはボタンと同一。
pub fn sidebar_item(
    theme: &Theme,
    id: &'static str,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
    selected: bool,
) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Ghost);
    let fg = if selected {
        theme.neutral_text
    } else {
        theme.neutral_text_low
    };
    b.ink = fg;
    b.base = b
        .base
        .w_full()
        .justify_start()
        .rounded(px(radius::LG))
        .gap(px(spacing::MD))
        .pl(px(SIDEBAR_INDICATOR_INSET
            + SIDEBAR_INDICATOR.1
            + spacing::MD))
        .pr(px(spacing::LG))
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgba(fg))
        .child(crate::icon(glyph).size(px(font_size::LG)))
        .child(div().flex_1().min_w_0().truncate().child(label.into()));
    b
}

/// サイドバー行（[`sidebar_item`]）を `XS` 間隔で縦に並べ、`selected` 番目の行の左端にアクセント（`accent-solid`）のインジケーターを描画する。
/// インジケーターは行ごとに保持し、選択行の変更時に旧行のインジケーターは中央へ縮んで消え、同時に新行のインジケーターが中央から伸びて出現する
/// （消滅は `Motion::Hop`（ease-out）、出現は `Motion::HopIn`（ease-in-out））。縮小時は上下に幅と同じ高さ（1:1）まで縮んでから全体が縮小し、出現時はその逆
/// （幅より低く潰れることはない）。インジケーターの出現状態は `id` ごとに保持する。
pub fn sidebar(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: &'static str,
    selected: usize,
    items: impl IntoIterator<Item = Button>,
) -> Div {
    use crate::animation::{Motion as Kind, Transition};
    let (h, w) = SIDEBAR_INDICATOR;
    let items: Vec<Button> = items.into_iter().collect();
    let shown = |i: usize| if i == selected { 1.0 } else { 0.0 };
    let now = crate::drive::now();
    let animated = crate::drive::animated(cx);
    // 行ごとのインジケーター出現度（0 = 非表示、1 = 完全表示）。
    let state = window.use_keyed_state(id, cx, |_, _| Vec::<Transition>::new());
    let shapes: Vec<(f32, bool)> = state.update(cx, |ts, _| {
        // 初期表示時点で選択行のインジケーターは表示済み。
        while ts.len() < items.len() {
            ts.push(Transition::rest(shown(ts.len())));
        }
        ts.iter_mut()
            .enumerate()
            .map(|(i, t)| {
                let kind = if i == selected {
                    Kind::HopIn
                } else {
                    Kind::Hop
                };
                t.go(shown(i), kind, now, animated);
                t.at(now)
            })
            .collect()
    });
    if shapes.iter().any(|&(_, moving)| moving) {
        keep_drawing(window, cx);
    }
    // 出現度 `p` のインジケーターサイズ: 高さは `p` に比例し、幅は高さに達するまで固定（1:1 の点から縦に伸びる）。
    let marks = shapes
        .into_iter()
        .enumerate()
        .filter_map(move |(i, (p, _))| {
            let height = p.max(0.0) * h;
            let width = height.min(w);
            let center = i as f32 * (BUTTON_HEIGHT + spacing::XS) + BUTTON_HEIGHT / 2.0;
            (height > 0.0).then(|| {
                div()
                    .absolute()
                    .left(px(SIDEBAR_INDICATOR_INSET + (w - width) / 2.0))
                    .top(px(center - height / 2.0))
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(radius::FULL))
                    .bg(rgba(theme.accent_solid))
            })
        });
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(px(spacing::XS))
        .children(items)
        // 行の後に配置し、行の背景より上に描画する。
        .children(marks)
}

/// 行（[`list_item`]）をカード1枚に縦に並べ、行間に 1px の区切り線を描画する。
/// 先頭・末尾の行はカードの角丸（`LG`）に合わせて丸める（行の塗りがカードの角からはみ出さない）。
pub fn list(theme: &Theme, items: impl IntoIterator<Item = Button>) -> Div {
    let items: Vec<Button> = items.into_iter().collect();
    let last = items.len().saturating_sub(1);
    let line = theme.neutral_border_subtle;
    card(theme)
        .flex()
        .flex_col()
        .children(items.into_iter().enumerate().flat_map(move |(i, mut b)| {
            if i == 0 {
                b = b.rounded_t(px(radius::LG));
            }
            if i == last {
                b = b.rounded_b(px(radius::LG));
            }
            let divider = (i > 0).then(|| div().h(px(1.0)).bg(rgba(line)).into_any_element());
            divider.into_iter().chain([b.into_any_element()])
        }))
}

/// メニューの外側パディング（カード縁と行の間）。行のホバー色がカード縁からわずかに離れる幅。
pub const MENU_PADDING: f32 = spacing::XS;
/// メニューカードの角丸。行の角丸（`LG`）にパディングを加えた同心の値。
pub const MENU_RADIUS: f32 = radius::LG + MENU_PADDING;
/// メニュー行の高さ。リスト行（ボタンの高さ）より詰め、最小タッチ領域（48px）ちょうどにする。
pub const MENU_ITEM_HEIGHT: f32 = 48.0;
/// メニュー行の左右パディング。カードのパディングと合計して、文字がカード縁から `LG` 離れる。
const MENU_ITEM_PADDING: f32 = spacing::MD;

/// 選択行: メニュー行（[`menu_item`]）の右に現在の値と開閉キャレット（`caret-up-down`）を配置する。呼び出し側が
/// `ui::popover_button` に渡し、押すと選択肢を別のパネルで開く。
pub fn select(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> Button {
    // 右の要素が独自のパディングを持つため、行の右パディングは詰める。
    let id: SharedString = id.into();
    let mut b = inert(menu_item(theme, id.clone(), glyph, label)).pr(px(spacing::SM));
    let pick_h = BUTTON_HEIGHT - spacing::SM * 2.0;
    let mut pick = base_button(theme, format!("{id}-pick").into(), Variant::Default).into_ghost(
        theme,
        theme.control_hover,
        theme.control_active,
    );
    pick.base = pick
        .base
        .relative()
        .gap(px(spacing::SM))
        // パディングは縦横 1:1: 行の縁との間は上下右とも `SM`、文字の周りも上下左右同一。
        .px(px((pick_h - font_size::MD) / 2.0))
        .h(px(pick_h))
        .rounded(px(radius::MD))
        .font_weight(FontWeight::NORMAL)
        .text_color(rgba(theme.neutral_text_low))
        .child(div().min_w_0().truncate().child(value.into()))
        .child(
            crate::icon(&crate::icons::CARET_UP_DOWN)
                .size(px(font_size::MD))
                .color(rgba(theme.neutral_text_low)),
        );
    // クリック処理は行が受ける（行の `on_click`）。ホバーと押下の演出はこの要素のみ。
    b.base = b.base.relative().child(pick);
    b
}

/// 行はボタンのままだが、ホバー・押下の色変化と波紋を抑制する（演出は内部要素に委譲する）。
fn inert(mut b: Button) -> Button {
    (b.hover, b.active, b.ripple, b.quiet) = (b.rest, b.rest, false, true);
    b
}

/// オン / オフ行: メニュー行（[`menu_item`]）の右に [`switch`]（`{id}-switch`）を配置する。行のどこを押しても切り替わる（行のホバー色に
/// スイッチが埋もれないよう、行はホバー色を出さない）。押下時の処理は呼び出し側が `on_click` で付与する。
pub fn switch_item(
    theme: &Theme,
    id: impl Into<SharedString>,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
    on: bool,
) -> Button {
    let id: SharedString = id.into();
    let mut b = inert(menu_item(theme, id.clone(), glyph, label));
    b.base = b
        .base
        .child(switch_display(theme, format!("{id}-switch"), on));
    b
}

/// スライダー行: メニュー行（[`menu_item`]）の右に現在値（`{id}-value`）と [`slider`] を配置する。行自体は操作不可（色変化・波紋・効果音なし）。
/// 値の文字はラベル側に配置し、スライダーは右端に寄せる（文字の長さ・サイズが変わっても、操作中のスライダーが移動しない）。
pub fn slider_item(
    theme: &Theme,
    id: &'static str,
    glyph: &'static crate::Icon,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    slider: Slider,
) -> Button {
    let mut b = inert(menu_item(theme, id, glyph, label));
    b.disabled = true;
    let value_id = format!("{id}-value");
    b.base = b
        .base
        .child(
            div()
                .debug_selector(move || value_id.clone())
                .flex_none()
                .text_color(rgba(theme.neutral_text_low))
                .child(value.into()),
        )
        .child(slider);
    b
}

/// 選択肢ポップオーバーが開く際の降下距離（px）。
pub const SELECT_POPOVER_RISE: f32 = spacing::SM;

/// 選択肢ポップオーバーの最小幅（px）。幅はコンテンツ（最長の選択肢）に合わせ、短い場合のみこの値まで拡張する。
pub const SELECT_POPOVER_MIN_WIDTH: f32 = 200.0;

/// 選択肢の行（ポップオーバー内に配置）: 文字のみで、選択中の行は右端にチェックマークを表示する。
pub fn select_option(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Default).into_ghost(
        theme,
        theme.control_hover,
        theme.control_active,
    );
    b.base = b
        .base
        .w_full()
        .justify_start()
        .gap(px(spacing::LG))
        .font_weight(FontWeight::NORMAL)
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .children(selected.then(|| crate::icon(&crate::icons::CHECK).size(px(font_size::MD))));
    b
}

/// ドロップダウンボタン: 現在の値と開閉キャレット（[`select`] と同じ `caret-up-down`）を表示する。行内ではなく単独で配置する、
/// 複数から1つ選ぶ操作（行内なら [`select`]）。`glyph` 指定時は値の左に表示する。呼び出し側が `ui::popover_button` に
/// 渡すか、[`dropdown_popover`] を `.child` で付与して選択肢を開く。
pub fn dropdown(
    theme: &Theme,
    id: impl Into<SharedString>,
    variant: Variant,
    glyph: Option<&'static crate::Icon>,
    value: impl Into<SharedString>,
) -> Button {
    let mut b = content_button(theme, id, variant);
    let caret = crate::icon(&crate::icons::CARET_UP_DOWN).size(px(font_size::MD));
    b.base = b
        .base
        .relative()
        // 文字側は広め、キャレット側は狭め（キャレットは独自のパディングを持つ）。
        .pl(px(spacing::XL))
        .pr(px(spacing::LG))
        .font_weight(FontWeight::NORMAL)
        .children(glyph.map(|g| crate::icon(g).size(px(font_size::LG))))
        .child(div().min_w_0().truncate().child(value.into()))
        .child(caret);
    b
}

/// 選択肢ポップオーバーの表示位置（開いた要素を基準とする）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Popover {
    /// 右下に右端揃えで配置（[`menu_popover`]）。
    BelowEnd,
    /// 下に左右中央揃えで配置（[`dropdown`]）。
    Below,
    /// 上に左端揃えで配置（画面下隅に配置した [`dropdown`]）。
    AboveStart,
}

/// [`dropdown`] の選択肢ポップオーバー（セットアップウィザード用）: 同じウィンドウの中で、ボタンの下に左右中央揃えで表示する。`up` の場合は
/// （画面下隅に配置したボタン用に）上に左端揃えで表示する。
#[allow(clippy::too_many_arguments)]
pub fn dropdown_popover(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: &'static str,
    open: bool,
    up: bool,
    items: impl IntoIterator<Item = Button>,
    on_dismiss: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let place = if up {
        Popover::AboveStart
    } else {
        Popover::Below
    };
    popover(theme, window, cx, id, open, place, items, on_dismiss)
}

/// 操作のメニュー（[`menu_item`] の並び）のポップオーバー: 開いた要素の子に配置し、その右下に右端を揃えて、同じウィンドウの中に
/// 浮遊させる（仮想キーボードの一覧）。画面のメニューは、別のパネルで開く `ui::popover_button` を使う。
pub fn menu_popover(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: impl Into<SharedString>,
    open: bool,
    items: impl IntoIterator<Item = Button>,
    on_dismiss: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    popover(
        theme,
        window,
        cx,
        id,
        open,
        Popover::BelowEnd,
        items,
        on_dismiss,
    )
}

/// メニューカード（[`menu`]）に影と縁取りを付けて浮遊させる。背面にウィンドウ全体（`viewport`）を覆う透明な板を敷き、外部
/// クリック時にそれが受けて `on_dismiss` を呼ぶ（下の要素は押されない。開いているボタンの再クリックでも、閉じてすぐ再度開くことはない）。
/// `id` ごとに毎回呼び、`open` で開閉する。開くと [`SELECT_POPOVER_RISE`] 上方から降りながら出現し（`Motion::Enter`）、
/// 閉じるとその逆で消滅する（`Motion::Exit`）。消滅完了まで描画を継続し、閉じ始めた時点で背面の板は除去する。
#[allow(clippy::too_many_arguments)]
fn popover(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: impl Into<SharedString>,
    open: bool,
    place: Popover,
    items: impl IntoIterator<Item = Button>,
    on_dismiss: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    use crate::animation::{Motion as Kind, Transition};
    let now = crate::drive::now();
    let animated = crate::drive::animated(cx);
    let id: SharedString = id.into();
    let state = window.use_keyed_state(SharedString::from(format!("{id}-popover")), cx, |_, _| {
        Transition::rest(0.0)
    });
    let to = if open { 1.0 } else { 0.0 };
    state.update(cx, |t, _| {
        t.go(
            to,
            if open { Kind::Enter } else { Kind::Exit },
            now,
            animated,
        )
    });
    let (shown, moving) = state.read(cx).at(now);
    if moving {
        keep_drawing(window, cx);
    }
    if !open && !moving {
        // 行の並びに影響しないよう、空でも浮遊させる。
        return div().absolute();
    }
    let viewport = window.viewport_size();
    // 開いた要素の縁上の、サイズゼロの点。ここにカードの角（または辺の中央）を合わせる。
    let (at, anchor) = match place {
        Popover::BelowEnd => (div().right_0().bottom_0(), gpui::Anchor::TopRight),
        Popover::Below => (
            div().left(gpui::relative(0.5)).bottom_0(),
            gpui::Anchor::TopCenter,
        ),
        Popover::AboveStart => (div().left_0().top_0(), gpui::Anchor::BottomLeft),
    };
    // 開いた要素との間隔は `XS`。出現時は、その向こう側から [`SELECT_POPOVER_RISE`] 分だけ接近する。
    let gap = px(spacing::XS - SELECT_POPOVER_RISE * (1.0 - shown));
    let card = menu(theme, items)
        .id("select-popover")
        .occlude()
        .min_w(px(SELECT_POPOVER_MIN_WIDTH))
        // 項目が多くてウィンドウに収まらなければ、中でスクロールする。
        .max_h(viewport.height - px(2.0 * PANEL_MARGIN))
        .overflow_y_scroll()
        .opacity(shown)
        // ダークテーマではカード上に重なると同色で境目が消えるため、影に加えて薄い線で縁取る。
        .border_1()
        .border_color(rgba(theme.neutral_border_subtle))
        .shadow_md();
    let card = if place == Popover::AboveStart {
        card.mb(gap)
    } else {
        card.mt(gap)
    };
    at.absolute()
        .children(open.then(|| {
            deferred(
                anchored()
                    .position_mode(gpui::AnchoredPositionMode::Window)
                    .position(point(px(0.0), px(0.0)))
                    .child(
                        div()
                            .id("select-backdrop")
                            .w(viewport.width)
                            .h(viewport.height)
                            .occlude()
                            .on_mouse_down(MouseButton::Left, on_dismiss),
                    ),
            )
        }))
        .child(deferred(anchored().anchor(anchor).snap_to_window().child(card)).priority(1))
}

/// メニュー行（[`menu_item`]）を縦に配置する。区切り線は描画せず、行はカード（[`MENU_RADIUS`]）と同心の角丸にし、ホバー・押下時のみ変化する。
/// 行はリストより詰める（高さ [`MENU_ITEM_HEIGHT`]、左右 [`MENU_ITEM_PADDING`]）。
pub fn menu(theme: &Theme, items: impl IntoIterator<Item = Button>) -> Div {
    // 内側のカードも外のパネルと同じ角丸にする（小さいと、外の角が背景色で塗りつぶされ丸みが変化しないように見える）。
    card(theme)
        .rounded(px(MENU_RADIUS))
        .flex()
        .flex_col()
        .p(px(MENU_PADDING))
        .children(items.into_iter().map(|b| {
            // 項目が多くてカードの中でスクロールするときも、行を縮めない。
            b.h(px(MENU_ITEM_HEIGHT))
                .flex_shrink_0()
                .px(px(MENU_ITEM_PADDING))
                .rounded(px(MENU_RADIUS - MENU_PADDING))
        }))
}

/// `rows` 行の [`menu`] の高さ（px）。
pub fn menu_height(rows: usize) -> f32 {
    rows as f32 * MENU_ITEM_HEIGHT + 2.0 * MENU_PADDING
}

/// 文言が `labels` の行を並べた [`menu`] が、どの文言も省略せずに収まる幅（px。[`SELECT_POPOVER_MIN_WIDTH`] 以上）。行に付く
/// アイコン（[`menu_item`] の左か、[`select_option`] の右のチェックマーク）1つ分を含む。
pub fn menu_width(window: &Window, labels: impl IntoIterator<Item = SharedString>) -> f32 {
    let width = |label| crate::font::width(label, font_size::MD, FontWeight::NORMAL, window);
    let widest = labels.into_iter().map(width).fold(px(0.0), Pixels::max);
    let around = 2.0 * (MENU_PADDING + MENU_ITEM_PADDING) + font_size::LG + spacing::LG;
    (f32::from(widest) + around).max(SELECT_POPOVER_MIN_WIDTH)
}

/// 見出しアイコンのサイズ。
pub(crate) const HEADING_ICON: f32 = 64.0;
/// 見出しテキストの行の高さ（文字サイズに対する比率）。
pub(crate) const HEADING_LEADING: f32 = 1.4;
/// 見出しの間隔: アイコン → タイトル（タイトル → 概要の倍。アイコンとテキストを分離し、テキスト同士は一体に見せる）。
const HEADING_HERO_GAP: f32 = spacing::LG;
/// 見出しの間隔: タイトル → 説明。
const HEADING_GAP: f32 = spacing::SM;

/// 見出し: 上からアイコン等（`hero`、`{id}-hero`）・タイトル（`{id}-title`）・説明（`{id}-description`）を左揃えで縦配置する。
/// ダイアログとウィザードの画面で共通の見た目: アイコン → タイトルは [`HEADING_HERO_GAP`]、タイトル → 説明は [`HEADING_GAP`]。
/// タイトルは `LG` の太字、説明は `MD` の `text-low`（行の高さはいずれも [`HEADING_LEADING`]）。説明の内容形式は
/// 呼び出し側が決定するため、`description` は文字列でもスクロール可能な枠でもよい。空タイトル・`None` の説明は表示しない。
/// 中央揃えにする場合は、返された列に `items_center().text_center()` を付与する。
pub fn heading(
    theme: &Theme,
    id: &str,
    hero: impl IntoElement,
    title: SharedString,
    description: Option<impl IntoElement>,
) -> Div {
    heading_revealing(theme, id, hero, title, description, Reveal::SHOWN)
}

/// 隠している要素が現れる途中の見え方。配置は変えない（場所は現れる前から取っておく）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reveal {
    /// 不透明度（0..=1）。0でも押せるので、押させたくない間は呼び出し側が覆う。
    pub opacity: f32,
    /// 置く位置から下へのずれ（px）。
    pub rise: f32,
}

impl Reveal {
    /// 現れ終えた見え方。
    pub const SHOWN: Self = Self {
        opacity: 1.0,
        rise: 0.0,
    };

    pub(crate) fn apply<E: Styled>(self, element: E) -> E {
        element.relative().top(px(self.rise)).opacity(self.opacity)
    }
}

/// [`heading`] の、タイトルと説明を `reveal` の見え方にするもの（`hero` はそのまま）。
pub(crate) fn heading_revealing(
    theme: &Theme,
    id: &str,
    hero: impl IntoElement,
    title: SharedString,
    description: Option<impl IntoElement>,
    reveal: Reveal,
) -> Div {
    let (hero_id, title_id, description_id) = (
        format!("{id}-hero"),
        format!("{id}-title"),
        format!("{id}-description"),
    );
    let has_title = !title.is_empty();
    let has_text = has_title || description.is_some();
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_none()
                .debug_selector(move || hero_id)
                .when(has_text, |d| d.mb(px(HEADING_HERO_GAP)))
                .child(hero),
        )
        .children(has_title.then(|| {
            reveal
                .apply(div())
                .id(SharedString::from(title_id.clone()))
                .debug_selector(move || title_id)
                .flex_none()
                .text_size(px(font_size::LG))
                .line_height(px(font_size::LG * HEADING_LEADING))
                .font_weight(FontWeight::BOLD)
                .child(title)
        }))
        .children(description.map(|description| {
            reveal
                .apply(div())
                .id(SharedString::from(description_id.clone()))
                .debug_selector(move || description_id)
                .when(has_title, |d| d.mt(px(HEADING_GAP)))
                // コンテンツがスクロール枠の場合、見出し列が低い際に説明部分のみが縮小される。
                .min_h_0()
                .flex()
                .flex_col()
                .text_size(px(font_size::MD))
                .line_height(px(font_size::MD * HEADING_LEADING))
                .text_color(rgba(theme.neutral_text_low))
                .child(description)
        }))
}

/// ダイアログパネルの幅（px。影の余白を含む。1px = 1mm）。ボタンを横に並べ、テキストは1行約24文字。
pub const DIALOG_WIDTH: u32 = 560;
/// 説明の表示行数上限。超過分はスクロールする。
const DIALOG_LINES: usize = 3;

/// ダイアログパネルの高さ（px。影の余白を含む。幅は [`DIALOG_WIDTH`]）。
/// タイトルと説明を実際に折り返して行数を計算する（説明は [`DIALOG_LINES`] 行まで）。開く際に（`PanelSpec::sized`）使用すれば、
/// パディングが過不足のない高さで開く。
// ponytail: 開いた後に言語が変わっても再計算しない（長くなった分は説明がスクロールする）。必要なら描画済みレイアウトから再計算する。
pub fn dialog_height(window: &Window, title: &str, description: &str) -> u32 {
    // テキスト幅 = パネル − 影の余白 − 縁（説明はさらに右に `SM`）。
    let inner = DIALOG_WIDTH as f32 - 2.0 * (PANEL_MARGIN + spacing::XL);
    // 行の高さとアイコンから算出するため、テキストスケールに合わせる（テキストの折り返しはテキストシステムが同じ倍率で計測する）。
    let scale = gpui::text_scale();
    let lines = |text: &str, size: f32, weight: FontWeight, wrap: f32| {
        let font = gpui::Font {
            weight,
            ..crate::font::font()
        };
        let run = gpui::TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_text(
                SharedString::from(text.to_owned()),
                px(size),
                &[run],
                Some(px(wrap)),
                None,
            )
            .map_or(1, |ls| {
                ls.iter().map(|l| l.wrap_boundaries().len() + 1).sum()
            })
    };
    let title = lines(title, font_size::LG, FontWeight::BOLD, inner);
    let body = lines(
        description,
        font_size::MD,
        FontWeight::NORMAL,
        inner - spacing::SM,
    )
    .min(DIALOG_LINES);
    let h = 2.0 * (PANEL_MARGIN + spacing::XL)
        + HEADING_ICON * scale
        + HEADING_HERO_GAP
        + title as f32 * font_size::LG * HEADING_LEADING * scale
        + HEADING_GAP
        + body as f32 * font_size::MD * HEADING_LEADING * scale
        + spacing::XL
        + BUTTON_HEIGHT;
    h.ceil() as u32
}

/// ダイアログ（子パネル）の内容。[`dialog`] で生成する。
#[derive(IntoElement)]
pub struct Dialog {
    id: &'static str,
    theme: Theme,
    glyph: &'static crate::Icon,
    /// アイコンのウェイト（既定は Fill。[`Dialog::weight`]）。
    weight: crate::Weight,
    title: SharedString,
    description: SharedString,
    content: Option<gpui::AnyElement>,
    actions: Vec<Button>,
}

impl Dialog {
    /// 説明とボタンの間に置く内容（一覧など）。高さは呼び出し側が [`dialog_height`] に加える（間隔の `spacing::XL`
    /// を含める）。
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// アイコンのウェイトを変更する（既定は Fill）。Fill では強すぎる、または形状が判別しにくいアイコン（電源等）に使用する。
    pub fn weight(mut self, weight: crate::Weight) -> Self {
        self.weight = weight;
        self
    }
}

/// ダイアログ（子パネル）の内容。上に見出し（アイコン・タイトル・説明。ウィザードの画面と共通の [`heading`]。左揃え）、
/// 下にボタンを均等幅で横1列に配置する。間隔は固定値で、全体を上下中央に配置する（余った高さは上下の縁に分配）。
/// 説明は [`DIALOG_LINES`] 行まで表示し、超過分やパネルに収まらない分は説明のみスクロールする（`{id}-body`、バーは `{id}-bars`）。
/// パネルは幅 [`DIALOG_WIDTH`]、高さ [`dialog_height`]。
/// ボタンは渡した順に左から配置: 肯定（主操作）を右端に、否定（キャンセル・閉じる）を左に。`id` はパネル内で一意とする。
/// 開閉・応答の返却は呼び出し側（`ui::PanelSpec::child`）が行う。
pub fn dialog(
    theme: &Theme,
    id: &'static str,
    glyph: &'static crate::Icon,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    actions: impl IntoIterator<Item = Button>,
) -> Dialog {
    Dialog {
        id,
        theme: *theme,
        glyph,
        weight: crate::Weight::Fill,
        title: title.into(),
        description: description.into(),
        content: None,
        actions: actions.into_iter().collect(),
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Dialog {
            id,
            theme,
            glyph,
            weight,
            title,
            description,
            content,
            actions,
        } = self;
        let scroll = window
            .use_keyed_state(id, cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();
        let body_id = format!("{id}-body");
        // パディングは縁 `XL`、見出し内は [`heading`] の通り、テキスト → ボタン `XL`。
        // 説明枠は [`DIALOG_LINES`] 行までで、超過分はスクロールする。縮小可能（min_h_0）なのは見出し列と説明枠のみのため、
        // パネルが低くても説明のみが縮小される。
        // 右の `SM` はスクロールバーがテキストに重ならないための余白（左は付けず、テキスト左端をタイトルに揃える）。
        let body = div()
            .id(SharedString::from(body_id.clone()))
            .debug_selector(move || body_id.clone())
            .min_h_0()
            .max_h(crate::font::scaled(
                DIALOG_LINES as f32 * font_size::MD * HEADING_LEADING,
            ))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pr(px(spacing::SM))
            .child(description);
        let description = div()
            .relative()
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .child(scrollbars(&theme, format!("{id}-bars"), &scroll));
        let icon = crate::icon(glyph)
            .weight(weight)
            .size(px(HEADING_ICON))
            .color(rgba(theme.accent_solid));
        dialog_panel(&theme)
            .flex()
            .flex_col()
            .justify_center()
            .p(px(spacing::XL))
            .child(heading(&theme, id, icon, title, Some(description)).min_h_0())
            .children(content.map(|content| div().mt(px(spacing::XL)).flex_none().child(content)))
            .child(
                div()
                    .mt(px(spacing::XL))
                    .flex_none()
                    .w_full()
                    .flex()
                    .gap(px(spacing::SM))
                    .children(actions.into_iter().map(|b| b.flex_1())),
            )
    }
}

/// テーマプレビューのウィンドウ1枚のサイズと、手前のウィンドウを奥のウィンドウからずらすオフセット（px）。
const PREVIEW_WINDOW: (f32, f32) = (176.0, 120.0);
const PREVIEW_SHIFT: (f32, f32) = (96.0, 44.0);

/// テーマのプレビュー（テキストなしの図示）: 重なった2枚のウィンドウ。手前のウィンドウにテキストを模した線とアクセント色のボタンを配置する。
/// テーマの背景色の上に描くので、別のテーマのカードに置いても区別できる。`k` は大きさの倍率。
///
/// 一覧には数十個が並び、ホバーやスクロールのたびに再構築する。線やウィンドウを子要素にするとレイアウト計算が1フレームに
/// 収まらなくなるので、1つの要素の中に直接描画する。
fn theme_windows(theme: &Theme, k: f32) -> impl IntoElement + use<> {
    let theme = *theme;
    // 寸法はそれぞれ整数に丸める。端数が残ると、線の太さが 1px ずつばらつく。
    let n = move |v: f32| (v * k).round();
    let (w, h) = (n(PREVIEW_WINDOW.0), n(PREVIEW_WINDOW.1));
    let (dx, dy) = (n(PREVIEW_SHIFT.0), n(PREVIEW_SHIFT.1));
    let margin = n(spacing::LG);
    canvas(
        |_, _, _| (),
        move |area, _, window, cx| {
            // スクロールで隠れているプレビューは描画しない。
            if !area.intersects(&window.content_mask().bounds) {
                return;
            }
            // 余白の内側の左上から (`x`, `y`) に、大きさ `w` × `h` の `style` を描画する。
            let mut paint = |x: f32, y: f32, w: f32, h: f32, style: StyleRefinement| {
                let bounds = Bounds::new(
                    area.origin + point(px(margin + x), px(margin + y)),
                    size(px(w), px(h)),
                );
                gpui::Style::default()
                    .refined(style)
                    .paint(bounds, window, cx, |_, _| {});
            };
            let pill = |color| {
                StyleRefinement::default()
                    .rounded(px(radius::FULL))
                    .bg(rgba(color))
            };
            let (pad, line) = (n(spacing::LG), n(6.0));
            for (x, y, lines) in [
                (0.0, 0.0, [56.0, 96.0, 72.0]),
                (dx, dy, [72.0, 132.0, 108.0]),
            ] {
                // ウィンドウは影で背景から浮かせる（枠線は使用しない）。
                let card_radius = theme.surfaces.card.radius.map_or(radius::LG, f32::from) * k;
                let card = StyleRefinement::default().shadow_md();
                paint(
                    x,
                    y,
                    w,
                    h,
                    theme
                        .surfaces
                        .card
                        .apply(card, theme.card, 0.0)
                        .rounded(px(card_radius)),
                );
                for (i, width) in lines.into_iter().enumerate() {
                    let color = match i {
                        0 => theme.neutral_text,
                        _ => theme.neutral_text_low,
                    };
                    let top = pad + i as f32 * (line + n(spacing::SM));
                    paint(x + pad, y + top, n(width), line, pill(color));
                }
            }
            // 手前のウィンドウの右下のボタン。上に載る色（`on-accent`）も短い線で表現する。
            let (bw, bh, lw, lh) = (n(52.0), n(22.0), n(24.0), n(4.0));
            let (x, y) = (dx + w - pad - bw, dy + h - pad - bh);
            let button_radius = theme.surfaces.button.radius.map_or(radius::FULL, f32::from) * k;
            let button = theme
                .surfaces
                .button
                .apply(pill(theme.accent_solid), theme.accent_solid, 0.0)
                .rounded(px(button_radius))
                .circular_corners();
            paint(x, y, bw, bh, button);
            let (lx, ly) = (((bw - lw) / 2.0).floor(), ((bh - lh) / 2.0).floor());
            paint(x + lx, y + ly, lw, lh, pill(theme.on_accent));
        },
    )
    .flex_none()
    .w(px(w + dx + 2.0 * margin))
    .h(px(h + dy + 2.0 * margin))
    .map(|d| theme.surfaces.panel.apply(d, theme.background, 0.0))
    .rounded(px(theme
        .surfaces
        .panel
        .radius
        .map_or(radius::LG, f32::from)
        * k))
}

/// テーマプレビュー（`theme-preview`）: テーマやパーソナルカラーの選択画面で、`theme` の適用結果を表示する。サイズは固定で、
/// 配置は呼び出し側が決定する。
pub fn theme_preview(theme: &Theme) -> Div {
    div()
        .debug_selector(|| "theme-preview".into())
        .flex_none()
        .child(theme_windows(theme, 1.0))
}

/// テーマの一覧のプレビュー倍率。3列に並べても収まる大きさにする。
const THEME_TILE_SCALE: f32 = 0.5;

/// テーマの一覧の1つ: `shown` のプレビューを図にした選択肢（[`choice`]）。
pub fn theme_tile(
    theme: &Theme,
    id: impl Into<SharedString>,
    shown: &Theme,
    label: impl Into<SharedString>,
    selected: bool,
) -> Button {
    let graphic = theme_windows(shown, THEME_TILE_SCALE);
    choice(theme, id, selected, graphic, label)
}

/// グループ: 小見出しの下にコンテンツ（カードやリスト）を配置する。設定項目のグルーピングに使用する。
pub fn group(theme: &Theme, title: impl Into<SharedString>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SM))
        .child(caption(theme, title))
        .child(body)
}

/// 注釈付きの設定項目: `body`（カードやリスト）の下に、現在値の説明や補足の `note` を配置する。設定項目の注釈はすべてこれで付ける。
/// 小見出しも付けるときは、これを [`group`] の `body` に渡す。
pub fn noted(theme: &Theme, body: impl IntoElement, note: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SM))
        .child(body)
        .child(caption(theme, note))
}

/// カードの外に置く小さな文字（[`group`] の小見出しと [`noted`] の注釈）。左端をカードの中の文字に揃える。
fn caption(theme: &Theme, text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let shadow = theme.surfaces.caption_shadow.map(|(color, dy)| {
        div()
            .absolute()
            .left(px(spacing::LG))
            .right(px(spacing::LG))
            .top(px(dy as f32))
            .text_color(rgba(color))
            .child(text.clone())
    });
    div()
        .relative()
        .px(px(spacing::LG))
        .text_size(px(font_size::SM))
        .text_color(rgba(theme.neutral_text_low))
        .children(shadow)
        .child(text)
}

/// 折りたためる区分の見出し（背景上に置く）。左のキャレットで、コンテンツを展開しているか（`open`）を示す。`large` は大きな区分の
/// 見出し、そうでなければその中の小見出し。押したときの開閉と、コンテンツを表示するかどうかは呼び出し側が決める。
pub fn disclosure(
    theme: &Theme,
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    open: bool,
    large: bool,
) -> Button {
    let mut b = base_button(theme, id.into(), Variant::Ghost);
    let (size, weight, color) = if large {
        (font_size::MD, FontWeight::BOLD, theme.neutral_text)
    } else {
        (font_size::SM, FontWeight::NORMAL, theme.neutral_text_low)
    };
    let caret = if open {
        &crate::icons::CARET_DOWN
    } else {
        &crate::icons::CARET_RIGHT
    };
    b.base = b
        .base
        .w_full()
        .h(px(MENU_ITEM_HEIGHT))
        .justify_start()
        .gap(px(spacing::SM))
        .px(px(spacing::MD))
        .rounded(px(radius::LG))
        .text_size(px(size))
        .font_weight(weight)
        .text_color(rgba(color))
        .child(
            crate::icon(caret)
                .size(px(font_size::SM))
                .color(rgba(color)),
        )
        .child(div().min_w_0().truncate().child(title.into()));
    b
}

/// 画面やパネルの背景面。文字色もロールから決定する。
pub fn surface(theme: &Theme) -> Div {
    div()
        .font(crate::font::font())
        .rounded(px(radius::XL))
        .map(|d| theme.surfaces.panel.apply(d, theme.background, 0.0))
        .text_color(rgba(theme.neutral_text))
        .text_size(px(font_size::MD))
        .line_height(px(font_size::MD * 1.4))
}

#[cfg(test)]
mod tests {
    #[test]
    fn button_outline_follows_the_superellipse() {
        let n = crate::corner::SUPERELLIPSE.exp2();
        for i in 0..=96 {
            let a = std::f32::consts::TAU * i as f32 / 96.0;
            let (x, y) = outline_point(a, n);
            assert!((x.abs().powf(n) + y.abs().powf(n) - 1.0).abs() < 1e-5);
            let (x, y) = outline_point(a, 2.0);
            assert!((x * x + y * y - 1.0).abs() < 1e-5);
        }
    }

    use super::*;
    use std::time::Duration;

    #[test]
    fn ghost_background_opacity_and_theme_apply_only_to_ghost() {
        let (dark, light) = (&Theme::DARK, &Theme::LIGHT);
        let ghost = || base_button(light, "g".into(), Variant::Ghost);
        let (rest, hover, active) = ghost().colors();
        assert_eq!(hover, light.control_on_background_hover);
        let (r, h, a) = ghost().background_opacity(0.5).colors();
        assert_eq!(r & 0xff, 0, "通常時は透明のまま");
        assert_eq!((rest & 0xff, r), (0, rest));
        assert_eq!(h, scale_alpha(hover, 0.5));
        assert_eq!(a, scale_alpha(active, 0.5));
        assert_eq!(
            ghost().background_opacity(7.0).colors().1,
            hover,
            "範囲外は 100% にクランプ"
        );
        // 色の差し替えと不透明度は、適用順序に依存しない。
        let swapped = (
            dark.control_on_background_hover,
            dark.control_on_background_active,
        );
        let one = ghost()
            .ghost_background(dark)
            .background_opacity(0.5)
            .colors();
        let two = ghost()
            .background_opacity(0.5)
            .ghost_background(dark)
            .colors();
        assert_eq!(one, two);
        assert_eq!(
            (one.1, one.2),
            (scale_alpha(swapped.0, 0.5), scale_alpha(swapped.1, 0.5))
        );
        // Ghost 以外では効果なし。
        let plain = base_button(light, "d".into(), Variant::Default)
            .ghost_background(dark)
            .background_opacity(0.5);
        assert_eq!(plain.colors().1, light.control_hover);
    }

    /// 背景のないボタンは、周りの色で塗らずに透明にする（下の色が変わっても、四角く浮いて見えない）。
    #[test]
    fn flat_buttons_are_transparent_at_rest() {
        let t = &Theme::DARK;
        let icon = &crate::icons::CHECK;
        for b in [
            menu_item(t, "a", icon, "a"),
            switch_item(t, "b", icon, "b", true),
            select(t, "c", icon, "c", "c"),
            select_option(t, "d", "d", false),
            ghost_tile(t, "e"),
            sidebar_item(t, "f", icon, "f", true),
            disclosure(t, "g", "g", true, true),
            choice(t, "h", false, div(), "h"),
            choice(t, "i", true, div(), "i"),
        ] {
            assert_eq!(b.colors().0 & 0xff, 0, "{}", b.id);
        }
        // 塗りがカードとして見えるものは塗る。
        assert_eq!(tile(t, "j").colors().0 & 0xff, 0xff);
    }

    #[test]
    fn dark_layers_get_lighter_towards_the_front() {
        let t = &Theme::DARK;
        // 無彩色なので、1チャンネルの大小が明度の大小。
        let layers = [
            t.background,
            t.card,
            t.control,
            t.control_hover,
            t.control_active,
        ]
        .map(|c| c >> 24);
        assert!(layers.is_sorted_by(|a, b| a < b), "{layers:?}");
    }

    #[test]
    fn scale_alpha_scales_only_the_alpha() {
        assert_eq!(scale_alpha(0x11223380, 0.5), 0x11223340);
        assert_eq!(scale_alpha(0x112233ff, 1.0), 0x112233ff);
        assert_eq!(scale_alpha(0x112233ff, 0.0), 0x11223300);
    }

    #[test]
    fn spinner_turns_once_per_half_second() {
        let t0 = Instant::now();
        let a = spinner_turns(t0);
        let quarter = spinner_turns(t0 + Duration::from_millis(125));
        let full = spinner_turns(t0 + Duration::from_millis(500));
        assert!(((quarter - a).rem_euclid(1.0) - 0.25).abs() < 1e-3);
        assert!((full - a).abs() < 1e-3);
    }

    #[test]
    fn state_fade_interpolates_material_state_smoothly() {
        let t0 = Instant::now();
        let rest = StateFade::rest(0.0);
        let mid_target = rest.toward(1.0, t0, true);
        let (_, moving) = mid_target.at(t0);
        assert!(moving);
        let (mid, _) = mid_target.at(t0 + Duration::from_millis(duration_ms::NORMAL / 2));
        assert!(mid > 0.0 && mid < 1.0, "mid {mid}");
        assert_eq!(
            mid_target.at(t0 + Duration::from_millis(duration_ms::NORMAL)),
            (1.0, false)
        );
        assert_eq!(rest.toward(1.0, t0, false).at(t0), (1.0, false));
    }

    #[test]
    fn fade_runs_from_start_to_target_over_normal() {
        let t0 = Instant::now();
        let f = Fade {
            from: 0x000000ff,
            to: 0xffffffff,
            start: Some(t0),
            state: 0,
        };
        assert_eq!(f.at(t0), (0x000000ff, true));
        let (mid, moving) = f.at(t0 + Duration::from_millis(duration_ms::NORMAL / 2));
        assert!(moving && mid != 0x000000ff && mid != 0xffffffff);
        assert_eq!(
            f.at(t0 + Duration::from_millis(duration_ms::NORMAL)),
            (0xffffffff, false)
        );
    }

    #[test]
    fn fade_blends_alpha_for_transparent_rest() {
        // Ghost: 静止色は透明。ホバーへの遷移途中の背景は半透明であるべき。
        let mid = mix(0x80808000, 0x808080ff, 0.5);
        assert_eq!(mid & 0xff, 0x80, "{mid:08x}");
    }

    #[test]
    fn mix_keeps_out_of_range_progress_at_the_ends() {
        let (a, b) = (0x204060ff, 0xc0a08040);
        assert_eq!(mix(a, b, -0.5), mix(a, b, 0.0));
        assert_eq!(mix(a, b, 1.5), mix(a, b, 1.0));
        assert_eq!(mix(a, b, f32::INFINITY), mix(a, b, 1.0));
        assert_eq!(mix(a, b, f32::NAN), mix(a, b, 0.0));
    }

    #[test]
    fn ink_to_show_holds_previous_until_target_is_readable() {
        let ink = |c: u32| -> Hsla { rgba(c).into() };
        let (dark, white) = (ink(0x111111ff), ink(0xffffffff));
        let light_bg = rgba(0xf0f0f0ff);
        // 明るい背景に白は読めないため、暗い表示中の色を保つ（Default / Primary の遷移中）。
        assert_eq!(ink_to_show(white, dark, light_bg, false, false), dark);
        // 背景が半透明なら背後が分からないため判定せず、指定色を表示する。
        assert_eq!(
            ink_to_show(white, dark, rgba(0xf0f0f020), false, false),
            white
        );
        // Ghost は不透明な背景でも判定しない。背後の画像が変わっても古い暗い前景色が残らない。
        assert_eq!(ink_to_show(white, dark, light_bg, false, true), white);
        // 遷移が終わったら、コントラストによらず指定色を表示する。
        assert_eq!(ink_to_show(white, dark, light_bg, true, false), white);
        // 遷移先が今の背景でも読めるなら、遷移の途中でも切り替える。
        assert_eq!(ink_to_show(dark, white, light_bg, false, false), dark);
        // 指定色が表示中の色と変わらない場合はその色のまま。
        assert_eq!(ink_to_show(dark, dark, light_bg, false, false), dark);
    }

    #[test]
    fn ripple_grows_fades_and_ends() {
        let slow = duration_ms::SLOW as f32;
        let (r0, a0) = ripple_frame(0.0, 100.0).unwrap();
        let (r1, a1) = ripple_frame(slow / 2.0, 100.0).unwrap();
        assert!(r0 == 0.0 && r1 > 50.0 && r1 < 100.0, "{r1}");
        assert!(a0 as f32 == RIPPLE_ALPHA && a1 < a0 && a1 > 0);
        assert_eq!(ripple_frame(slow, 100.0), None);
    }

    #[test]
    fn corner_cuts_follow_the_radius() {
        // 辺に近い行ほど深く削れ、半径に達すると削れない。
        assert!(corner_inset(10.0, 0.5) > corner_inset(10.0, 5.0));
        assert_eq!(corner_inset(10.0, 10.0), 0.0);
        assert_eq!(corner_inset(0.0, 0.5), 0.0);
        // 円の方程式に従う（半径10、辺から5の行は `10 - sqrt(75)`）。
        assert!((corner_inset(10.0, 5.0) - (10.0 - 75f32.sqrt())).abs() < 1e-5);
        // 過大な角丸（カプセル形）は高さの半分にクランプされる。
        assert_eq!(
            clamp_corners([9999.0, 4.0, -1.0, 0.0], 100.0, 40.0),
            [20.0, 4.0, 0.0, 0.0]
        );
    }

    #[test]
    fn settled_fade_stays_put() {
        let f = Fade {
            from: 1,
            to: 0x3060c0ff,
            start: None,
            state: 0,
        };
        assert_eq!(f.at(Instant::now()), (0x3060c0ff, false));
    }

    #[test]
    fn a_fade_follows_the_theme_but_restarts_on_a_new_state() {
        let t0 = Instant::now();
        let (a, b, c) = (0x101010ff, 0x202020ff, 0x808080ff);
        let rest = Fade::rest(a, 0);
        // テーマの補間で色が動く間は、遅れずに同じ色を表示する。
        let followed = rest.toward(0, b, t0, true, true);
        assert_eq!(followed.at(t0), (b, false));
        // 切り替え中でも、ホバーは今の色から遷移し、途中で目標が動いても始めからやり直さない。
        let hover = followed.toward(1, c, t0, true, true);
        assert_eq!(hover.at(t0), (b, true));
        let later = t0 + Duration::from_millis(duration_ms::NORMAL);
        assert_eq!(hover.toward(1, a, later, true, true).at(later), (a, false));
        // 切り替え中でなければ、同じ状態の色の変化（選択など）も遷移する。
        assert_eq!(rest.toward(0, b, t0, true, false).at(t0), (a, true));
        assert_eq!(rest.toward(1, b, t0, false, false).at(t0), (b, false));
    }
}
