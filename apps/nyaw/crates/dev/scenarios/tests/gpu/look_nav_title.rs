//! 見た目の確認用: ナビゲーションバーのタイトルを押せる Ghost ボタンにした状態（`PanelSpec::title_menu`）を、
//! ダーク・ライトの両方で実 GPU で描画し、`target/tmp/look-nav-title-<タイトル>-<テーマ>-<状態>.bmp` に書き出す。
//! 通常は背景がなく、ホバーすると背景が付く（押せないタイトルは変わらない）ことを、休止とホバーの差で確認する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::{
    AppContext, Context, Modifiers, MouseMoveEvent, PlatformInput, Render, Window, div, point,
    prelude::*, px,
};
use kernel::Pose;
use ui::{PanelControl, PanelSpec, capture, open_panel_window};

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 休止とホバーで、これだけ以上のピクセルが変わるボタン（ホバーで背景が付く）。
const HOVER_PIXELS: usize = 1500;

/// タイトルの左にある「…」ボタンの分（ボタンと間隔）。タイトルはその右から始まる。
const LEADING: f32 = design::components::BUTTON_HEIGHT + design::spacing::SM;
/// タイトルのボタンの中でポインターを置く点（ピクセル）と、背景の色を読む点（文字より左で、ボタンの丸みの内側）。
const TITLE_AT: (f32, f32) = (70.0 + LEADING, 0.0);
const TITLE_BG_AT: f32 = 44.0 + LEADING;
/// 「…」ボタンの背景の色を読む点の、ボタンの中心からの距離（記号を避ける）。
const MORE_BG_OFFSET: f32 = 20.0;
/// タイトルの文字の左端（左端の「…」ボタンと、タイトルのボタンの左の余白の右）。
const TEXT_AT: f32 = design::components::PANEL_MARGIN
    + 2.0 * design::spacing::SM
    + design::components::BUTTON_HEIGHT
    + design::spacing::LG;
/// 短いタイトル（`Display 1`）の文字の幅より小さい値。
const TEXT_MIN_WIDTH: f32 = 60.0;

/// 「…」ボタンの中心の水平位置（ピクセル）。バーの左端。
fn more_at() -> f32 {
    use design::{components::BUTTON_HEIGHT, components::PANEL_MARGIN, spacing};
    PANEL_MARGIN + spacing::SM + BUTTON_HEIGHT / 2.0
}

