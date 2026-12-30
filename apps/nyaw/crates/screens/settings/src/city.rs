//! 街のパネル（イースターエッグ。コードネームは city）。情報画面のバージョンの行を続けて押すと現れる。
//! ウェブサイトのダウンロードページの空と街並み（`apps/web/src/download/` の `Sky.tsx`・`City.tsx`・`city.css`）の移植で、
//! 並び・色・動きをそろえる。サイトを変えたら合わせる。どの形も角丸の四角形なので、画像を使わずに描画する。

use std::time::{Duration, Instant};

use design::animation::{Curve, Ease};
use design::components::{self, PANEL_MARGIN};
use design::{Theme, drive, press};
use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Render, Window, canvas, fill, point, prelude::*, px, rgba, size,
};
use kernel::PanelId;
use kernel::vr::Vec2;
use ui::PanelSpec;

/// パネルを出すまでに続けて押す回数と、続けて押したとみなす間隔。
const TAPS: u32 = 7;
const TAP_GAP: Duration = Duration::from_secs(1);

/// 景色の大きさ（px）。幅は街並みと空の1周分で、サイトの SVG の1単位を 1px で描画する。
const WIDTH: f32 = 1200.0;
const HEIGHT: f32 = 720.0;
/// 影の余白を含むパネルの解像度（px）。
const PX: (u32, u32) = (
    (WIDTH + 2.0 * PANEL_MARGIN) as u32,
    (HEIGHT + 2.0 * PANEL_MARGIN) as u32,
);

const SKY: u32 = 0xeff1f5ff;
const CLOUD: u32 = 0xdce0e8ff;
/// 建物の色（並び順に繰り返す）と、小窓の色（消灯・点灯）。
const FAR_COLORS: [u32; 3] = [0xc9ccd5ff, 0xc1c4cfff, 0xd1d4dcff];
const NEAR_COLORS: [u32; 3] = [0x8c8fa1ff, 0x9ca0b0ff, 0x7c7f93ff];
const WINDOW: [u32; 2] = [0x5c5f77ff, 0x6c6f85ff];

/// 雲を並べる帯の高さ（px）。
const CLOUD_BAND: f32 = 288.0;
/// 雲の中心（x は幅、y は帯の高さに対する割合）と幅（px）、左・中央・右の円の半径と、中央の円の中心の x（雲の幅を120とした値）。
/// サイトは開くたびに乱数で形を決めるので、そのうちの1つを写した。
const CLOUDS: [[f32; 7]; 5] = [
    [0.12, 0.48, 161.0, 26.0, 34.0, 24.0, 66.0],
    [0.32, 0.23, 108.0, 21.0, 30.0, 21.0, 58.0],
    [0.51, 0.60, 164.0, 23.0, 30.0, 20.0, 63.0],
    [0.68, 0.30, 97.0, 25.0, 32.0, 25.0, 62.0],
    [0.90, 0.70, 102.0, 23.0, 33.0, 24.0, 63.0],
];

/// 奥の建物の左端、幅、高さ。
const FAR: [[f32; 3]; 13] = [
    [0.0, 143.0, 122.0],
    [140.0, 73.0, 176.0],
    [204.0, 121.0, 108.0],
    [305.0, 88.0, 154.0],
    [383.0, 123.0, 95.0],
    [505.0, 104.0, 191.0],
    [601.0, 66.0, 127.0],
    [655.0, 130.0, 102.0],
    [773.0, 102.0, 183.0],
    [866.0, 118.0, 114.0],
    [976.0, 70.0, 140.0],
    [1044.0, 111.0, 211.0],
    [1145.0, 55.0, 153.0],
];
/// 手前の建物の、小窓の列数と高さ。幅は列数で決まり、[`GAP`] を空けて並べると1周がちょうど [`WIDTH`] になる。
const NEAR: [(u32, u32); 10] = [
    (3, 198),
    (4, 105),
    (2, 158),
    (4, 213),
    (5, 131),
    (3, 156),
    (3, 83),
    (3, 144),
    (4, 212),
    (3, 115),
];
const GAP: f32 = 11.0;
/// 建物の角丸。縁から小窓までの余白も同じにする。
const RADIUS: f32 = 10.0;
/// 小窓の一辺と、並べる間隔。
const PANE: f32 = 17.0;
const PITCH: u32 = 30;
/// 登場時に行き過ぎても下端が見えないよう、建物を下に延ばす長さ。
const BELOW: u32 = 50;

