//! The setup wizard's first screen plays its intro on a real GPU: only the logo and the bubbles show while it plays,
//! the rest appears afterwards, the bubbles answer a click, and leaving the screen blends to the normal theme.
//! Writes `target/tmp/setup-intro-<mode>-*.bmp` to look at. Also prints how long a draw of the looping screen takes.
//! Real platform + GPU, so it needs a display. The GUI event loop must run on the main thread, so it has its own main.

pub fn main() {
    use std::{cell::RefCell, rc::Rc, time::Duration, time::Instant};

    use design::{Mode, Theme};
    use gpui::{
        AppContext, AsyncApp, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        PlatformInput, point, px,
    };
    use ui::{capture, open_panel_window};

    const SIZE: (u32, u32) = (1152, 864);

    type Shots = Vec<(String, Mode, ui::Frame)>;
    let shots: Rc<RefCell<Shots>> = Default::default();
    let out = shots.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        cx.set_global(design::Motion::default());
        cx.spawn(async move |cx| {
            for mode in [Mode::Dark, Mode::Light] {
                let window = cx.update(|cx| {
                    cx.set_global(design::Scheme::of(mode));
                    open_panel_window(cx, SIZE, |_, cx| {
                        let view = cx.new(|_| setup::SetupWizard::new(0));
                        cx.new(|_| ui::PanelRoot::new(view.into()))
                    })
                    .expect("cannot open panel window")
                });
                let draw = |cx: &mut AsyncApp| {
                    cx.update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed")
                        .expect("captured")
                };
                let start = Instant::now();
                // Draws every 16 ms until `at` ms after the window opened, then keeps the picture.
                let mut spent = Vec::new();
                let mut shoot = async |name: &str, at: u64, cx: &mut AsyncApp| {
                    loop {
                        let began = Instant::now();
                        let frame = draw(cx);
                        spent.push(began.elapsed());
                        if start.elapsed() >= Duration::from_millis(at) {
                            out.borrow_mut().push((name.to_owned(), mode, frame));
                            return;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                    }
                };
                let send = |events: Vec<PlatformInput>, cx: &mut AsyncApp| {
                    for event in events {
                        let _ = cx.update_window(window.into(), |_, window, cx| {
                            window.dispatch_event(event, cx)
                        });
                    }
                };
                let move_to = |x: f32, y: f32| {
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(x), px(y)),
                        ..Default::default()
                    })
                };
                let click = |x: f32, y: f32| {
                    let position = point(px(x), px(y));
                    vec![
                        move_to(x, y),
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                    ]
                };
                // The "Next" button at the bottom right.
                let next = (SIZE.0 as f32 - 110.0, SIZE.1 as f32 - 75.0);

                shoot("1-logo", 800, cx).await;
                // The background is repainted by a circle that grows from the center (the corners are last).
                shoot("1b-wiping", 1900, cx).await;
                shoot("2-bubbles", 2400, cx).await;
                // Pressing "Next" while it is hidden does nothing.
                send(click(next.0, next.1), cx);
                // Leave, so that the button is not hovered once it appears.
                send(vec![move_to(20.0, 20.0)], cx);
                shoot("3-hidden", 3300, cx).await;
                shoot("4-revealing", 4450, cx).await;
                shoot("5-done", 6500, cx).await;
                send(click(200.0, 250.0), cx);
                shoot("6-wave", 6750, cx).await;
                shoot("7-settled", 9000, cx).await;
                send(click(next.0, next.1), cx);
                send(vec![move_to(20.0, 20.0)], cx);
                shoot("8-leaving", 9130, cx).await;
                shoot("9-next-page", 10_000, cx).await;
                // "Back" at the bottom left: the logo and the bubbles replay, the rest stays.
                send(click(110.0, next.1), cx);
                send(vec![move_to(20.0, 20.0)], cx);
                shoot("10-replaying", 11_800, cx).await;
                shoot("11-replayed", 15_500, cx).await;

                spent.sort();
                println!(
                    "setup_intro {mode:?}: draw + readback median {:?}, p95 {:?}, max {:?} ({} draws)",
                    spent[spent.len() / 2],
                    spent[spent.len() * 95 / 100],
                    spent[spent.len() - 1],
                    spent.len()
                );
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let shots = shots.take();
    for (name, mode, frame) in &shots {
        let mode = format!("{mode:?}").to_lowercase();
        crate::look::save(frame, &format!("target/tmp/setup-intro-{mode}-{name}.bmp"));
    }
    // Pixels of `color` in the footer's band, where "Next" is.
    let in_footer = |frame: &ui::Frame, color: u32| {
        let rows = (frame.height - 130)..(frame.height - 20);
        rows.flat_map(|y| (frame.width / 2..frame.width - 20).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = ((y * frame.width + x) * 4) as usize;
                let want = color.to_be_bytes();
                (0..3).all(|c| frame.rgba[i + c].abs_diff(want[c]) <= 2)
            })
            .count()
    };
    // Pixels whose every channel lies between the two colors (a mix of them, within a small margin).
    let in_footer_between = |frame: &ui::Frame, a: u32, b: u32| {
        let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
        let rows = (frame.height - 130)..(frame.height - 20);
        rows.flat_map(|y| (frame.width / 2..frame.width - 20).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = ((y * frame.width + x) * 4) as usize;
                (0..3).all(|c| {
                    let v = frame.rgba[i + c];
                    v.saturating_add(3) >= a[c].min(b[c]) && v <= a[c].max(b[c]).saturating_add(3)
                })
            })
            .count()
    };
    // The share of the pixels of `color` in the whole frame.
    let share = |frame: &ui::Frame, color: u32| {
        let want = color.to_be_bytes();
        let n = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (0..3).all(|c| p[c].abs_diff(want[c]) <= 2))
            .count();
        n as f32 / (frame.width * frame.height) as f32
    };
    for mode in [Mode::Dark, Mode::Light] {
        let get = |name: &str| {
            let found = shots.iter().find(|(n, m, _)| n == name && *m == mode);
            &found.expect(name).2
        };
        // The background is repainted by a circle from the card of the normal theme to the branded one, and stays
        // branded afterwards (the bubbles and the content cover the rest, so a quarter is enough).
        let (card, branded) = (Theme::of(mode).card, Theme::branded(mode).background);
        let start = share(get("1-logo"), card);
        assert!(start > 0.5, "{mode:?}: starts in the normal card ({start})");
        // The circle starts when the logo has loaded and the readback is a frame or more behind the clock, so at
        // "2-bubbles" a slow GPU may still be far from the corners. Only the circle having started is required here;
        // every later shot has to be fully branded (below).
        let kept = share(get("2-bubbles"), branded);
        assert!(
            kept > 0.01,
            "{mode:?} 2-bubbles: the branded background has started ({kept})"
        );
        for name in [
            "3-hidden",
            "4-revealing",
            "5-done",
            "6-wave",
            "7-settled",
            "10-replaying",
            "11-replayed",
        ] {
            let kept = share(get(name), branded);
            assert!(
                kept > 0.25,
                "{mode:?} {name}: the branded background is kept ({kept})"
            );
            let leaked = share(get(name), card);
            assert!(
                leaked < 0.02,
                "{mode:?} {name}: the normal card is gone ({leaked})"
            );
        }
        // The branded "Next" is filled with the text color of the site.
        let fill = Theme::branded(mode).accent_solid;
        for name in ["1-logo", "2-bubbles", "3-hidden"] {
            let n = in_footer(get(name), fill);
            assert!(n < 100, "{mode:?} {name}: \"Next\" is hidden ({n})");
        }
        let shown = in_footer(get("5-done"), fill);
        assert!(shown > 4000, "{mode:?}: \"Next\" appears ({shown})");
        // Coming back replays the move to the branded theme too, so "Next" is somewhere between the two fills.
        let between = in_footer_between(get("10-replaying"), Theme::of(mode).accent_solid, fill);
        assert!(
            between > 4000,
            "{mode:?}: coming back keeps the rest shown ({between})"
        );
        // The next page is in the normal theme.
        let accent = Theme::of(mode).accent_solid;
        let normal = in_footer(get("9-next-page"), accent);
        assert!(
            normal > 4000,
            "{mode:?}: the next page is not branded ({normal})"
        );
    }
}
