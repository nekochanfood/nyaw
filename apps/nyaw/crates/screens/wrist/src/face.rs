//! wrist の文字盤。直径 `d` px の円内に描画する（実物はウィンドウ全体、選択画面では小さなプレビュー）。
//! 色は画面のテーマによらず、黒地に白とパーソナルカラーだけを使う（[`theme`]。配分などの規則は AGENT.md の「デザインのルール」）。
//!
//! デザインは 1 つ 1 関数（`fn(&Face) -> Div`）で、文字盤の種類ごとのファイルに配置する。追加方法は AGENT.md の「デザインを足す」。
//!
//! 見ていない間は常時表示（AOD）の文字盤にする: 時と分だけを簡素に出し、秒は出さない（分が変わるまで描き直さない）。
//! 通常の表示との間は [`Face::awake`]（0 が AOD、1 が通常）で移る。何がどう動いて
//! 現れるかはデザインごとに決める。

mod analog;
mod antique;
mod edge;
mod sky;
mod tape;
mod terminal;
mod zoom;

use std::f32::consts::TAU;

use chrono::{DateTime, Local, Timelike};
use design::dial::Pen;
pub(crate) use design::dial::fade;
use design::{Mode, Theme, font, radius, scale};
use gpui::{
    AnyElement, App, Div, Font, FontWeight, Pixels, Radians, SharedString, TextAlign, TextRun,
    canvas, div, point, prelude::*, px, rgba,
};
use preferences::{WristChoice, WristDesign};

/// 寸法を決定する基準の直径（実物の文字盤）。デザインはこのサイズを前提に記述し、他のサイズには [`Face`] がスケーリングする。
pub const BASE: f32 = 400.0;

/// 通常の表示へどこまで移ったか。
#[derive(Clone, Copy)]
pub struct Awake {
    /// 0 が AOD、1 が通常。
    pub at: f32,
    /// AOD へ戻る動きか（通常の表示から始まった移り変わりか）。現れるときと消えるときで動きを変えるデザインが使う。
    pub leaving: bool,
}

impl From<f32> for Awake {
    fn from(at: f32) -> Self {
        Self { at, leaving: false }
    }
}

/// 文字盤の内容（一辺 `d` の正方形。背景の丸いカードは呼び出し側が配置する）。`date` は現在の言語での日付と、その短い形。
/// `theme` は [`theme`] の色を渡す。`hour12` なら、時の数字を 12 時間で出す。
pub fn dial(
    design: WristDesign,
    theme: &Theme,
    now: DateTime<Local>,
    [date, date_short]: [SharedString; 2],
    d: f32,
    awake: Awake,
    hour12: bool,
) -> Div {
    let f = Face {
        theme,
        now,
        date,
        date_short,
        k: d / BASE,
        awake: awake.at.clamp(0.0, 1.0),
        leaving: awake.leaving,
        hour12,
    };
    // デザインを追加したら、ここに 1 行追加する（追加漏れがあるとコンパイルエラーになる）。
    let face = match design {
        WristDesign::Chronometer => analog::chronometer(&f),
        WristDesign::Orbit => analog::orbit(&f),
        WristDesign::Y2024 => analog::y2024(&f),
        WristDesign::Radar => analog::radar(&f),
        WristDesign::Antique => antique::antique(&f),
        WristDesign::Zoom => zoom::zoom(&f),
        WristDesign::Edge => edge::edge(&f),
        WristDesign::Tape => tape::tape(&f),
        WristDesign::Sky => sky::sky(&f),
        WristDesign::Terminal => terminal::terminal(&f),
    };
    face.debug_selector(move || format!("dial-{}", design.key()))
}

/// 選んだ文字盤 `choice` を描く（[`dial`] と同じ引数）。プラグインの文字盤は、プラグインが描く。無効にした、消した、描けない
/// などで描けなければ、時刻が読めるよう既定のデザインで代わりに描く。
pub fn draw(
    choice: WristChoice,
    theme: &Theme,
    now: DateTime<Local>,
    date: SharedString,
    d: f32,
    awake: Awake,
    cx: &mut App,
) -> AnyElement {
    let hour12 = preferences::get(cx).wrist_hour12;
    let design = match choice {
        WristChoice::Builtin(design) => design,
        WristChoice::Plugin(name) => {
            let at = plugins::FaceTime {
                hour: now.hour(),
                clock_hour: if hour12 { now.hour12().1 } else { now.hour() },
                period: period(now, hour12),
                minute: now.minute(),
                second: now.second(),
                date: date.to_string(),
                awake: awake.at.clamp(0.0, 1.0),
                turns: turns(now.hour(), now.minute(), now.second()),
            };
            match plugins::face(name, &at, theme, d, cx) {
                Ok(face) => return face,
                Err(_) => WristDesign::default(),
            }
        }
    };
    let dates = [date, i18n::date_short(cx, now).into()];
    dial(design, theme, now, dates, d, awake, hour12).into_any_element()
}

