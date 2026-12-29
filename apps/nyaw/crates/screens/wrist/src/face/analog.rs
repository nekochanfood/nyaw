//! アナログ文字盤: 針で時刻を示す。

use chrono::Timelike;
use design::dial::Pen;
use gpui::{Div, FontWeight, prelude::*};

use super::{BASE, Bend, Face, Text, fade, lerp, mix};

/// 両端の丸い目盛り。丸みを含めて、中心からの距離 `from`〜`to` に収める。
fn tick(pen: &mut Pen, turn: f32, from: f32, to: f32, width: f32, color: u32) {
    let cap = width / BASE;
    // 太さより短い目盛りは、丸い点にする。
    let to = to - cap;
    pen.rounded_spoke(turn, (from + cap).min(to - 0.001), to, width, color);
}

/// クロノメーター（既定）: 1秒刻みの端の丸い目盛りと、根元だけ細い針。目盛りは偶数の秒が長く、1〜12時の位置がさらに長い。
/// AOD は時針と分針、12・3・6・9時の目盛りだけ。通常の表示へ移るときは、目盛りが12時から時計回りに順に伸び、
/// 秒針が中心から伸びる。
pub fn chronometer(f: &Face) -> Div {
    /// 目盛りの外側の端と、（長さ, 太さ）。
    const RIM: f32 = 0.96;
    const ODD: (f32, f32) = (0.045, 3.0);
    const EVEN: (f32, f32) = (0.085, 3.0);
    const HOUR: (f32, f32) = (0.155, 7.0);

    let (base, main, accent) = (f.theme.card, f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let sweep = f.phase(0.4, 1.0);
    let marks: Vec<f32> = (0..60)
        .map(|i| f.phase(i as f32 / 100.0, i as f32 / 100.0 + 0.4))
        .collect();
    let dial = f.paint(move |pen| {
        for (i, grown) in marks.iter().enumerate() {
            let (length, width) = match i {
                _ if i % 5 == 0 => HOUR,
                _ if i % 2 == 0 => EVEN,
                _ => ODD,
            };
            let asleep = if i % 15 == 0 { 0.06 } else { 0.0 };
            let length = lerp(asleep, length, *grown);
            if length > 0.0 {
                tick(pen, i as f32 / 60.0, RIM - length, RIM, width, main);
            }
        }
        // 根元の細い軸と、その先の両端の丸い太い棒。
        for (turn, length) in [(hour, 0.5), (minute, 0.73)] {
            pen.spoke(turn, 0.0, 0.2, 6.0, main);
            pen.rounded_spoke(turn, 0.21, length, 18.0, main);
        }
        pen.disc(0.0, 0.0, 8.0, main);
        if sweep > 0.0 {
            pen.spoke(second, -0.2 * sweep, 0.94 * sweep, 4.0, accent);
            pen.disc(0.0, 0.0, 10.0 * sweep, accent);
            pen.disc(0.0, 0.0, 3.5 * sweep, base);
        }
    });
    f.frame().child(dial)
}

/// オービット: 秒針の代わりに、秒の数字が縁に沿って曲がって回る。反対側には短い日付が並んで回る。
/// AOD は時針と分針だけ。通常の表示へ移るときは、秒と日付が中心から外へ飛び出す。
pub fn orbit(f: &Face) -> Div {
    /// 秒と日付の中心までの距離。
    const TRACK: f32 = 0.82;

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let out = f.phase(0.0, 1.0);
    let hands = f.paint(move |pen| {
        plain_hands(pen, hour, minute, main);
    });
    // 秒は頭を外へ、日付は頭を中心へ向ける。2つは1本の棒の両端のように、同じ向きで回る。
    let end = |text: String, size: f32, color: u32, turn: f32, bend: Bend| {
        f.text(Text {
            turn,
            reach: lerp(0.3, TRACK, out),
            bend,
            ..Text::new(text, size, FontWeight::NORMAL, fade(color, out))
        })
    };
    let date = f.date_short.to_string();
    f.frame()
        .child(end(f.clock("%S"), 44.0, accent, second, Bend::Over))
        .child(end(date, 28.0, main, second + 0.5, Bend::Under))
        .child(hands)
}

/// 2024: 十字の線で切った、明るさの違う4つの面。12・3・6・9はドットの数字で、秒は縁を回る円で示す。
/// AOD は時針と分針だけ。AOD へ移るときは、先に背景が黒く沈み、遅れて目盛り、最後に秒の円が消える（戻るときは逆の順）。
pub fn y2024(f: &Face) -> Div {
    /// 12時から時計回りに4つの面の色と、十字の線の色。
    const QUARTERS: [u32; 4] = [0x373737ff, 0x2d2d2dff, 0x242424ff, 0x1a1a1aff];
    const CROSS: u32 = 0x505050ff;
    const DIGITS: u32 = 0x8f8f8fff;
    const TICKS: u32 = 0xbdbdbdff;
    /// 時針の、少し暗い白。
    const HOUR: u32 = 0xa0a0a0ff;
    /// 目盛りと秒の丸の中心までの距離。
    const TRACK: f32 = 0.89;
    const NUMBERS: [[&str; 5]; 4] = [
        [
            "  #  #####",
            " ##      #",
            "# #  #####",
            "  #  #",
            "  #  #####",
        ],
        ["#####", "    #", "#####", "    #", "#####"],
        ["#####", "#", "#####", "#   #", "#####"],
        ["#####", "#   #", "#####", "    #", "#####"],
    ];

    let main = f.theme.neutral_text;
    let [hour, minute, second] = f.hands();
    let (ground, marks, dot) = (f.phase(0.4, 1.0), f.phase(0.15, 0.6), f.phase(0.0, 0.25));
    let dial = f.paint(move |pen| {
        if ground > 0.0 {
            for (i, color) in QUARTERS.into_iter().enumerate() {
                let from = i as f32 / 4.0;
                pen.sector(from, from + 0.25, 1.0, fade(color, ground));
            }
            for turn in [0.0, 0.25] {
                pen.spoke(turn, -1.0, 1.0, 2.5, fade(CROSS, ground));
            }
        }
        if marks > 0.0 {
            for i in 0..60 {
                let turn = i as f32 / 60.0;
                let color = fade(TICKS, marks);
                // 偶数の時だけ、太く丸い目盛りにする。
                if i % 10 == 0 {
                    tick(pen, turn, TRACK - 0.058, TRACK + 0.058, 11.0, color);
                } else {
                    tick(pen, turn, TRACK - 0.02, TRACK + 0.02, 3.5, color);
                }
            }
        }
    });
    let numbers = f.paint(move |pen| {
        if ground > 0.0 {
            for (i, rows) in NUMBERS.into_iter().enumerate() {
                pen.dots(i as f32 / 4.0, 0.66, &rows, 5.0, fade(DIGITS, ground));
            }
        }
    });
    let hands = f.paint(move |pen| {
        pen.rounded_spoke(hour, 0.0, 0.49, 23.0, HOUR);
        pen.rounded_spoke(minute, 0.0, 0.73, 23.0, main);
        if dot > 0.0 {
            pen.disc(second, TRACK, 11.5, fade(main, dot));
        }
    });
    f.frame().child(dial).child(numbers).child(hands)
}

/// 両端の丸い、同じ太さの線だけの時針と分針（オービットとレーダーで共通）。
fn plain_hands(pen: &mut Pen, hour: f32, minute: f32, color: u32) {
    for (turn, length) in [(hour, 0.44), (minute, 0.7)] {
        pen.rounded_spoke(turn, 0.0, length, 13.0, color);
    }
}

/// レーダー: 秒針がアクセントカラーの光の尾を引いて回る。背景は同心円と方位の線。
/// AOD は時針と分針だけ。通常の表示へ移るときは、同心円が中心から波のように広がったあと、秒針が手前から今の位置まで回り込み、
/// その後ろに尾が開く。戻るときは、秒針がさらに先へ進み、尾が秒針へ閉じながら消える。秒針と尾は1つの光の帯なので、長さと
/// 濃さは常にそろえる。
pub fn radar(f: &Face) -> Div {
    /// 尾の長さ（周の割合）と、重ねる扇形の数。重なるほど濃くなり、秒針の側が明るくなる。
    const TRAIL: f32 = 0.3;
    const LAYERS: usize = 40;
    /// 現れるときと消えるときに、秒針が進む量（周の割合）。
    const SWING: f32 = 0.25;
    const RINGS: [f32; 4] = [0.24, 0.48, 0.72, 0.96];

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let (ping, sweep) = (f.phase(0.0, 0.55), f.phase(0.35, 1.0));
    let ahead = if f.leaving { SWING } else { -SWING };
    let beam = second + ahead * (1.0 - sweep);
    let light = (sweep * 2.0).min(1.0);
    let grid = fade(main, 0.22);
    let pattern = move |pen: &mut Pen| {
        if ping > 0.0 {
            for i in 0..12 {
                let from = if i % 3 == 0 { 0.0 } else { RINGS[2] };
                let to = RINGS[3] * ping;
                if from < to {
                    pen.spoke(i as f32 / 12.0, from, to, 2.0, grid);
                }
            }
            for ring in RINGS {
                pen.arc(0.0, 1.0, ring * ping, 2.0, grid);
            }
        }
        if sweep > 0.0 {
            // 明るさは枚数で変える（1枚の色を薄くすると、丸めの誤差が重なって色味が変わる）。
            let layers = (LAYERS as f32 * light).ceil() as usize;
            for i in 1..=layers {
                let from = beam - TRAIL * sweep * i as f32 / layers as f32;
                pen.sector(from, beam, RINGS[3], fade(accent, 0.028));
            }
            pen.spoke(beam, 0.0, RINGS[3], 5.0, fade(accent, light));
        }
    };
    let hands = f.paint(move |pen| {
        plain_hands(pen, hour, minute, main);
        if sweep > 0.0 {
            pen.disc(0.0, 0.0, 11.0, fade(accent, light));
        }
    });
    f.frame().child(f.paint(pattern)).child(hands)
}

/// ナンバー: 正立した1〜12の数字と、数字に重ならない長さの時針と分針。秒針は分針より少し長く、数字の内側の縁まで伸びる。
/// 今の時の数字は、アクセントカラーの丸に載せる。
/// AOD は時針と分針、今の時の数字だけ。通常の表示へ移るときは、今の時の数字の後ろに丸が広がり、残りの数字がその両隣から
/// 反対側へ順に浮かび上がる。
pub fn numbers(f: &Face) -> Div {
    /// 数字の中心までの距離と、今の時の丸の半径。
    const TRACK: f32 = 0.83;
    const BADGE: f32 = 27.0;
    /// 時針と分針の長さ。分針の先は、丸の内側の縁のすぐ手前に来る。
    const HOUR: f32 = 0.41;
    const MINUTE: f32 = 0.63;

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let now = f.now.hour() as usize % 12;
    let (badge, sweep) = (f.phase(0.0, 0.4), f.phase(0.5, 1.0));
    let numerals = (0..12).map(|i| {
        // 今の時から、近いほうの向きに数えて何個離れているか（0〜6）。
        let away = (i + 12 - now) % 12;
        let from = away.min(12 - away) as f32 * 0.1;
        let color = if i == now {
            mix(main >> 8, f.theme.on_accent >> 8, badge) << 8 | 0xff
        } else {
            fade(main, f.phase(from, from + 0.4))
        };
        let numeral = if i == 0 { 12 } else { i };
        f.text(Text {
            turn: i as f32 / 12.0,
            reach: TRACK,
            ..Text::new(numeral.to_string(), 34.0, FontWeight::MEDIUM, color)
        })
    });
    let disc = f.paint(move |pen| {
        if badge > 0.0 {
            pen.disc(now as f32 / 12.0, TRACK, BADGE * badge, accent);
        }
    });
    let hands = f.paint(move |pen| {
        for (turn, length) in [(hour, HOUR), (minute, MINUTE)] {
            pen.rounded_spoke(turn, 0.0, length, 16.0, main);
        }
        if sweep > 0.0 {
            let color = fade(accent, sweep);
            pen.rounded_spoke(second, -0.12, 0.74, 4.0, color);
            pen.disc(0.0, 0.0, 8.0, color);
        }
    });
    // 秒針と重なっても読めるよう、数字は針より手前に置く。
    (f.frame().child(hands)).child(disc).children(numerals)
}
