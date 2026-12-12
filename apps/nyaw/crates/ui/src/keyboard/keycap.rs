//! キー 1 つの刻印を描く。置き方は [`legend::decorate`] が決め、ここはそのとおりに描く。
use super::{
    legend::{self, Mark, Placed},
    swap,
};
use design::Theme;
use gpui::{Window, div, prelude::*, px, rgba};
use kernel::subsystems::keyboard::{KeyIcon, Keyboard, Keycap};
use std::collections::HashMap;

/// 刻印の字の入れ替えの動き（[`swap::Swap`]）に要るもの。
pub(super) struct Swaps<'a> {
    pub swaps: &'a mut HashMap<String, swap::Swap>,
    pub now: std::time::Instant,
    pub animated: bool,
    /// 動いている途中のキーがあるか（次のフレームも描く）。
    pub moving: bool,
}

/// キーの刻印（`width`×`height` のキー、縮尺 `k`）。[`legend::decorate`] の計画のとおりに置き、字の入れ替えは
/// [`swap`] で動かす（置き方は ui の AGENT.md の「キートップの刻印」）。
#[allow(clippy::too_many_arguments)]
pub(super) fn key_legend(
    keyboard: &Keyboard,
    key: &Keycap,
    width: f32,
    height: f32,
    k: f32,
    theme: &Theme,
    window: &Window,
    motion: &mut Swaps,
) -> gpui::AnyElement {
    let name = &key.name;
    // キーの字は描画と同じく全域の文字の拡大・太字に従わないため、測るときも外す。
    let mut measure = |text: &str, size: f32, bold: bool| {
        let weight = if bold {
            gpui::FontWeight::BOLD
        } else {
            gpui::FontWeight::NORMAL
        };
        f32::from(gpui::with_text_exact(true, || {
            design::font::width(text.to_string(), size, weight, window)
        }))
    };
    let marks = legend::decorate(keyboard, key, width, height, k, &mut measure);
    let mut content = div().absolute().inset_0();
    for placed in &marks {
        match &placed.mark {
            Mark::Icon { icon, on } => {
                let selector = format!("legend-{name}-{}", keyboard.label(key.code));
                content = content.child(icon_mark(placed, *icon, *on, selector, name, theme));
            }
            // 字はまとめて、入れ替えの動きを通して描く。
            Mark::Text { .. } => {}
            Mark::Dot { lit } => {
                let background = toggled_color(theme, keyboard.is_character(key.code));
                content = content.child(dot_mark(placed, *lit, name, background, theme));
            }
        }
    }
    let to = swap::inks(&marks);
    let mut slot = motion.swaps.remove(name);
    let (inks, moving) = swap::Swap::show(
        &mut slot,
        to,
        (width, height, k),
        motion.now,
        motion.animated,
    );
    motion.moving |= moving;
    if let Some(slot) = slot {
        motion.swaps.insert(name.clone(), slot);
    }
    content
        .children(inks.into_iter().map(|ink| {
            let color = ink.color(theme.neutral_text, theme.neutral_text_low);
            ink_mark(ink, color, name)
        }))
        .into_any_element()
}

/// 刻印のアイコン（[`KeyIcon`]）の図柄。
fn icon_glyph(icon: KeyIcon) -> &'static design::Icon {
    match icon {
        KeyIcon::Tab => &design::icons::ARROW_LINE_RIGHT,
        KeyIcon::CapsLock => &design::icons::ARROW_FAT_LINES_UP,
        KeyIcon::Shift => &design::icons::ARROW_FAT_UP,
        KeyIcon::Backspace => &design::icons::BACKSPACE,
        KeyIcon::Enter => &design::icons::ARROW_ELBOW_DOWN_LEFT,
        KeyIcon::Menu => &design::icons::LIST,
        KeyIcon::ZenkakuHankaku => &design::icons::TRANSLATE,
    }
}

/// 名前の代わりのアイコン。効いている間（`on`）は塗りにして濃くする。
fn icon_mark(
    placed: &Placed,
    icon: KeyIcon,
    on: bool,
    selector: String,
    name: &str,
    theme: &Theme,
) -> gpui::Div {
    let (weight, color) = if on {
        (design::Weight::Fill, theme.neutral_text)
    } else {
        (design::Weight::Regular, theme.neutral_text_low)
    };
    // テストが描いた太さを確かめられるよう、名前は描く太さから付ける。
    let state = format!(
        "icon-{name}-{}",
        if weight == design::Weight::Fill {
            "fill"
        } else {
            "regular"
        }
    );
    div()
        .debug_selector(move || selector)
        .absolute()
        .left(px(placed.left))
        .top(px(placed.top))
        .child(
            div().debug_selector(move || state).child(
                design::icon(icon_glyph(icon))
                    .weight(weight)
                    .size(px(placed.width))
                    .color(rgba(color)),
            ),
        )
}

