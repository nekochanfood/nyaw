//! wrist の文字盤。直径 `d` px の円内に描画する（実物はウィンドウ全体、選択画面では小さなプレビュー）。
//! 色は画面のテーマによらず、黒地に白とパーソナルカラーだけを使う（[`theme`]。配分などの規則は AGENT.md の「デザインのルール」）。
//!
//! デザインは1つ1関数（`fn(&Face) -> Div`）で、文字盤の種類ごとのファイルに配置する。追加方法は AGENT.md の「デザインを足す」。
//!
//! 見ていない間は常時表示（AOD）の文字盤にする: 時と分だけを簡素に出し、秒は出さない（分が変わるまで再描画しない）。
//! 通常の表示との間は [`Face::awake`]（0が AOD、1が通常）で移る。何がどう動いて
//! 現れるかはデザインごとに決める。

mod numbers;
mod ring;

use chrono::{DateTime, Local, Timelike};
use design::dial::Pen;
pub(crate) use design::dial::{CAP_HEIGHT, Text, fade, lerp, mix};
use design::{Mode, Theme, radius, scale};
use gpui::{AnyElement, App, Div, SharedString, canvas, div, prelude::*, px};
use preferences::{WristChoice, WristDesign};

/// 寸法を決定する基準の直径（実物の文字盤）。デザインはこのサイズを前提に記述し、他のサイズには [`Face`] がスケーリングする。
pub const BASE: f32 = 400.0;

/// 通常の表示へどこまで移ったか。
#[derive(Clone, Copy)]
pub struct Awake {
    /// 0が AOD、1が通常。
    pub at: f32,
    /// AOD へ戻る動きか（通常の表示から始まった移り変わりか）。現れるときと消えるときで動きを変えるデザインが使う。
    pub leaving: bool,
}

impl From<f32> for Awake {
    fn from(at: f32) -> Self {
        Self { at, leaving: false }
    }
}

/// 組み込みのデザイン `design` の文字盤（背景の丸いカードは呼び出し側が配置する）。
fn dial(design: WristDesign, f: &Face) -> Div {
    // デザインを追加したら、ここに1行追加する（追加漏れがあるとコンパイルエラーになる）。
    let face = match design {
        WristDesign::Numbers => numbers::numbers(f),
        WristDesign::Ring => ring::ring(f),
    };
    face.debug_selector(move || format!("dial-{}", design.id()))
}

/// 選んだ文字盤 `choice` を、直径 `d` で描く。`theme` は [`theme`] の色を渡す。プラグインの文字盤は、プラグインが描く。無効に
/// した、消した、描けないなどで描けなければ、時刻が読めるよう既定のデザインで代わりに描く。
pub fn draw(
    choice: WristChoice,
    theme: &Theme,
    now: DateTime<Local>,
    d: f32,
    awake: Awake,
    cx: &mut App,
) -> AnyElement {
    let f = Face {
        theme,
        now,
        date: i18n::date(cx, now).into(),
        k: d / BASE,
        awake: awake.at.clamp(0.0, 1.0),
        hour12: preferences::get(cx).wrist_hour12,
    };
    let design = match choice {
        WristChoice::Builtin(design) => design,
        // 起動直後は、まだ読み込んでいないだけなので、代わりの文字盤を一瞬出さずに待つ（読み込むと再描画する）。
        WristChoice::Plugin(_) if plugins::starting(cx) => {
            return div().size(px(d)).into_any_element();
        }
        WristChoice::Plugin(name) => {
            let at = plugins::FaceTime {
                now,
                clock_hour: if f.hour12 { now.hour12().1 } else { now.hour() },
                period: period(now, f.hour12),
                date: f.date.to_string(),
                date_short: i18n::date_short(cx, now),
                awake: f.awake,
                leaving: awake.leaving,
                turns: f.hands(),
            };
            match plugins::face(name, &at, theme, d, cx) {
                Ok(face) => {
                    let face = div().size(px(d)).child(face);
                    let face = face.debug_selector(move || format!("dial-{name}"));
                    return face.into_any_element();
                }
                Err(_) => WristDesign::default(),
            }
        }
    };
    dial(design, &f).into_any_element()
}

/// 時刻 `now` の午前か午後か（`AM` / `PM`）。12時間で出す設定（`hour12`）でなければ `None`。組み込みのデザインは出さない。
fn period(now: DateTime<Local>, hour12: bool) -> Option<&'static str> {
    hour12.then(|| if now.hour12().0 { "PM" } else { "AM" })
}

