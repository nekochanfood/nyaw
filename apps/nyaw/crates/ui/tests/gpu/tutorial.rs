//! Smoke test of the tutorial on the production frame loop (`ui::run_with`) with the real wrist, dashboard, beam and setup
//! wizard on the novr emulator, rendered on the real GPU. It goes through setup, opens the dashboard with X twice (which
//! starts the tutorial), passes every step with Next, and finishes. Each step's emulator screen goes to
//! `target/tmp/tutorial-*.bmp` to look at. Runs only with `--ignored` on a machine with a display.

use crate::common;

use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Driven, Emu};
use dashboard::CoachSpot;
use kernel::vr::novr::Button;
use kernel::vr::{Quat, Vec3};
use kernel::{Kernel, Pose, Vec2, VrBackend};

const SCREEN: (u32, u32) = (1280, 720);
/// Where setup puts its wizard (1.5m ahead of the eye at the origin) and its size in px (1px = 1mm).
const WIZARD: Vec3 = Vec3::new(0.0, 0.0, -1.5);
const WIZARD_PX: (f32, f32) = (1152.0, 864.0);
/// The pages of setup before Done in novr (no SteamVR step).
const SETUP_PAGES: usize = 5;
/// Times to press X twice again when the kernel did not count the double press (each pair is two frames apart, so a
/// slow frame can push it past `kernel::DOUBLE_PRESS`).
const DOUBLE_PRESS_TRIES: u32 = 3;
/// Steps of the tour from the first screen up to Done, and where the coach stands at each when only Next is pressed:
/// docked at first, above the bar while nothing is docked, beside the docked screen (lower by the screen's bar).
const STEPS: [(&str, CoachSpot); 14] = [
    ("intro", CoachSpot::Docked),
    ("bar", CoachSpot::Bar),
    ("toggle", CoachSpot::Bar),
    ("menu", CoachSpot::Bar),
    ("quick-settings", CoachSpot::Bar),
    ("grab", CoachSpot::Beside),
    ("dock", CoachSpot::Beside),
    ("nav-bar", CoachSpot::Below),
    // Quick settings closes on the way in, so the slot is free.
    ("launcher", CoachSpot::Bar),
    ("pick", CoachSpot::Beside),
    ("operate", CoachSpot::Beside),
    ("minimize", CoachSpot::Below),
    // The practice window is put away, so the slot is free.
    ("recall", CoachSpot::Bar),
    ("done", CoachSpot::Bar),
];

pub fn main() -> ExitCode {
    if !common::should_run("tutorial") {
        return ExitCode::SUCCESS;
    }
    let (backend, emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, Default::default());
    // As in `main`: the wrist (with the dashboard and the toast), the beam, and setup on a first run.
    let mut panels = vec![app_shell::spec(
        &kernel.settings(),
        &preferences::Preferences::load(kernel.app_config()),
        |from, opened| testing::spec(from, opened),
        |from, opened| settings::spec(from, opened),
    )];
    panels.extend(beam::specs());
    panels.push(setup::spec());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&emu, &remote)))
            .is_ok();
        println!("tutorial: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: false,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("tutorial", &result)
}

/// The screen point of pixel `(x, y)` on a panel at `pose` that is `size` px and `width` m wide.
pub fn on_panel(emu: &Emu, pose: Pose, size: (f32, f32), width: f32, (x, y): (f32, f32)) -> Vec2 {
    let k = width / size.0;
    let local = Vec3::new((x - size.0 / 2.0) * k, (size.1 / 2.0 - y) * k, 0.0);
    let world = pose.transform_point(local);
    emu.run(move |e| e.project(world))
        .expect("the panel is in front of the eye")
}

pub fn click(emu: &Emu, at: Vec2) {
    press(emu, at);
    // Let the page change and the panels settle.
    std::thread::sleep(Duration::from_millis(900));
}

/// Clicks without waiting for the page change to finish.
fn press(emu: &Emu, at: Vec2) {
    emu.point(Some(at));
    std::thread::sleep(Duration::from_millis(150));
    emu.button(Button::Trigger, true);
    std::thread::sleep(Duration::from_millis(80));
    emu.button(Button::Trigger, false);
}

fn shoot(emu: &Emu, name: &str) -> (u32, u32, Vec<u8>) {
    let (width, height, rgba) = emu.run(|e| e.screenshot());
    let frame = ui::Frame {
        width,
        height,
        rgba: rgba.clone(),
    };
    crate::look::save(&frame, &format!("target/tmp/tutorial-{name}.bmp"));
    (width, height, rgba)
}