/// 時刻 `now` の午前か午後か（`AM` / `PM`）。12 時間で出す設定（`hour12`）でなければ `None`。組み込みのデザインは出さない。
fn period(now: DateTime<Local>, hour12: bool) -> Option<&'static str> {
    hour12.then(|| if now.hour12().0 { "PM" } else { "AM" })
}

/// 選ぶ画面（`ui::prefs::watch_faces`）に渡すプレビューと、選べるプラグインの文字盤。
pub const FACE_PREVIEW: ui::prefs::FacePreview = ui::prefs::FacePreview {
    draw: preview,
    plugins: plugin_faces,
};

/// 動いているプラグインの文字盤と、その名前。
fn plugin_faces(cx: &App) -> Vec<(WristChoice, SharedString)> {
    (plugins::faces(cx).into_iter())
        .filter_map(|f| Some((WristChoice::plugin(&f.name)?, f.title.into())))
        .collect()
}

/// 文字盤の色: 画面のテーマによらず、地は黒（`card`）、文字と針は白（`neutral_text`）、アクセントはパーソナルカラー
/// （`accent_solid`。上に載せる `on_accent` も白か黒）。残りの役割（プラグインの文字盤が使う）はダークテーマの色。
pub fn theme(theme: &Theme) -> Theme {
    const WHITE: u32 = 0xffffffff;
    let light_on_accent = theme.on_accent >> 24 > 0x7f;
    Theme {
        card: scale::BLACK,
        neutral_text: WHITE,
        accent_solid: theme.accent_solid,
        on_accent: if light_on_accent { WHITE } else { scale::BLACK },
        ..Theme::of(Mode::Dark)
    }
}

/// 選択画面に表示するプレビュー: 直径 `d` の丸いカードに、固定時刻（10:09:36）の文字盤。カードと区別可能な背景上に配置する。
pub fn preview(design: WristChoice, d: f32, cx: &mut App) -> Div {
    preview_at(design, d, 1.0, [10, 9, 36], cx)
}

/// 今日の `[時, 分, 秒]` に、AOD から通常の表示へ `awake`（[`dial`]）まで移った時点の [`preview`]。見た目を画像で
/// 確かめるのに使う。
pub fn preview_at(
    design: WristChoice,
    d: f32,
    awake: impl Into<Awake>,
    [hour, minute, second]: [u32; 3],
    cx: &mut App,
) -> Div {
    let theme = theme(&Theme::current(cx));
    let now = Local::now();
    let sample = now.with_hour(hour).and_then(|t| t.with_minute(minute));
    let sample = sample.and_then(|t| t.with_second(second)).unwrap_or(now);
    div()
        .flex_none()
        .size(px(d))
        .rounded(px(radius::FULL))
        .circular_corners()
        .bg(rgba(theme.card))
        .child(draw(
            design,
            &theme,
            sample,
            i18n::date(cx, sample).into(),
            d,
            awake.into(),
            cx,
        ))
}

/// 文字盤 1 枚を描画するためのコンテキスト。デザイン関数はこれのみを受け取る。
/// 寸法は基準の直径（[`BASE`]）を前提に記述し、[`Face::px`] / [`Face::size`] で実際のサイズに変換する。
pub(crate) struct Face<'a> {
    pub theme: &'a Theme,
    pub now: DateTime<Local>,
    /// 現在の言語での日付。
    pub date: SharedString,
    /// 曜日の無い短い日付。
    pub date_short: SharedString,
    /// 基準に対する縮尺。
    k: f32,
    /// 通常の表示へどこまで移ったか（0 が AOD、1 が通常）。デザインはこれで、AOD に無い要素の出し方を決める。
    pub awake: f32,
    /// [`Awake::leaving`]。
    pub leaving: bool,
    /// 時の数字を 12 時間で出す（[`Self::clock`] が使う）。
    pub hour12: bool,
}

