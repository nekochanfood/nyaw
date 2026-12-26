//! 最初の画面の背景の丸。ウェブサイトのランディングページの「Bubbles」（`apps/web/src/bubbles/`）の移植で、
//! 並び・イントロ・常時の回転・ポインターとクリックへの反応・数値をそろえる。サイトを変えたら合わせる。
//!
//! 事前に計算したアニメーション（Lottie）にはしない。反応はポインターの位置から丸ごとのずれを毎フレーム求めるので、
//! 時間軸の決まったアニメーションでは表せない。丸は角丸の四角形として GPU が描くので、画像を作る処理もいらない。

mod field;

use std::{
    f32::consts::TAU,
    hash::{BuildHasher, RandomState},
    time::{Duration, Instant},
};

use design::animation::Motion as Ease;
use design::{IntroWatch, drive};
use gpui::{
    App, Bounds, ContentMask, DispatchPhase, IntoElement, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce, Window, canvas, fill,
    point, prelude::*, px, rgba, size,
};

use field::{Body, Kick};

/// 円1つ。座標はフルロゴ（`assets/logos/Logo_Full_*.svg`）の SVG のもの。
pub(crate) struct Bubble {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    /// 濃いほうの色か。
    strong: bool,
}

const fn bubble(x: f32, y: f32, r: f32, strong: bool) -> Bubble {
    Bubble { x, y, r, strong }
}

/// 並び（`apps/web/src/bubbles/circles.ts`）。パネルは横長の 4:3 なので、サイトの縦長の画面向けの並びは持たない。
pub(crate) const BUBBLES: [Bubble; 14] = [
    bubble(141.2, 151.3, 54.14, true),
    bubble(213.0, -25.0, 54.14, true),
    bubble(304.4, 60.6, 54.14, true),
    bubble(26.1, 90.6, 54.14, true),
    bubble(225.1, 109.0, 28.28, false),
    bubble(129.6, 31.2, 28.28, true),
    bubble(274.2, 142.3, 21.84, true),
    bubble(69.7, 15.5, 21.84, true),
    bubble(176.0, 71.0, 21.12, false),
    bubble(325.8, 148.2, 21.12, false),
    bubble(222.5, 184.0, 21.12, false),
    bubble(128.8, -34.0, 20.34, true),
    bubble(107.0, 78.9, 15.33, false),
    bubble(219.3, 56.6, 15.33, false),
];

/// フルロゴの viewBox の大きさと、ロゴの中心（並びはここをパネルの中央に合わせる）。
const VIEW_BOX: (f32, f32) = (352.49, 150.19);
const CENTER: (f32, f32) = (176.245, 75.095);
/// 濃さ（背景上に透かす不透明度、0〜255）。20% と10%。
const STRONG: u8 = 51;
const SOFT: u8 = 26;
/// イントロで円が集まり始める位置の、配置位置から外向きの距離（ロゴの座標）。
const TRAVEL: f32 = 300.0;
/// イントロで、中央に近い円から順に遅らせる時間。
const STAGGER: Duration = Duration::from_millis(50);
/// 常時の回転の1周（秒）。
const TURN_SECS: f32 = 120.0;

fn from_center(b: &Bubble) -> f32 {
    (b.x - CENTER.0).hypot(b.y - CENTER.1)
}

/// イントロで入る順番。中央に近い円が先で、0から数える。
fn order(b: &Bubble) -> u32 {
    let distance = from_center(b);
    BUBBLES
        .iter()
        .filter(|other| from_center(other) < distance)
        .count() as u32
}

/// イントロを始めてから、全部の丸が入り終えるまでの時間。
pub(crate) fn entrance() -> Duration {
    let last = BUBBLES.len() as u32 - 1;
    design::animation::scaled_duration(STAGGER) * last
        + Duration::from_millis(Ease::Gather.duration_ms().max(Ease::Orbit.duration_ms()))
}

