//! ブランド化されたテーマ: ウェブサイトの配色（Catppuccin。ライトは Latte、ダークは Frappé）を、アプリの役割の色に
//! 当てはめたもの。セットアップウィザードの最初の画面だけが使う。設定や [`Theme::current`] には関わらないので、
//! 使う画面が [`Theme::branded`] を引いて部品に渡し、通常のテーマとの間は [`Theme::blend`] でつなぐ。
//!
//! 値は `apps/web/src/styles.css` の `[data-brand]` の写し（役割の割り当ても同じ）。サイトの色を変えたら合わせる。tokens.json に
//! 置かないのは、アプリの 12 段のスケールではなく、コントラストの検査も受けないため。

use crate::{Mode, Theme, components::mix};

/// サイトで使う Catppuccin の色。
struct Palette {
    base: u32,
    surface0: u32,
    surface1: u32,
    surface2: u32,
    overlay0: u32,
    subtext0: u32,
    text: u32,
    lavender: u32,
}

const LATTE: Palette = Palette {
    base: 0xeff1f5ff,
    surface0: 0xccd0daff,
    surface1: 0xbcc0ccff,
    surface2: 0xacb0beff,
    overlay0: 0x9ca0b0ff,
    subtext0: 0x6c6f85ff,
    text: 0x4c4f69ff,
    lavender: 0x7287fdff,
};

const FRAPPE: Palette = Palette {
    base: 0x303446ff,
    surface0: 0x414559ff,
    surface1: 0x51576dff,
    surface2: 0x626880ff,
    overlay0: 0x737994ff,
    subtext0: 0xa5adceff,
    text: 0xc6d0f5ff,
    lavender: 0xbabbf1ff,
};

/// 不透明な色の、不透明度を `alpha`（0〜255）にする。
const fn alpha(color: u32, alpha: u8) -> u32 {
    color & !0xff | alpha as u32
}

impl Theme {
    /// `mode` のブランド化されたテーマ。サイトが使わない役割は、通常のテーマのままにする。
    pub const fn branded(mode: Mode) -> Theme {
        let p = match mode {
            Mode::Light => LATTE,
            Mode::Dark => FRAPPE,
        };
        Theme {
            // サイトの本文のカードの面。ポップアップの面も同じ色で、縁と影で分ける
            background: p.base,
            card: p.base,
            neutral_text: p.text,
            neutral_text_low: p.subtext0,
            neutral_border: p.overlay0,
            neutral_border_subtle: p.surface0,
            control: p.surface0,
            control_hover: p.surface0,
            control_active: p.surface1,
            control_on_background: p.surface0,
            control_on_background_hover: p.surface1,
            control_on_background_active: p.surface2,
            // サイトの塗りのボタン（`bg-neutral-text text-card hover:bg-neutral-text/85`）
            accent_solid: p.text,
            accent_solid_hover: alpha(p.text, 0xd9),
            accent_solid_active: alpha(p.text, 0xbf),
            on_accent: p.base,
            focus_ring: p.lavender,
            ..Theme::of(mode)
        }
    }

    /// このテーマから `to` へ、`t`（0〜1）だけ近づけた色（テーマの切り替えと同じく OKLab で混ぜる）。
    pub fn blend(self, to: Theme, t: f32) -> Theme {
        // 端は混ぜずに返す（色空間の往復で値がずれないように）
        if t <= 0.0 {
            self
        } else if t >= 1.0 {
            to
        } else {
            self.zip(to, |a, b| mix(a, b, t))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branded_uses_the_site_colors_per_mode() {
        let (light, dark) = (Theme::branded(Mode::Light), Theme::branded(Mode::Dark));
        assert_eq!(
            (light.background, light.neutral_text),
            (LATTE.base, LATTE.text)
        );
        assert_eq!(
            (dark.background, dark.neutral_text),
            (FRAPPE.base, FRAPPE.text)
        );
        assert_eq!(light.danger_solid, Theme::LIGHT.danger_solid);
    }

    #[test]
    fn blend_goes_from_one_theme_to_the_other() {
        let (from, to) = (Theme::branded(Mode::Dark), Theme::DARK);
        assert_eq!(from.blend(to, 0.0), from);
        assert_eq!(from.blend(to, 1.0), to);
        let mid = from.blend(to, 0.5).background;
        assert_ne!(mid, from.background);
        assert_ne!(mid, to.background);
    }
}