impl Face<'_> {
    /// 基準の寸法を実際のサイズ（px 値）に変換する。
    pub fn size(&self, base: f32) -> f32 {
        base * self.k
    }

    pub fn px(&self, base: f32) -> Pixels {
        px(self.size(base))
    }

    /// 文字盤のフレーム。[`Self::paint`] と [`Self::text`] を、下から順に子に追加する。
    pub fn frame(&self) -> Div {
        div()
            .relative()
            .flex_none()
            .size(self.px(BASE))
            // 文字盤はグラフィカル要素。フォントサイズも直径に合わせて設定済みのため、全域のフォントサイズ・太字化には従わない（サイズは UI スケールで変化する）。
            .text_exact()
    }

    /// [`Self::awake`] のうち `from`〜`to` の区間の進み具合（0〜1）。要素ごとに区間をずらして、順に現れるようにする。
    pub fn phase(&self, from: f32, to: f32) -> f32 {
        ((self.awake - from) / (to - from)).clamp(0.0, 1.0)
    }

    /// 現在の時刻を chrono のフォーマットで取得する（`%H` / `%M` / `%S`）。時（`%H`、`%-H`）は、設定に合わせて 12 時間の数字になる。
    pub fn clock(&self, format: &str) -> String {
        let format = match self.hour12 {
            true => format.replace("%H", "%I").replace("%-H", "%-I"),
            false => format.to_string(),
        };
        self.now.format(&format).to_string()
    }

    /// 時針・分針・秒針の向き（12 時から時計回りの周の割合）。
    pub fn hands(&self) -> [f32; 3] {
        turns(self.now.hour(), self.now.minute(), self.now.second())
    }

    /// 文字盤全体に重ねる描画サーフェス（`hands`）。`draw` に渡る [`Pen`] で、中心からの方向と距離で線や円を描画する。
    pub fn paint(&self, draw: impl Fn(&mut Pen) + 'static) -> Div {
        let k = self.k;
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| draw(&mut Pen::new(window, bounds, k)),
        );
        div().absolute().size_full().child(surface.size_full())
    }

    /// 等幅の書体の `text` を、左端 `x`・中央の高さ `y`（中心を原点に、半径に対する割合で右と下が正）に置く。
    pub fn mono(&self, x: f32, y: f32, size: f32, text: &str, color: u32) -> Div {
        self.text(Text {
            font: font::mono(),
            ..Text::new(text.to_string(), size, FontWeight::NORMAL, color)
                .at(x + mono_width(text, size) / 2.0, y)
        })
    }

    /// 文字を 1 か所に描く。`text` は寸法も色も [`Text`] で決める。
    pub fn text(&self, text: Text) -> Div {
        let k = self.k;
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let size = px(text.size * k);
                let radius = f32::from(bounds.size.width) / 2.0;
                // 曲げて置くときは 1 文字ずつ、そうでなければ全体を 1 つの塊として置く。
                let pieces: Vec<String> = if text.bend == Bend::None {
                    vec![text.text.to_string()]
                } else {
                    text.text.chars().map(String::from).collect()
                };
                let lines = pieces.into_iter().map(|piece| {
                    let run = TextRun {
                        len: piece.len(),
                        font: text.font.clone(),
                        color: rgba(text.color).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    (window.text_system()).shape_line(piece.into(), size, &[run], None)
                });
                let lines: Vec<_> = lines.collect();
                let total: f32 = lines.iter().map(|l| f32::from(l.width())).sum();
                let mut from = -total / 2.0;
                for line in lines {
                    let width = f32::from(line.width());
                    // 塊の中央から、この文字の中央までの円周の割合。
                    let along = (from + width / 2.0) / (radius * text.reach).max(1.0) / TAU;
                    from += width;
                    let (turn, spin) = match text.bend {
                        Bend::None => (text.turn, text.spin),
                        Bend::Over => (text.turn + along, text.turn + along),
                        Bend::Under => (text.turn - along, text.turn - along + 0.5),
                    };
                    let (sin, cos) = (turn * TAU).sin_cos();
                    let r = radius * text.reach;
                    let mut center = bounds.center() + point(px(r * sin), px(-r * cos));
                    if text.start {
                        center.x += line.width() / 2.0;
                    }
                    // 大文字と数字の高さの中央を `center` に合わせる（行の中央は、書体の上下の余白の分だけずれる）。
                    let baseline = (size + line.ascent - line.descent) / 2.0;
                    let origin = point(
                        center.x - line.width() / 2.0,
                        center.y + size * (CAP_HEIGHT / 2.0) - baseline,
                    );
                    window.with_rotation(center, Radians(spin * TAU), |window| {
                        let _ = line.paint(origin, size, TextAlign::Left, None, window, cx);
                    });
                }
            },
        );
        div().absolute().size_full().child(surface.size_full())
    }
}

/// 書体の大文字と数字の高さ（フォントサイズに対する割合）。
const CAP_HEIGHT: f32 = 0.73;

/// [`Face::text`] で描く文字。
pub(crate) struct Text {
    pub text: SharedString,
    pub font: Font,
    /// フォントサイズ（基準の寸法）。
    pub size: f32,
    pub color: u32,
    /// 文字の中央の、中心からの方向（周の割合）と距離（半径に対する割合。負は反対側）。
    pub turn: f32,
    pub reach: f32,
    /// 文字の中央を軸に時計回りに回す量（周の割合）。
    pub spin: f32,
    pub bend: Bend,
    /// 置き場所を、文字の中央ではなく左端に合わせる（曲げない文字だけ）。
    pub start: bool,
}

