//! E2E for the reset page (`settings-reset`) on the Settings screen, with the VR laser: every reset asks first, the
//! dictionary and the wrist clock ask once, and resetting all data asks twice before it restarts nyaw.

use gpui::TestAppContext;
use kernel::Pose;
use kernel::subsystems::ime::{Command, Event, Ime};
use preferences::Preference;
use settings::{Page, Settings};
use testkit::{Driver, VrKit};

fn open<'a>(cx: &'a mut TestAppContext) -> VrKit<'a, Settings> {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-reset").step().step();
    assert!(kit.read(|s| s.pages == [Page::Reset]));
    kit
}

#[gpui::test]
fn the_dictionary_is_reset_after_a_confirmation(cx: &mut TestAppContext) {
    let mut kit = open(cx);
    let (ime, commands, events) = Ime::fixed();
    kit.kernel.set_ime(ime);
    // Each dialog opens as a new panel.
    for (dialog, button, reset) in [(1, "confirm-cancel", false), (2, "confirm-ok", true)] {
        kit.panel(0).click("reset-dictionary").step();
        assert!(!commands.try_iter().any(|c| c == Command::Reset), "asks");
        kit.panel(dialog).click(button).step();
        let asked = commands.try_iter().any(|c| c == Command::Reset);
        assert_eq!(asked, reset, "{button}");
    }
    kit.panel(0).settle();
    for failed in [true, false] {
        events.send(Event::Forgot { failed }).unwrap();
        kit.step().settle();
        let shown = kit.try_bounds("reset-dictionary-failed").is_some();
        assert_eq!(shown, failed);
    }
}

#[gpui::test]
fn the_wrist_clock_goes_back_after_a_confirmation(cx: &mut TestAppContext) {
    let mut kit = open(cx);
    let placed = |kit: &mut VrKit<'_, Settings>| {
        let saved = kit.app(|cx| preferences::get(cx));
        (saved.wrist_offset, saved.wrist_scale)
    };
    kit.app(|cx| {
        preferences::set(Preference::WristOffset(Some(Pose::IDENTITY)), cx);
        preferences::set(Preference::WristScale(1.5), cx);
    });
    kit.step();
    for (dialog, button, now) in [
        (1, "confirm-cancel", (Some(Pose::IDENTITY), 1.5)),
        (2, "confirm-ok", (None, 1.0)),
    ] {
        kit.panel(0).click("reset-wrist").step();
        kit.panel(dialog).click(button).step().step();
        assert_eq!(placed(&mut kit), now, "{button}");
    }
}

/// The first dialog only opens the second one. The last button restarts nyaw, so this test does not press it.
#[gpui::test]
fn resetting_all_data_asks_twice(cx: &mut TestAppContext) {
    let mut kit = open(cx);
    let quits =
        |kit: &mut VrKit<'_, Settings>| kit.app(|cx| cx.default_global::<ui::PanelControl>().quit);
    kit.click("reset-all").step();
    kit.panel(1).click("confirm-ok").step().step();
    assert!(kit.kernel.panel(1).closed, "the first dialog closes");
    assert!(!kit.kernel.panel(2).closed, "the second dialog opens");
    assert!(!quits(&mut kit));
    kit.panel(2).click("confirm-cancel").step().step();
    assert!(kit.kernel.panel(2).closed);
    assert!(!quits(&mut kit));
}
