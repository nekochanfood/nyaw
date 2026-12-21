//! 画面の積み重ね（`components::navigation`）: 積む・押したまま左から右へ動かして戻る（マウス・指のスライド）。
//! テストでは `Motion` を置かないので、積み下ろしの動きは即座に終わる。

use design::{
    Theme,
    components::{REORDER_HOLD, navigation, reorder_list, slider},
    drive,
};
use gpui::{
    App, Context, Entity, IntoElement, Modifiers, MouseButton, MouseExitEvent, Pixels, Point,
    Render, ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, prelude::*, px,
};
use requests::InputSource;

#[derive(Default)]
struct View {
    stack: Vec<u8>,
    taps: usize,
    backs: usize,
    value: f32,
    /// スワイプバックを切る（`without_swipe_back`）。
    no_swipe: bool,
}

/// 画面 1 枚: 左上に `push`（次の画面を積む）、その下に幅いっぱいの `tap`（押した回数）、`slider`。
fn page(this: &Entity<View>, n: u8, cx: &mut App) -> gpui::AnyElement {
    let (push, tap, set) = (this.clone(), this.clone(), this.clone());
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .id("push")
                .debug_selector(|| "push".into())
                .w(px(100.0))
                .h(px(40.0))
                .on_click(move |_, _, cx| {
                    push.update(cx, |v, cx| {
                        v.stack.push(n + 1);
                        cx.notify()
                    })
                }),
        )
        .child(
            div()
                .id("tap")
                .debug_selector(|| "tap".into())
                .w_full()
                .h(px(40.0))
                .on_click(move |_, _, cx| {
                    tap.update(cx, |v, cx| {
                        v.taps += 1;
                        cx.notify()
                    })
                }),
        )
        .child(slider(
            &Theme::DARK,
            "slider",
            this.read(cx).value,
            move |v, _, cx| {
                set.update(cx, |s, cx| {
                    s.value = v;
                    cx.notify()
                })
            },
        ))
        .into_any_element()
}

impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, back) = (cx.entity(), cx.entity());
        let nav = navigation(
            &Theme::DARK,
            "nav",
            &self.stack,
            move |&n, _, cx| page(&this, n, cx),
            move |_, cx| {
                back.update(cx, |v, cx| {
                    v.stack.pop();
                    v.backs += 1;
                    cx.notify()
                })
            },
        );
        let nav = if self.no_swipe {
            nav.without_swipe_back()
        } else {
            nav
        };
        div().size_full().child(nav)
    }
}

const W: f32 = 400.0;

fn setup(cx: &mut TestAppContext, stack: Vec<u8>) -> (Entity<View>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| View {
        stack,
        value: 0.5,
        ..View::default()
    });
    cx.simulate_resize(gpui::size(px(W), px(300.0)));
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    (view, cx)
}

fn depth(view: &Entity<View>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.stack.len() - 1)
}

/// `selector` の行の左端近く。
fn left_of(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    point(px(20.0), cx.debug_bounds(selector).unwrap().center().y)
}

/// 押したまま `from` から右へ `steps` 回 `step` px ずつ動かす（離さない）。
fn drag_right(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    steps: usize,
    step: f32,
) -> Point<Pixels> {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let mut at = from;
    for _ in 0..steps {
        at.x += px(step);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    at
}

fn slide(at: Point<Pixels>, dx: f32, dy: f32, phase: TouchPhase) -> ScrollWheelEvent {
    ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: phase,
    }
}

fn top_x(cx: &mut VisualTestContext) -> Pixels {
    cx.debug_bounds("nav-top").unwrap().origin.x
}

#[gpui::test]
fn pushing_shows_the_new_page_on_top(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0]);
    let at = cx.debug_bounds("push").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(depth(&view, cx), 1);
    let top = cx.debug_bounds("nav-top").unwrap();
    assert_eq!(top.origin.x, px(0.0), "the pushed page is in place");
    assert_eq!(top.size.width, px(W));
}

#[gpui::test]
fn mouse_swipe_past_half_goes_back_without_clicking(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    // `tap` を押して右へ。ページは指に付いてくるので、離す所にも `tap` がある。
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 12, 20.0);
    assert!(
        top_x(cx) > px(200.0),
        "follows the pointer: {:?}",
        top_x(cx)
    );
    // 下の画面は上の画面の左隣に隙間なく並び、引っ張られて入ってくる。
    let below = cx.debug_bounds("nav-below").unwrap().origin.x;
    assert_eq!(below, top_x(cx) - px(W));
    assert_eq!(depth(&view, cx), 1, "not until released");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
    assert_eq!(view.read_with(cx, |v, _| (v.backs, v.taps)), (1, 0));
}

