//! エッジ: 余白を広く取り、左下に時刻と日付、右上に秒だけを、細い文字で置いた静かな文字盤。

use gpui::{Div, FontWeight, prelude::*};

use super::{Face, Text, fade, lerp};

/// 時刻の下に、左端をそろえて日付（英語の月と曜日）を、少し暗い白で置く。秒がアクセントカラー。文字の大きさはすべて同じ。
/// AOD は時刻だけ。通常の表示へ移るときは、日付が時刻の下から、秒が右上の外側から、わずかに動きながら浮かび上がる。
pub fn edge(f: &Face) -> Div {
    /// 時刻と日付の左端。
    const LEFT: f32 = -0.56;

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let shown = f.phase(0.0, 1.0);
    let put = |x: f32, y: f32, format: &str, color: u32| {
        f.text(Text {
            start: true,
            ..Text::new(f.clock(format), 32.0, FontWeight::NORMAL, color).at(x, y)
        })
    };
    let face = f.frame().child(put(LEFT, 0.31, "%H:%M", main));
    if shown == 0.0 {
        return face;
    }
    let (date, seconds) = (lerp(0.44, 0.5, shown), lerp(-0.6, -0.5, shown));
    face.child(put(LEFT, date, "%a %b %-d", fade(main, 0.7 * shown)))
        .child(put(0.4, seconds, "%S", fade(accent, shown)))
}