/// 1周を流れる時間（秒）と、掴んで動かした量に対して動く割合。
const CLOUDS_FLOW: (f32, f32) = (225.0, 0.4);
const FAR_FLOW: (f32, f32) = (155.0, 0.6);
const NEAR_FLOW: (f32, f32) = (84.0, 1.0);

/// 掴むと街が動く範囲の高さ（px）。それより上を掴むと空が動く。
const TOWN: f32 = 260.0;
/// 放したあとに減速する時定数（秒）と、滑り出すのに必要な速さ（px/秒）。
const GLIDE: f32 = 0.325;
const GLIDE_FROM: f32 = 50.0;
/// 放す前にこれだけ止まっていたら滑らせない。
const STILL: Duration = Duration::from_millis(100);

/// 建物が下から出る動きと、その距離。左の建物から順に、右へ 1px ごとに `RISE_LAG` ミリ秒遅らせる。
const RISE: Curve = Curve::new(680, Ease::OutBack);
const RISE_FROM: f32 = 265.0;
const RISE_LAG: f32 = 49.0 * 23.0 / WIDTH;
/// 雲が右から現れる動きと、その距離、1つごとの遅れ（ミリ秒）。
const DRIFT_IN: Curve = Curve::new(1000, Ease::Bezier(0.0, 0.55, 0.45, 1.0));
const DRIFT_FROM: f32 = 90.0;
const DRIFT_LAG: f32 = 140.0;

/// バージョンの行を続けて押した回数。
#[derive(Default)]
pub(crate) struct Taps {
    count: u32,
    last: Option<Instant>,
}

impl Taps {
    /// 1回押す。[`TAPS`] 回続いたら `true` を返し、最初から数え直す。
    pub(crate) fn tap(&mut self) -> bool {
        let now = drive::now();
        if self.last.is_none_or(|at| now - at >= TAP_GAP) {
            self.count = 0;
        }
        self.last = Some(now);
        self.count += 1;
        let done = self.count == TAPS;
        if done {
            *self = Self::default();
        }
        done
    }
}

/// 設定画面 `from` の手前に開く。文字を出さないよう、ナビゲーションバーにもタイトルを付けない。
pub(crate) fn spec(from: PanelId) -> PanelSpec {
    PanelSpec::spawn(from, |_, _, _| City::new())
        .sized(Vec2::new(PX.0 as f32, PX.1 as f32) / 1000.0, PX)
}

/// 掴んで動かした量（px。右が正）。放したあとは、放した速さから減速しながら滑る。
#[derive(Clone, Copy)]
struct Pan {
    moved: f32,
    /// 放した速さ（px/秒）と時刻。
    speed: f32,
    released: Instant,
}

impl Pan {
    fn at(self, now: Instant) -> f32 {
        let since = (now - self.released).as_secs_f32();
        self.moved + self.speed * GLIDE * (1.0 - (-since / GLIDE).exp())
    }
}

/// 掴んでいる間の状態。
struct Held {
    /// 動かしている [`City::pans`] の番号。
    pan: usize,
    x: Pixels,
    at: Instant,
    /// 直近の速さ（px/秒）。
    speed: f32,
}

struct City {
    since: Instant,
    /// 空と街。
    pans: [Pan; 2],
    held: Option<Held>,
}

impl City {
    fn new() -> Self {
        let since = drive::now();
        let still = Pan {
            moved: 0.0,
            speed: 0.0,
            released: since,
        };
        Self {
            since,
            pans: [still; 2],
            held: None,
        }
    }

    fn grab(&mut self, at: Point<Pixels>) {
        let now = drive::now();
        let pan = usize::from(at.y >= px(PANEL_MARGIN + HEIGHT - TOWN));
        // 滑っている途中なら、その場で止める。
        self.pans[pan] = Pan {
            moved: self.pans[pan].at(now),
            speed: 0.0,
            released: now,
        };
        self.held = Some(Held {
            pan,
            x: at.x,
            at: now,
            speed: 0.0,
        });
    }

    fn drag(&mut self, x: Pixels) {
        let Some(held) = &mut self.held else { return };
        let now = drive::now();
        let dx = f32::from(x - held.x);
        let secs = (now - held.at).as_secs_f32().max(0.001);
        self.pans[held.pan].moved += dx;
        (held.x, held.at) = (x, now);
        held.speed = 0.6 * dx / secs + 0.4 * held.speed;
    }

    fn release(&mut self) {
        let Some(held) = self.held.take() else { return };
        let now = drive::now();
        if now - held.at < STILL && held.speed.abs() > GLIDE_FROM {
            let pan = &mut self.pans[held.pan];
            (pan.speed, pan.released) = (held.speed, now);
        }
    }
}

