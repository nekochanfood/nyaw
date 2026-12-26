//! ウィザード: ユーザーに順番に操作させる画面。どこでも使えるよう、状態（[`Wizard`]）と見た目（[`wizard_welcome`] / [`wizard_step`]）を分ける。
//! 画面はコンテンツのみ（背景なし）。パネルの背景（[`wizard_panel`]。背景色）と `navigation`（右から入る遷移・スワイプバック）で包んで使う。
//! 見た目は全画面で揃える: 縁の余白は [`WIZARD_MARGIN`]、内容は上下中央寄せ、ボタンは下の帯（フッター。右が先へ進む操作、左がそのほか）。

use design_prelude::*;

mod design_prelude {
    pub use crate::components::{Button, Variant, content_button};
    pub use crate::{Icon, Theme, font_size, spacing};
    pub use gpui::{
        Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div, px, rgba,
    };
}

/// 画面の縁から内容・フッターまでの余白（全画面で共通）。
pub const WIZARD_MARGIN: f32 = spacing::XL;
/// 「step」画面の内容（見出しとコンテンツ）の最大幅。横長のパネルでは、この幅の列を左右中央に配置する（行が間延びしない）。
pub const WIZARD_CONTENT: f32 = 704.0;
// 見出し（アイコン・タイトル・説明）はダイアログと同じ部品（画面の種類で見た目を揃える）。
use crate::components::{
    BUTTON_HEIGHT, BUTTON_PADDING, HEADING_ICON, Reveal, heading, heading_revealing,
};
/// 「次へ」「戻る」のアイコンの大きさ。
const ARROW: f32 = font_size::LG;
/// 「次へ」「戻る」の最小の幅。文字が短くても、押しやすい幅を保つ。
const ARROW_BUTTON_MIN: f32 = BUTTON_HEIGHT * 2.5;

/// ウィザードの進み具合（0始まりの現在の手順と全体の数）。UI を持たないため単体でテストできる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wizard {
    step: usize,
    len: usize,
}

