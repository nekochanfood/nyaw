//! ダッシュボードのスタイルの選択（[`dashboard_styles`]）と、その図にする縮図。縮図は今の配色で Lottie を組み、開閉の間だけ
//! フレームを更新する。
use design::{
    Theme, components, drive,
    lottie::{Animation, to_image},
};
use gpui::{App, Div, SpringConfig, SpringState, Window, div, img, prelude::*, px};
use preferences::{DashboardStyle, Preference};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const W: u32 = 240;
const H: u32 = 176;
const FPS: u32 = 60;
const LOOP: u32 = 240;
const CLOSE: u32 = 108;
const OPEN: u32 = 138;
const REST: u32 = 192;

/// ダッシュボードのスタイルの選択（`setting-style-immersive` / `setting-style-compact`）。押すとすぐに切り替わり、押したほうの
/// 縮図を閉じる動きから再生し直す。もう片方の再生は続ける。
pub fn dashboard_styles(window: &mut Window, cx: &mut App) -> Div {
    let theme = Theme::current(cx);
    let now = preferences::get(cx).dashboard_style;
    let playback = window.use_keyed_state("setting-style-playback", cx, |_, _| Playback::new());
    let choices = DashboardStyle::ALL.map(|style| {
        let (id, label) = match style {
            DashboardStyle::Immersive => (
                "setting-style-immersive",
                "settings.dashboard.styles.immersive",
            ),
            DashboardStyle::Compact => {
                ("setting-style-compact", "settings.dashboard.styles.compact")
            }
        };
        let graphic = preview(style, *playback.read(cx), theme, window, cx);
        let playback = playback.clone();
        components::choice(&theme, id, now == style, graphic, i18n::t(cx, label)).on_click(
            move |_, window, cx| {
                preferences::set(Preference::DashboardStyle(style), cx);
                playback.update(cx, |p, cx| {
                    p.replay(style, drive::now());
                    cx.notify();
                });
                window.refresh();
            },
        )
    });
    components::choice_grid(&theme, 2, choices)
}

/// 縮図ごとの再生の開始時刻。
#[derive(Clone, Copy)]
struct Playback {
    immersive: Instant,
    compact: Instant,
}

impl Playback {
    fn new() -> Self {
        // 初めは両方を同期する。
        let now = drive::now();
        Self {
            immersive: now,
            compact: now,
        }
    }

    fn replay(&mut self, style: DashboardStyle, now: Instant) {
        let start = match style {
            DashboardStyle::Immersive => &mut self.immersive,
            DashboardStyle::Compact => &mut self.compact,
        };
        *start = now - Duration::from_secs_f64(CLOSE as f64 / FPS as f64);
    }

    fn start_for(self, style: DashboardStyle) -> Instant {
        match style {
            DashboardStyle::Immersive => self.immersive,
            DashboardStyle::Compact => self.compact,
        }
    }
}

fn preview(
    style: DashboardStyle,
    playback: Playback,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let id = match style {
        DashboardStyle::Immersive => "immersive-preview",
        DashboardStyle::Compact => "compact-preview",
    };
    let state = window.use_keyed_state(id, cx, |_, _| {
        (
            theme,
            animation(style, theme),
            None::<((u32, f32), std::sync::Arc<gpui::RenderImage>)>,
        )
    });
    let image = state.update(cx, |(drawn, anim, last), cx| {
        // 表示したままテーマが変わったら、新しい配色で再生成する。
        if *drawn != theme {
            (*drawn, *anim, *last) = (theme, animation(style, theme), None);
        }
        let mut frame = 0;
        if drive::animated(cx) {
            let start = playback.start_for(style);
            let elapsed = drive::now().saturating_duration_since(start);
            let total = (elapsed.as_secs_f64() * FPS as f64) as u64;
            frame = (total % LOOP as u64) as u32;
            if (CLOSE..REST).contains(&frame) {
                drive::keep_drawing_decor(window, cx);
            } else {
                let next =
                    total - frame as u64 + u64::from(CLOSE + if frame >= REST { LOOP } else { 0 });
                drive::draw_at(
                    start + Duration::from_secs_f64(next as f64 / FPS as f64),
                    window,
                    cx,
                );
                frame = 0;
            }
        }
        let scale = window.scale_factor();
        if let Some((key, image)) = last.as_ref()
            && *key == (frame, scale)
        {
            return Some(image.clone());
        }
        let pixels = anim.render(
            frame as f64,
            (W as f32 * scale).round() as u32,
            (H as f32 * scale).round() as u32,
        )?;
        let image = to_image(&pixels)?;
        *last = Some(((frame, scale), image.clone()));
        Some(image)
    });
    div()
        .w(px(W as f32))
        .h(px(H as f32))
        .flex_none()
        .children(image.map(|i| img(i).size_full()))
}

