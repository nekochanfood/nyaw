//! キー1つのキーラベルを描く。置き方は [`legend::decorate`] が決め、ここはそのとおりに描画する。
use super::{
    ime::Sign,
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

/// キーの刻印（`width`×`height` のキー、縮尺 `k`、入力モードなど `sign`）。[`legend::decorate`] の計画のとおりに置き、字の入れ替えは
/// [`swap`] で動かす（置き方は ui の AGENT.md の「キートップの刻印」）。
#[allow(clippy::too_many_arguments)]
pub(super) fn key_legend(
    keyboard: &Keyboard,
    key: &Keycap,
    sign: Option<Sign>,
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
    let marks = legend::decorate(keyboard, key, sign, width, height, k, &mut measure);
    // 点けているキーは色を反転するので、刻印はキーの色で描く。
    let toggled = is_toggled(keyboard, key.code);
    let original = *theme;
    let inverted;
    let theme = if toggled {
        inverted = Theme {
            neutral_text: theme.key,
            neutral_text_low: theme.key,
            ..*theme
        };
        &inverted
    } else {
        theme
    };
    let mut content = div().absolute().inset_0();
    for placed in &marks {
        match &placed.mark {
            Mark::Icon { icon, on } => {
                let selector = format!("legend-{name}-{}", keyboard.label(key.code));
                content = content.child(icon_mark(placed, *icon, *on, selector, name, theme));
            }
            Mark::Lock => {
                let selector = format!("lock-{name}");
                let lock = design::icon(&design::icons::LOCK_SIMPLE)
                    .weight(design::Weight::Fill)
                    .size(px(placed.width))
                    .color(rgba(theme.neutral_text));
                content = content.child(
                    div()
                        .debug_selector(move || selector)
                        .absolute()
                        .left(px(placed.left))
                        .top(px(placed.top))
                        .child(lock),
                );
            }
            // 字はまとめて、入れ替えの動きを通して描く。
            Mark::Text { .. } => {}
            Mark::Dot { lit } => {
                // 消灯中の点は、通常はキーボードの背景色、反転したキーでは薄いキーラベルの色。
                let (background, off) = if toggled {
                    let background = toggled_color(&original);
                    (
                        background,
                        over(theme.neutral_text & 0xffff_ff00 | 0x40, background),
                    )
                } else {
                    (toggled_color(theme), theme.key_deck)
                };
                content = content.child(dot_mark(placed, *lit, name, background, off, theme));
            }
        }
    }
    let to = swap::inks(&marks);
    let mut slot = motion.swaps.remove(name);
    // 伏せる欄では、全角/半角のキーに南京錠だけを出す。前の入力モードの字を、消える動きで南京錠と並べない（ほかのキーの
    // 入れ替えの動きは残す）。
    if matches!(sign, Some(Sign::Secret))
        && keyboard.icon(key.code) == Some(KeyIcon::ZenkakuHankaku)
    {
        slot = None;
    }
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
    // テストが描画した太さを確認できるよう、名前は描画する太さから付ける。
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
fn dot_mark(
    placed: &Placed,
    lit: bool,
    name: &str,
    background: u32,
    off: u32,
    theme: &Theme,
) -> gpui::Div {
    let (selector, color) = if lit {
        (
            format!("latch-{name}"),
            latch_dot_color(theme, background, off),
        )
    } else {
        (format!("latch-off-{name}"), off)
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

/// 文字1つを `color` で描画する。移動の機能の矢印はキャレットのアイコン（主字は太線、補助の字は細線で薄く）。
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

/// 不透明な `background` の上に `color`（アルファ付き）を重ねた色。
fn over(color: u32, background: u32) -> u32 {
    let alpha = (color & 0xff) as f32 / 255.0;
    let channel = |shift: u32| {
        let (c, b) = ((color >> shift) & 0xff, (background >> shift) & 0xff);
        (c as f32 * alpha + b as f32 * (1.0 - alpha)).round() as u32
    };
    channel(24) << 24 | channel(16) << 16 | channel(8) << 8 | 0xff
}

/// 消灯中の点と判別できる、点灯中の点の色とのコントラストの下限。
const DOT_LIT_VS_OFF: f32 = 1.5;

/// 固定の点の色。点は押下中の色のキーに載るため、その色と 3:1（WCAG の図形のコントラスト）以上の差がある色を選ぶ。
/// 単押し（押下中の色で点は消灯）と判別できるよう、実際に描く消灯中の点の色（`off`。通常はキーボードの背景色、
/// 反転したキーでは薄いキーラベルの色を塗りに重ねた色）とも差のある色にする。
/// アクセントの塗りの色、アクセントの字の色、キーの字の色の順に試す（パーソナルカラーを無彩色にした場合などは、
/// キーの字の色になる）。どれも判別しにくいとき（テーマを切り替えている途中など）は、押下中の色との差が大きいほうの
/// 白か黒から灰色を順に試し（17刻みで試してから、間の灰色も1刻みで試す）、両方の差がある色にする。
/// それも無ければ、その白か黒にする。
fn latch_dot_color(theme: &Theme, background: u32, off: u32) -> u32 {
    let visible = |color: u32| {
        design::contrast(color, background) >= 3.0 && design::contrast(color, off) >= DOT_LIT_VS_OFF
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

/// Shift・Ctrl・Caps Lock などを点けている（固定・オン）間か。
pub(super) fn is_toggled(keyboard: &Keyboard, code: u16) -> bool {
    keyboard.is_on(code) || keyboard.latch(code) != kernel::subsystems::keyboard::Latch::Off
}

/// 点けている間のキーの塗り。ひと目で分かるように、刻印の色と反転する。
pub(super) fn toggled_color(theme: &Theme) -> u32 {
    theme.neutral_text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latch_dot_stays_visible_on_the_pressed_key_whatever_the_accent() {
        for mode in [design::Mode::Light, design::Mode::Dark] {
            // 既定のアクセントでは、点はアクセントの色のまま、押下中のキーと判別できる。
            let theme = Theme::of(mode);
            let dot = latch_dot_color(&theme, theme.key_active, theme.key_deck);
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
                latch_dot_color(&grey, grey.key_active, grey.key_deck),
                grey.neutral_text,
                "{mode:?}"
            );
            assert!(
                design::contrast(grey.neutral_text, grey.key_active) >= 3.0,
                "{mode:?}"
            );
            // どの色も判別しにくい（テーマを切り替えている途中など）ときも、白か黒で 3:1 以上を保つ。
            let fading = Theme {
                neutral_text: theme.key_active,
                ..grey
            };
            let dot = latch_dot_color(&fading, fading.key_active, fading.key_deck);
            assert!(dot == 0xffff_ffff || dot == 0x0000_00ff, "{mode:?}");
            assert!(design::contrast(dot, fading.key_active) >= 3.0, "{mode:?}");
            // 消灯中の点と同じ色のアクセント（プラグインのテーマ）では、点灯中の点を次の候補の色にする。
            let deck = Theme {
                accent_solid: theme.key_deck,
                ..theme
            };
            let dot = latch_dot_color(&deck, deck.key_active, deck.key_deck);
            assert_ne!(dot, deck.key_deck, "{mode:?}");
            assert!(
                design::contrast(dot, deck.key_deck) >= DOT_LIT_VS_OFF,
                "{mode:?}"
            );
            assert!(design::contrast(dot, deck.key_active) >= 3.0, "{mode:?}");
        }
        // どの候補も消灯中の点と判別しにくく、白でも消灯中の点と同じ色になるときは、両方と差のある灰色にする。
        let theme = Theme::of(design::Mode::Light);
        let pale = Theme {
            key_active: 0x2020_20ff,
            key_deck: 0xffff_ffff,
            accent_solid: 0xeeee_eeff,
            accent_text: 0xeeee_eeff,
            neutral_text: 0xeeee_eeff,
            ..theme
        };
        let dot = latch_dot_color(&pale, pale.key_active, pale.key_deck);
        assert!(design::contrast(dot, pale.key_active) >= 3.0, "{dot:08x}");
        assert!(
            design::contrast(dot, pale.key_deck) >= DOT_LIT_VS_OFF,
            "{dot:08x}"
        );
        // 両方と差のある灰色が17刻みの間にしか無いときも、その灰色にする（`#959595` の押下色と `#292929` の背景では
        // `#454545`〜`#494949` だけが通る）。
        let narrow = Theme {
            key_active: 0x9595_95ff,
            key_deck: 0x2929_29ff,
            accent_solid: 0x2929_29ff,
            accent_text: 0x2929_29ff,
            neutral_text: 0x2929_29ff,
            ..theme
        };
        let dot = latch_dot_color(&narrow, narrow.key_active, narrow.key_deck);
        assert!(design::contrast(dot, narrow.key_active) >= 3.0, "{dot:08x}");
        assert!(
            design::contrast(dot, narrow.key_deck) >= DOT_LIT_VS_OFF,
            "{dot:08x}"
        );
    }

    #[test]
    fn the_latch_dot_stays_visible_on_every_toggled_key() {
        // 無彩色の暗いアクセント（ライトテーマで点灯色が消灯中の点に近くなる）も含めて、反転したキーの点を確認する。
        let accents = [
            design::Accent::DEFAULT,
            design::Accent::new(0.542, 0.0, 0.0),
        ];
        for mode in [design::Mode::Light, design::Mode::Dark] {
            for accent in accents {
                let theme = Theme::with(mode, accent);
                let background = toggled_color(&theme);
                let inverted = Theme {
                    neutral_text: theme.key,
                    neutral_text_low: theme.key,
                    ..theme
                };
                let off = over(inverted.neutral_text & 0xffff_ff00 | 0x40, background);
                let dot = latch_dot_color(&inverted, background, off);
                assert!(
                    design::contrast(dot, background) >= 3.0,
                    "{mode:?} {accent:?}: {dot:08x}"
                );
                assert!(
                    design::contrast(dot, off) >= DOT_LIT_VS_OFF,
                    "{mode:?} {accent:?}: {dot:08x} vs {off:08x}"
                );
            }
        }
    }
}
