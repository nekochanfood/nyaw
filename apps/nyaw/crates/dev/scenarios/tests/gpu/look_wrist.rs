//! 見た目の確認用: 手首の時計の再生中の画面、文字盤へ切り替える途中、画面が5枚と30枚のときのページの点、AOD へ移る途中を実 GPU で描画し、
//! `target/tmp/look-wrist-<名前>.bmp` に書き出す。切り替えの途中の針や目盛りが、円の外にはみ出さないことを検査する。

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Render, Window, div, point, prelude::*, px,
};
use kernel::subsystems::media;
use ui::{PanelControl, capture, open_panel_window};

const PX: (u32, u32) = (448, 448);

/// 撮る1枚: 名前、送る入力（種類と x）、見ているかの切り替え、撮るまで待つ再生時間（ms）。
type Step = (
    &'static str,
    &'static [(&'static str, f32)],
    Option<bool>,
    u64,
);

/// 本番（`app_shell`）と同じく、ウィンドウいっぱいの枠の中に時計を置く。
struct Host(Entity<wrist::Wrist>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // 黒い文字盤の輪郭が見えるよう、灰色を敷く。
        div()
            .size_full()
            .bg(gpui::rgb(0x787882))
            .child(self.0.clone())
    }
}

/// 並ぶ画面が文字盤も含めて `count` 枚になるよう、何も描かない画面を足す。
fn fill_screens(count: usize, cx: &mut gpui::App) {
    for i in ui::wrist_screens(cx).len() + 1..count {
        let screen = ui::WristScreen {
            id: format!("filler-{i}").leak(),
            shown: |_| true,
            draw: |_, _, _| gpui::Empty.into_any_element(),
        };
        ui::register_wrist_screen(screen, cx);
    }
}

fn playing() -> Arc<media::NowPlaying> {
    // 明るいジャケット（文字が読めるかを厳しめに見る）。
    let size = 256u32;
    let rgba: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (x, y) = (i % size, i / size);
            let stripe = if (x + y) / 32 % 2 == 0 { 255 } else { 200 };
            [stripe, 255 - (y / 2) as u8, 180, 255]
        })
        .collect();
    let art = media::Image {
        width: size,
        height: size,
        rgba: rgba.into(),
    };
    Arc::new(media::NowPlaying {
        title: "Morning Light".into(),
        artist: "Quiet Harbor".into(),
        album: "Album".into(),
        playing: true,
        position: Duration::from_secs(100),
        duration: Some(Duration::from_secs(225)),
        at: std::time::Instant::now(),
        app: media::App {
            id: "Player.exe".into(),
            name: "Player".into(),
            icon: None,
            exe: None,
        },
        art: Some(art),
        backdrop: None,
        light: Some(true),
        controls: media::Controls {
            play_pause: true,
            next: true,
            previous: true,
            seek: true,
            raise: false,
        },
        session: Default::default(),
        sessions: 1,
    })
}

fn mouse(kind: &str, x: f32) -> PlatformInput {
    let position = point(px(x), px(110.0));
    let modifiers = Modifiers::none();
    match kind {
        "down" => PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        "hover" => PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }),
        "move" => PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers,
        }),
        _ => PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }),
    }
}

pub fn main() {
    if !crate::common::should_run("look_wrist") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        plugins::load_bundled(cx);
        dashboard::register_wrist_screen(cx);
        // 移る途中も撮るので、動きを付ける。
        cx.set_global(design::Motion::default());
        let look = |on: bool, cx: &mut gpui::App| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.media = Some(playing());
            let status = &mut ctl.panels.entry(0).or_default().status;
            (status.gazed, status.pointed) = (on, on);
        };
        let window = open_panel_window(cx, PX, |_, cx| {
            let wrist = cx.new(|cx| wrist::Wrist::new(0, cx));
            cx.new(|_| Host(wrist))
        })
        .expect("cannot open panel window");
        cx.spawn(async move |cx| {
            // 切り替えて止まった後、指を付けたまま文字盤の側へ半分戻した所、離した後、目を離した途中の順に撮る。
            let steps: [Step; 7] = [
                (
                    "face",
                    &[("hover", 220.0), ("hover", 221.0)],
                    Some(true),
                    600,
                ),
                (
                    "playing",
                    &[
                        ("down", 320.0),
                        ("move", 220.0),
                        ("move", 120.0),
                        ("up", 120.0),
                    ],
                    None,
                    600,
                ),
                (
                    "between",
                    &[("down", 120.0), ("move", 220.0), ("move", 290.0)],
                    None,
                    300,
                ),
                (
                    "back",
                    &[("move", 121.0), ("move", 121.0), ("up", 121.0)],
                    None,
                    600,
                ),
                ("few", &[], None, 600),
                ("many", &[], None, 600),
                ("leaving", &[], Some(false), 5450),
            ];
            for (name, inputs, looking, wait) in steps {
                if let Some(on) = looking {
                    cx.update(|cx| look(on, cx));
                }
                let count = match name {
                    "few" => 5,
                    "many" => 30,
                    _ => 2,
                };
                if count > 2 {
                    cx.update(|cx| fill_screens(count, cx));
                }
                for (kind, x) in inputs {
                    cx.update_window(window.into(), |_, window, cx| {
                        window.dispatch_event(mouse(kind, *x), cx);
                        window.draw(cx).clear(cx);
                    })
                    .expect("window is closed");
                }
                let mut last = None;
                for _ in 0..wait / 50 {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed");
                    last = frame.ok().or(last);
                }
                out.borrow_mut().push((name, last.expect("captured")));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let shots = shots.take();
    for (name, frame) in &shots {
        crate::look::save(frame, &format!("target/tmp/look-wrist-{name}.bmp"));
    }
    let frame = |name| &shots.iter().find(|(n, _)| *n == name).expect("captured").1;
    let (rest, between) = (frame("face"), frame("between"));
    assert_ne!(rest.rgba, between.rgba, "the screens moved");
    // 円の外（縁のにじみの 2px を除く）は、切り替えの途中でも止まっているときと同じ（影だけ）。
    let k = rest.width as f32 / PX.0 as f32;
    let radius = (200.0 + 2.0) * k;
    let center = rest.width as f32 / 2.0;
    for i in 0..(rest.width * rest.height) as usize {
        let (x, y) = (i % rest.width as usize, i / rest.width as usize);
        if (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center) > radius {
            let at = i * 4..i * 4 + 4;
            assert_eq!(rest.rgba[at.clone()], between.rgba[at], "({x}, {y})");
        }
    }
    println!("look_wrist: ok");
}