fn shape(color: u32, x: f32, y: f32, w: f32, h: f32, radius: f32, angle: f32) -> Value {
    let [r, g, b, a] = color.to_be_bytes().map(|v| v as f32 / 255.);
    json!({"ty":"gr","it":[
        {"ty":"rc","p":{"k":[0,0]},"s":{"k":[w,h]},"r":{"k":radius}},
        {"ty":"fl","c":{"k":[r,g,b,1]},"o":{"k":100.*a}},
        {"ty":"tr","p":{"k":[x,y]},"r":{"k":angle}}
    ]})
}

// 原点を支点に縮める。文字盤のボタンは縁へ、設定画面はバーへ戻る。
fn layer(style: DashboardStyle, shapes: Vec<Value>, origin: [f32; 2], rank: Option<u32>) -> Value {
    let scale = match rank {
        None => json!({"k":[100,100]}),
        Some(rank) => {
            let spring = SpringConfig::new(440., 28., 1.);
            let delay = rank as f32 * 0.030 * FPS as f32;
            let mut keys = Vec::new();
            for (start, opening) in [(CLOSE as f32, false), (OPEN as f32 + delay, true)] {
                for i in 0..=30 {
                    let t = i as f32 / FPS as f32;
                    let response = |time| spring.step(SpringState::default(), 100., time).position;
                    let scale = if opening {
                        if i == 30 { 100. } else { response(t) }
                    } else if i == 0 {
                        100.
                    } else if style == DashboardStyle::Compact {
                        // ばねを逆再生し、450ms かけて文字盤の縁に引き込む。
                        response((0.45 - t).max(0.) * 0.6)
                    } else {
                        (100. - response(t)).max(0.)
                    };
                    keys.push(json!({"t":start+i as f32,"s":[scale,scale]}));
                    if !opening && scale == 0. {
                        break;
                    }
                }
            }
            json!({"a":1,"k":keys})
        }
    };
    json!({"ty":4,"ip":0,"op":LOOP,"ks":{"p":{"k":origin},"s":scale},"shapes":shapes})
}