#[gpui::test]
fn short_slow_swipe_snaps_back(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 15, 4.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 1);
    assert_eq!(view.read_with(cx, |v, _| (v.backs, v.taps)), (0, 0));
    assert_eq!(top_x(cx), px(0.0));
    // 戻った後は普通に押せる。
    let tap = cx.debug_bounds("tap").unwrap().center();
    cx.simulate_click(tap, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.taps), 1);
}

#[gpui::test]
fn without_swipe_back_the_page_stays_put(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    view.update(cx, |v, cx| {
        v.no_swipe = true;
        cx.notify()
    });
    cx.run_until_parked();
    // マウスで右へ大きく動かしても、ページは動かず戻らない。
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 12, 20.0);
    assert_eq!(top_x(cx), px(0.0));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    // 指のスライドでも。
    for (dx, phase) in [
        (40.0, TouchPhase::Started),
        (200.0, TouchPhase::Moved),
        (0.0, TouchPhase::Ended),
    ] {
        cx.simulate_event(slide(from, dx, 0.0, phase));
    }
    assert_eq!(top_x(cx), px(0.0));
    assert_eq!(depth(&view, cx), 1);
    assert_eq!(view.read_with(cx, |v, _| v.backs), 0);
}

#[gpui::test]
fn a_quick_flick_goes_back_even_if_short(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 4, 25.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
}

