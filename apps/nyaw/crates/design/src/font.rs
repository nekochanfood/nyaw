//! フォント。Gen Interface JP（Inter + Noto Sans JP 系の欧文・和文を統合したフォント）を使用する。
//! フォントはバイナリーに埋め込む（静的フォント、OFL。`fonts/LICENSE-gen-interface-jp`）。
//! 使用するウェイト（NORMAL / MEDIUM / BOLD）のみを同梱する。他のウェイトが必要なら同一配布物から追加する。
//! 数字を桁揃えで表示する計測表示には等幅の 0xProto（OFL。`fonts/LICENSE-0xproto`）の Regular のみを使用する。
//! 装飾用フォント（時計の文字盤等）は [`serif`]（Vercel の Geist Serif）、[`segment`]（DSEG7 Classic）、[`engraved`]（Michroma）。いずれも OFL で、
//! 画面の本文には使用しない。追加する際も OFL のものに限り、`fonts/` にライセンスを配置する。

use std::borrow::Cow;

use gpui::{
    App, Font, FontFallbacks, FontFeatures, FontStyle, FontVariations, FontWeight, Pixels,
    SharedString, TextRun, Window, px,
};

pub const FAMILY: &str = "Gen Interface JP";
pub const MONO_FAMILY: &str = "0xProto";
pub const SERIF_FAMILY: &str = "Geist Serif";
pub const SEGMENT_FAMILY: &str = "DSEG7 Classic";
pub const ENGRAVED_FAMILY: &str = "Michroma";

/// 字幅と高さがほぼ等しいフォント Rubik Mono One（OFL、`fonts/LICENSE-rubik-mono-one`）から、数字だけを
/// 抜き出したデータ（fontTools の `pyftsubset --text=0123456789 --layout-features=`）。文字盤「ズーム」の数字の輪郭に使う。
/// 輪郭を直接読むので、GPUI には登録しない。
pub const RUBIK_MONO_DIGITS: &[u8] = include_bytes!("../fonts/RubikMonoOne-Digits.ttf");

/// フォントを GPUI に登録する。ウィンドウ作成前に一度呼び出す。
pub fn install(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/GenInterfaceJP-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/GenInterfaceJP-Medium.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/GenInterfaceJP-Bold.ttf").as_slice()),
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

/// 既定フォント（プラグインのフォントを選択していれば、そのフォント。無い文字は [`FAMILY`] で描画する）。
pub fn font() -> Font {
    let chosen = UI_FAMILY.with_borrow(Clone::clone);
    let (family, fallbacks) = match chosen {
        Some(family) => (family, Some(FontFallbacks::from_fonts(vec![FAMILY.into()]))),
        None => (FAMILY.into(), None),
    };
    Font {
        family,
        features: FontFeatures::default(),
        variations: FontVariations::default(),
        fallbacks,
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

/// 既定フォントへフォールバックするフォント（未収録のグリフは既定フォントで描画する。Windows はシステムフォントからのみフォールバック可能）。
fn with_fallback(family: &'static str, weight: FontWeight) -> Font {
    Font {
        family: family.into(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![FAMILY.into()])),
        features: FontFeatures::default(),
        variations: FontVariations::default(),
        weight,
        style: FontStyle::Normal,
    }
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