fn animation(style: DashboardStyle, theme: Theme) -> Animation {
    let accent = theme.accent_solid;
    let mut layers = Vec::new();
    let layer = |shapes, origin, rank| layer(style, shapes, origin, rank);
    match style {
        DashboardStyle::Immersive => {
            let origin = [120., 154.];
            // 設定は 4:3。サイドバーは全幅の 320/1024。
            let mut panel = vec![shape(accent, -74., -92., 3., 14., 1.5, 0.)];
            for (i, width) in [26., 30., 22., 28.].into_iter().enumerate() {
                panel.push(shape(
                    theme.control,
                    -68. + width / 2.,
                    -112. + i as f32 * 20.,
                    width,
                    5.,
                    2.5,
                    0.,
                ));
            }
            for (y, on) in [(-116., true), (-82., false), (-48., true)] {
                let (track, knob, x) = if on {
                    (accent, theme.on_accent, 62.)
                } else {
                    (theme.track, theme.card, 52.)
                };
                panel.push(shape(knob, x, y, 8., 8., 4., 0.));
                panel.push(shape(track, 57., y, 22., 12., 6., 0.));
                panel.push(shape(theme.card, 25., y, 96., 28., 6., 0.));
            }
            panel.push(shape(theme.sidebar, -55., -82., 50., 120., 11., 0.));
            panel.push(shape(theme.sidebar, -40., -82., 20., 120., 0., 0.));
            panel.push(shape(theme.background, 0., -82., 160., 120., 11., 0.));
            // バーを手前に固定し、開閉に合わせて対象ボタンの強調色だけを重ねる。
            let mut active = layer(vec![shape(accent, 20., 0., 16., 16., 8., 0.)], origin, None);
            active["ks"]["o"] = json!({"a":1,"k":[
                {"t":CLOSE,"s":[100]}, {"t":CLOSE+9,"s":[0]},
                {"t":OPEN,"s":[0]}, {"t":OPEN+9,"s":[100]}
            ]});
            layers.push(active);
            let mut bar = Vec::new();
            for (i, x) in [-58., -30., -2., 20., 39., 58.].into_iter().enumerate() {
                let width = if i == 1 { 34. } else { 16. };
                bar.push(shape(theme.control, x, 0., width, 16., 8., 0.));
            }
            bar.push(shape(theme.background, 0., 0., 144., 28., 14., 0.));
            layers.push(layer(bar, origin, None));
            layers.push(layer(panel, origin, Some(0)));
        }
        DashboardStyle::Compact => {
            let origin = [120., 88.];
            let mut face = vec![shape(accent, 0., 0., 6., 6., 3., 0.)];
            for (angle, len, width, color) in [
                (-55.5_f32, 27., 4., 0xffffffff),
                (54., 39., 4., 0xffffffff),
                (216., 46., 2., accent),
            ] {
                let (s, c) = angle.to_radians().sin_cos();
                face.push(shape(
                    color,
                    s * len / 2.,
                    -c * len / 2.,
                    width,
                    len,
                    width / 2.,
                    angle,
                ));
            }
            for i in 0..12 {
                let angle = i as f32 * 30.;
                let (s, c) = angle.to_radians().sin_cos();
                face.push(shape(0xffffffff, 48. * s, -48. * c, 2.5, 8., 1.25, angle));
            }
            face.push(shape(0x000000ff, 0., 0., 108., 108., 54., 0.));
            layers.push(layer(face, origin, None));
            // compose/ring.rs と同じ弦長と時計回りの順序。文字盤の直径は300から108に縮小する。
            let step = 2. * (62_f32 / 378.).asin();
            for i in 0..6 {
                let angle = if i < 3 {
                    (1. - i as f32) * step
                } else {
                    std::f32::consts::PI + (4. - i as f32) * step
                };
                let (s, c) = angle.sin_cos();
                let color = if i == 3 { accent } else { theme.control };
                layers.push(layer(
                    vec![shape(color, 22. * s, 22. * c, 19.44, 19.44, 9.72, 0.)],
                    [origin[0] + 46. * s, origin[1] + 46. * c],
                    Some(i),
                ));
            }
        }
    }
    let source = json!({"v":"5.12.2","w":W,"h":H,"fr":FPS,"ip":0,"op":LOOP,"layers":layers});
    Animation::from_json(&source.to_string()).expect("dashboard style Lottie")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressing_a_card_restarts_only_that_card() {
        use DashboardStyle::{Compact, Immersive};
        let mut playback = Playback::new();
        let start = playback.immersive;
        assert_eq!(playback.start_for(Compact), playback.start_for(Immersive));
        for (i, style) in [Compact, Immersive, Immersive, Compact]
            .into_iter()
            .enumerate()
        {
            let now = start + Duration::from_secs(2 + i as u64);
            let other = if style == Compact { Immersive } else { Compact };
            let before = playback.start_for(other);
            playback.replay(style, now);
            assert_eq!(playback.start_for(other), before, "keeps playing");
            assert_eq!(now - playback.start_for(style), Duration::from_millis(1800));
        }
    }

    #[test]
    fn previews_open_close_and_loop() {
        for style in [DashboardStyle::Immersive, DashboardStyle::Compact] {
            let anim = animation(style, Theme::of(design::Mode::Dark));
            let draw = |frame: u32| anim.render(frame as f64, W, H).unwrap();
            let open = draw(0);
            let closed = draw(OPEN);
            if style == DashboardStyle::Compact {
                assert!(draw(CLOSE + 18).data() != closed.data());
            } else {
                let button = |x| closed.pixel(x, 154).unwrap();
                for x in [62, 90, 118, 140, 159, 178] {
                    assert_eq!(button(x), open.pixel(62, 154).unwrap());
                }
                assert_ne!(button(140), open.pixel(140, 154).unwrap());
                assert_eq!(closed.pixel(120, 72).unwrap().alpha(), 0);
            }
            assert!(open.data() != closed.data());
            assert!(open.data() == draw(REST).data());
            assert!(open.data() == draw(LOOP - 1).data());
        }
    }
}