/// 固定を示す点。点のあるキーでは消灯中もキーより暗い点を出し、点く場所を示す。点灯中の点は、点いている間のキーの
/// 塗り（`background`）に載る。
fn dot_mark(placed: &Placed, lit: bool, name: &str, background: u32, theme: &Theme) -> gpui::Div {
    let (selector, color) = if lit {
        (format!("latch-{name}"), latch_dot_color(theme, background))
    } else {
        (format!("latch-off-{name}"), theme.key_deck)
    };
    div()
        .debug_selector(move || selector)
        .absolute()
        .left(px(placed.left))
        .top(px(placed.top))
        .size(px(placed.width))
        .rounded(px(placed.width / 2.))
        .bg(rgba(color))
}

/// 字 1 つを `color` で描く。移動の機能の矢印はキャレットのアイコン（主字は太線、補助の字は細線で薄く）。
fn ink_mark(ink: swap::Ink, color: u32, name: &str) -> gpui::AnyElement {
    let selector = format!("{}-{name}-{}", ink.role.selector(), ink.text);
    let place = div()
        .debug_selector(move || selector)
        .absolute()
        .left(px(ink.left))
        .top(px(ink.top));
    if let Some(icon) = legend::caret(&ink.text).filter(|_| ink.caret) {
        let weight = if ink.bold() {
            design::Weight::Bold
        } else {
            design::Weight::Regular
        };
        return place
            .size(px(ink.size))
            .child(
                design::icon(icon)
                    .weight(weight)
                    .size(px(ink.size))
                    .color(rgba(color)),
            )
            .into_any_element();
    }
    place
        .whitespace_nowrap()
        .text_size(px(ink.size))
        .line_height(px(ink.size))
        .font_weight(gpui::FontWeight(ink.weight))
        .text_color(rgba(color))
        .child(ink.text)
        .into_any_element()
}

/// 消灯中の点（キーボードの地の色）と見分けられる、点灯中の点の色とのコントラストの下限。
const DOT_LIT_VS_OFF: f32 = 1.5;

/// 固定の点の色。点は押下中の色のキーに載るため、その色と 3:1（WCAG の図形のコントラスト）以上の差がある色を選ぶ。
/// 単押し（押下中の色で点は消灯）と見分けられるよう、消灯中の点の色（キーボードの地の色）とも差のある色にする。
/// アクセントの塗りの色、アクセントの字の色、キーの字の色の順に試す（パーソナルカラーを無彩色にした場合などは、
/// キーの字の色になる）。どれも見分けにくいとき（テーマを切り替えている途中など）は、押下中の色との差が大きいほうの
/// 白か黒から灰色を順に試し（17 刻みで試してから、間の灰色も 1 刻みで試す）、両方の差がある色にする。
/// それも無ければ、その白か黒にする。
fn latch_dot_color(theme: &Theme, background: u32) -> u32 {
    let visible = |color: u32| {
        design::contrast(color, background) >= 3.0
            && design::contrast(color, theme.key_deck) >= DOT_LIT_VS_OFF
    };
    [theme.accent_solid, theme.accent_text, theme.neutral_text]
        .into_iter()
        .find(|&color| visible(color))
        .unwrap_or_else(|| {
            let (white, black) = (0xffff_ffff, 0x0000_00ff);
            let from_white =
                design::contrast(white, background) >= design::contrast(black, background);
            let grey = |level: u32| level << 24 | level << 16 | level << 8 | 0xff;
            let level = |step: u32| if from_white { 255 - step } else { step };
            (0..=15)
                .map(|step| step * 17)
                .chain(0..=255)
                .map(|step| grey(level(step)))
                .find(|&color| visible(color))
                .unwrap_or(if from_white { white } else { black })
        })
}

/// 押下中の色へ混ぜるパーソナルカラーの色味の割合の候補（大きい順）。
const TINTS: [f32; 8] = [0.4, 0.35, 0.3, 0.25, 0.2, 0.15, 0.1, 0.05];