impl Wizard {
    /// `len` 個の手順（1以上）。
    pub fn new(len: usize) -> Self {
        Self {
            step: 0,
            len: len.max(1),
        }
    }
    pub fn step(&self) -> usize {
        self.step
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn is_first(&self) -> bool {
        self.step == 0
    }
    pub fn is_last(&self) -> bool {
        self.step + 1 == self.len
    }
    /// 次へ。最後なら動かず `false`（呼び出し側が完了として扱う）。
    // 手順を進める操作で、イテレータの `next` ではない。
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> bool {
        let ok = !self.is_last();
        if ok {
            self.step += 1;
        }
        ok
    }
    /// 前へ。最初なら動かず `false`。
    pub fn back(&mut self) -> bool {
        let ok = !self.is_first();
        if ok {
            self.step -= 1;
        }
        ok
    }
}

/// ウィザードのパネル: 背景（`background`。設定画面のコンテンツ側と同じ）のパネル。画面にはカードや一覧をそのまま並べられる。
/// 中の画面（[`navigation`](crate::components::navigation) の四角い背景）は、パネルの角丸でクリッピングする（しないと角丸を覆う）。
pub fn wizard_panel(theme: &Theme) -> Div {
    crate::components::panel(theme)
        .p(px(0.0))
        .overflow_hidden()
        .clip_rounded()
}

/// 「次へ」ボタン（文字 + 右の caret）。ポジティブな意味のボタンは青（`Variant::Primary` = accent）。完了・開始などにも使う。id は呼び出し側が決める。
pub fn wizard_next(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Button {
    arrow_button(
        theme,
        id,
        label,
        &crate::icons::CARET_RIGHT,
        true,
        Variant::Primary,
    )
}

/// 色の付かない「次へ」ボタン（[`wizard_next`] と同じ形で、背景上に置く無彩色）。先に試してほしい操作がまだのときなど、
/// 進めはするが進むことを勧めない場面に使う。
pub fn wizard_next_muted(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Button {
    arrow_button(
        theme,
        id,
        label,
        &crate::icons::CARET_RIGHT,
        true,
        Variant::OnBackground,
    )
}

/// 「戻る」ボタン（左の caret + 文字）。
pub fn wizard_back(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Button {
    arrow_button(
        theme,
        id,
        label,
        &crate::icons::CARET_LEFT,
        false,
        // 背景に直接置くので、背景用の色。
        Variant::OnBackground,
    )
}

fn arrow_button(
    theme: &Theme,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    glyph: &'static Icon,
    after: bool,
    variant: Variant,
) -> Button {
    let arrow = crate::icon(glyph)
        .weight(crate::Weight::Bold)
        .size(px(ARROW));
    // 文字の側は文字のボタンと同じ余白、矢印の側は少し詰める（矢印は自分の余白を持つ）。端は正円のカプセル。
    let (text, icon) = (px(BUTTON_PADDING), px(spacing::XL));
    let b = content_button(theme, id, variant)
        .min_w(px(ARROW_BUTTON_MIN))
        .circular_corners();
    if after {
        b.pl(text).pr(icon).child(label.into()).child(arrow)
    } else {
        b.pl(icon).pr(text).child(arrow).child(label.into())
    }
}

/// 説明（空なら出さない）。
fn text(description: SharedString) -> Option<SharedString> {
    (!description.is_empty()).then_some(description)
}

/// 画面の上に出すアイコン（アクセント色。大きさは全画面で共通）。ロゴなど別のものを出すときは `hero` に直接渡す。
pub fn wizard_icon(theme: &Theme, glyph: &'static Icon) -> impl IntoElement {
    crate::icon(glyph)
        .size(px(HEADING_ICON))
        .color(rgba(theme.accent_solid))
}

/// 下の帯（`{id}-footer`）: 右に先へ進む操作 `next`、左にそのほか（戻る・言語の選択など）`other`。無ければ左は空き。
fn footer(id: &str, other: Option<impl IntoElement>, next: Button) -> gpui::Stateful<Div> {
    div()
        .id(SharedString::from(format!("{id}-footer")))
        .w_full()
        .flex()
        .justify_between()
        .child(other.map_or_else(|| div().into_any_element(), IntoElement::into_any_element))
        .child(next)
}

/// 「welcome」画面（完了画面にも使える）: アイコン（やロゴ）・タイトル・説明を画面の上下左右中央に置き、ボタンは「step」と
/// 同じ下の帯（右に先へ進む `next`、左にそのほかの `other`）。タイトル・説明は、空なら出さない。
pub fn wizard_welcome(
    theme: &Theme,
    id: &str,
    hero: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    other: Option<impl IntoElement>,
    next: Button,
) -> Div {
    wizard_welcome_revealing(
        theme,
        id,
        hero,
        title,
        description,
        other,
        next,
        Reveal::SHOWN,
    )
}

/// [`wizard_welcome`] の、`hero` のほか（タイトル・説明・下の帯）を `reveal` の見え方にするもの。`hero` の演出の間は
/// ほかを隠し、あとから浮かび上がらせる画面に使う。
#[allow(clippy::too_many_arguments)]
pub fn wizard_welcome_revealing(
    theme: &Theme,
    id: &str,
    hero: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    other: Option<impl IntoElement>,
    next: Button,
    reveal: Reveal,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .p(px(WIZARD_MARGIN))
        // 上の空きと下の帯の枠が同じだけ伸びるので、内容は画面の上下中央に来る。
        .child(div().flex_1())
        .child(
            heading_revealing(
                theme,
                id,
                hero,
                title.into(),
                text(description.into()),
                reveal,
            )
            .items_center()
            .text_center(),
        )
        .child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .justify_end()
                .child(reveal.apply(footer(id, other, next))),
        )
}

/// 「step」画面: 内容（アイコン・タイトル・説明・`body` のフォームなど）を上下中央寄せ（幅は [`WIZARD_CONTENT`] まで）にし、下に左「戻る」・右「次へ」のフッター。
/// 最初の手順は `back` を `None` にする（フッターの左は空き）。
#[allow(clippy::too_many_arguments)]
pub fn wizard_step(
    theme: &Theme,
    id: &str,
    hero: impl IntoElement,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    body: impl IntoElement,
    back: Option<Button>,
    next: Button,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .p(px(WIZARD_MARGIN))
        .gap(px(spacing::XL))
        .child(
            div()
                .id(SharedString::from(format!("{id}-content")))
                .flex_1()
                .min_h_0()
                .w_full()
                .max_w(px(WIZARD_CONTENT))
                .self_center()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(spacing::XL))
                .child(heading(
                    theme,
                    id,
                    hero,
                    title.into(),
                    text(description.into()),
                ))
                .child(body),
        )
        .child(footer(id, back, next).flex_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_forward_and_back_within_bounds() {
        let mut w = Wizard::new(3);
        assert!(w.is_first() && !w.back());
        assert!(w.next() && w.next());
        assert!(w.is_last() && !w.next());
        assert_eq!(w.step(), 2);
        assert!(w.back() && w.step() == 1);
        assert_eq!(Wizard::new(0).len(), 1);
    }
}
