//! A plugin pinned to the dashboard bar gets a button there. Pressing it docks the plugin's page above the bar, and
//! pressing it again closes the page. Runs the real wrist and dashboard on both runtimes, with the counter example
//! loaded as a development plugin.

use app_shell::AppShell as Wrist;
use gpui::TestAppContext;
use kernel::PanelId;
use testkit::Driver;

const COUNTER: &str = "net.chanfoo.nyaw.example.counter";
const BUTTON: &str = "dashboard-plugin-net.chanfoo.nyaw.example.counter";

fn wrist(cx: &mut gpui::Context<Wrist>) -> Wrist {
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
}

/// The same steps on each runtime. `on` points the kit at a panel, `closed` says whether a panel has closed, and
/// `settle` runs frames until opening and docking have finished.
fn scenario<D: Driver<Wrist>>(
    kit: &mut D,
    on: impl Fn(&mut D, PanelId),
    closed: impl Fn(&mut D, PanelId) -> bool,
    settle: impl Fn(&mut D),
) {
    settle(kit);
    // The dashboard opens hidden at startup; show it as the controller shortcut would.
    let dashboard = kit.read(|w| w.dashboard).expect("dashboard opened");
    kit.app(|cx| dashboard::show(dashboard, cx));
    settle(kit);

    on(kit, dashboard);
    kit.click(BUTTON);
    settle(kit);
    let page = kit.app(|cx| ui::docked(cx)).expect("the page is docked");
    // The plugin draws its page there.
    on(kit, page);
    kit.hover("counter-value");

    on(kit, dashboard);
    kit.click(BUTTON);
    settle(kit);
    assert!(closed(kit, page), "the same button closes the page");
}

#[gpui::test]
fn novr(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| wrist(cx));
    scenario(
        &mut kit,
        |kit, panel| {
            kit.select_panel(panel);
        },
        |kit, panel| kit.kernel.panel(panel).closed,
        |kit| {
            for _ in 0..40 {
                kit.step();
            }
        },
    );
}

#[gpui::test]
fn vr(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| wrist(cx));
    scenario(
        &mut kit,
        |kit, panel| {
            kit.panel(panel);
        },
        |kit, panel| kit.kernel.panel(panel).closed,
        |kit| {
            for _ in 0..40 {
                kit.step();
            }
        },
    );
}
