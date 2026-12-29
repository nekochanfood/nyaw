//! 画面の積み重ね（`components::navigation`）: 積む・押したまま左から右へ動かして戻る（マウス・指のスライド）。
//! テストでは `Motion` を置かないので、積み下ろしの動きは即座に終わる。

use design::{
    Theme,
    components::{REORDER_HOLD, navigation, reorder_list, slider},
    drive,
};
use gpui::{
    App, Context, Entity, IntoElement, Modifiers, MouseButton, MouseExitEvent, Pixels, Point,
    Render, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, Window, div,
    point, prelude::*, px,
};
use requests::InputSource;

#[derive(Default)]
struct View {
    stack: Vec<u8>,
    taps: usize,
    backs: usize,
    /// 画面を組み立てた回数。
    renders: usize,
    value: f32,
    /// スワイプバックを切る（`without_swipe_back`）。
    no_swipe: bool,
}

/// 画面1枚: 左上に `push`（次の画面を積む）、その下に幅いっぱいの `tap`（押した回数）、`slider`。
fn page(this: &Entity<View>, n: u8, cx: &mut App) -> gpui::AnyElement {
    this.update(cx, |v, _| v.renders += 1);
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
                .relative()
                .w_full()
                .h(px(40.0))
                .children(design::spot::mark("tap", px(0.0), cx))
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

fn slide(at: Point<Pixels>, dx: f32, dy: f32, phase: TouchPhase) -> ScrollEvent {
    ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: phase,
        source: Default::default(),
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
    // もう一方の手がパネルを押して離す（外れる）。手0のスワイプはそのまま続く。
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

/// 2枚目の画面に並べ替えの一覧（2行）を置く。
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
    // 手0が行を押したまま動かさずに待ってグラブする（グラブするまでスワイプの候補でもある）。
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

/// 動いている間は、子要素を再構築せずに移動する。子要素が変わったときと、停止したときは再構築する。
#[gpui::test]
fn a_moving_page_is_not_rendered_again(cx: &mut TestAppContext) {
    drive::hold();
    cx.update(|cx| cx.set_global(design::Motion::default()));
    let (view, cx) = setup(cx, vec![0]);
    let duration = design::animation::Motion::Page.duration_ms();
    // 動き始めは1ピクセルも進まないので、毎回はっきり進む間隔にする。
    let step = std::time::Duration::from_millis(duration / 4);
    // 本番のフレームループと同じく、再描画を要求したビューだけを再描画する。
    let frame = |cx: &mut VisualTestContext| {
        let before = view.read_with(cx, |v, _| v.renders);
        cx.update(|window, _| window.redraw_view(view.entity_id()));
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.renders) - before
    };
    let at = cx.debug_bounds("push").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    // ポインターの下を画面の要素が通ると再構築するため、要素のない所へ外しておく。
    let away = point(px(W / 2.0), px(280.0));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    frame(cx);
    let mut x = top_x(cx);
    for _ in 0..3 {
        drive::advance(step);
        assert_eq!(frame(cx), 0, "only moved");
        assert!(top_x(cx) < x, "{:?} -> {:?}", x, top_x(cx));
        x = top_x(cx);
    }
    // テストの環境では、通知しただけで描かれる。
    let before = view.read_with(cx, |v, _| v.renders);
    view.update(cx, |_, cx| cx.notify());
    let after = view.read_with(cx, |v, _| v.renders);
    assert_eq!(after - before, 2, "changed");
    drive::advance(step * 4);
    assert_eq!(frame(cx), 1, "stopped, and only the top page is left");
    assert_eq!(top_x(cx), px(0.0));

    let from = left_of(cx, "tap");
    let at = drag_right(cx, from, 4, 20.0);
    let (before, x) = (view.read_with(cx, |v, _| v.renders), top_x(cx));
    cx.simulate_mouse_move(
        at + point(px(30.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(top_x(cx), x + px(30.0), "follows the pointer");
    assert_eq!(view.read_with(cx, |v, _| v.renders), before, "only moved");
}

/// `push` を押し、入ってくる画面を `advance` のたびに動かせる状態にする。返すのは1フレーム進めて描画する関数。
fn push_slowly(
    view: &Entity<View>,
    cx: &mut VisualTestContext,
) -> impl Fn(&mut VisualTestContext) + use<> {
    let step = std::time::Duration::from_millis(design::animation::Motion::Page.duration_ms() / 12);
    let id = view.entity_id();
    let at = cx.debug_bounds("push").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    move |cx| {
        drive::advance(step);
        // 本番のフレームループと同じく、再描画を要求したビューだけを再描画する。
        cx.update(|window, cx| {
            window.redraw_view(id);
            window.draw(cx).clear(cx);
        });
    }
}

/// 動いている画面のスライダーは、押したときも、押したまま画面が動いても、見えている位置で値を決める。
#[gpui::test]
fn a_slider_on_a_moving_page_is_pressed_where_it_is(cx: &mut TestAppContext) {
    drive::hold();
    cx.update(|cx| cx.set_global(design::Motion::default()));
    let (view, cx) = setup(cx, vec![0]);
    let frame = push_slowly(&view, cx);
    // 動き始めと終わりは遅いので、はっきり動いている途中まで進める。
    while top_x(cx) > px(W * 0.6) {
        frame(cx);
    }
    let x = top_x(cx);
    // 溝の `t` の割合の位置。値は、ハンドルの幅の分だけずれる。
    let at = |cx: &mut VisualTestContext, t: f32| {
        let b = cx.debug_bounds("slider").unwrap();
        point(b.left() + b.size.width * t, b.center().y)
    };
    let value = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.value);
    let p = at(cx, 0.25);
    cx.simulate_mouse_down(p, MouseButton::Left, Modifiers::none());
    assert!((value(cx) - 0.25).abs() < 0.05, "{}", value(cx));

    // 値が変わった次のフレームは全体を組み立て直すので、その先まで進める。
    frame(cx);
    frame(cx);
    let moved = x - top_x(cx);
    assert!(moved > px(10.0), "still moving: {moved:?}");
    let p = at(cx, 0.5);
    cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::none());
    assert!((value(cx) - 0.5).abs() < 0.03, "{}", value(cx));
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
}

/// 案内のリングで囲む要素の範囲は、画面が動いている間も毎回の描画で書き込まれる。
#[gpui::test]
fn a_spot_on_a_moving_page_is_found_in_every_frame(cx: &mut TestAppContext) {
    drive::hold();
    cx.update(|cx| {
        cx.set_global(design::Motion::default());
        design::spot::want(vec!["tap".into()], cx);
    });
    let (view, cx) = setup(cx, vec![0]);
    let frame = push_slowly(&view, cx);
    for _ in 0..3 {
        cx.update(|window, cx| design::spot::take(window, cx));
        frame(cx);
        let tap = cx.debug_bounds("tap").unwrap();
        let found = cx.update(|window, cx| design::spot::take(window, cx));
        assert_eq!(found.iter().map(|s| s.bounds).collect::<Vec<_>>(), [tap]);
    }
}

/// 同じビューに2つ置いても、それぞれの画面を表示する。
#[gpui::test]
fn two_navigations_in_a_view_keep_their_own_pages(cx: &mut TestAppContext) {
    struct Two;
    impl Render for Two {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let nav = |id, color: gpui::Hsla| {
                let page = move |_: &u8, _: &mut Window, _: &mut App| {
                    div().size_full().bg(color).into_any_element()
                };
                let nav = navigation(&Theme::DARK, id, &[0], page, |_, _| {});
                div().size(px(50.0)).child(nav)
            };
            div()
                .child(nav("red", gpui::red()))
                .child(nav("blue", gpui::blue()))
        }
    }
    let (_, cx) = cx.add_window_view(|_, _| Two);
    cx.run_until_parked();
    let quads = cx.update(|window, _| window.painted_quads());
    let count = |color| {
        let same = |q: &&gpui::Quad| q.background.as_solid() == Some(color);
        quads.iter().filter(same).count()
    };
    assert_eq!((count(gpui::red()), count(gpui::blue())), (1, 1));
}

#[gpui::test]
fn moving_page_is_clipped_to_the_fixed_right_corners(cx: &mut TestAppContext) {
    use gpui::Corners;
    use std::time::Duration;

    const RADIUS: f32 = 24.0;

    struct RoundedNav {
        stack: Vec<u8>,
    }

    impl Render for RoundedNav {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            navigation(
                &Theme::DARK,
                "nav",
                &self.stack,
                |&page, _, _| {
                    let page = div().size_full().when(page == 1, |d| d.bg(gpui::red()));
                    page.into_any_element()
                },
                |_, _| {},
            )
            .rounded_right(RADIUS)
            .fading(0.5)
        }
    }

    drive::hold();
    cx.update(|cx| cx.set_global(design::Motion::default()));
    let (view, cx) = cx.add_window_view(|_, _| RoundedNav { stack: vec![0] });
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
        let (quads, scale) = cx.update(|window, _| (window.painted_quads(), window.scale_factor()));
        // フェードで色が薄まるので、色相だけで判定する。
        let is_page = |q: &&gpui::Quad| {
            q.background
                .as_solid()
                .is_some_and(|c| c.s == 1.0 && c.h == 0.0)
        };
        let mask = quads.iter().find(is_page).unwrap().content_mask;
        assert_eq!(mask.round, frame.scale(scale));
        assert_eq!(
            mask.radii,
            Corners {
                top_right: px(RADIUS),
                bottom_right: px(RADIUS),
                ..Corners::default()
            }
            .scale(scale)
        );
    };

    view.update(cx, |view, cx| {
        view.stack.push(1);
        cx.notify();
    });
    redraw(cx);
    let duration = Duration::from_millis(design::animation::Motion::Page.duration_ms());
    drive::advance(duration / 2);
    redraw(cx);
    assert_clip(cx);

    drive::advance(duration);
    redraw(cx);
    let at = drag_right(cx, frame.center(), 4, 20.0);
    assert_clip(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}
