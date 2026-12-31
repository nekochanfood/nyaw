//! フォント。既定は Gen Interface JP（Inter + Noto Sans JP 系の欧文・和文を統合したフォント）を使用する。
//! 言語ごとの優先フォントは `locales/languages.json` の `fonts` で指定し、[`set_locale_fonts`] で切り替える。日本語以外の言語の欧文は
//! Inter（OFL、`fonts/LICENSE-inter`）で、中国語の文字は Noto Sans SC / TC（OFL、`fonts/LICENSE-noto-sans-sc`・`fonts/LICENSE-noto-sans-tc`）で
//! 表示する。中国語と組み合わせるのは、全角の約物と記号を除いた Inter（[`INTER_LATIN_FAMILY`]。`fonts/inter_latin.py` で作る）である。
//! フォントはバイナリーに埋め込む（可変フォント、OFL。`fonts/LICENSE-gen-interface-jp`）。
//! ウェイトは100〜800の任意の値を指定できる（Inter と Noto Sans SC / TC は100〜900）。オプティカルサイズ（`opsz`）と句読点の幅（`PNWD`）は
//! Gen Interface JP のフォントの既定値（14と83）のままにし、配布元が「Normal」と呼ぶ本文向けの字形で表示する。
//! `fonts/` の静的フォント（`GenInterfaceJP-Regular.ttf` など）は `apps/web` の画像の生成に使うもので、アプリには埋め込まない。
//! 数字を桁揃えで表示する計測表示には等幅の 0xProto（OFL。`fonts/LICENSE-0xproto`）の Regular のみを使用する。
//! 装飾用フォント（時計の文字盤等）は [`serif`]（Vercel の Geist Serif）、[`segment`]（DSEG7 Classic）、[`engraved`]（Michroma）。いずれも OFL で、
//! 画面の本文には使用しない。追加する際も OFL のものに限り、`fonts/` にライセンスを配置する。

use std::borrow::Cow;

use gpui::{
    App, Font, FontFallbacks, FontFeatures, FontStyle, FontVariations, FontWeight, Pixels,
    SharedString, TextRun, Window, px,
};

pub const FAMILY: &str = "Gen Interface JP Variable";
pub const INTER_FAMILY: &str = "Inter";
pub const INTER_LATIN_FAMILY: &str = "Inter Latin";
pub const SC_FAMILY: &str = "Noto Sans SC";
pub const TC_FAMILY: &str = "Noto Sans TC";
pub(crate) const MONO_FAMILY: &str = "0xProto";
const SERIF_FAMILY: &str = "Geist Serif";
const SEGMENT_FAMILY: &str = "DSEG7 Classic";
const ENGRAVED_FAMILY: &str = "Michroma";

/// 字幅と高さがほぼ等しいフォント Rubik Mono One（OFL、`fonts/LICENSE-rubik-mono-one`）から、数字だけを
/// 抜き出したデータ（fontTools の `pyftsubset --text=0123456789 --layout-features=`）。文字盤「ズーム」の数字の輪郭に使う。
/// 輪郭を直接読むので、GPUI には登録しない。
pub(crate) const RUBIK_MONO_DIGITS: &[u8] = include_bytes!("../fonts/RubikMonoOne-Digits.ttf");

/// フォントを GPUI に登録する。ウィンドウ作成前に一度呼び出す。
pub fn install(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/GenInterfaceJP-Variable.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/Inter-Variable.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/InterLatin-Variable.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/NotoSansSC-Variable.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/NotoSansTC-Variable.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/0xProto-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/GeistSerif-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/DSEG7Classic-Bold.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/Michroma-Regular.ttf").as_slice()),
        ])
        .expect("embedded fonts are valid");
}

/// 文字サイズの倍率と太字化をグローバルに適用する（`ui` が全体設定から呼び出す）。適用先は GPUI のテキストシステム（組版・
/// フォント選択）のため、画面のコードは等倍の大きさ・太さを記述するだけでよく、適用漏れは発生しない。除外対象は
/// `.text_exact()` を付与した部分木のみ（画像内の文字）。変更があれば全ウィンドウを再描画し、`true` を返す。AGENT.md の「文字の大きさと太字化」。
pub fn set_text(scale: f32, bold: bool, cx: &mut App) -> bool {
    let before = gpui::text_settings();
    gpui::set_text_scale(scale);
    gpui::set_bold_text(bold);
    if gpui::text_settings() == before {
        return false;
    }
    cx.refresh_windows();
    true
}

