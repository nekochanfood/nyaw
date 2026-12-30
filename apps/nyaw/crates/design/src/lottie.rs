//! Lottie のアニメーションを再生する部品。`intro_logo("id").height(px(144.))` は、フルロゴのイントロ
//! （リポジトリルートの `assets/animations/logo-full`）を再生し、再生し終えたら、文字や耳やしっぽを押すとその部品が反応する。
//! 読み込みと描画はバックグラウンドスレッドで行う。進め方（[`Playback`]）は GPUI に依存しない。詳しくは AGENT.md。

use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, DispatchPhase, ElementId, IntoElement, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, Pixels, RenderImage, RenderOnce, Window, WindowId, canvas, div,
    img, prelude::*, px,
};
pub use lottie::Animation;

use crate::{Logo, Mode, drive};

/// フルロゴのイントロ。合成は、ロゴの外形（[`Logo::Full`] の viewBox）の四辺に [`MARGIN`] を足した大きさ。
fn source(mode: Mode) -> &'static str {
    match mode {
        Mode::Light => {
            include_str!("../../../../../assets/animations/logo-full/logo-full-light.json")
        }
        Mode::Dark => {
            include_str!("../../../../../assets/animations/logo-full/logo-full-dark.json")
        }
    }
}

/// 左耳が2回動いた後、右耳が動き始めるフレーム。
pub const RIGHT_EAR_FRAME: f64 = 120.0;

/// 背景の円と同じイージングで1秒かけて塗り替える。
pub fn intro_wipe(elapsed: Duration) -> f32 {
    use crate::animation::Motion;
    Motion::Gather.ease(elapsed.as_secs_f32().min(1.0))
}

/// イントロのロゴの今の状況。画面が、ほかの演出をロゴに合わせるのに読む（[`IntroLogo::watch`]）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IntroStatus {
    /// イントロを始めた時刻（[`drive::now`] の時計）。読み込み中は `None`。
    pub started: Option<Instant>,
    /// 読み込めず、静止画のロゴを出している。
    pub failed: bool,
    /// ポインターが、押すと反応する部品の上にある。
    pub over_part: bool,
}

/// [`IntroStatus`] を画面と部品で分け合う入れ物。ロゴを置き直すときは、画面が既定の値に戻す。
pub type IntroWatch = Rc<Cell<IntroStatus>>;

fn report(watch: &IntroWatch, change: impl FnOnce(&mut IntroStatus)) {
    let mut status = watch.get();
    change(&mut status);
    watch.set(status);
}

/// 合成の四辺の余白（`assets/animations/logo-full/build.mjs` の MARGIN）と、ロゴの外形の幅。
const MARGIN: f32 = 24.0;
const VIEW_BOX_WIDTH: f32 = 352.49;

/// 再生の進め方。イントロの区間を再生し、再生し終えたら（`ready`）、押された部品の反応の区間を再生する。
#[derive(Debug, Default)]
pub struct Playback {
    segment: Option<Segment>,
    /// イントロを始めた時刻。
    started: Option<Instant>,
    ready: bool,
    /// 表示するフレーム。
    frame: f64,
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    from: f64,
    to: f64,
    since: Instant,
    intro: bool,
}

impl Playback {
    /// イントロを始める。`animated` でなければ（動きのないテストなど）、再生し終えた状態から始める。
    pub fn start(&mut self, anim: &Animation, animated: bool, now: Instant) {
        if self.started.is_some() {
            return;
        }
        self.started = Some(now);
        let Some(intro) = anim.marker("intro") else {
            self.ready = true;
            self.frame = anim.in_point;
            return;
        };
        if animated {
            self.segment = Some(Segment {
                from: intro.start,
                to: intro.end(),
                since: now,
                intro: true,
            });
            self.frame = intro.start;
        } else {
            self.ready = true;
            self.frame = intro.end();
        }
    }

