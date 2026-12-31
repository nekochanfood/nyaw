use design::{Theme, components::slider, drive};
use gpui::{
    Context, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, PlatformInput,
    Render, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, Window, div, point, prelude::*,
    px,
};
use requests::InputSource;

/// 値と、離した知らせ（`on_release`）の回数。
struct View(f32, u32);

impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, released) = (cx.entity(), cx.entity());
        let slider = slider(&Theme::DARK, "s", self.0, move |v, _, cx| {
            this.update(cx, |s, cx| {
                s.0 = v;
                cx.notify()
            })
        })
        .on_release(move |_, _, cx| released.update(cx, |s, _| s.1 += 1));
        div().p(px(40.0)).child(slider)
    }
}

fn setup(cx: &mut TestAppContext) -> (gpui::Entity<View>, &mut gpui::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| View(0.5, 0));
    cx.simulate_resize(gpui::size(px(400.0), px(200.0)));
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn filled_slider_follows_drag_in_a_parent_smaller_than_the_handle(cx: &mut TestAppContext) {
    struct Filled {
        value: f32,
        vertical: bool,
    }

    impl Render for Filled {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.entity();
            let slider = slider(&Theme::DARK, "fill", self.value, move |value, _, cx| {
                this.update(cx, |s, cx| {
                    s.value = value;
                    cx.notify();
                });
            })
            .fill();
            let parent = div().ml(px(40.0)).mt(px(40.0));
            if self.vertical {
                parent.h(px(10.0)).child(slider.vertical())
            } else {
                parent.w(px(10.0)).child(slider)
            }
        }
    }

    for vertical in [false, true] {
        let (view, cx) = cx.add_window_view(|_, _| Filled {
            value: 0.5,
            vertical,
        });
        cx.simulate_resize(gpui::size(px(400.0), px(200.0)));
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();

        let at = cx.debug_bounds("fill-handle").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        let next = if vertical {
            point(at.x, at.y - px(4.0))
        } else {
            point(at.x + px(4.0), at.y)
        };
        cx.simulate_mouse_move(next, MouseButton::Left, Modifiers::none());
        let value = view.read_with(cx, |v, _| v.value);
        assert!(value > 0.5 && value < 1.0, "{value}");
        cx.simulate_mouse_up(next, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        let center = cx.debug_bounds("fill-handle").unwrap().center();
        let offset = center - next;
        assert!(f32::from(if vertical { offset.y } else { offset.x }).abs() < 1.0);
    }
}

