//! 選べるテーマ（[`Scheme`]。組み込みとプラグインのもの）と、役割の色の上書き（[`Theme::with_roles`]）。
//! プラグインのテーマの色は検査しない（組み込みのテーマのコントラストの規則は当てない）。

use crate::{Accent, Mode, Theme};

/// 2色の WCAG コントラスト比（1〜21。不透明度は見ない）。
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// 0xRRGGBBAA の相対輝度。
fn luminance(c: u32) -> f32 {
    let channel = |shift: u32| {
        let v = ((c >> shift) & 0xff) as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8)
}

impl Theme {
    /// 役割 `roles`（名前と色）を上書きしたテーマ。知らない名前があれば、その名前を返す。
    pub fn with_roles<'a>(
        mut self,
        roles: impl IntoIterator<Item = (&'a str, u32)>,
    ) -> Result<Theme, String> {
        for (name, color) in roles {
            *self
                .role_mut(name)
                .ok_or_else(|| format!("unknown color role {name:?}"))? = color;
        }
        Ok(self)
    }

    /// このテーマと反対の明るさの組み込みのテーマ（地が文字より明るければダーク）。
    pub fn opposite(&self) -> Theme {
        if luminance(self.background) > luminance(self.neutral_text) {
            Theme::DARK
        } else {
            Theme::LIGHT
        }
    }
}

/// 選べるテーマ1つ。GPUI のグローバルに置いたものが現在のテーマになる（未設定時はダーク）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub colors: Theme,
    /// 明暗。ロゴなど、明るい背景と暗い背景で画像を切り替える要素が使う。
    pub mode: Mode,
    /// パーソナルカラーを使うか。使わないテーマでは、選んだ色を当てない。
    pub personal_color: bool,
}

impl Scheme {
    pub const DARK: Scheme = Scheme::built_in(Theme::DARK, Mode::Dark);
    pub const LIGHT: Scheme = Scheme::built_in(Theme::LIGHT, Mode::Light);
    pub const MIDNIGHT: Scheme = Scheme::built_in(Theme::MIDNIGHT, Mode::Dark);

    const fn built_in(colors: Theme, mode: Mode) -> Scheme {
        Scheme {
            colors,
            mode,
            personal_color: true,
        }
    }

    /// 明暗が `mode` の組み込みのテーマ（ダークかライト）。
    pub const fn of(mode: Mode) -> Scheme {
        match mode {
            Mode::Dark => Scheme::DARK,
            Mode::Light => Scheme::LIGHT,
        }
    }

    /// 塗りを `accent` にした色。パーソナルカラーを使わないテーマなら、そのままの色。
    pub fn with(&self, accent: Accent) -> Theme {
        let mut theme = if self.personal_color {
            self.colors.accented(self.mode, accent)
        } else {
            self.colors
        };
        let s = &mut theme.surfaces;
        for surface in [
            &mut s.panel,
            &mut s.card,
            &mut s.sidebar,
            &mut s.sidebar_divider,
            &mut s.row,
            &mut s.heading,
            &mut s.button,
            &mut s.icon,
            &mut s.dialog,
            &mut s.deck,
            &mut s.key,
            &mut s.field,
            &mut s.search,
            &mut s.secondary,
            &mut s.tooltip,
            &mut s.track,
            &mut s.knob,
        ] {
            if surface.material.is_some() {
                surface.accent = theme.accent_solid;
            }
        }
        theme
    }
}

impl Default for Scheme {
    fn default() -> Self {
        Scheme::DARK
    }
}

#[cfg(feature = "gpui")]
impl gpui::Global for Scheme {}

#[cfg(feature = "gpui")]
impl Scheme {
    /// 今のテーマ。
    pub fn current(cx: &gpui::App) -> Scheme {
        cx.try_global::<Scheme>().copied().unwrap_or_default()
    }

    /// 今のテーマにする。[`crate::Motion`] があれば、どの役割の色も今の色から [`crate::duration_ms::SLOW`] かけて移る。
    pub fn set(self, cx: &mut gpui::App) {
        if Scheme::current(cx) == self {
            return;
        }
        Theme::begin_fade(cx);
        cx.set_global(self);
        // アニメーション無効時（遷移が始まらない）も、描画後に変更されたことがあるため即座に再描画する。
        cx.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_the_wcag_ratio() {
        assert!((contrast(0x000000ff, 0xffffffff) - 21.0).abs() < 0.01);
        assert!((contrast(0x777777ff, 0x777777ff) - 1.0).abs() < 1e-6);
        assert_eq!(
            contrast(0x123456ff, 0xabcdefff),
            contrast(0xabcdefff, 0x123456ff)
        );
    }

    /// パーソナルカラーの押下色は、そのテーマのスクロールバーのつまみ（`track`）と区別できる（組み込みの `track` では
    /// なく、プラグインのテーマの `track` で調べる）。
    #[test]
    fn the_pressed_accent_stands_apart_from_the_themes_track() {
        let theme = Theme::DARK.with_roles([("track", 0x828282ff)]).unwrap();
        let t = theme.accented(Mode::Dark, crate::Accent::new(0.8, 0.0, 0.0));
        assert!(contrast(t.accent_solid_active, t.track) >= 1.05);
    }

    /// 暗い `track` に合わせて押下色をずらしても、上の文字は3状態すべてで読める（ずらしてから文字色を選ぶ）。
    #[test]
    fn the_pressed_accent_is_moved_before_the_text_color_is_chosen() {
        for track in [0x202020ff, 0x303030ff, 0x404040ff, 0x505050ff, 0x606060ff] {
            let theme = Theme::DARK.with_roles([("track", track)]).unwrap();
            for lightness in [0.45, 0.55, 0.65, 0.75] {
                let t = theme.accented(Mode::Dark, crate::Accent::new(lightness, 0.1, 250.0));
                for state in [t.accent_solid, t.accent_solid_hover, t.accent_solid_active] {
                    assert!(
                        contrast(t.on_accent, state) >= 3.0,
                        "{track:08x} {lightness} {state:08x}"
                    );
                }
                assert!(contrast(t.accent_solid_active, t.track) >= 1.05);
            }
        }
    }

    /// プラグインのテーマの塗りがホバーで明るくなるものでも、パーソナルカラーを当てた後の3状態すべてで、上の文字が
    /// 読める（3:1）。
    #[test]
    fn the_accent_text_stays_readable_on_every_state() {
        let bright_hover = [
            ("accent-solid", 0x808080ff),
            ("accent-solid-hover", 0x939393ff),
        ];
        let theme = Theme::DARK.with_roles(bright_hover).unwrap();
        let t = theme.accented(Mode::Dark, crate::Accent::new(0.65, 0.0, 0.0));
        for state in [t.accent_solid, t.accent_solid_hover, t.accent_solid_active] {
            assert!(contrast(t.on_accent, state) >= 3.0, "{state:08x}");
        }
    }

    #[test]
    fn the_opposite_is_judged_by_brightness() {
        assert_eq!(Theme::LIGHT.opposite(), Theme::DARK);
        assert_eq!(Theme::MIDNIGHT.opposite(), Theme::LIGHT);
        let paper = Theme::LIGHT.with_roles([("background", 0xfaf4edff)]);
        assert_eq!(paper.unwrap().opposite(), Theme::DARK);
    }

    #[test]
    fn roles_are_overridden_by_name() {
        let t = Theme::DARK.with_roles([("card", 0x102030ff)]).unwrap();
        assert_eq!(t.card, 0x102030ff);
        assert_eq!(
            Theme::DARK.with_roles([("nope", 0)]).unwrap_err(),
            "unknown color role \"nope\""
        );
    }
}
