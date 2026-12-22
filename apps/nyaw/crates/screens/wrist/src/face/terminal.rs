//! ターミナル: Linux のシェルで `date` を実行した画面に、日付と時刻が出る。

use gpui::{Div, prelude::*};

use super::{BASE, Face, lerp, mono_width};

/// プロンプトの、アクセントカラーで書くユーザー名とホスト名、続く部分。
const USER: &str = "nyaw@wrist";
const PATH: &str = ":~$ ";
/// 時刻と、それ以外の行の文字の大きさ。
const TIME: f32 = 60.0;
const LINE: f32 = 21.0;
/// `date` で日付と時刻を順に表示し、最後の行に、次の入力を待つカーソルが 1 秒ごとに点滅する。
/// AOD は時と分だけ。通常の表示へ移るときは、時刻が左へ寄りながら、ほかの行と秒が上から順に 1 文字ずつ打ち出される。
pub fn terminal(f: &Face) -> Div {
    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let slide = f.phase(0.0, 0.7);
    let left = -mono_width("00:00:00", TIME) / 2.0;
    let [clock, seconds] = [f.clock("%H:%M"), f.clock(":%S")];
    let x = lerp(-mono_width(&clock, TIME) / 2.0, left, slide);
    let y = lerp(0.0, 0.13, slide);

    let prompt = |y: f32, command: &str, t: f32| {
        let typed = typed(&format!("{USER}{PATH}{command}"), t);
        let (user, rest) = typed.split_at(USER.len().min(typed.len()));
        [
            (left, y, LINE, user.to_string(), accent),
            (
                left + mono_width(USER, LINE),
                y,
                LINE,
                rest.to_string(),
                main,
            ),
        ]
    };
    let (date, seconds) = (
        typed(&f.clock("%F"), f.phase(0.3, 0.6)),
        typed(&seconds, f.phase(0.7, 1.0)),
    );
    let lines = [
        (left, -0.29, LINE, date, main),
        (x, y, TIME, clock.clone(), main),
        (x + mono_width(&clock, TIME), y, TIME, seconds, main),
    ];
    let time = if f.hour12 {
        "date +%I:%M:%S"
    } else {
        "date +%T"
    };
    const LAST: f32 = 0.38;
    let lines = (prompt(-0.45, "date +%F", f.phase(0.0, 0.4)).into_iter())
        .chain(prompt(-0.1, time, f.phase(0.4, 0.8)))
        .chain(prompt(LAST, "", f.phase(0.7, 1.0)))
        .chain(lines)
        .filter(|(.., text, _)| !text.is_empty());
    let lines = lines.map(|(x, y, size, text, color)| f.mono(x, y, size, &text, color));

    let cursor = f.awake >= 1.0 && f.clock("%S").ends_with(['0', '2', '4', '6', '8']);
    let cursor = f.paint(move |pen| {
        if cursor {
            let from = left + mono_width(USER, LINE) + mono_width(PATH, LINE);
            let (to, half) = (from + mono_width(" ", LINE), 0.6 * LINE / (BASE / 2.0));
            let (top, bottom) = (LAST - half, LAST + half);
            pen.shape(
                &[vec![(from, top), (to, top), (to, bottom), (from, bottom)]],
                main,
            );
        }
    });
    f.frame().children(lines).child(cursor)
}

/// `text`（ASCII）の先頭から `t`（0〜1）の割合の文字。
fn typed(text: &str, t: f32) -> String {
    text[..(text.len() as f32 * t).round() as usize].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_typed_from_the_start() {
        assert_eq!(typed("date", 0.0), "");
        assert_eq!(typed("date", 0.5), "da");
        assert_eq!(typed("date", 1.0), "date");
    }
}
