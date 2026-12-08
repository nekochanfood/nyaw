//! The title of a panel's navigation bar is a button only when the panel asks for it (`PanelSpec::title_menu`). Its popover
//! stands over the bar with its left edge on the bar's left edge, while the "…" menu keeps to the right edge.

use design::components::{Variant, button};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*};
use testkit::Driver;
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

/// Opens the panel with its bar and presses `button` on the bar. Returns the popover's left and right edges as the distance
/// from the bar's own (m), and the bar's width (m).
fn open_from_bar(cx: &mut gpui::TestAppContext, button: &'static str) -> (f32, f32, f32) {
    let mut kit = scenarios::vr(cx, |_, _| Host);
    kit.click("open").step();
    let (owner, bar, popover) = (1, 2, 3);
    assert_eq!(kit.kernel.panel(bar).nav_bar_of, Some(owner));
    kit.panel(bar).click(button).step();
    assert_eq!(
        kit.kernel.panel(popover).parent.map(|p| p.panel),
        Some(owner)
    );
    let (b, p) = (kit.kernel.panel(bar), kit.kernel.panel(popover));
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
fn the_more_menu_stands_on_the_right_edge_of_the_bar(cx: &mut gpui::TestAppContext) {
    let (left, right, width) = open_from_bar(cx, "nav-more");
    assert!(right.abs() < 0.01 * width, "right edge off by {right} m");
    assert!(left > 0.0, "the menu is narrower than the bar");
}