/// 文字を円周に沿って曲げるか。
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Bend {
    None,
    /// 文字の頭を外側に向け、時計回りに並べる（文字盤の上側で正立する）。
    Over,
    /// 文字の頭を内側に向け、反時計回りに並べる（文字盤の下側で正立する）。
    Under,
}

impl Text {
    /// 文字の中央を、中心を原点とする位置（半径に対する割合で右と下が正）に置く。
    pub fn at(self, x: f32, y: f32) -> Self {
        Self {
            turn: x.atan2(-y) / TAU,
            reach: x.hypot(y),
            ..self
        }
    }

    /// 中心に正立させて置く文字。置き場所と向きは、呼び出し側がほかのフィールドで変える。
    pub fn new(text: impl Into<SharedString>, size: f32, weight: FontWeight, color: u32) -> Self {
        Self {
            text: text.into(),
            font: Font {
                weight,
                ..font::font()
            },
            size,
            color,
            turn: 0.0,
            reach: 0.0,
            spin: 0.0,
            bend: Bend::None,
            start: false,
        }
    }
}

/// [`Face::mono`] で並べた `text` の幅（半径に対する割合）。0xProto の字幅は、どの文字もフォントサイズの 0.62 倍。
pub(crate) fn mono_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * 0.62 * size / (BASE / 2.0)
}

/// 0xRRGGBB の 2 色を `t`（0〜1）で混ぜる。
pub(crate) fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let part = |c: u32| (c >> shift & 0xff) as f32;
        color << 8 | lerp(part(a), part(b), t).round() as u32
    })
}

/// `from` から `to` へ `t`（0〜1）だけ進んだ値。
pub(crate) fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// 時針・分針・秒針の方向（12 時から時計回りの周の割合 0〜1）。時針は分で、分針は秒でスムーズに進む。
fn turns(hour: u32, minute: u32, second: u32) -> [f32; 3] {
    let second = second as f32 / 60.0;
    let minute = (minute as f32 + second) / 60.0;
    [(hour % 12) as f32 / 12.0 + minute / 12.0, minute, second]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_point_at_the_time() {
        assert_eq!(turns(0, 0, 0), [0.0, 0.0, 0.0]);
        assert_eq!(turns(15, 0, 0), [0.25, 0.0, 0.0], "15 時は 3 時の方向");
        let [hour, minute, second] = turns(6, 30, 30);
        assert!((second - 0.5).abs() < 1e-6);
        assert!((minute - 30.5 / 60.0).abs() < 1e-6, "分針は秒の分だけ進む");
        let want = 0.5 + 30.5 / 60.0 / 12.0;
        assert!((hour - want).abs() < 1e-6, "時針は分の分だけ進む");
    }

    /// 12 時間の設定では、時の数字だけが 12 時間になる（0 時台は 12）。午前と午後は、組み込みのデザインには出さず、渡せるだけにする。
    #[test]
    fn hours_follow_the_time_format() {
        let theme = theme(&Theme::of(Mode::Dark));
        let read = |hour: u32, hour12: bool| {
            let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
            let now = now.and_hms_opt(hour, 5, 9).unwrap();
            let now = now.and_local_timezone(Local).unwrap();
            let face = Face {
                theme: &theme,
                now,
                date: "".into(),
                date_short: "".into(),
                k: 1.0,
                awake: 1.0,
                leaving: false,
                hour12,
            };
            (face.clock("%H:%M:%S %-H"), period(now, hour12))
        };
        assert_eq!(read(0, true), ("12:05:09 12".into(), Some("AM")));
        assert_eq!(read(12, true), ("12:05:09 12".into(), Some("PM")));
        assert_eq!(read(15, true), ("03:05:09 3".into(), Some("PM")));
        assert_eq!(read(15, false), ("15:05:09 15".into(), None));
    }

    /// 種類・デザインの名前（`watch.face.*` / `watch.design.*`）が、すべての言語の文言に存在する。
    #[test]
    fn every_face_and_design_has_a_name() {
        for &face in preferences::WristFace::ALL {
            let mut keys = vec![format!("watch.face.{}", face.key())];
            let designs = face.designs().iter();
            keys.extend(designs.map(|d| format!("watch.design.{}", d.key())));
            for key in keys {
                for lang in i18n::Lang::ALL {
                    assert!(i18n::get(lang, &key).is_some(), "{key} ({})", lang.code());
                }
            }
        }
    }
}