/// 選ぶ画面（`ui::prefs::watch_faces`）に渡すプレビューと、選べるプラグインの文字盤。
pub const FACE_PREVIEW: ui::prefs::FacePreview = ui::prefs::FacePreview {
    draw: preview,
    plugins: plugin_faces,
};

/// 動いているプラグインの文字盤。
fn plugin_faces(cx: &App) -> Vec<ui::prefs::PluginFace> {
    let faces = plugins::faces(cx).into_iter();
    faces
        .filter_map(|f| {
            Some(ui::prefs::PluginFace {
                choice: WristChoice::plugin(&f.name)?,
                title: f.title.into(),
                kind: f.kind,
                bundled: f.bundled,
            })
        })
        .collect()
}

/// 文字盤の色: 画面のテーマによらず、地は黒（`card`）、文字と針は白（`neutral_text`）、アクセントはパーソナルカラー
/// （`accent_solid`。上に載せる `on_accent` も白か黒）。残りの役割（プラグインの文字盤が使う）はダークテーマの色。
pub fn theme(theme: &Theme) -> Theme {
    const WHITE: u32 = 0xffffffff;
    let light_on_accent = theme.on_accent >> 24 > 0x7f;
    let mut surfaces = theme.surfaces;
    surfaces.card = Default::default();
    Theme {
        surfaces,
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

/// 今日の `[時, 分, 秒]` に、AOD から通常の表示へ `awake` まで移った時点の [`preview`]。見た目を画像で
/// 確認するのに使う。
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
        .map(|d| theme.surfaces.card.apply(d, theme.card, 0.0))
        .rounded(px(radius::FULL))
        .child(draw(design, &theme, sample, d, awake.into(), cx))
}

/// 文字盤1枚を描画するためのコンテキスト。デザイン関数はこれのみを受け取る。
/// 寸法は基準の直径（[`BASE`]）を前提に記述し、[`Face::paint`] と [`Face::text`] が実際のサイズに変換する。
pub(crate) struct Face<'a> {
    pub theme: &'a Theme,
    pub now: DateTime<Local>,
    /// 現在の言語での日付。
    pub date: SharedString,
    /// 基準に対する縮尺。
    k: f32,
    /// 通常の表示へどこまで移ったか（0が AOD、1が通常）。デザインはこれで、AOD に無い要素の出し方を決める。
    pub awake: f32,
    /// 時の数字を12時間で出す（[`Self::clock`] が使う）。
    pub hour12: bool,
}

impl Face<'_> {
    /// 文字盤のフレーム。[`Self::paint`] と [`Self::text`] を、下から順に子に追加する。
    pub fn frame(&self) -> Div {
        div()
            .relative()
            .flex_none()
            .size(px(BASE * self.k))
            // 文字盤はグラフィカル要素。フォントサイズも直径に合わせて設定済みのため、全域のフォントサイズ・太字化には従わない（サイズは UI スケールで変化する）。
            .text_exact()
    }

    /// [`Self::awake`] のうち `from`〜`to` の区間の進み具合（0〜1）。要素ごとに区間をずらして、順に現れるようにする。
    pub fn phase(&self, from: f32, to: f32) -> f32 {
        ((self.awake - from) / (to - from)).clamp(0.0, 1.0)
    }

    /// 現在の時刻を chrono のフォーマットで取得する（`%H` / `%M` / `%S`）。時（`%H`、`%-H`）は、設定に合わせて12時間の数字になる。
    pub fn clock(&self, format: &str) -> String {
        if self.hour12 {
            let format = format.replace("%H", "%I").replace("%-H", "%-I");
            return self.now.format(&format).to_string();
        }
        self.now.format(format).to_string()
    }

    /// 時針・分針・秒針の向き（12時から時計回りの周の割合）。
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

    /// 文字を1か所に描画する。`text` は寸法も色も [`Text`] で決める。
    pub fn text(&self, text: Text) -> Div {
        let k = self.k;
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| text.paint(bounds, k, window, cx),
        );
        div().absolute().size_full().child(surface.size_full())
    }
}

/// 時針・分針・秒針の方向（12時から時計回りの周の割合0〜1）。時針は分で、分針は秒でスムーズに進む。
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

    /// 12時間の設定では、時の数字だけが12時間になる（0時台は12）。午前と午後は、組み込みのデザインには出さず、渡せるだけにする。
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
                k: 1.0,
                awake: 1.0,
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
