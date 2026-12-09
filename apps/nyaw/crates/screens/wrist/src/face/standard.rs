//! スタンダード文字盤: 中央に日付と大きな時刻を表示する。デザインごとに、縁での秒の表現方法が異なる。
//! AOD は時刻だけ。縁と日付は、デザインごとの順で現れる（ドットは 1 つずつ、リングは 12 時から、ゲージは目盛りの掃引）。

use design::{components, font_size, radius, spacing};
use gpui::{Div, FontWeight, prelude::*, px, rgba};

use super::{BASE, Face, fade};

/// 中央の時刻（大きな数字）。
fn time(f: &Face, weight: FontWeight) -> Div {
    f.time()
        .text_size(f.px(96.0))
        .font_weight(weight)
        .line_height(f.px(104.0))
}

/// 時刻の上の、控えめな色の日付。AOD では出さない（`shown` は見せる度合い 0〜1）。
fn date(f: &Face, shown: f32) -> Div {
    f.date()
        .text_size(f.px(font_size::LG))
        .text_color(rgba(f.theme.neutral_text_low))
        .opacity(shown)
}

/// ドット（既定）: 縁に 12 個の点の目盛りと、現在の秒を示す点（アクセントカラー）。
/// 通常の表示へ移るときは、点が 12 時から時計回りに 1 つずつふくらむ。秒の点は最後に出る。
pub fn dots(f: &Face) -> Div {
    // 目盛りの中心は、縁から `spacing::LG` 内側。
    const REACH: f32 = 0.88;
    let (low, accent, second) = (
        f.theme.neutral_text_low,
        f.theme.accent_solid,
        f.minute_progress(),
    );
    let grown: [f32; 12] = std::array::from_fn(|i| {
        let start = i as f32 / 12.0 * 0.6;
        f.phase(start, start + 0.4)
    });
    let tick = f.phase(0.7, 1.0);
    let marks = f.paint(move |pen| {
        for (i, grown) in grown.into_iter().enumerate() {
            let radius = if i % 3 == 0 { 7.0 } else { 4.0 };
            pen.disc(i as f32 / 12.0, REACH, radius * grown, low);
        }
        pen.disc(second, REACH, 6.0 * tick, fade(accent, tick));
    });
    f.frame()
        .child(marks)
        .child(date(f, f.phase(0.3, 1.0)))
        .child(time(f, FontWeight::BOLD))
}

/// リング: 縁のリングが秒で充填される（アクセントカラー）。日付はアクセントカラーのタグに配置する。
/// 通常の表示へ移るときは、リングが 12 時から今の秒まで伸び、タグが広がる。
pub fn ring(f: &Face) -> Div {
    let inset = spacing::MD;
    // 溝はリングと一緒に濃くなる。
    let theme = design::Theme {
        groove: fade(f.theme.groove, f.awake),
        ..*f.theme
    };
    let ring = components::progress_ring(
        &theme,
        f.size(BASE - 2.0 * inset),
        f.size(10.0),
        f.minute_progress() * f.awake,
    );
    let tag_shown = f.phase(0.4, 1.0);
    let tag = f
        .date()
        .opacity(tag_shown)
        .px(f.px(spacing::MD * tag_shown))
        .py(f.px(spacing::XS))
        .rounded(px(radius::FULL))
        .bg(rgba(f.theme.accent_solid))
        .text_color(rgba(f.theme.on_accent))
        .text_size(f.px(font_size::MD))
        .font_weight(FontWeight::BOLD);
    f.frame()
        .gap(f.px(spacing::SM))
        .child(gpui::div().absolute().child(ring))
        .child(tag)
        .child(time(f, FontWeight::BOLD))
}

/// ゲージ: 縁に 60 本の細い目盛り。0 秒から現在の秒までがアクセントカラーで点灯する。
/// 通常の表示へ移るときは、12 時から 1 周の掃引で目盛りが順に点く（掃引の先端は明るく、過ぎると今の秒の色に落ち着く）。
pub fn gauge(f: &Face) -> Div {
    let (off, on, second, sweep) = (
        f.theme.neutral_border,
        f.theme.accent_solid,
        f.minute_progress(),
        f.awake,
    );
    let marks = f.paint(move |pen| {
        for i in 0..60 {
            let turn = i as f32 / 60.0;
            // 掃引が過ぎてからの距離（周）。まだ届いていない目盛りは描かない。
            let behind = sweep * 1.1 - turn;
            if sweep < 1.0 && behind <= 0.0 {
                continue;
            }
            let (from, width) = if i % 5 == 0 { (0.8, 4.0) } else { (0.86, 2.5) };
            let settled = if turn <= second { on } else { off };
            // 先端の 0.1 周は点灯色から、落ち着いた色へ移る。
            let color = if sweep < 1.0 && behind < 0.1 && settled == off {
                on
            } else {
                settled
            };
            pen.spoke(turn, from, 0.94, width, color);
        }
    });
    f.frame()
        .child(marks)
        .child(date(f, f.phase(0.5, 1.0)))
        .child(time(f, FontWeight::MEDIUM))
}