fn color((w, _, rgba): &(u32, u32, Vec<u8>), at: Vec2) -> [u8; 3] {
    let i = ((at.y as u32 * w + at.x as u32) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

/// Asks the frame loop for `f` and waits for the answer.
fn ask<R: Send + 'static>(
    remote: &Sender<ui::Remote>,
    f: impl FnOnce(&mut gpui::App) -> R + Send + 'static,
) -> R {
    let (tx, rx) = channel();
    remote
        .send(Box::new(move |cx| {
            let _ = tx.send(f(cx));
        }))
        .expect("frame loop has stopped");
    rx.recv_timeout(common::TIMEOUT).expect("no answer")
}

/// Waits up to `within` until `pred` holds in the app, asking every 50 ms. Returns whether it held.
fn until(
    remote: &Sender<ui::Remote>,
    within: Duration,
    pred: impl Fn(&mut gpui::App) -> bool + Clone + Send + 'static,
) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if ask(remote, pred.clone()) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Setup holds the lockdown on every page but Done.
fn locked(cx: &mut gpui::App) -> bool {
    ui::settings(cx).lockdown
}

/// The double presses of X the kernel has counted (shared by every panel).
fn double_presses(cx: &mut gpui::App) -> u32 {
    cx.try_global::<ui::PanelControl>()
        .and_then(|c| c.panels.values().map(|p| p.status.double_press).max())
        .unwrap_or(0)
}

/// Startup, then Next through every page of setup until Done. Pages change on time, not on frames, so on a slow machine
/// a press can come before "Next" shows up; such a press does nothing, so Next is pressed again until setup is at Done
/// (where it lets go of the lockdown).
pub fn pass_setup(emu: &Emu, remote: &Sender<ui::Remote>) {
    // Startup and the first renders.
    // The first page hides "Next" until its intro (about 4 s after the logo loads) ends.
    std::thread::sleep(Duration::from_secs(6));
    assert!(
        until(remote, common::TIMEOUT, locked),
        "the setup wizard did not open"
    );
    let wizard = Pose::new(WIZARD, Quat::IDENTITY);
    // "Next" sits at the lower right of every page (margin 24 + padding 24, at least 135 px wide).
    let next = on_panel(
        emu,
        wizard,
        WIZARD_PX,
        WIZARD_PX.0 / 1000.0,
        (1040.0, WIZARD_PX.1 - 48.0 - 27.0),
    );
    let mut presses = 0;
    while ask(remote, locked) {
        assert!(
            presses < SETUP_PAGES * 3,
            "setup did not reach Done after {presses} presses of Next"
        );
        click(emu, next);
        presses += 1;
    }
    println!("tutorial: setup reached Done after {presses} presses of Next");
}

/// X twice opens the dashboard and finishes setup; the dashboard starts the tutorial. Presses again if the kernel did
/// not count the pair, then waits for the tutorial to start.
pub fn open_dashboard(emu: &Emu, remote: &Sender<ui::Remote>) {
    let before = ask(remote, double_presses);
    for tries in 1..=DOUBLE_PRESS_TRIES {
        emu.point(None);
        for down in [true, false, true, false] {
            emu.button(Button::X, down);
            std::thread::sleep(Duration::from_millis(40));
        }
        if until(remote, Duration::from_secs(2), move |cx| {
            double_presses(cx) > before
        }) {
            if tries > 1 {
                println!("tutorial: the double press of X was counted on try {tries}");
            }
            break;
        }
        assert!(
            tries < DOUBLE_PRESS_TRIES,
            "the double press of X was not counted in {tries} tries"
        );
        // Longer than `kernel::DOUBLE_PRESS`, so the next press starts a new pair.
        std::thread::sleep(kernel::DOUBLE_PRESS + Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(2));
    if ask(remote, |cx| ui::tour::running(cx)) {
        return;
    }
    let start = Instant::now();
    assert!(
        until(remote, common::TIMEOUT, |cx| ui::tour::running(cx)),
        "the tutorial did not start"
    );
    println!(
        "tutorial: the tutorial started {:.1} s later than usual",
        start.elapsed().as_secs_f32()
    );
    // Let the coach settle as it does when the tutorial starts on time.
    std::thread::sleep(Duration::from_secs(2));
}

/// The screen point of the coach's "Next" (and "Start", "Done") while it stands at `spot`. The eye is the origin and the
/// dashboard's settings are the defaults. It sits at the lower right: margin 24 + padding 24, at least 135 px wide, 54 px high.
pub fn forward(emu: &Emu, spot: CoachSpot) -> Vec2 {
    let size = (dashboard::COACH_PX.0 as f32, dashboard::COACH_PX.1 as f32);
    let coach = dashboard::coach_pose(spot, preferences::DASHBOARD_DISTANCE, 0.0);
    on_panel(
        emu,
        coach,
        size,
        dashboard::COACH_M.x,
        (size.0 - 48.0 - 50.0, size.1 - 48.0 - 27.0),
    )
}

fn scenario(emu: &Emu, remote: &Sender<ui::Remote>) {
    pass_setup(emu, remote);
    shoot(emu, "00-setup-done");
    open_dashboard(emu, remote);

    let size = (dashboard::COACH_PX.0 as f32, dashboard::COACH_PX.1 as f32);
    let card = on_panel(
        emu,
        dashboard::coach_pose(CoachSpot::Bar, preferences::DASHBOARD_DISTANCE, 0.0),
        size,
        dashboard::COACH_M.x,
        (size.0 / 2.0, 60.0),
    );
    let mut during = None;
    for (i, (step, spot)) in STEPS.iter().enumerate() {
        let shot = shoot(emu, &format!("{:02}-{step}", i + 1));
        if *step == "done" {
            during = Some(shot);
        }
        // From 9 to 10 the counter gains a digit: catch the pages and the counter mid-slide too.
        if *step == "pick" {
            press(emu, forward(emu, *spot));
            std::thread::sleep(Duration::from_millis(60));
            shoot(emu, "10-sliding");
            std::thread::sleep(Duration::from_millis(900));
            continue;
        }
        click(emu, forward(emu, *spot));
    }
    // Done closes the coach and the practice window and ends the tour.
    assert!(
        until(remote, common::TIMEOUT, |cx| !ui::tour::running(cx)),
        "the tutorial did not end"
    );
    let after = shoot(emu, "15-finished");
    let during = during.expect("reached Done");
    assert_ne!(
        color(&during, card),
        color(&after, card),
        "the coach is still shown"
    );
}