/// Shift・Super などを点けている（固定・オン）間のキーの塗り。押下中の色（字を入れるキー `character` 以外は一段暗い
/// 色）に、明るさを変えずにパーソナルカラーの色味を混ぜ（[`design::components::tint`]）、単押しと見分けやすくする。
/// 色域に収める分だけ明るさがずれるため、混ぜる前の色に対する点（[`latch_dot_color`]）が 3:1、字が 7:1・補助の字が
/// 4.5:1 を保つ割合のうち、いちばん大きいものにする。
pub(super) fn toggled_color(theme: &Theme, character: bool) -> u32 {
    let base = if character {
        theme.key_active
    } else {
        theme.key_mod_active
    };
    let dot = latch_dot_color(theme, base);
    TINTS
        .into_iter()
        .map(|t| design::components::tint(base, theme.accent_solid, t))
        .find(|&color| {
            design::contrast(dot, color) >= 3.0
                && design::contrast(theme.neutral_text, color) >= 7.0
                && design::contrast(theme.neutral_text_low, color) >= 4.5
        })
        .unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latch_dot_stays_visible_on_the_pressed_key_whatever_the_accent() {
        for mode in [design::Mode::Light, design::Mode::Dark] {
            // 既定のアクセントでは、点はアクセントの色のまま、押下中のキーと見分けられる。
            let theme = Theme::of(mode);
            let dot = latch_dot_color(&theme, theme.key_active);
            // 既定のテーマでは、消灯中の点との差を見なくても同じ色になる（既定の見た目は変わらない）。
            let pressed_only = [theme.accent_solid, theme.accent_text, theme.neutral_text]
                .into_iter()
                .find(|&color| design::contrast(color, theme.key_active) >= 3.0);
            assert_eq!(Some(dot), pressed_only, "{mode:?}");
            assert!(
                dot == theme.accent_solid || dot == theme.accent_text,
                "{mode:?}"
            );
            assert!(design::contrast(dot, theme.key_active) >= 3.0, "{mode:?}");
            // 押下中のキーと同じ色のアクセント（無彩色のパーソナルカラー）では、点をキーの字の色にする。
            let grey = Theme {
                accent_solid: theme.key_active,
                accent_text: theme.key_active,
                ..theme
            };
            assert_eq!(
                latch_dot_color(&grey, grey.key_active),
                grey.neutral_text,
                "{mode:?}"
            );
            assert!(
                design::contrast(grey.neutral_text, grey.key_active) >= 3.0,
                "{mode:?}"
            );
            // どの色も見分けにくい（テーマを切り替えている途中など）ときも、白か黒で 3:1 以上を保つ。
            let fading = Theme {
                neutral_text: theme.key_active,
                ..grey
            };
            let dot = latch_dot_color(&fading, fading.key_active);
            assert!(dot == 0xffff_ffff || dot == 0x0000_00ff, "{mode:?}");
            assert!(design::contrast(dot, fading.key_active) >= 3.0, "{mode:?}");
            // 消灯中の点と同じ色のアクセント（プラグインのテーマ）では、点灯中の点を次の候補の色にする。
            let deck = Theme {
                accent_solid: theme.key_deck,
                ..theme
            };
            let dot = latch_dot_color(&deck, deck.key_active);
            assert_ne!(dot, deck.key_deck, "{mode:?}");
            assert!(
                design::contrast(dot, deck.key_deck) >= DOT_LIT_VS_OFF,
                "{mode:?}"
            );
            assert!(design::contrast(dot, deck.key_active) >= 3.0, "{mode:?}");
        }
        // どの候補も消灯中の点と見分けにくく、白でも消灯中の点と同じ色になるときは、両方と差のある灰色にする。
        let theme = Theme::of(design::Mode::Light);
        let pale = Theme {
            key_active: 0x2020_20ff,
            key_deck: 0xffff_ffff,
            accent_solid: 0xeeee_eeff,
            accent_text: 0xeeee_eeff,
            neutral_text: 0xeeee_eeff,
            ..theme
        };
        let dot = latch_dot_color(&pale, pale.key_active);
        assert!(design::contrast(dot, pale.key_active) >= 3.0, "{dot:08x}");
        assert!(
            design::contrast(dot, pale.key_deck) >= DOT_LIT_VS_OFF,
            "{dot:08x}"
        );
        // 両方と差のある灰色が 17 刻みの間にしか無いときも、その灰色にする（`#959595` の押下色と `#292929` の地では
        // `#454545`〜`#494949` だけが通る）。
        let narrow = Theme {
            key_active: 0x9595_95ff,
            key_deck: 0x2929_29ff,
            accent_solid: 0x2929_29ff,
            accent_text: 0x2929_29ff,
            neutral_text: 0x2929_29ff,
            ..theme
        };
        let dot = latch_dot_color(&narrow, narrow.key_active);
        assert!(design::contrast(dot, narrow.key_active) >= 3.0, "{dot:08x}");
        assert!(
            design::contrast(dot, narrow.key_deck) >= DOT_LIT_VS_OFF,
            "{dot:08x}"
        );
    }

    #[test]
    fn toggled_keys_are_tinted_without_hiding_the_dot_or_the_legend() {
        for mode in [design::Mode::Light, design::Mode::Dark] {
            let theme = Theme::of(mode);
            for character in [true, false] {
                let base = if character {
                    theme.key_active
                } else {
                    theme.key_mod_active
                };
                let color = toggled_color(&theme, character);
                // 既定のアクセントでは色が混ざり、押下中（単押し）の色と見分けられる。
                assert_ne!(color, base, "{mode:?} {character}");
                let dot = latch_dot_color(&theme, color);
                assert!(design::contrast(dot, color) >= 3.0, "{mode:?} {character}");
                assert!(design::contrast(theme.neutral_text, color) >= 7.0);
                assert!(design::contrast(theme.neutral_text_low, color) >= 4.5);
            }
            // 押下中の色と同じ無彩色のアクセントでは、混ぜても色は変わらない。
            let grey = Theme {
                accent_solid: theme.key_active,
                accent_text: theme.key_active,
                ..theme
            };
            assert_eq!(toggled_color(&grey, true), grey.key_active, "{mode:?}");
        }
    }
}