#[gpui::test]
fn grab_follows_outside_the_window_until_release(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let at = cx.debug_bounds("s-handle").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    // ウィンドウの外（右の遠く）までドラッグしても掴んだまま、端で止まる。
    cx.simulate_mouse_move(
        point(px(5000.0), px(900.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(view.read_with(cx, |v, _| v.0), 1.0);
    // 外から戻ってきても追従する。
    let s = cx.debug_bounds("s").unwrap();
    cx.simulate_mouse_move(
        point(s.origin.x + px(100.0), px(900.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    let held = view.read_with(cx, |v, _| v.0);
    assert!(held > 0.4 && held < 0.6, "{held}");
    // 外で離したら止まる。
    cx.simulate_mouse_up(
        point(px(5000.0), px(900.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(
        point(s.origin.x + px(10.0), px(900.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(view.read_with(cx, |v, _| v.0), held);
    // 離した通知は、ドラッグ中は来ず、離したときに1回だけ。
    assert_eq!(view.read_with(cx, |v, _| v.1), 1);
}

/// VR では、もう一方の手の移動や離しでつかみは終わらない。つかんだ手がパネルを失ったら終わる。
#[gpui::test]
fn only_the_grabbing_hand_releases(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let at = cx.debug_bounds("s-handle").unwrap().center();
    let from = |cx: &mut gpui::VisualTestContext, hand: u8| {
        cx.update(|_, cx| cx.set_global(InputSource(Some(hand), Default::default())));
    };
    // 手1の押下の後、再描画（覆い）より先に届いたもう一方の手の押下は、グラブ中の手を替えず、値も動かさない。
    let s = cx.debug_bounds("s").unwrap();
    cx.update(|window, cx| {
        for (hand, x) in [(1, at.x), (0, s.origin.x + px(1.0))] {
            cx.set_global(InputSource(Some(hand), Default::default()));
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: point(x, at.y),
                    button: MouseButton::Left,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        }
    });
    assert_eq!(view.read_with(cx, |v, _| v.0), 0.5);
    from(cx, 0);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.1), 0);
    from(cx, 1);
    cx.simulate_event(MouseExitEvent {
        position: at,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    assert_eq!(view.read_with(cx, |v, _| v.1), 1);
}

#[gpui::test]
fn lost_release_is_noticed_on_the_next_move(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let at = cx.debug_bounds("s-handle").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    // 離した知らせが来ないまま、ボタンを押していない動きが来た。
    cx.simulate_mouse_move(point(px(5000.0), px(0.0)), None, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.0), 0.5);
    // 離したとみなした時点で、離した知らせも届く（決めるのを取りこぼさない）。
    assert_eq!(view.read_with(cx, |v, _| v.1), 1);
}

#[gpui::test]
fn pressing_the_groove_moves_the_handle_there_and_grabs_it(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let s = cx.debug_bounds("s").unwrap();
    let at = |x: f32| point(s.origin.x + px(x), s.center().y);
    // 移動幅は約 167.6px、始点はハンドルの幅の半分（約 16.2px）の位置: x = 167px は値 0.9。
    cx.simulate_mouse_down(at(167.0), MouseButton::Left, Modifiers::none());
    assert!((view.read_with(cx, |v, _| v.0) - 0.9).abs() < 0.01);
    // そのままつかんでいる。
    cx.simulate_mouse_move(at(49.7), MouseButton::Left, Modifiers::none());
    assert!((view.read_with(cx, |v, _| v.0) - 0.2).abs() < 0.01);
    cx.simulate_mouse_up(at(49.7), MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.1), 1);
}

fn slide(at: gpui::Point<gpui::Pixels>, dx: f32, phase: TouchPhase) -> ScrollEvent {
    ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: phase,
        source: Default::default(),
    }
}

#[gpui::test]
fn touch_slide_on_the_handle_follows_the_finger(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let at = cx.debug_bounds("s-handle").unwrap().center();
    // 長押しなしで、指の移動量の合計だけハンドルが動く（約 167.6px の移動幅で 16.8px = 0.1）。
    cx.simulate_event(slide(at, 8.4, TouchPhase::Started));
    cx.simulate_event(slide(at, 8.4, TouchPhase::Moved));
    assert!((view.read_with(cx, |v, _| v.0) - 0.6).abs() < 0.01);
    // 行き過ぎても、指が戻れば戻る。
    cx.simulate_event(slide(at, 900.0, TouchPhase::Moved));
    assert_eq!(view.read_with(cx, |v, _| v.0), 1.0);
    cx.simulate_event(slide(at, -900.0, TouchPhase::Moved));
    assert!((view.read_with(cx, |v, _| v.0) - 0.6).abs() < 0.01);
    // 終わったら次のスライドは今の位置から。
    assert_eq!(view.read_with(cx, |v, _| v.1), 0, "滑らせている間は来ない");
    cx.simulate_event(slide(at, 0.0, TouchPhase::Ended));
    // 離した後の惰性（同じ段階の入力）が続いても、離した通知は1回。
    cx.simulate_event(slide(at, 3.0, TouchPhase::Ended));
    assert_eq!(view.read_with(cx, |v, _| v.1), 1);
    let now = cx.debug_bounds("s-handle").unwrap().center();
    cx.simulate_event(slide(now, -16.8, TouchPhase::Started));
    assert!((view.read_with(cx, |v, _| v.0) - 0.5).abs() < 0.01);
}

#[gpui::test]
fn touch_slide_off_the_handle_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let s = cx.debug_bounds("s").unwrap();
    let groove = point(s.origin.x + px(180.0), s.center().y);
    cx.simulate_event(slide(groove, 50.0, TouchPhase::Moved));
    cx.simulate_event(slide(groove, 0.0, TouchPhase::Ended));
    assert_eq!(view.read_with(cx, |v, _| (v.0, v.1)), (0.5, 0));
}

#[gpui::test]
fn grabbing_does_not_move_the_value(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let b = cx.debug_bounds("s-handle").unwrap();
    // ハンドルの端をグラブしても値は動かない。ポインターの絶対位置 − グラブしたオフセット が値になる。
    let edge = point(b.origin.x + px(2.0), b.center().y);
    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.0), 0.5);
    cx.simulate_mouse_move(
        point(edge.x + px(16.8), edge.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert!((view.read_with(cx, |v, _| v.0) - 0.6).abs() < 0.01);
}

/// スライダーと、その下の要素が受けた移動の回数。
struct Beside(u32);

impl Render for Beside {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let other = div()
            .id("other")
            .debug_selector(|| "other".into())
            .w(px(100.0))
            .h(px(40.0))
            .on_mouse_move(move |_, _, cx| this.update(cx, |s, _| s.0 += 1));
        let slider = slider(&Theme::DARK, "s", 0.5, |_, _, _| {});
        div().p(px(40.0)).child(slider).child(other)
    }
}

#[gpui::test]
fn other_elements_ignore_the_pointer_while_grabbed(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Beside(0));
    cx.run_until_parked();
    let handle = cx.debug_bounds("s-handle").unwrap().center();
    let other = cx.debug_bounds("other").unwrap().center();
    let moved = |cx: &mut gpui::VisualTestContext, button: Option<MouseButton>| {
        cx.simulate_mouse_move(other, button, Modifiers::none());
        view.read_with(cx, |v, _| v.0)
    };
    assert_eq!(moved(cx, None), 1);
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(moved(cx, Some(MouseButton::Left)), 1, "つかんでいる間");
    cx.simulate_mouse_up(other, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(moved(cx, None), 2, "離した後");
}

#[gpui::test]
fn halo_spreads_from_the_golden_ratio_handle_and_draws_back(cx: &mut TestAppContext) {
    let (_, cx) = setup(cx);
    cx.update(|_, cx| cx.set_global(design::Motion::default()));
    drive::hold();
    let handle = cx.debug_bounds("s-handle").unwrap();
    let ratio = f32::from(handle.size.width) / f32::from(handle.size.height);
    assert!((ratio - 1.618).abs() < 0.05, "{ratio}");
    // リングがハンドルの上へはみ出す量。
    let spread = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("s-handle-halo")
            .map_or(0.0, |halo| f32::from(handle.top() - halo.top()))
    };
    let later = |ms| drive::advance(std::time::Duration::from_millis(ms));
    assert_eq!(spread(cx), 0.0);
    cx.simulate_mouse_move(handle.center(), None, Modifiers::none());
    spread(cx);
    later(50);
    let mid = spread(cx);
    assert!(mid > 0.0 && mid < 5.0, "{mid}");
    later(500);
    assert_eq!(spread(cx), 5.0);
    cx.simulate_mouse_move(point(px(0.0), px(0.0)), None, Modifiers::none());
    spread(cx);
    later(150);
    let mid = spread(cx);
    assert!(mid > 0.0 && mid < 5.0, "{mid}");
    later(500);
    assert_eq!(spread(cx), 0.0);
}

/// ハンドルより狭い親。
struct Narrow(f32);

impl Render for Narrow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let slider = slider(&Theme::DARK, "s", self.0, move |v, _, cx| {
            this.update(cx, |s, cx| {
                s.0 = v;
                cx.notify()
            })
        })
        .fill();
        div().p(px(40.0)).child(div().w(px(30.0)).child(slider))
    }
}

#[gpui::test]
fn a_filling_slider_keeps_its_travel_in_a_narrow_parent(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Narrow(0.5));
    cx.run_until_parked();
    let at = cx.debug_bounds("s-handle").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let right = point(at.x + px(1.0), at.y);
    cx.simulate_mouse_move(right, MouseButton::Left, Modifiers::none());
    let v = view.read_with(cx, |v, _| v.0);
    assert!(v > 0.5 && v < 0.6, "{v}");
}

/// シークバーは、バーのどこかを指すかつかんでいる間だけ、ハンドルを出す。
struct Seek {
    value: f32,
    released: Vec<f32>,
}

impl Render for Seek {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, released) = (cx.entity(), cx.entity());
        let slider = slider(&Theme::DARK, "s", self.value, move |v, _, cx| {
            this.update(cx, |s, cx| {
                s.value = v;
                cx.notify()
            })
        })
        .seek(&Theme::DARK)
        .on_release(move |v, _, cx| released.update(cx, |s, _| s.released.push(v)));
        div().p(px(40.0)).child(div().w(px(200.0)).child(slider))
    }
}

#[gpui::test]
fn a_seek_bar_shows_its_handle_only_while_in_use(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Seek {
        value: 0.5,
        released: Vec::new(),
    });
    cx.run_until_parked();
    let shown = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds("s-handle").is_some()
    };
    let bar = cx.debug_bounds("s").unwrap();
    let at = |x: f32| point(bar.left() + px(x), bar.center().y);
    let away = point(px(0.0), px(0.0));
    assert!(!shown(cx), "指していない");
    cx.simulate_mouse_move(at(5.0), None, Modifiers::none());
    assert!(shown(cx), "ハンドルから離れた所を指しても出す");
    cx.simulate_mouse_move(away, None, Modifiers::none());
    assert!(!shown(cx));
    // 指さずに押しても（指で触れたなど）、そこへ移ってつかむ。バーの外へ動かしても、離すまで出したままにする。
    cx.simulate_mouse_down(at(150.0), MouseButton::Left, Modifiers::none());
    let value = view.read_with(cx, |v, _| v.value);
    assert!(value > 0.75 && value < 0.85, "{value}");
    cx.simulate_mouse_move(at(-50.0), MouseButton::Left, Modifiers::none());
    assert!(shown(cx));
    assert!(view.read_with(cx, |v, _| v.released.is_empty()));
    cx.simulate_mouse_up(at(-50.0), MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.released.clone()), [0.0]);
    cx.simulate_mouse_move(away, None, Modifiers::none());
    assert!(!shown(cx));
}