/// `(x, y)` を原点のまわりに `angle`（ラジアン。画面の座標では時計回り）回す。
fn rotate((x, y): (f32, f32), angle: f32) -> (f32, f32) {
    let (sin, cos) = angle.sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

/// 円の層の状態。画面を再配置すると再生成し、回る向きも再決定する。
struct Layer {
    /// 回る向き。1が時計回り。
    turn: f32,
    /// 置いた時刻（常時の回転の起点）。
    since: Instant,
    /// 直前に進めた時刻。
    last: Instant,
    bodies: [Body; BUBBLES.len()],
    /// 描く範囲の左上から見たポインターの位置。
    pointer: Option<(f32, f32)>,
    /// 描く範囲の大きさ（直前の描画）。
    area: (f32, f32),
    /// 操作に応える（直前の描画）。
    ready: bool,
    pressed: bool,
    /// これから届く波（届く時刻、丸の番号、波）。
    waves: Vec<(Instant, usize, Kick)>,
}

impl Layer {
    fn new(now: Instant, turn: f32) -> Self {
        Self {
            turn,
            since: now,
            last: now,
            bodies: Default::default(),
            pointer: None,
            area: (0.0, 0.0),
            ready: false,
            pressed: false,
            waves: Vec::new(),
        }
    }

    /// 常時の回転の、今の角度。
    fn spin(&self, now: Instant) -> f32 {
        let turns = now.saturating_duration_since(self.since).as_secs_f32() / TURN_SECS;
        self.turn * TAU * turns.fract()
    }

    /// 描く範囲の位置を、回している層の中の位置にする。
    fn to_layer(&self, (x, y): (f32, f32), spin: f32) -> (f32, f32) {
        let center = (self.area.0 / 2.0, self.area.1 / 2.0);
        let (x, y) = rotate((x - center.0, y - center.1), -spin);
        (x + center.0, y + center.1)
    }

    /// `now` まで進め、円ごとの描画位置（中心と半径。描画範囲の左上から）を返す。2つ目は毎フレーム再描画するか。
    /// `entered` はイントロを始めてからの時間（`None` は始める前）。`still` なら配置位置で止める。
    fn advance(
        &mut self,
        area: (f32, f32),
        now: Instant,
        entered: Option<Duration>,
        interactive: bool,
        still: bool,
    ) -> ([(f32, f32, f32); BUBBLES.len()], bool) {
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .min(1.0 / 30.0);
        self.last = now;
        self.area = area;
        // 並びはロゴの座標の1を `u` px にして、描画範囲を覆うまで拡大し、中央を合わせる（はみ出した分はクリップされる）
        let u = (area.0 / VIEW_BOX.0).max(area.1 / VIEW_BOX.1);
        let center = (area.0 / 2.0, area.1 / 2.0);
        for (body, b) in self.bodies.iter_mut().zip(&BUBBLES) {
            body.x = center.0 + (b.x - CENTER.0) * u;
            body.y = center.1 + (b.y - CENTER.1) * u;
            body.r = b.r * u;
        }
        let arrived = still || entered.is_some_and(|t| t >= entrance());
        self.ready = interactive && arrived;
        let bodies = &mut self.bodies;
        self.waves.retain(|&(at, i, kick)| {
            if at > now {
                return true;
            }
            bodies[i].vx += kick.vx;
            bodies[i].vy += kick.vy;
            false
        });
        let spin = if still { 0.0 } else { self.spin(now) };
        let pointer = self
            .pointer
            // 動きを止めている間は、ポインターに押されて円が動くこともない。
            .filter(|_| self.ready && !design::animation::reduced())
            .map(|p| self.to_layer(p, spin));
        let moving = field::step(&mut self.bodies, pointer, dt);

        let discs = std::array::from_fn(|i| {
            let (b, body) = (&BUBBLES[i], self.bodies[i]);
            let mut at = (body.x - center.0, body.y - center.1);
            if !still {
                // イントロ: 外向きに離れた位置から集まりながら、中央を軸に、常時の回転と同じ向きに90度回り込む
                let progress = |motion: Ease| {
                    let waited = entered
                        .unwrap_or_default()
                        .saturating_sub(design::animation::scaled_duration(STAGGER) * order(b));
                    let p = motion.progress(waited);
                    motion.ease(p.min(1.0))
                };
                let far = TRAVEL * u * (1.0 - progress(Ease::Gather)) / from_center(b);
                at.0 += (b.x - CENTER.0) * far;
                at.1 += (b.y - CENTER.1) * far;
                at = rotate(at, -self.turn * TAU / 4.0 * (1.0 - progress(Ease::Orbit)));
            }
            let (x, y) = rotate((at.0 + body.dx, at.1 + body.dy), spin);
            (x + center.0, y + center.1, body.r)
        });
        let entering = !still && entered.is_some() && !arrived;
        (discs, entering || moving || !self.waves.is_empty())
    }

    /// 描く範囲の位置 `at` を押した。そこから波が広がって、丸が少し押される。
    /// 動きを止めている間は、波を起こさない。
    fn press(&mut self, at: (f32, f32), now: Instant) {
        if !self.ready || design::animation::reduced() {
            return;
        }
        let from = self.to_layer(at, self.spin(now));
        for (i, body) in self.bodies.iter().enumerate() {
            let kick = field::wave(body, from);
            self.waves
                .push((now + Duration::from_secs_f32(kick.delay), i, kick));
        }
    }
}

/// 背景の円。親いっぱい（`absolute`）に描画するので、子要素より先に配置する。
#[derive(IntoElement)]
pub(crate) struct Bubbles {
    /// 円の色（不透明度は円ごとの濃さに置き換える）。
    pub color: u32,
    /// イントロを始める時刻。`None` は、まだ外で待つ。
    pub start: Option<Instant>,
    /// 操作に応えてよい（円のイントロの間は、この値によらず応えない）。
    pub interactive: bool,
    /// ロゴの要素上の操作は、ロゴのもの。
    pub logo: IntroWatch,
}

impl RenderOnce for Bubbles {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("setup-bubbles", cx, |_, _| {
            let random = RandomState::new().hash_one(0u8);
            Layer::new(drive::now(), if random & 1 == 0 { 1.0 } else { -1.0 })
        });
        let Bubbles {
            color,
            start,
            interactive,
            logo,
        } = self;
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, cx| {
                // 動きのないとき（テスト）は、配置位置で止める
                let still = !drive::animated(cx);
                let now = drive::now();
                let entered = start
                    .filter(|&at| at <= now)
                    .map(|at| now.duration_since(at));
                let area = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let (discs, busy) = state.update(cx, |layer, _| {
                    layer.advance(area, now, entered, interactive, still)
                });
                // 隣の画面（画面の遷移の間に並ぶ）へはみ出さない
                window.with_content_mask(
                    Some(ContentMask {
                        bounds,
                        ..Default::default()
                    }),
                    |window| {
                        for (&(x, y, r), b) in discs.iter().zip(&BUBBLES) {
                            let disc = Bounds::new(
                                bounds.origin + point(px(x - r), px(y - r)),
                                size(px(r * 2.0), px(r * 2.0)),
                            );
                            let alpha = if b.strong { STRONG } else { SOFT };
                            window.paint_quad(
                                fill(disc, rgba(color & !0xff | u32::from(alpha)))
                                    .corner_radii(px(r)),
                            );
                        }
                    },
                );
                if still {
                    return;
                }
                if busy {
                    drive::keep_drawing(window, cx);
                } else {
                    // 常時の回転。1回の動きはわずかなので、装飾の頻度で足りる
                    drive::keep_drawing_decor(window, cx);
                }
                listen(window, bounds, state, logo);
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

/// ポインターと押下を円の層に伝える。円は子要素より先に描画するので、ロゴ（[`design::IntroStatus::over_part`] を書く側）
/// より後に同じイベントを受け取る。
fn listen(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    state: gpui::Entity<Layer>,
    logo: IntroWatch,
) {
    // 描く範囲の左上から見た位置。範囲の外と、ロゴの部品の上なら `None`
    let local = move |at: Point<Pixels>, logo: &IntroWatch| {
        (bounds.contains(&at) && !logo.get().over_part).then(|| {
            let at = at - bounds.origin;
            (f32::from(at.x), f32::from(at.y))
        })
    };
    let (layer, watch) = (state.clone(), logo.clone());
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            let at = local(e.position, &watch);
            layer.update(cx, |layer, _| layer.pointer = at);
        }
    });
    let layer = state.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            layer.update(cx, |layer, _| {
                layer.pointer = None;
                layer.pressed = false;
            });
        }
    });
    let layer = state.clone();
    window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
            let inside = bounds.contains(&e.position);
            layer.update(cx, |layer, _| layer.pressed = inside);
        }
    });
    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
            let at = local(e.position, &logo);
            state.update(cx, |layer, _| {
                if std::mem::take(&mut layer.pressed)
                    && let Some(at) = at
                {
                    layer.press(at, drive::now());
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f32, f32) = (1152.0, 864.0);

    /// 丸は層ごと一緒に回るので、置いた位置で離れていれば重ならない。
    #[test]
    fn they_do_not_touch() {
        for (i, a) in BUBBLES.iter().enumerate() {
            for b in &BUBBLES[i + 1..] {
                assert!((a.x - b.x).hypot(a.y - b.y) > a.r + b.r);
            }
        }
    }

    /// 内側の丸が先に動けば、イントロの途中で丸どうしが置いた位置より近づくことはない。
    #[test]
    fn the_intro_order_goes_from_the_center_out() {
        let mut by_order: Vec<_> = BUBBLES.iter().collect();
        by_order.sort_by_key(|b| order(b));
        assert!(by_order.is_sorted_by(|a, b| from_center(a) <= from_center(b)));
        let orders: Vec<_> = by_order.iter().map(|b| order(b)).collect();
        assert_eq!(orders, (0..BUBBLES.len() as u32).collect::<Vec<_>>());
    }

    fn outside(&(x, y, r): &(f32, f32, f32)) -> bool {
        x + r < 0.0 || y + r < 0.0 || x - r > AREA.0 || y - r > AREA.1
    }

    /// イントロの前は全部の円が範囲の外で待ち、終われば配置位置（回転の分を除く）に着く。
    #[test]
    fn the_intro_brings_them_in_from_outside() {
        let t0 = Instant::now();
        for turn in [1.0, -1.0] {
            let mut layer = Layer::new(t0, turn);
            let (waiting, busy) = layer.advance(AREA, t0, None, true, false);
            assert!(waiting.iter().all(outside), "{waiting:?}");
            assert!(!busy);
            let (_, busy) = layer.advance(AREA, t0, Some(entrance() / 2), true, false);
            assert!(busy);
            let (arrived, busy) = layer.advance(AREA, t0, Some(entrance()), true, false);
            assert!(!busy);
            let (still, _) = layer.advance(AREA, t0, None, true, true);
            for (a, s) in arrived.iter().zip(&still) {
                assert!((a.0 - s.0).hypot(a.1 - s.1) < 0.5, "{a:?} {s:?}");
            }
        }
    }

    /// 動きを止めている間は、押しても波は起きない。
    #[test]
    fn reduced_motion_stops_the_wave() {
        let t0 = Instant::now();
        let mut layer = Layer::new(t0, 1.0);
        layer.advance(AREA, t0, Some(entrance()), true, false);
        design::animation::set_reduced(true);
        layer.press((100.0, 100.0), t0);
        assert!(layer.waves.is_empty());
        design::animation::set_reduced(false);
        layer.press((100.0, 100.0), t0);
        assert_eq!(layer.waves.len(), BUBBLES.len());
    }

    /// 丸のイントロの間と、画面が許さない間は、押しても波は起きない。
    #[test]
    fn presses_make_a_wave_only_when_ready() {
        let t0 = Instant::now();
        let mut layer = Layer::new(t0, 1.0);
        for (entered, interactive) in [(entrance() / 2, true), (entrance(), false)] {
            layer.advance(AREA, t0, Some(entered), interactive, false);
            layer.press((100.0, 100.0), t0);
            assert!(layer.waves.is_empty());
        }
        layer.advance(AREA, t0, Some(entrance()), true, false);
        layer.press((100.0, 100.0), t0);
        assert_eq!(layer.waves.len(), BUBBLES.len());
        let later = t0 + Duration::from_secs(1);
        let (_, busy) = layer.advance(AREA, later, Some(entrance()), true, false);
        assert!(busy && layer.waves.is_empty());
    }
}
