use design::{
    Motion, Theme,
    components::{Variant, button, choice},
    drive,
};
use gpui::{
    Context, IntoElement, Modifiers, MouseButton, Render, TestAppContext, Window, div, prelude::*,
    px,
};

struct View(bool);

impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let b = button(&Theme::DARK, "b", "Go", Variant::Primary);
        div()
            .p(px(40.0))
            .child(if self.0 { b.no_ripple() } else { b })
    }
}

/// ボタンを押した直後に、波紋のために描き続けようとしているか。
fn animating_after_press(cx: &mut TestAppContext, opt_out: bool) -> bool {
    cx.update(|cx| cx.set_global(Motion::default()));
    let (_, cx) = cx.add_window_view(|_, _| View(opt_out));
    cx.simulate_resize(gpui::size(px(400.0), px(200.0)));
    cx.run_until_parked();
    let at = cx.debug_bounds("b").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    // 押下の色の移り変わり（NORMAL）が終わり、波紋（SLOW）だけが残る時点まで待つ。
    std::thread::sleep(std::time::Duration::from_millis(250));
    cx.update(|w, cx| {
        cx.global_mut::<Motion>().animating.clear();
        w.refresh();
    });
    cx.run_until_parked();
    cx.update(|_, cx| !cx.global::<Motion>().animating.is_empty())
}

#[gpui::test]
fn press_starts_a_ripple_unless_opted_out(cx: &mut TestAppContext) {
    assert!(animating_after_press(cx, false));
}

#[gpui::test]
fn no_ripple_opts_out(cx: &mut TestAppContext) {
    assert!(!animating_after_press(cx, true));
}

/// ホバーを保持する要素。
struct Hovered(std::rc::Rc<std::cell::Cell<bool>>);

impl Render for Hovered {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let seen = self.0.clone();
        div().p(px(40.0)).child(
            div()
                .id("h")
                .debug_selector(|| "h".into())
                .size(px(100.0))
                .on_hover(move |h, _, _| seen.set(*h)),
        )
    }
}

/// ポインターがパネルから離れたら、再描画してもホバーに戻らない（最後の位置の下の要素が光り続けない。子要素が動く通知の
/// カードで、指していないカードがホバーの色になっていた）。
#[gpui::test]
fn leaving_the_window_does_not_rehover_on_redraw(cx: &mut TestAppContext) {
    let seen = std::rc::Rc::new(std::cell::Cell::new(false));
    let (_, cx) = cx.add_window_view({
        let seen = seen.clone();
        move |_, _| Hovered(seen)
    });
    cx.run_until_parked();
    let at = cx.debug_bounds("h").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    assert!(seen.get());
    cx.simulate_event(gpui::MouseExitEvent {
        position: at,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
    assert!(!seen.get());
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(!seen.get(), "描き直してもホバーに戻らない");
}

/// 選択肢1つ。値は選択中かどうか。
struct Choice(bool);

impl Render for Choice {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let graphic = div().size(px(60.0));
        choice(&Theme::DARK, "c", self.0, graphic, "One").w(px(120.0))
    }
}

/// 選択肢は、図の上を指しても色が変わるのは丸だけで、選ぶと丸の中の円が途中の大きさを経て広がる。
#[gpui::test]
fn a_choice_reacts_only_in_its_mark(cx: &mut TestAppContext) {
    drive::hold();
    cx.update(|cx| cx.set_global(Motion::default()));
    let (view, cx) = cx.add_window_view(|_, _| Choice(false));
    // 描画した四角形の幅と色。
    let quads = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let of = |q: &gpui::Quad| (q.bounds.size.width.as_f32(), q.background.as_solid());
            window.painted_quads().iter().map(of).collect::<Vec<_>>()
        })
    };
    let settle = || drive::advance(std::time::Duration::from_secs(1));
    let scale = cx.update(|window, _| window.scale_factor());
    let rest = quads(cx);
    let cell = cx.debug_bounds("c").unwrap();
    let graphic = cell.origin + gpui::point(px(20.0), px(20.0));
    cx.simulate_mouse_move(graphic, None, Modifiers::none());
    quads(cx);
    settle();
    let hovered = quads(cx);
    assert_ne!(rest, hovered);
    let wide = |quads: &[(f32, Option<gpui::Hsla>)]| {
        let wide = quads.iter().filter(|q| q.0 > 30.0 * scale);
        wide.filter(|q| q.1.is_some_and(|c| c.a > 0.0)).count()
    };
    assert_eq!(
        (wide(&rest), wide(&hovered)),
        (0, 0),
        "no ground of its own"
    );

    view.update(cx, |v, _| v.0 = true);
    let start = quads(cx);
    drive::advance(std::time::Duration::from_millis(60));
    let middle = quads(cx);
    settle();
    let end = quads(cx);
    // アクセント色の円の幅。
    let circle = |quads: &[(f32, Option<gpui::Hsla>)]| {
        let found = quads.iter().find(|q| q.1.is_some_and(|c| c.s > 0.1));
        found.map_or(0.0, |q| q.0)
    };
    assert_eq!(circle(&start), 0.0);
    assert!(circle(&middle) > 0.0 && circle(&middle) < circle(&end));
    assert_eq!(circle(&end), 24.0 * scale);
}