    /// 時計を `now` まで進める。区間を再生中なら `true`。動きを止めている間は、再生の途中でも区間の終端
    /// （イントロなら完成形のロゴ）へ移り、再生し終えた状態にする。
    pub fn advance(&mut self, frame_rate: f64, now: Instant) -> bool {
        let Some(seg) = self.segment else {
            return false;
        };
        if crate::animation::reduced() {
            self.frame = seg.to;
            self.segment = None;
            self.ready |= seg.intro;
            return false;
        }
        let frame = seg.from + now.saturating_duration_since(seg.since).as_secs_f64() * frame_rate;
        if frame >= seg.to {
            self.frame = seg.to;
            self.segment = None;
            self.ready |= seg.intro;
            return false;
        }
        self.frame = frame;
        true
    }

    /// 再生中の区間が `frame` に進むまで、`now` から待つ時間（丸めで手前のフレームにならないよう、0.1ms 長くする）。
    pub fn until(&self, frame: f64, frame_rate: f64, now: Instant) -> Duration {
        let Some(seg) = self.segment else {
            return Duration::ZERO;
        };
        let after = Duration::from_secs_f64((frame - seg.from).max(0.0) / frame_rate);
        (seg.since + after + Duration::from_micros(100)).saturating_duration_since(now)
    }

    /// 合成の座標 `(x, y)` が押された。イントロを再生し終えていて、部品（`cl` が `intro-hit <部品>`）に当たれば、
    /// その部品の反応の区間（`twitch-<部品>`）を始めて `true` を返す。
    pub fn press(&mut self, anim: &Animation, x: f64, y: f64, now: Instant) -> bool {
        // 動きを止めている間は、押しても反応の動きを始めない。
        if !self.ready || crate::animation::reduced() {
            return false;
        }
        let Some(class) = anim.hit(self.frame, x, y) else {
            return false;
        };
        let Some(marker) = class
            .strip_prefix("intro-hit ")
            .and_then(|part| anim.marker(&format!("twitch-{part}")))
        else {
            return false;
        };
        self.segment = Some(Segment {
            from: marker.start,
            // 終端のフレームは再生し終えたあとも表示する。最後の区間の終端は合成の外（`out_point`）で何も描かれないので、
            // その1フレーム手前で止める。
            to: marker.end().min(anim.out_point - 1.0),
            since: now,
            intro: false,
        });
        self.frame = marker.start;
        true
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    /// イントロを始めた時刻。
    pub fn started(&self) -> Option<Instant> {
        self.started
    }

    pub fn frame(&self) -> f64 {
        self.frame
    }
}

fn intro_gray(card: u32) -> u8 {
    // 背景とのコントラスト比を10:1にする。届かない場合は、差が大きい側の白か黒に寄せる。
    let y = crate::custom::luminance(card) + 0.05;
    let target = if y * y < 0.05 * 1.05 {
        y * 10.
    } else {
        y / 10.
    };
    let gray = (target - 0.05).clamp(0., 1.);
    palette::Srgb::<f32>::from_linear(palette::LinSrgb::new(gray, gray, gray))
        .into_format::<u8>()
        .red
}

fn silhouette(key: Key) -> Option<lottie::Pixmap> {
    static MONO: std::sync::OnceLock<Option<Animation>> = std::sync::OnceLock::new();
    let anim = MONO
        .get_or_init(|| {
            Animation::from_json(include_str!(
                "../../../../../assets/animations/logo-full/logo-full-mono.json"
            ))
            .ok()
        })
        .as_ref()?;
    let mut mono = anim.render(key.frame as f64, key.width, key.height)?;
    lottie::tint_gray(&mut mono, key.gray);
    Some(mono)
}

// 描画待ちでロゴが同じフレームのままでも、円は背景と同じ位置まで進める。
fn mask(result: &mut [u8], full: &[u8], w: usize, radius: f32) {
    let cx = w as f32 / 2.;
    let cy = (full.len() / (4 * w)) as f32 / 2.;
    for (y, row) in result.chunks_exact_mut(4 * w).enumerate() {
        let dy = y as f32 + 0.5 - cy;
        if dy.abs() >= radius {
            continue;
        }
        let dx = (radius * radius - dy * dy).sqrt();
        let left = (cx - dx).round() as usize;
        let right = w - left;
        if left < right {
            row[4 * left..4 * right]
                .copy_from_slice(&full[4 * (y * w + left)..4 * (y * w + right)]);
        }
    }
}

/// 描画済みの画像の内容（同じなら再描画しない）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    frame: i64,
    mode: Mode,
    gray: u8,
    width: u32,
    height: u32,
}