impl Render for City {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = drive::now();
        // 動きを止めている間は、登場し終えた最初の並びで止め、掴んでも動かさない。
        let animated = drive::animated(cx);
        let time = animated.then(|| (now - self.since).as_secs_f32());
        let [sky, town] = self.pans.map(|pan| pan.at(now));
        if animated {
            // 流れ続けるので装飾にあたるが、パネル全体が動く景色なので、頻度を落とさず毎フレーム描画する。
            drive::keep_drawing(window, cx);
        }
        let city = cx.entity();
        components::card_panel(&Theme::current(cx))
            .bg(rgba(SKY))
            .overflow_hidden()
            .clip_rounded()
            // タッチ操作でも、長押しを待たずに掴む。
            .on_mouse_move(|_, _, cx| press::immediate(cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    if drive::animated(cx) {
                        this.grab(e.position);
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |area, _, window, _| {
                        paint(area, time, [sky, town], window);
                        // 掴んだまま外へ出ても追えるよう、ウィンドウ全体で受ける。
                        let this = city.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            // 押していない移動は、もう片方の手のもの。
                            if phase.bubble() && e.pressed_button == Some(MouseButton::Left) {
                                this.update(cx, |this, _| this.drag(e.position.x));
                            }
                        });
                        let this = city.clone();
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble() && e.button == MouseButton::Left {
                                this.update(cx, |this, _| this.release());
                            }
                        });
                        window.on_mouse_event(move |e: &MouseExitEvent, phase, _, cx| {
                            if phase.bubble() && e.pressed_button == Some(MouseButton::Left) {
                                city.update(cx, |this, _| this.release());
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
    }
}

/// `at` px 流れた並びの、1周目を描く位置（-[`WIDTH`]〜0）と、その周の先頭が開いたときにあった位置。
fn lap_at(at: f32) -> (f32, f32) {
    (-at.rem_euclid(WIDTH), (at / WIDTH).floor() * WIDTH)
}

/// 登場から `time` 秒後の景色。`None` なら、登場し終えた最初の並び。`pans` は空と街を掴んで動かした量。
fn paint(area: Bounds<Pixels>, time: Option<f32>, pans: [f32; 2], window: &mut Window) {
    let entered = |curve: Curve, lag_ms: f32| {
        time.map_or(1.0, |t| {
            curve.ease(((t * 1000.0 - lag_ms) / curve.nominal_ms() as f32).clamp(0.0, 1.0))
        })
    };
    let [sky, town] = pans;
    let shift = |(secs, share): (f32, f32), pan: f32| {
        lap_at(WIDTH * time.unwrap_or(0.0) / secs - pan * share)
    };
    let tile = |window: &mut Window, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32| {
        let at = Bounds::new(area.origin + point(px(x), px(y)), size(px(w), px(h)));
        window.paint_quad(fill(at, rgba(color)).corner_radii(px(radius)));
    };
    // 流れて空いた右側を埋めるため、同じ並びを2周分描画する。
    let laps = [0.0, WIDTH];

    let (clouds, _) = shift(CLOUDS_FLOW, sky);
    for lap in laps {
        for (i, [x, y, width, left, top, right, middle]) in CLOUDS.into_iter().enumerate() {
            let shown = entered(DRIFT_IN, DRIFT_LAG * i as f32);
            // 重なった円が透けないよう、不透明度ではなく空の色から変える。
            let color = components::mix(SKY, CLOUD, shown);
            let unit = width / 120.0;
            let x = lap + x * WIDTH - width / 2.0;
            // 円の下端と底辺をそろえる。
            let bottom = y * CLOUD_BAND + top * unit;
            let by = point(px(clouds + DRIFT_FROM * (1.0 - shown)), px(0.0));
            window.with_translation(by, |window| {
                for (center, r) in [(left, left), (middle, top), (120.0 - right, right)] {
                    let d = 2.0 * r * unit;
                    let x = x + (center - r) * unit;
                    tile(window, x, bottom - d, d, d, r * unit, color);
                }
                let base = 18.0 * unit;
                let span = (120.0 - left - right) * unit;
                let x = x + left * unit;
                tile(window, x, bottom - base, span, base, 0.0, color);
            });
        }
    }

    // 建物は地面の下から上がる。順番は開いたときの位置で決め、途中で掴んで動かしても、上がった建物が上がり直さないようにする。
    // 開いたとき右の外にあった建物は最後に、左の外にあった建物は最初に、まとめて上げる。
    let rise = |x: f32| px(RISE_FROM * (1.0 - entered(RISE, RISE_LAG * x.clamp(0.0, WIDTH))));
    let (far, first) = shift(FAR_FLOW, town);
    for lap in laps {
        for (i, [x, width, height]) in FAR.into_iter().enumerate() {
            let x = lap + x;
            window.with_translation(point(px(far), rise(first + x)), |window| {
                let (y, h) = (HEIGHT - height, height + BELOW as f32);
                tile(window, x, y, width, h, RADIUS, FAR_COLORS[i % 3]);
            });
        }
    }
    let (near, first) = shift(NEAR_FLOW, town);
    for lap in laps {
        let mut x = lap;
        for (i, (columns, height)) in NEAR.into_iter().enumerate() {
            let width = 2.0 * RADIUS + PANE + ((columns - 1) * PITCH) as f32;
            window.with_translation(point(px(near), rise(first + x)), |window| {
                let (y, h) = (HEIGHT - height as f32, (height + BELOW) as f32);
                tile(window, x, y, width, h, RADIUS, NEAR_COLORS[i % 3]);
                let rows = (height + BELOW - RADIUS as u32).div_ceil(PITCH);
                for n in 0..rows * columns {
                    let lit = (n * 13 + i as u32 * 7 + n * n) % 17 < 6;
                    let pane_x = x + RADIUS + (PITCH * (n % columns)) as f32;
                    let pane_y = y + RADIUS + (PITCH * (n / columns)) as f32;
                    let color = WINDOW[usize::from(lit)];
                    tile(window, pane_x, pane_y, PANE, PANE, 3.0, color);
                }
            });
            x += width + GAP;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Page, Settings};
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use ui::PanelControl;

    #[gpui::test]
    fn pressing_the_version_again_and_again_opens_the_city(cx: &mut TestAppContext) {
        cx.update(ui::install);
        let (_, cx) = cx.add_window_view(|_, cx| {
            let settings = Settings {
                pages: vec![Page::About],
                ..Settings::new(0)
            };
            ui::PanelRoot::new(cx.new(|_| settings).into())
        });
        cx.simulate_resize(size(px(crate::PX.0 as f32), px(crate::PX.1 as f32)));
        cx.run_until_parked();
        let version = cx.debug_bounds("setting-version").unwrap().center();
        let opened_after = |presses: u32, cx: &mut VisualTestContext| {
            for _ in 0..presses {
                cx.simulate_click(version, Modifiers::none());
            }
            cx.update(|_, cx| cx.default_global::<PanelControl>().spawns.len())
        };
        assert_eq!(opened_after(TAPS - 1, cx), 0);
        drive::advance(TAP_GAP);
        assert_eq!(opened_after(TAPS - 1, cx), 0, "a pause starts over");
        assert_eq!(opened_after(1, cx), 1);
        assert_eq!(opened_after(1, cx), 1, "counts from the start again");
    }

    /// 掴んだ側だけが動き、止めてから放すとそこで止まり、払って放すと同じ向きに滑る。
    #[test]
    fn dragging_moves_the_grabbed_half_and_a_flick_glides() {
        drive::hold();
        let mut city = City::new();
        let after = |city: &City| city.pans.map(|pan| pan.at(drive::now()));
        let mut drag = |y: f32, pause: Duration| {
            city.grab(point(px(100.0), px(y)));
            drive::advance(Duration::from_millis(10));
            city.drag(px(140.0));
            drive::advance(pause);
            city.release();
            drive::advance(Duration::from_secs(5));
            after(&city)
        };
        let [sky, town] = drag(PANEL_MARGIN + HEIGHT - 1.0, STILL);
        assert_eq!([sky, town], [0.0, 40.0]);
        let [sky, town] = drag(PANEL_MARGIN + 1.0, Duration::ZERO);
        assert!(sky > 100.0, "glides on: {sky}");
        assert_eq!(town, 40.0);
    }

    /// 掴んで周の境目を越えても、画面に見えている建物が開いたときにあった位置は変わらない（登場をやり直さない）。
    #[test]
    fn crossing_a_lap_keeps_where_each_building_started() {
        for at in [-1300.0, -100.0, 0.0, 100.0, 1300.0] {
            let (left, first) = lap_at(at);
            assert!((-WIDTH..=0.0).contains(&left), "{at}");
            assert_eq!(first - left, at, "at the left edge of the view");
        }
    }

    #[test]
    fn one_lap_of_the_near_street_is_as_wide_as_the_view() {
        let width = |columns| 2.0 * RADIUS + PANE + ((columns - 1) * PITCH) as f32 + GAP;
        assert_eq!(
            NEAR.map(|(columns, _)| width(columns)).iter().sum::<f32>(),
            WIDTH
        );
    }
}
