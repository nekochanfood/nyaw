//! A Playwright-style E2E test foundation. Tests only state which element to operate and how,
//! and never write profile names or coordinate math.
//!
//! Runtimes are equal "means", so a kit is provided equally for each runtime:
//!
//! - [`NoVrKit`]: novr (emulator). As in production novr, points and clicks with the mouse (right-hand controller),
//!   and the image the user sees is the emulator screen ([`NoVrKit::screenshot`]). No window is shown.
//! - [`VrKit`]: VR (mock). Operates via the laser, and rendering is sent to the VR panel.
//!
//! [`DesktopKit`] sends the mouse directly to the panel window without going through a runtime (for real runtimes with no controllers).
//!
//! Basic operations ([`Driver`]) must be doable natively on every runtime, so a scenario of
//! basic operations is written once and run on all runtimes with [`on_every_runtime!`]. VR-specific features
//! (hands, controller models, panel movement, etc.) are [`VrKit`]'s own methods, and tests that only look at UI logic
//! are verified with [`NoVrKit`] alone.
//!
//! ```ignore
//! fn click_counts<D: Driver<Testing>>(kit: &mut D) {
//!     kit.click("click-me");
//!     assert_eq!(kit.read(|h| h.clicks), 1);
//! }
//! on_every_runtime!(click_counts, |_, _| Testing::default());
//! ```
//!
//! Elements are specified with GPUI's `.debug_selector(|| "name".into())`.
//!
//! The kits run the same frame functions as production (`panels`). They use whatever [`panels::Shell`] is plugged into the
//! app, so plug in yours (`panels::set_shell`) before creating a kit; without one, every behaviour is the default.
//!
//! Setting the environment variable `PANTHER_E2E_WATCH` (display time per frame, in ms) lets you watch the panels in a window during tests.
//!
//! For tests on real runtimes (Monado / SteamVR), use [`runtimes`] (install wizard, launch, and cleanup).

pub mod cli;
pub mod desktop;
pub mod novr;
mod panels;
pub mod raster;
pub mod runtimes;
pub mod vr_kit;
mod watch;

pub use desktop::DesktopKit;
use gpui::{Bounds, Pixels};
use kernel::PanelId;
use kernel::subsystems::ime::Ime;
pub use kernel::subsystems::input::Action;
pub use kernel::vr::novr::Button;
pub use kernel::vr::{Device, Hand, Pose, Quat, Vec2, Vec3};
pub use novr::NoVrKit;
pub use vr_kit::{DEFAULT_PROFILE, VrKit};

/// Basic operations that can be done natively on every runtime.
pub trait Driver<V> {
    /// Points at the center of an element (novr: emulator mouse; VR: laser).
    fn hover(&mut self, selector: &'static str) -> &mut Self;
    /// Clicks the center of an element (novr: left click = trigger; VR: select button).
    fn click(&mut self, selector: &'static str) -> &mut Self;
    /// Holds down at the center of an element (novr: left button; VR: select button). Moving with `hover` while held makes a drag.
    fn down(&mut self, selector: &'static str) -> &mut Self;
    /// Releases the button pressed by `down` at the place currently pointed at.
    fn up(&mut self) -> &mut Self;
    /// Grabs `from`, carries it to `to`, and releases (GPUI drag and drop).
    fn drag(&mut self, from: &'static str, to: &'static str) -> &mut Self {
        self.down(from).hover(to).up()
    }
    /// Scrolls vertically by `lines` lines at the center of an element (novr: arrow keys = right-hand stick; VR: stick).
    fn scroll(&mut self, selector: &'static str, lines: f32) -> &mut Self;
    /// Reads the view's state.
    fn read<R>(&mut self, f: impl FnOnce(&V) -> R) -> R;
    /// Color (0xRRGGBB) at the center of an element as visible to the user. novr: emulator screen; VR: panel texture.
    fn color_at(&mut self, selector: &'static str) -> u32;
    /// Reads or writes GPUI globals (such as the settings the frame loop copies from the kernel, `ui::settings`).
    fn app<R>(&mut self, f: impl FnOnce(&mut gpui::App) -> R) -> R;
    /// Steps one frame of the production frame loop (panel operations from the views, rendering, input).
    fn step(&mut self) -> &mut Self;
    /// Selects the panel used for subsequent operations and reads (such as a panel the app opened itself, like the
    /// keyboard, which gets the next PanelId).
    fn select_panel(&mut self, panel: PanelId) -> &mut Self;
    /// The bounds on the selected panel (logical pixels) of the element tagged with `debug_selector`, or `None` when it
    /// is not rendered.
    fn try_bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>>;
    /// Replaces text conversion (`Kernel::set_ime`), such as with the OS's real engines.
    fn set_ime(&mut self, ime: Ime);
    /// The open panel that shows `selector` (for panels the app opened itself, whose ids the test doesn't know).
    fn find(&mut self, selector: &'static str) -> Option<PanelId>;
    /// Steps enough frames for animations and asynchronous redraws to finish.
    fn settle(&mut self) -> &mut Self {
        for _ in 0..SETTLE_FRAMES {
            self.step();
        }
        self
    }
}

/// The frames [`Driver::settle`] steps.
pub const SETTLE_FRAMES: usize = 60;

/// Creates tests that run a basic-operation scenario `scenario(&mut impl Driver<V>)` with the kit of every runtime.
/// The tests are named `scenario::novr` / `scenario::vr`. `setup` (`fn(&mut App)`) runs before each kit is created, to
/// plug in the app's behaviour (`panels::set_shell`). Attributes written before the scenario's name (such as
/// `#[ignore = "..."]` for a scenario that needs something the usual run doesn't have) go on both tests.
#[macro_export]
macro_rules! on_every_runtime {
    ($(#[$attr:meta])* $scenario:ident, $build:expr) => {
        $crate::on_every_runtime!($(#[$attr])* $scenario, $build, |_: &mut gpui::App| {});
    };
    ($(#[$attr:meta])* $scenario:ident, $build:expr, $setup:expr) => {
        mod $scenario {
            // `$build` uses names from the caller's scope (such as the view type), so pull them in
            #[allow(unused_imports)]
            use super::*;

            #[gpui::test]
            $(#[$attr])*
            fn novr(cx: &mut gpui::TestAppContext) {
                cx.update($setup);
                super::$scenario(&mut $crate::NoVrKit::new(cx, $build));
            }

            #[gpui::test]
            $(#[$attr])*
            fn vr(cx: &mut gpui::TestAppContext) {
                cx.update($setup);
                super::$scenario(&mut $crate::VrKit::new(cx, $build));
            }
        }
    };
}