/// 部品の状態。アニメーションはテーマごとに一度だけ読む。
#[derive(Default)]
struct Player {
    light: Load,
    dark: Load,
    playback: Playback,
    image: Option<(Arc<RenderImage>, Key)>,
    wiping: bool,
    mono: Option<Arc<RenderImage>>,
    rendering: Option<Key>,
    /// 直近の `tick` の引数。画像が出来たとき、再描画を待たずに次フレームを生成するのに使う。
    last: Option<(Mode, (u32, u32), bool)>,
    /// 合成の画像を置いた範囲（ウィンドウの座標）。押した位置を合成の座標にするのに使う。
    stage: Bounds<Pixels>,
}

#[derive(Default)]
enum Load {
    #[default]
    Idle,
    Loading,
    Ready(Arc<Animation>),
    Failed,
}

impl Player {
    fn load(&mut self, mode: Mode) -> &mut Load {
        match mode {
            Mode::Light => &mut self.light,
            Mode::Dark => &mut self.dark,
        }
    }

    /// 毎回の描画で呼ぶ。読み込みと描画を必要に応じて始め、画像を差し替えるときに `window` の再描画を要求する。
    /// 再生中は次のフレームの画像を先に作り、その時刻になってから差し替える。
    fn tick(
        &mut self,
        mode: Mode,
        size: (u32, u32),
        animated: bool,
        window: WindowId,
        cx: &mut gpui::Context<Self>,
    ) {
        let anim = match self.load(mode) {
            Load::Ready(anim) => anim.clone(),
            Load::Loading | Load::Failed => return,
            load @ Load::Idle => {
                *load = Load::Loading;
                cx.spawn(async move |this, cx| {
                    let parsed = cx
                        .background_executor()
                        .spawn(async move { Animation::from_json(source(mode)) })
                        .await;
                    let _ = this.update(cx, |p, cx| {
                        *p.load(mode) = match parsed {
                            Ok(anim) => Load::Ready(Arc::new(anim)),
                            Err(e) => {
                                logger::warn!("cannot load the logo animation", error = e);
                                Load::Failed
                            }
                        };
                        cx.notify();
                        drive::redraw(window, cx);
                    });
                })
                .detach();
                return;
            }
        };
        self.last = Some((mode, size, animated));
        let now = drive::now();
        self.playback.start(&anim, animated, now);
        let playing = self.playback.advance(anim.frame_rate, now);
        if self.rendering.is_some() || size.0 == 0 || size.1 == 0 {
            return;
        }
        let mut key = Key {
            frame: self.playback.frame().floor() as i64,
            mode,
            gray: if self.wiping {
                intro_gray(crate::Theme::current(cx).card)
            } else {
                0
            },
            width: size.0,
            height: size.1,
        };
        let mut wait = Duration::ZERO;
        if playing && self.image.is_some() {
            // 表示中の画像が今のフレームと同じかどうかによらず、次のフレームを先に作る。今のフレームを作ると、画像が
            // 出来て表示される頃には次のフレームの時刻になっていて、常に1フレーム遅れ、再生成が続いてしまう。
            key.frame += 1;
            wait = self.playback.until(key.frame as f64, anim.frame_rate, now);
        } else if self.image.as_ref().is_some_and(|(_, shown)| *shown == key) {
            return;
        }
        self.rendering = Some(key);
        let wiping = self.wiping;
        let render = drive::not_before(wait, move || {
            let full = anim.render(key.frame as f64, key.width, key.height)?;
            let mono = wiping.then(|| silhouette(key)).flatten();
            Some((to_image(&full)?, mono.as_ref().and_then(to_image)))
        });
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { render() })
                .await;
            let _ = this.update(cx, |p, cx| {
                p.rendering = None;
                if let Some((image, mono)) = image {
                    p.mono = mono;
                    p.image = Some((image, key));
                }
                cx.notify();
                drive::redraw(window, cx);
                // 次のフレームは、画面が再描画されるのを待たずにここから生成を開始する。再描画を待つと、画像が出来て
                // から次の再描画までの待ちの分だけ周期が延び、表示周期の整数倍に切り上がって半分ほどの
                // フレームレートになる。
                if let Some((mode, size, animated)) = p.last {
                    p.tick(mode, size, animated, window, cx);
                }
            });
        })
        .detach();
    }

    /// ウィンドウの座標 `position` を、合成の座標にする。まだ読めていなければ `None`。
    fn locate(
        &mut self,
        mode: Mode,
        position: gpui::Point<Pixels>,
    ) -> Option<(Arc<Animation>, f64, f64)> {
        let Load::Ready(anim) = self.load(mode) else {
            return None;
        };
        let anim = anim.clone();
        let (w, h) = (
            f32::from(self.stage.size.width),
            f32::from(self.stage.size.height),
        );
        if w <= 0. || h <= 0. {
            return None;
        }
        let x = f32::from(position.x - self.stage.origin.x) / w * anim.width as f32;
        let y = f32::from(position.y - self.stage.origin.y) / h * anim.height as f32;
        Some((anim, x as f64, y as f64))
    }

    /// ウィンドウの座標 `position` が押された。反応を始めたら `true`。
    fn press(&mut self, mode: Mode, position: gpui::Point<Pixels>) -> bool {
        self.locate(mode, position)
            .is_some_and(|(anim, x, y)| self.playback.press(&anim, x, y, drive::now()))
    }

    /// ウィンドウの座標 `position` が、押すと反応する部品の上か（イントロの再生中でも、見えている部品なら `true`）。
    fn over_part(&mut self, mode: Mode, position: gpui::Point<Pixels>) -> bool {
        if !self.stage.contains(&position) {
            return false;
        }
        let frame = self.playback.frame();
        self.locate(mode, position)
            .is_some_and(|(anim, x, y)| anim.hit(frame, x, y).is_some())
    }
}

