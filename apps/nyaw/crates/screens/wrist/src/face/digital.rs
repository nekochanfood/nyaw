//! デジタル文字盤: 時刻を数字で、秒まで表示する。デザインごとに、数字の表示方式（液晶・フリップ・ターミナル）が異なる。
//! AOD は時と分の数字だけ。通常の表示へ移るときの見せ方もそれぞれの題材に合わせる（液晶はバックライトの段階的な点灯、フリップは
//! カードが折れ目から開く、ターミナルは打ち込み）。

use design::{font, font_size, radius, spacing};
use gpui::{Div, FontWeight, div, prelude::*, px, relative, rgba};

use super::{Face, fade};

/// 液晶: 7 セグメントの数字。消灯セグメントも薄く表示される。下部のバーが秒で充填される（アクセントカラー）。
/// 通常の表示へ移るときは、バックライトが 4 段で点くように、消灯セグメント・日付・秒が段階的に現れる。
pub fn lcd(f: &Face) -> Div {
    let t = f.theme;
    let step = |shown: f32| (shown * 4.0).floor() / 4.0;
    let (lit, rest) = (step(f.awake), step(f.phase(0.25, 1.0)));
    // 消灯セグメント: テキスト色の極低不透明度。
    let unlit = fade(t.neutral_text & !0xff | 0x1c, lit);
    // `all` は全セグメント点灯文字（同一幅のため、正確に重なる）。
    let digits = |text: String, all: &'static str, size: f32| {
        div()
            .relative()
            .font(font::segment())
            .text_size(f.px(size))
            .line_height(f.px(size * 1.15))
            .child(div().text_color(rgba(unlit)).child(all))
            .child(div().absolute().top_0().left_0().child(text))
    };
    let bar = div()
        .opacity(rest)
        .w(f.px(180.0))
        .h(f.px(6.0))
        .rounded(px(radius::FULL))
        .bg(rgba(t.groove))
        .child(
            div()
                .w(relative(f.minute_progress()))
                .h_full()
                .rounded(px(radius::FULL))
                .bg(rgba(t.accent_solid)),
        );
    f.frame()
        .gap(f.px(spacing::SM))
        .child(
            f.date()
                .opacity(lit)
                .font(font::mono())
                .text_size(f.px(font_size::MD))
                .text_color(rgba(t.neutral_text_low)),
        )
        .child(digits(f.clock("%H:%M"), "88:88", 84.0).debug_selector(|| "time".into()))
        .child(
            digits(f.clock("%S"), "88", 34.0)
                .opacity(rest)
                .text_color(rgba(t.neutral_text_low)),
        )
        .child(bar)
}

/// フリップ時計: 時と分を 1 枚ずつのカードに表示する（カード中央に折れ目）。カード間のドットはアクセントカラー。
/// AOD はカードの無い数字だけ。通常の表示へ移るときは、時・分の順にカードが折れ目から上下へ開く。
pub fn flip(f: &Face) -> Div {
    let t = f.theme;
    let (width, height) = (138.0, 156.0);
    // `open` はカードの開き具合（0〜1）。カードは折れ目を中心に、上下へ同じだけ伸びる。
    let card = |text: String, open: f32| {
        div()
            .relative()
            .w(f.px(width))
            .h(f.px(height))
            .flex()
            .items_center()
            .justify_center()
            .text_size(f.px(104.0))
            .font_weight(FontWeight::BOLD)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(f.px(height / 2.0 * (1.0 - open)))
                    .w_full()
                    .h(f.px(height * open))
                    .rounded(f.px(radius::LG))
                    .bg(rgba(t.control)),
            )
            .child(text)
            // 折れ目: カードを上下に分割する、カード色の細い線。
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(f.px(height / 2.0 - 1.5))
                    .w_full()
                    .h(f.px(3.0))
                    .bg(rgba(fade(t.card, open))),
            )
    };
    let dot = || {
        div()
            .size(f.px(12.0))
            .rounded(px(radius::FULL))
            .circular_corners()
            .bg(rgba(t.accent_solid))
    };
    let colon = div()
        .opacity(f.phase(0.5, 1.0))
        .flex()
        .flex_col()
        .gap(f.px(24.0))
        .child(dot())
        .child(dot());
    f.frame()
        .gap(f.px(spacing::MD))
        .child(
            f.date()
                .opacity(f.phase(0.3, 1.0))
                .text_size(f.px(font_size::MD))
                .text_color(rgba(t.neutral_text_low)),
        )
        .child(
            div()
                .debug_selector(|| "time".into())
                .flex()
                .items_center()
                .gap(f.px(spacing::SM))
                .child(card(f.clock("%H"), f.phase(0.0, 0.7)))
                .child(colon)
                .child(card(f.clock("%M"), f.phase(0.3, 1.0))),
        )
        .child(
            div()
                .opacity(f.phase(0.6, 1.0))
                .px(f.px(spacing::MD))
                .rounded(f.px(radius::MD))
                .bg(rgba(t.control))
                .text_size(f.px(font_size::LG))
                .font_weight(FontWeight::BOLD)
                .text_color(rgba(t.neutral_text_low))
                .child(f.clock("%S")),
        )
}

/// ターミナル: 等幅フォントで、コマンド出力のように日付と時刻を表示する。カーソル（アクセントカラー）は 1 秒ごとに点滅する。
/// AOD は時と分だけで、カーソルは出さない。通常の表示へ移るときは、上の行から順に打ち込まれ、最後に秒が付く。
pub fn terminal(f: &Face) -> Div {
    let t = f.theme;
    // `text` の先頭から `typed`（0〜1）の割合だけを見せる行。残りは透明にして場所を取っておく（行の幅と高さが変わらない）。
    let typing = |text: String, typed: f32| {
        let count = text.chars().count();
        let at = text
            .char_indices()
            .nth((count as f32 * typed).ceil() as usize)
            .map_or(text.len(), |(i, _)| i);
        let (shown, hidden) = text.split_at(at);
        div()
            .flex()
            .child(shown.to_string())
            .child(div().text_color(rgba(0)).child(hidden.to_string()))
    };
    let prompt = |command: &'static str, typed: f32| {
        typing(format!("$ {command}"), typed).text_color(rgba(t.neutral_text_low))
    };
    let lit = f.awake >= 1.0 && f.now.timestamp() % 2 == 0;
    let cursor = div()
        .w(f.px(24.0))
        .h(f.px(44.0))
        .bg(rgba(if lit { t.accent_solid } else { 0 }));
    let lines = div()
        .font(font::mono())
        .text_size(f.px(22.0))
        .line_height(f.px(30.0))
        .flex()
        .flex_col()
        .child(prompt("date", f.phase(0.0, 0.25)))
        .child(typing(f.date.to_string(), f.phase(0.2, 0.45)).debug_selector(|| "date".into()))
        .child(prompt("time", f.phase(0.4, 0.65)).mt(f.px(spacing::SM)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(f.px(6.0))
                .text_size(f.px(44.0))
                .line_height(f.px(54.0))
                .child(
                    div()
                        .debug_selector(|| "time".into())
                        .flex()
                        .child(f.clock("%H:%M"))
                        .child(typing(f.clock(":%S"), f.phase(0.7, 1.0))),
                )
                .child(cursor),
        );
    f.frame().child(lines)
}