/// 文字に合わせて決めた長さ `length`（px。行高由来のボックス等）を、現在の文字サイズ倍率に合わせる。
/// 文字自体には不要（テキストシステムが適用する）。文字に追従すべき非テキスト寸法にのみ使用する。
pub fn scaled(length: f32) -> Pixels {
    px(length * gpui::text_scale())
}

/// `text` を既定フォントの `size` px・太さ `weight` で1行に組版したときの幅。
/// 組版はテキストシステムが行うため、文字サイズ倍率・太字化が適用された画面表示どおりの幅を返す。
pub fn width(
    text: impl Into<SharedString>,
    size: f32,
    weight: FontWeight,
    window: &Window,
) -> Pixels {
    let text = text.into();
    let run = TextRun {
        len: text.len(),
        font: Font { weight, ..font() },
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text, px(size), &[run], None);
    line.width
}

thread_local! {
    /// 画面の本文フォントとして、プラグインが提供したフォントを使うときのファミリー名（[`set_family`]）。`None` なら [`FAMILY`]。
    /// GPUI のアプリはスレッドごとに1つのため、スレッドごとに保持する（並列テストのアプリ同士で混ざらない）。
    static UI_FAMILY: std::cell::RefCell<Option<SharedString>> = const { std::cell::RefCell::new(None) };
    /// 表示言語に合わせて優先するフォントのファミリー名（[`set_locale_fonts`]。`languages.json` の `fonts`）。
    static LOCALE_FAMILIES: std::cell::Cell<&'static [&'static str]> = const { std::cell::Cell::new(&[]) };
}

/// 表示言語の優先フォント（`languages.json` の `fonts`。優先する順。無い言語なら空）を設定する。`ui::sync_panel` が表示言語とともに呼ぶ。
/// 優先フォントを指定した言語では本文フォントをそのフォントにし、共通字が既定フォントの別地域字形で描かれるのを防ぐ。
pub fn set_locale_fonts(families: &'static [&'static str], cx: &mut App) -> bool {
    let changed = LOCALE_FAMILIES.replace(families) != families;
    if changed {
        cx.refresh_windows();
    }
    changed
}

/// 画面の本文フォントを、プラグインが提供したフォント（[`App::text_system`] に登録済みのもの）に設定する（`None` で既定フォントに
/// 戻す）。変更があれば全ウィンドウを再描画し、`true` を返す。そのフォントに無い文字は既定フォントで描画する。
pub fn set_family(family: Option<SharedString>, cx: &mut App) -> bool {
    let changed = UI_FAMILY.with_borrow_mut(|now| {
        let changed = *now != family;
        *now = family;
        changed
    });
    if changed {
        cx.refresh_windows();
    }
    changed
}

/// 既定フォント（言語の優先フォントまたはプラグインのフォントを選択していればそのフォント。無い文字は既定フォントで描画する）。
pub fn font() -> Font {
    font_for(UI_FAMILY.with_borrow(Clone::clone), FontWeight::NORMAL)
}

/// `chosen`（あれば）、言語の優先フォント、既定フォントの順に、文字を収録している最初のフォントで描画するフォント。
fn font_for(chosen: Option<SharedString>, weight: FontWeight) -> Font {
    let locale = LOCALE_FAMILIES.get().iter().copied();
    let mut families = chosen
        .into_iter()
        .chain(locale.chain([FAMILY]).map(SharedString::from));
    let family = families.next().expect("the default font is always listed");
    let fallbacks: Vec<_> = families.map(|family| family.to_string()).collect();
    Font {
        family,
        features: FontFeatures::default(),
        variations: FontVariations::default(),
        fallbacks: (!fallbacks.is_empty()).then(|| FontFallbacks::from_fonts(fallbacks)),
        weight,
        style: FontStyle::Normal,
    }
}

/// 既定フォントへフォールバックするフォント（未収録のグリフは言語の優先フォント・既定フォントの順で描画する）。
fn with_fallback(family: &'static str, weight: FontWeight) -> Font {
    font_for(Some(family.into()), weight)
}

/// 等幅フォント（計測表示等）。和文グリフは未収録。
pub fn mono() -> Font {
    with_fallback(MONO_FAMILY, FontWeight::NORMAL)
}