/// 描いた画像を、GPUI の画像にする。
pub fn to_image(pixmap: &lottie::Pixmap) -> Option<Arc<RenderImage>> {
    render_image(pixmap.width(), pixmap.height(), lottie::bgra(pixmap))
}

fn render_image(w: u32, h: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(crate::images::track(Arc::new(RenderImage::new(vec![
        image::Frame::new(buffer),
    ]))))
}

/// フルロゴのイントロの部品。高さで大きさを決め、幅は [`Logo::Full`] の縦横比から決める（静止画の [`crate::logo`] と同じ大きさ）。
/// 合成の余白の分は、外側へはみ出して描く。
#[derive(IntoElement)]
pub struct IntroLogo {
    id: ElementId,
    height: Pixels,
    watch: Option<IntroWatch>,
    wipe: f32,
}

pub fn intro_logo(id: impl Into<ElementId>) -> IntroLogo {
    IntroLogo {
        id: id.into(),
        height: px(crate::font_size::LG),
        watch: None,
        wipe: 1.0,
    }
}

impl IntroLogo {
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = height;
        self
    }

    /// 中央から広がる背景の円の内側だけに完成色を出す。
    pub fn wipe(mut self, progress: f32) -> Self {
        self.wipe = progress;
        self
    }

    /// 状況を `watch` に書き込む。
    pub fn watch(mut self, watch: IntroWatch) -> Self {
        self.watch = Some(watch);
        self
    }
}

