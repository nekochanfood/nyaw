//! A plugin pinned to the dashboard bar gets a button there, and pressing it docks the plugin's page above the bar.
//! Runs the real wrist and dashboard on the novr emulator, with the counter example loaded as a development plugin.

use app_shell::AppShell as Wrist;
use gpui::TestAppContext;
use testkit::{Button, Driver, NoVrKit};

const COUNTER: &str = "io.github.example.counter";

fn settle(kit: &mut NoVrKit<Wrist>) {
    for _ in 0..40 {
        kit.step();
    }
}

#[gpui::test]
fn a_pinned_plugin_docks_its_page_from_the_bar(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        let example = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../plugins/examples/counter"
        );
        plugins::load_now(std::path::Path::new(example), plugins::Source::Dev, cx);
        plugins::pin(COUNTER, true, cx);
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    kit.step().step();
    // The left hand's X button twice shows the dashboard (see `dashboard.rs`).
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    settle(&mut kit);
    let dashboard = kit.read(|w| w.dashboard).expect("dashboard opened");

    let next = kit.panel_count();
    kit.select_panel(dashboard)
        .click("dashboard-plugin-io.github.example.counter");
    settle(&mut kit);
    assert!(kit.panel_count() > next, "the button opened nothing");
    let page = next;
    let slot = kit.kernel.panel(page).parent.expect("docked");
    assert!(slot.panel == dashboard && slot.slot.is_some());
    // The plugin draws its page there.
    kit.select_panel(page).hover("counter-value");

    // The same button closes it again.
    kit.select_panel(dashboard)
        .click("dashboard-plugin-io.github.example.counter");
    settle(&mut kit);
    assert!(kit.kernel.panel(page).closed);
}