/// セリフ見出しフォント（Vercel の Geist Serif。OFL、`fonts/LICENSE-geist`）。欧文と数字のみ。
pub fn serif() -> Font {
    with_fallback(SERIF_FAMILY, FontWeight::NORMAL)
}

/// 7セグメント液晶数字フォント（DSEG7 Classic の Bold。OFL、`fonts/LICENSE-dseg`）。数字と `:` を等幅で描画する。
pub fn segment() -> Font {
    with_fallback(SEGMENT_FAMILY, FontWeight::BOLD)
}

/// 計器や機器のラベルのような、横に広い角丸フォント（Michroma。OFL、`fonts/LICENSE-michroma`）。欧文と数字のみ。
pub fn engraved() -> Font {
    with_fallback(ENGRAVED_FAMILY, FontWeight::NORMAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_fonts_come_before_the_default_font() {
        let families = |font: Font| {
            let fallbacks = font.fallbacks.iter().flat_map(|f| f.fallback_list());
            let mut families = vec![font.family.to_string()];
            families.extend(fallbacks.cloned());
            families
        };
        assert_eq!(families(font_for(None, FontWeight::NORMAL)), [FAMILY]);

        LOCALE_FAMILIES.set(&[INTER_LATIN_FAMILY, SC_FAMILY]);
        let locale = [INTER_LATIN_FAMILY, SC_FAMILY, FAMILY];
        assert_eq!(families(font_for(None, FontWeight::NORMAL)), locale);
        for (font, first) in [
            (
                font_for(Some("Plugin Font".into()), FontWeight::NORMAL),
                "Plugin Font",
            ),
            (mono(), MONO_FAMILY),
        ] {
            assert_eq!(families(font), [&[first], &locale[..]].concat());
        }
        LOCALE_FAMILIES.set(&[]);
    }

    /// 欧文は Inter で、中国語のフォントが全角で描く約物は中国語のフォントで描く（`fonts/inter_latin.py`）。
    #[test]
    fn inter_latin_leaves_full_width_punctuation_to_the_chinese_fonts() {
        let face = |bytes| ttf_parser::Face::parse(bytes, 0).expect("embedded font is valid");
        let inter = face(include_bytes!("../fonts/Inter-Variable.ttf"));
        let latin = face(include_bytes!("../fonts/InterLatin-Variable.ttf"));
        for (face, family) in [(&inter, INTER_FAMILY), (&latin, INTER_LATIN_FAMILY)] {
            let mut names = face.names().into_iter().filter(|name| name.name_id == 1);
            assert!(names.any(|name| name.to_string().as_deref() == Some(family)));
        }
        for ch in (' '..='~').chain("éßøЖΩ".chars()) {
            assert!(latin.glyph_index(ch).is_some(), "missing {ch}");
        }
        for ch in "“”‘’…—·×→①".chars() {
            assert!(inter.glyph_index(ch).is_some(), "missing {ch}");
            assert!(
                latin.glyph_index(ch).is_none(),
                "{ch} hides the Chinese glyph"
            );
        }
    }

    #[test]
    fn embedded_noto_fonts_have_expected_family_and_script_glyphs() {
        for (bytes, family, samples) in [
            (
                include_bytes!("../fonts/NotoSansSC-Variable.ttf").as_slice(),
                SC_FAMILY,
                ['设', '网', '软'],
            ),
            (
                include_bytes!("../fonts/NotoSansTC-Variable.ttf").as_slice(),
                TC_FAMILY,
                ['設', '網', '軟'],
            ),
        ] {
            let face = ttf_parser::Face::parse(bytes, 0).expect("embedded font is valid");
            let typographic_family = face
                .names()
                .into_iter()
                .find(|name| name.name_id == 16)
                .and_then(|name| name.to_string())
                .expect("typographic family name present");
            assert_eq!(typographic_family, family);
            for ch in samples {
                assert!(face.glyph_index(ch).is_some(), "{family} missing {ch}");
            }
        }
        // 通常の本文フォントに簡体字専用のグリフがないことを確認し、優先フォントで補う根拠を固定する。
        let jp = ttf_parser::Face::parse(
            include_bytes!("../fonts/GenInterfaceJP-Variable.ttf").as_slice(),
            0,
        )
        .unwrap();
        assert!(jp.glyph_index('设').is_none());
    }
}