impl RenderOnce for IntroLogo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mode = crate::Scheme::current(cx).mode;
        let animated = crate::drive::animated(cx);
        let width = self.height * Logo::Full.aspect();
        // 合成の大きさ（ロゴの外形に余白を足したもの）と、外形からのはみ出し
        let k = f32::from(width) / VIEW_BOX_WIDTH;
        let margin = px(MARGIN * k);
        let (stage_w, stage_h) = (width + margin * 2., self.height + margin * 2.);
        let scale = window.scale_factor();
        let size = (
            (f32::from(stage_w) * scale).ceil() as u32,
            (f32::from(stage_h) * scale).ceil() as u32,
        );

        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Player::default());
        let id = window.window_handle().window_id();
        let viewport = window.viewport_size();
        let radius =
            self.wipe * f32::from(viewport.width).hypot(f32::from(viewport.height)) * scale / 2.;
        let wiping = radius < (size.0 as f32).hypot(size.1 as f32) / 2. && self.wipe < 1.;
        state.update(cx, |p, cx| {
            p.wiping = wiping;
            p.tick(mode, size, animated, id, cx);
        });
        let (failed, started, image) = state.read_with(cx, |p, _| {
            let load = match mode {
                Mode::Light => &p.light,
                Mode::Dark => &p.dark,
            };
            // テーマを切り替えた直後は、新しいテーマの画像を描き終えるまで前の画像を出す（消えるよりちらつかない）
            (
                matches!(load, Load::Failed),
                p.playback.started(),
                p.image.as_ref().and_then(|(full, key)| {
                    let Some(mono) = p.mono.as_ref().filter(|_| wiping) else {
                        return Some(full.clone());
                    };
                    if radius == 0. {
                        return Some(mono.clone());
                    }
                    let mut pixels = mono.as_bytes(0)?.to_vec();
                    mask(&mut pixels, full.as_bytes(0)?, key.width as usize, radius);
                    render_image(key.width, key.height, pixels)
                }),
            )
        });
        if let Some(watch) = &self.watch {
            report(watch, |s| (s.started, s.failed) = (started, failed));
        }
        if failed {
            // 読めなければ静止画のロゴを出す
            return crate::logo(Logo::Full)
                .height(self.height)
                .into_any_element();
        }

        let stage_bounds = {
            let (state, hover) = (state.clone(), self.watch.map(|w| (w, state.clone())));
            canvas(
                move |bounds, _, cx| state.update(cx, |p, _| p.stage = bounds),
                move |_, _, window, _| {
                    let Some((watch, state)) = hover else {
                        return;
                    };
                    // ロゴより下に描いた部品（背景の丸）は、同じイベントをこの後で受け取る
                    let moved = watch.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let over = state.update(cx, |p, _| p.over_part(mode, e.position));
                            report(&moved, |s| s.over_part = over);
                        }
                    });
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, _| {
                        if phase == DispatchPhase::Bubble {
                            report(&watch, |s| s.over_part = false);
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };
        let stage = div()
            .id(self.id)
            .absolute()
            .left(-margin)
            .top(-margin)
            .w(stage_w)
            .h(stage_h)
            .child(stage_bounds)
            .children(image.map(|i| img(i).size_full()))
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                if state.update(cx, |p, _| p.press(mode, e.position)) {
                    crate::cue::emit(crate::cue::Cue::Touch, window, cx);
                    window.refresh();
                }
            });
        div()
            .relative()
            .flex_none()
            .w(width)
            .h(self.height)
            .child(stage)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ロゴの文字・耳・しっぽを押すと [`crate::cue::Cue::Touch`] を要求し、ロゴの外を押しても何も要求しない。
    #[gpui::test]
    fn touching_a_part_requests_a_cue(cx: &mut gpui::TestAppContext) {
        struct View;
        impl Render for View {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(intro_logo("logo").height(px(144.)))
            }
        }
        let (_, cx) = cx.add_window_view(|_, _| View);
        cx.run_until_parked();
        let mut press = |x: f32, y: f32| {
            let at = gpui::point(px(x), px(y));
            cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
            cx.update(|window, cx| crate::cue::take(window, cx))
                .into_iter()
                .map(|(cue, _)| cue)
                .collect::<Vec<_>>()
        };
        let row: Vec<_> = (0..40).flat_map(|i| press(8. * i as f32, 100.)).collect();
        assert!(!row.is_empty());
        assert!(row.iter().all(|cue| *cue == crate::cue::Cue::Touch));
        assert_eq!(press(600., 400.), []);
    }

    #[test]
    fn wipe_matches_background_on_every_intro_frame() {
        for scheme in [
            crate::Scheme::LIGHT,
            crate::Scheme::DARK,
            crate::Scheme::MIDNIGHT,
        ] {
            let mode = scheme.mode;
            let card = scheme.colors.card;
            let gray = intro_gray(card);
            let color = u32::from_be_bytes([gray, gray, gray, 255]);
            assert!((crate::contrast(card, color) - 10.).abs() < 0.05);
            let anim = Animation::from_json(source(mode)).unwrap();
            let last = anim.marker("intro").unwrap().end() as i64;
            let half = Duration::from_millis(500);
            for frame in 0..=last {
                let key = Key {
                    frame,
                    mode,
                    gray,
                    width: 401,
                    height: 199,
                };
                let mono = silhouette(key).unwrap();
                let full = anim.render(frame as f64, key.width, key.height).unwrap();
                let elapsed = Duration::from_secs_f64(frame as f64 / anim.frame_rate)
                    .saturating_sub(
                        Duration::from_secs_f64(RIGHT_EAR_FRAME / anim.frame_rate) - half,
                    );
                let radius = intro_wipe(elapsed) * 500.;
                let mut shown = mono.clone();
                mask(shown.data_mut(), full.data(), 401, radius);
                for (i, pixel) in shown.pixels().iter().enumerate() {
                    let x = (i % 401) as f32 - 200.;
                    let y = (i / 401) as f32 - 99.;
                    let expected = if x.hypot(y) < radius {
                        full.pixels()[i]
                    } else {
                        let p = mono.pixels()[i];
                        let c = (f32::from(p.alpha()) * f32::from(gray) / 255.).round() as u8;
                        assert_eq!([p.red(), p.green(), p.blue()], [c; 3]);
                        p
                    };
                    assert_eq!(*pixel, expected, "frame {frame} at {x},{y}");
                }
            }
        }
    }

    fn anim() -> Animation {
        Animation::from_json(source(Mode::Light)).unwrap()
    }

    #[test]
    fn right_ear_frame_matches_the_animation() {
        for mode in [Mode::Light, Mode::Dark] {
            let ear = source(mode).split(r#""nm":"earR""#).nth(1).unwrap();
            assert!(ear.contains(&format!(r#""t":{},"s":[0]"#, RIGHT_EAR_FRAME)));
            assert!(ear.contains(&format!(r#""t":{},"s":[16]"#, RIGHT_EAR_FRAME + 4.)));
        }
    }

    /// 合成の座標で、左の耳の上の点。
    const EAR: (f64, f64) = (86., 50.);

    #[test]
    fn presses_do_nothing_until_the_intro_ends() {
        let anim = anim();
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.start(&anim, true, t0);
        assert!(!p.ready());
        // イントロの途中（2秒）では耳がもう見えているが、押しても反応しない
        let mid = t0 + Duration::from_secs(2);
        assert!(p.advance(anim.frame_rate, mid));
        assert!(!p.press(&anim, EAR.0, EAR.1, mid));
        // イントロ（3秒）を過ぎたら反応する
        let end = t0 + Duration::from_millis(3100);
        assert!(!p.advance(anim.frame_rate, end));
        assert!(p.ready());
        assert_eq!(p.frame(), anim.marker("intro").unwrap().end());
        assert!(p.press(&anim, EAR.0, EAR.1, end));
        let twitch = anim.marker("twitch-earL").unwrap();
        assert_eq!(p.frame(), twitch.start);
        assert!(p.advance(anim.frame_rate, end + Duration::from_millis(100)));
        // 反応の区間を再生し終えると、そこで止まる
        assert!(!p.advance(anim.frame_rate, end + Duration::from_secs(1)));
        assert_eq!(p.frame(), twitch.end());
    }

    /// 動きを止めている間は、イントロの再生中でも完成形のロゴへ移り、押しても反応の動きを始めない。
    #[test]
    fn reduced_motion_shows_the_finished_logo_at_once() {
        let anim = anim();
        let (t0, end) = (Instant::now(), anim.marker("intro").unwrap().end());
        let mut p = Playback::default();
        p.start(&anim, true, t0);
        assert!(p.advance(anim.frame_rate, t0 + Duration::from_secs(1)));
        crate::animation::set_reduced(true);
        assert!(!p.advance(anim.frame_rate, t0 + Duration::from_secs(1)));
        assert!((p.ready(), p.frame()) == (true, end));
        assert!(!p.press(&anim, EAR.0, EAR.1, t0), "反応の動きは始めない");
        // 始めから止めているなら、再生を始めない。
        let mut q = Playback::default();
        q.start(&anim, false, t0);
        assert!((q.ready(), q.frame()) == (true, end));
        crate::animation::set_reduced(false);
        assert!(p.press(&anim, EAR.0, EAR.1, t0), "解除すれば反応する");
    }

    /// 待機時間のとおりに進めると、イントロの全フレームを1枚ずつスキップせず通り、合成の長さで終わる。
    #[test]
    fn waiting_until_each_frame_steps_through_every_frame() {
        let anim = anim();
        let t0 = Instant::now();
        let mut p = Playback::default();
        p.start(&anim, true, t0);
        let (mut now, mut steps) = (t0, 0);
        loop {
            let next = p.frame().floor() + 1.0;
            now += p.until(next, anim.frame_rate, now);
            let playing = p.advance(anim.frame_rate, now);
            assert_eq!(p.frame().floor(), next);
            steps += 1;
            if !playing {
                break;
            }
        }
        assert_eq!(steps, 180);
        assert!(p.ready());
        assert!((now - t0).as_secs_f64() - 3.0 < 0.001);
        assert_eq!(p.until(999.0, anim.frame_rate, now), Duration::ZERO);
    }

    /// どの部品の反応も、再生し終えると完成形のロゴが表示されたままになる（最後の区間の終端は、合成の外にある）。
    #[test]
    fn every_reaction_ends_on_the_whole_logo() {
        let anim = anim();
        let intro_end = anim.marker("intro").unwrap().end();
        let whole = anim.render(intro_end, 401, 199).unwrap();
        // コンポーネントごとに、押せる位置を1つ探す
        let mut parts = std::collections::BTreeMap::new();
        for y in (0..199).step_by(3) {
            for x in (0..401).step_by(3) {
                if let Some(class) = anim.hit(intro_end, f64::from(x), f64::from(y)) {
                    parts.entry(class).or_insert((f64::from(x), f64::from(y)));
                }
            }
        }
        assert_eq!(parts.len(), 10, "{parts:?}");
        for (part, (x, y)) in parts {
            let t0 = Instant::now();
            let mut p = Playback::default();
            p.start(&anim, false, t0);
            assert!(p.press(&anim, x, y, t0), "{part}");
            assert!(!p.advance(anim.frame_rate, t0 + Duration::from_secs(1)));
            let shown = anim.render(p.frame(), 401, 199).unwrap();
            assert!(shown.data() == whole.data(), "{part}: frame {}", p.frame());
        }
    }

    #[test]
    fn presses_outside_the_parts_do_nothing() {
        let anim = anim();
        let mut p = Playback::default();
        p.start(&anim, false, Instant::now());
        assert!(p.ready());
        assert!(!p.press(&anim, 5., 5., Instant::now()));
    }

    #[test]
    fn without_motion_it_starts_at_the_end_of_the_intro() {
        let anim = anim();
        let mut p = Playback::default();
        p.start(&anim, false, Instant::now());
        assert!(!p.advance(anim.frame_rate, Instant::now()));
        assert_eq!(p.frame(), anim.marker("intro").unwrap().end());
    }
}
