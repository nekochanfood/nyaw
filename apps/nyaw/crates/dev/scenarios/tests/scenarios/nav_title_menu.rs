//! The title of a panel's navigation bar is a button only when the panel asks for it (`PanelSpec::title_menu`). Its popover
//! stands over the bar with its left edge on the bar's left edge, as does the "…" menu.

use design::components::{Variant, button};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*};
use testkit::{Action, Driver, Vec2, VrKit};
use ui::{BarSide, PanelControl, PanelSpec, bar_popover};

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Opens a panel (with a bar) whose title opens a popover of three rows.
struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = design::Theme::current(cx);
        div()
            .size_full()
            .child(
                button(&theme, "open", "Open", Variant::Default).on_click(|_, _, cx| {
                    let spec = PanelSpec::spawn(0, |_, _, _| Blank)
                        .titled_text("Display 1")
                        .title_menu(|owner, cx| {
                            cx.default_global::<PanelControl>().spawns.push(bar_popover(
                                owner,
                                BarSide::Left,
                                3,
                                |_, _, _| Blank,
                            ));
                        });
                    cx.default_global::<PanelControl>().spawns.push(spec);
                }),
            )
    }
}

/// The panel, its bar and the popover opened from the bar.
const OWNER: usize = 1;
const BAR: usize = 2;
const POPOVER: usize = 3;

/// Opens the panel with its bar and presses `button` on the bar to open its popover.
fn open<'a>(cx: &'a mut gpui::TestAppContext, button: &'static str) -> VrKit<'a, Host> {
    let mut kit = scenarios::vr(cx, |_, _| Host);
    kit.click("open").step();
    assert_eq!(kit.kernel.panel(BAR).nav_bar_of, Some(OWNER));
    kit.panel(BAR).click(button).step();
    assert_eq!(
        kit.kernel.panel(POPOVER).parent.map(|p| p.panel),
        Some(OWNER)
    );
    kit
}

/// Opens the popover of `button`. Returns the popover's left and right edges as the distance from the bar's own (m), and
/// the bar's width (m).
fn open_from_bar(cx: &mut gpui::TestAppContext, button: &'static str) -> (f32, f32, f32) {
    let kit = open(cx, button);
    let (b, p) = (kit.kernel.panel(BAR), kit.kernel.panel(POPOVER));
    let x = b.pose.inverse().transform_point(p.pose.position).x;
    let left = (x - p.size.x / 2.0) + b.size.x / 2.0;
    let right = (x + p.size.x / 2.0) - b.size.x / 2.0;
    (left, right, b.size.x)
}

#[gpui::test]
fn the_title_popover_stands_on_the_left_edge_of_the_bar(cx: &mut gpui::TestAppContext) {
    let (left, right, width) = open_from_bar(cx, "nav-title");
    assert!(left.abs() < 0.01 * width, "left edge off by {left} m");
    assert!(right < 0.0, "the popover is narrower than the bar");
}

#[gpui::test]
fn the_more_menu_stands_on_the_left_edge_of_the_bar(cx: &mut gpui::TestAppContext) {
    let (left, right, width) = open_from_bar(cx, "nav-more");
    assert!(left.abs() < 0.01 * width, "left edge off by {left} m");
    assert!(right < 0.0, "the menu is narrower than the bar");
}

/// Presses the empty part of the bar to close the popover of `button`: the bar keeps its shape while the trigger is held
/// and after it is released.
fn close_from_bar(cx: &mut gpui::TestAppContext, button: &'static str) {
    let mut kit = open(cx, button);
    let (title, close) = (kit.bounds("nav-title"), kit.bounds("nav-close"));
    let gap = (title.right() + close.left()) / 2.0;
    kit.point_at(Vec2::new(gap.into(), close.center().y.into()));
    let open = kit.bounds("nav-close");
    kit.press(Action::Select);
    assert!(kit.kernel.panel(POPOVER).closed);
    for step in 0..10 {
        if step == 5 {
            kit.release(Action::Select);
        }
        // The bar folds in real time.
        std::thread::sleep(std::time::Duration::from_millis(50));
        kit.step();
        assert_eq!(kit.bounds("nav-close"), open, "step {step}");
    }
}

#[gpui::test]
fn the_bar_stays_open_while_a_press_on_it_closes_the_title_popover(cx: &mut gpui::TestAppContext) {
    close_from_bar(cx, "nav-title");
}

#[gpui::test]
fn the_bar_stays_open_while_a_press_on_it_closes_the_more_menu(cx: &mut gpui::TestAppContext) {
    close_from_bar(cx, "nav-more");
}