#[gpui::test]
fn root_page_and_leftward_or_vertical_drags_do_not_go_back(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0]);
    let from = point(px(20.0), px(250.0));
    let at = drag_right(cx, from, 12, 20.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |v, _| v.backs),
        0,
        "nothing below the root"
    );

    view.update(cx, |v, cx| {
        v.stack.push(1);
        cx.notify()
    });
    cx.run_until_parked();
    // 右から左へ・縦だけに動かしても戻らない。
    let from = point(px(W - 20.0), px(250.0));
    let at = drag_right(cx, from, 10, -20.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let from = point(px(W - 20.0), px(20.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x, px(280.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(from.x, px(280.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(depth(&view, cx), 1);
}

#[gpui::test]
fn a_drift_before_moving_right_still_swipes(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    // 長押しの間の手ブレや、遅れたレーザーが手に追いつく分で、最初は左下へずれてから右へ動かす。
    let from = point(px(120.0), px(150.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let drift = point(from.x - px(60.0), from.y + px(30.0));
    cx.simulate_mouse_move(drift, MouseButton::Left, Modifiers::none());
    assert_eq!(top_x(cx), px(0.0), "the drift does not move the page");
    let mut at = drift;
    for _ in 0..12 {
        at.x += px(25.0);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    assert!(
        top_x(cx) > px(200.0),
        "follows from where it settled: {:?}",
        top_x(cx)
    );
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
}

#[gpui::test]
fn the_slider_handle_keeps_its_drag(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    let handle = cx.debug_bounds("slider-handle").unwrap().center();
    let at = drag_right(cx, handle, 10, 20.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 1);
    assert_eq!(view.read_with(cx, |v, _| v.value), 1.0);
    // 指のスライドも同じ。
    view.update(cx, |v, _| v.value = 0.0);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let handle = cx.debug_bounds("slider-handle").unwrap().center();
    cx.simulate_event(slide(handle, 14.0, 0.0, TouchPhase::Started));
    for _ in 0..10 {
        cx.simulate_event(slide(handle, 20.0, 0.0, TouchPhase::Moved));
    }
    cx.simulate_event(slide(handle, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(depth(&view, cx), 1);
    assert!(view.read_with(cx, |v, _| v.value) > 0.5);
}

#[gpui::test]
fn touch_slide_goes_back_and_swallows_the_coasting(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1, 2]);
    // スライドの宛先は押した所に固定（UI 層と同じ）。
    let at = point(px(W / 2.0), px(250.0));
    // 縦向きの始まりは奪わない。
    cx.simulate_event(slide(at, 2.0, 14.0, TouchPhase::Started));
    cx.simulate_event(slide(at, 300.0, 0.0, TouchPhase::Moved));
    cx.simulate_event(slide(at, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(depth(&view, cx), 2);

    cx.simulate_event(slide(at, 14.0, 0.0, TouchPhase::Started));
    for _ in 0..10 {
        cx.simulate_event(slide(at, 20.0, 0.0, TouchPhase::Moved));
    }
    assert!(top_x(cx) > px(200.0));
    cx.simulate_event(slide(at, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(depth(&view, cx), 1);
    // 離した後の慣性（終わりの段階のスクロール）では、下の画面までは戻らない。
    for _ in 0..5 {
        cx.simulate_event(slide(at, 20.0, 0.0, TouchPhase::Ended));
    }
    assert_eq!(depth(&view, cx), 1);
    // 次のスライドからはまた戻れる。
    cx.simulate_event(slide(at, 14.0, 0.0, TouchPhase::Started));
    cx.simulate_event(slide(at, 300.0, 0.0, TouchPhase::Moved));
    cx.simulate_event(slide(at, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(depth(&view, cx), 0);
}

#[gpui::test]
fn another_hands_pointer_does_not_disturb_the_swipe(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    let from = left_of(cx, "tap");
    let mut at = drag_right(cx, from, 6, 20.0);
    // もう一方の手（ボタンを押していない）が動き、パネルを掴んで離れる（掴んだ手はもう何も送ってこない）。
    cx.simulate_mouse_move(point(px(10.0), px(280.0)), None, Modifiers::none());
    cx.simulate_event(MouseExitEvent {
        position: point(px(10.0), px(280.0)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    for _ in 0..6 {
        at.x += px(20.0);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    assert!(top_x(cx) > px(200.0));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
}

#[gpui::test]
fn grabbing_the_panel_with_the_swiping_hand_ends_the_swipe(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 4, 4.0);
    // 押したまま外れた（その手でパネルを掴んだ）。そこで離したことにし、足りないので戻る。
    cx.simulate_event(MouseExitEvent {
        position: at,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    assert_eq!(top_x(cx), px(0.0));
    // 掴んでいる間に届かなかった離しの後の動きは何もしない。
    cx.simulate_mouse_move(point(px(10.0), at.y), None, Modifiers::none());
    assert_eq!(depth(&view, cx), 1);
    assert_eq!(view.read_with(cx, |v, _| v.taps), 0);
}

fn from_hand(cx: &mut VisualTestContext, hand: u8) {
    cx.update(|_, cx| cx.set_global(InputSource(Some(hand), Default::default())));
}

#[gpui::test]
fn another_hands_release_does_not_end_the_swipe(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, vec![0, 1]);
    from_hand(cx, 0);
    let from = left_of(cx, "tap");
    let mut at = drag_right(cx, from, 6, 20.0);
    // もう一方の手がパネルを押して離す（外れる）。手 0 のスワイプはそのまま続く。
    from_hand(cx, 1);
    let other = point(px(10.0), px(280.0));
    cx.simulate_mouse_down(other, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(other, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(other, MouseButton::Left, Modifiers::none());
    cx.simulate_event(MouseExitEvent {
        position: other,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    assert!(top_x(cx) > px(100.0), "{:?}", top_x(cx));
    assert_eq!(depth(&view, cx), 1);
    from_hand(cx, 0);
    for _ in 0..6 {
        at.x += px(20.0);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
}

/// 2 枚目の画面に並べ替えの一覧（2 行）を置く。
struct Listed(Vec<u8>);

impl Render for Listed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back = cx.entity();
        navigation(
            &Theme::DARK,
            "nav",
            &self.0,
            |&n, window, cx| {
                let rows = (0..2)
                    .map(|i| {
                        div()
                            .id(("row", i as usize))
                            .debug_selector(move || format!("row-{i}"))
                            .w_full()
                            .h(px(40.0))
                    })
                    .map(|row| div().w_full().child(row))
                    .collect();
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().debug_selector(|| "tap".into()).w_full().h(px(40.0)))
                    .when(n > 0, |page| {
                        page.child(reorder_list(
                            &Theme::DARK,
                            window,
                            cx,
                            "list",
                            rows,
                            |_| 0,
                            |_, _, _| {},
                        ))
                    })
                    .into_any_element()
            },
            move |_, cx| {
                back.update(cx, |v, cx| {
                    v.0.pop();
                    cx.notify()
                })
            },
        )
    }
}

#[gpui::test]
fn a_held_row_leaves_the_swipe_to_the_other_hand(cx: &mut TestAppContext) {
    drive::hold();
    let (view, cx) = cx.add_window_view(|_, _| Listed(vec![0, 1]));
    cx.simulate_resize(gpui::size(px(W), px(300.0)));
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // 手 0 が行を押したまま動かさずに待って掴む（掴むまでスワイプの候補でもある）。
    from_hand(cx, 0);
    let row = cx.debug_bounds("row-1").unwrap().center();
    cx.simulate_mouse_down(row, MouseButton::Left, Modifiers::none());
    drive::advance(REORDER_HOLD * 2);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // もう一方の手で右へ動かすと戻る。
    from_hand(cx, 1);
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 12, 20.0);
    assert!(top_x(cx) > px(200.0), "{:?}", top_x(cx));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.0.len()), 1);
}

/// 本番と同じく動き（`Motion`）を有効にして、積んだ直後の動きが終わってからスワイプで戻れる。
#[gpui::test]
fn with_motion_push_then_swipe_back(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(design::Motion::default()));
    let (view, cx) = setup(cx, vec![0]);
    let at = cx.debug_bounds("push").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(depth(&view, cx), 1);
    // 入ってくる動きを待つ（実時間）。
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    assert_eq!(top_x(cx), px(0.0), "settled");
    // 指のスライド
    let p = point(px(W / 2.0), px(250.0));
    cx.simulate_event(slide(p, 14.0, 0.0, TouchPhase::Started));
    for _ in 0..12 {
        cx.simulate_event(slide(p, 20.0, 0.0, TouchPhase::Moved));
    }
    assert!(top_x(cx) > px(200.0), "follows: {:?}", top_x(cx));
    cx.simulate_event(slide(p, 0.0, 0.0, TouchPhase::Ended));
    assert_eq!(depth(&view, cx), 0);
    // マウス（長押しでマウスの押下になったタッチも同じ）
    let at = cx.debug_bounds("push").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 12, 20.0);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(depth(&view, cx), 0);
}

#[gpui::test]
fn moving_page_is_clipped_to_the_fixed_right_corners(cx: &mut TestAppContext) {
    use gpui::{ContentMask, Corners, canvas};
    use std::{cell::Cell, rc::Rc, time::Duration};

    const RADIUS: f32 = 24.0;

    struct RoundedNav {
        stack: Vec<u8>,
        page_mask: Rc<Cell<ContentMask<Pixels>>>,
    }

    impl Render for RoundedNav {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mask = self.page_mask.clone();
            navigation(
                &Theme::DARK,
                "nav",
                &self.stack,
                move |&page, _, _| {
                    let mask = mask.clone();
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            if page == 1 {
                                mask.set(window.content_mask());
                            }
                        },
                    )
                    .size_full()
                    .into_any_element()
                },
                |_, _| {},
            )
            .rounded_right(RADIUS)
            .fading(0.5)
        }
    }

    drive::hold();
    cx.update(|cx| cx.set_global(design::Motion::default()));
    let page_mask = Rc::new(Cell::new(ContentMask::default()));
    let (view, cx) = cx.add_window_view(|_, _| RoundedNav {
        stack: vec![0],
        page_mask: page_mask.clone(),
    });
    let redraw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    };
    cx.simulate_resize(gpui::size(px(W), px(300.0)));
    redraw(cx);
    let frame = cx.debug_bounds("nav").unwrap();
    let assert_clip = |cx: &mut VisualTestContext| {
        assert!(top_x(cx) > frame.origin.x);
        let mask = page_mask.get();
        assert_eq!(mask.round, frame);
        assert_eq!(
            mask.radii,
            Corners {
                top_right: px(RADIUS),
                bottom_right: px(RADIUS),
                ..Corners::default()
            }
        );
    };

    view.update(cx, |view, cx| {
        view.stack.push(1);
        cx.notify();
    });
    redraw(cx);
    let duration = Duration::from_millis(design::animation::Motion::Page.duration_ms());
    drive::advance(duration / 2);
    page_mask.set(ContentMask::default());
    redraw(cx);
    assert_clip(cx);

    drive::advance(duration);
    redraw(cx);
    page_mask.set(ContentMask::default());
    let at = drag_right(cx, frame.center(), 4, 20.0);
    assert_clip(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}