pub fn main() {
    if !crate::common::should_run("look_nav_title") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        ui::install(cx);
        // (名前, タイトル, 押せるか)
        let cases = [
            ("short", "Display 1", true),
            (
                "long",
                "A very very long window title that cannot possibly fit in the bar",
                true,
            ),
            ("plain", "Display 1", false),
            (
                "long-plain",
                "A very very long window title that cannot possibly fit in the bar",
                false,
            ),
        ];
        let mut windows = Vec::new();
        for (i, (name, title, button)) in cases.into_iter().enumerate() {
            let (owner, bar) = (10 + 2 * i, 11 + 2 * i);
            let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| Blank).titled_text(title);
            let spec = if button {
                spec.title_menu(|_, _| {})
            } else {
                spec
            };
            let nav = spec.nav_bar_spec(owner, cx).expect("a nav bar");
            let res = nav.resolution();
            // ポイントされたバーは展開する。
            cx.default_global::<PanelControl>()
                .panels
                .entry(bar)
                .or_default()
                .status
                .pointed = true;
            let window = open_panel_window(cx, res, move |window, cx| {
                let view = nav.build(bar, window, cx);
                cx.new(|_| ui::PanelRoot::new(view))
            })
            .expect("cannot open panel window");
            windows.push((name, window, res));
        }
        cx.spawn(async move |cx| {
            for (theme, mode) in [("dark", Mode::Dark), ("light", Mode::Light)] {
                cx.update(|cx| cx.set_global(design::Scheme::of(mode)));
                for &(name, window, res) in &windows {
                    for state in ["rest", "hover", "more"] {
                        let mut last = None;
                        for _ in 0..6 {
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                            // タイトルの上（左端のボタンの中）、または「…」ボタンの上にポインターを置く。休止は外す。
                            let at = match state {
                                "hover" => point(px(TITLE_AT.0), px(res.1 as f32 / 2.0)),
                                "more" => point(px(more_at()), px(res.1 as f32 / 2.0)),
                                _ => point(px(-10.0), px(-10.0)),
                            };
                            let event = PlatformInput::MouseMove(MouseMoveEvent {
                                position: at,
                                pressed_button: None,
                                modifiers: Modifiers::default(),
                            });
                            let _ = cx.update_window(window.into(), |_, window, cx| {
                                window.dispatch_event(event, cx)
                            });
                            last = cx
                                .update_window(window.into(), |_, window, cx| capture(window, cx))
                                .expect("window is closed")
                                .ok()
                                .filter(|f| f.width == res.0);
                        }
                        out.borrow_mut()
                            .push((format!("{name}-{theme}-{state}"), last.expect("captured")));
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let shots = shots.take();
    assert_eq!(shots.len(), 24);
    for (name, frame) in &shots {
        crate::look::save(frame, &format!("target/tmp/look-nav-title-{name}.bmp"));
        let drawn = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 255)
            .count();
        assert!(drawn > 1000, "{name}: only {drawn} opaque px");
    }
    let changed = |a: &str, b: &str| {
        let get = |n: &str| {
            &shots
                .iter()
                .find(|(name, _)| name == n)
                .unwrap_or_else(|| panic!("{n}"))
                .1
        };
        get(a)
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(get(b).rgba.as_chunks::<4>().0)
            .filter(|(p, q)| p != q)
            .count()
    };
    // ホバーしたタイトルの背景は、バーのほかのボタンのホバーと同じ色。文字や記号を避けた、ボタンの中の点の色を比べる。
    let pixel = |name: &str, x: f32, y: f32| {
        let frame = &shots.iter().find(|(n, _)| n == name).expect(name).1;
        let at = (y as usize * frame.width as usize + x as usize) * 4;
        <[u8; 4]>::try_from(&frame.rgba[at..at + 4]).unwrap()
    };
    for theme in ["dark", "light"] {
        for name in ["short", "long"] {
            let y = shots[0].1.height as f32 / 2.0;
            let title = pixel(&format!("{name}-{theme}-hover"), TITLE_BG_AT, y);
            let more = pixel(
                &format!("{name}-{theme}-more"),
                more_at() + MORE_BG_OFFSET,
                y,
            );
            println!("look_nav_title: {name}-{theme} hover title={title:?} more={more:?}");
            assert!(
                title.iter().zip(more).all(|(a, b)| a.abs_diff(b) <= 1),
                "{name}-{theme}: the title hovers as {title:?}, the other buttons as {more:?}"
            );
            let n = changed(
                &format!("{name}-{theme}-rest"),
                &format!("{name}-{theme}-hover"),
            );
            println!("look_nav_title: {name}-{theme} hover changes {n} px");
            assert!(n >= HOVER_PIXELS, "{name}-{theme}: only {n} px changed");
        }
        // 同じ文字の押せるタイトルと押せないタイトルは、文字の位置と大きさが同じで、違いは文字の右の記号と省略の位置だけ。
        for (button, plain) in [("short", "plain"), ("long", "long-plain")] {
            let get = |n: &str| {
                let n = format!("{n}-{theme}-rest");
                &shots.iter().find(|(name, _)| *name == n).expect("shot").1
            };
            let (button, plain) = (get(button), get(plain));
            let first_diff = button
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(plain.rgba.as_chunks::<4>().0)
                .enumerate()
                .filter(|(_, (p, q))| p != q)
                .map(|(i, _)| i % button.width as usize)
                // 「…」ボタンは比べない。
                .filter(|&x| x as f32 >= TEXT_AT - design::spacing::LG - design::spacing::SM)
                .min()
                .expect("the caret differs");
            println!("look_nav_title: {theme} plain differs from x={first_diff}");
            assert!(
                first_diff as f32 >= TEXT_AT + TEXT_MIN_WIDTH,
                "{theme}: the plain title is laid out unlike the button, from x={first_diff}"
            );
        }
        let n = changed(
            &format!("plain-{theme}-rest"),
            &format!("plain-{theme}-hover"),
        );
        println!("look_nav_title: plain-{theme} hover changes {n} px");
        assert_eq!(
            n, 0,
            "plain-{theme}: the plain title reacted to the pointer"
        );
    }
}
