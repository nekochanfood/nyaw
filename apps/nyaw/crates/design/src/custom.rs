//! プラグインのテーマ: 役割の色の上書き（[`Theme::with_roles`]）、実行時のコントラストの検査（[`Theme::check`]。tokens.json
//! の規則をビルド時と同じく当てる）、今のテーマとして使う（[`Theme::set_custom`]）。

use crate::{CONTRAST_RULES, Mode, Theme};

/// 2 色の WCAG のコントラスト比（1〜21。不透明度は見ない）。ビルド時の検査（palette の `relative_contrast`）と同じ式。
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

    /// tokens.json のコントラストの規則を、`mode` の下限で当てる。満たさない規則があれば、すべてを並べて返す。
    pub fn check(mut self, mode: Mode) -> Result<(), String> {
        let at = usize::from(mode == Mode::Light);
        let mut failures = Vec::new();
        for &(fg, bg, min) in CONTRAST_RULES {
            let (Some(f), Some(b)) = (self.role_mut(fg).copied(), self.role_mut(bg).copied())
            else {
                continue;
            };
            let got = contrast(f, b);
            if got < min[at] {
                failures.push(format!("{fg} on {bg}: contrast {got:.2} < {}", min[at]));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join(", "))
        }
    }
}

/// 今のテーマとして使うプラグインのテーマ（ダーク, ライト）。置かれていなければ組み込みのテーマ。
#[cfg(feature = "gpui")]
pub(crate) struct CustomTheme(pub [Theme; 2]);

#[cfg(feature = "gpui")]
impl gpui::Global for CustomTheme {}

#[cfg(feature = "gpui")]
impl Theme {
    /// プラグインのテーマ（ダーク, ライト）を今のテーマにする（`None` なら組み込みに戻す）。ダークとライトの切り替えと
    /// パーソナルカラーは、その上にかかる。変われば、今の色から移る。
    pub fn set_custom(themes: Option<[Theme; 2]>, cx: &mut gpui::App) {
        let now = cx.try_global::<CustomTheme>().map(|c| c.0);
        if now == themes {
            return;
        }
        Theme::begin_fade(cx);
        match themes {
            Some(t) => cx.set_global(CustomTheme(t)),
            None => {
                cx.remove_global::<CustomTheme>();
            }
        }
        // 動きを止めている（移り変わりが始まらない）ときも、描画の後に変わったことがあるので、すぐに描き直す。
        cx.refresh_windows();
    }

    /// 今の地のテーマ（プラグインのテーマがあればそれ、無ければ組み込み）。
    pub(crate) fn base(mode: Mode, cx: &gpui::App) -> Option<Theme> {
        let custom = cx.try_global::<CustomTheme>()?;
        Some(custom.0[usize::from(mode == Mode::Light)])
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

    /// 組み込みのテーマは、実行時の検査も通る（ビルド時の検査と同じ規則と式）。
    #[test]
    fn the_built_in_themes_pass_the_runtime_check() {
        assert_eq!(Theme::DARK.check(Mode::Dark), Ok(()));
        assert_eq!(Theme::LIGHT.check(Mode::Light), Ok(()));
    }

    /// パーソナルカラーの押下色は、そのテーマのスクロールバーのつまみ（`track`）と区別できる（組み込みの `track` では
    /// なく、プラグインのテーマの `track` で調べる）。
    #[test]
    fn the_pressed_accent_stands_apart_from_the_themes_track() {
        let theme = Theme::DARK.with_roles([("track", 0x828282ff)]).unwrap();
        let t = theme.accented(Mode::Dark, crate::Accent::new(0.8, 0.0, 0.0));
        assert!(contrast(t.accent_solid_active, t.track) >= 1.05);
    }

    /// プラグインのテーマの塗りがホバーで明るくなるものでも、パーソナルカラーを当てた後の 3 状態すべてで、上の文字が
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
    fn roles_are_overridden_by_name_and_checked() {
        let t = Theme::DARK.with_roles([("card", 0x102030ff)]).unwrap();
        assert_eq!(t.card, 0x102030ff);
        assert_eq!(
            Theme::DARK.with_roles([("nope", 0)]).unwrap_err(),
            "unknown color role \"nope\""
        );
        // 文字と同じ色の地は読めない。
        let bad = Theme::DARK
            .with_roles([("card", Theme::DARK.neutral_text)])
            .unwrap();
        assert!(
            bad.check(Mode::Dark)
                .unwrap_err()
                .contains("neutral-text on card")
        );
    }
}
