//! E2E for the Pointer page of the Settings screen (opened from the input category), with the VR laser: the simple /
//! detailed switch of the movement sliders, the cursor rows, and the switches that silence the pointer's tap and hover
//! sounds.

use gpui::TestAppContext;
use preferences::PointerTuning;

use settings::{Category, Page, Settings};
use testkit::{Action, Driver, VrKit};

const DETAILED: [&str; 3] = [
    "setting-smoothing",
    "setting-release",
    "setting-laser-length",
];

/// Simple (the default) shows one slider, detailed the three it stands for. Under it are the cursor and sound rows.
#[gpui::test]
fn simple_is_one_slider_and_detailed_is_three(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-input").click("settings-pointer");
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).pointer_tuning,
        PointerTuning::Simple
    );
    let shown = |kit: &mut VrKit<'_, Settings>, id: &'static str| kit.try_bounds(id).is_some();
    assert!(shown(&mut kit, "setting-steadiness"));
    assert!(DETAILED.iter().all(|&id| !shown(&mut kit, id)));
    let steadiness = kit.bounds("setting-steadiness");
    for id in [
        "setting-cursor-size",
        "setting-tooltips",
        "setting-tap-sound",
        "setting-hover-sound",
    ] {
        assert!(kit.bounds(id).top() > steadiness.bottom(), "{id}");
    }

    scenarios::choose(
        &mut kit,
        "setting-pointer-tuning",
        "setting-tuning-detailed",
    );
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).pointer_tuning,
        PointerTuning::Detailed
    );
    assert!(!shown(&mut kit, "setting-steadiness"));
    assert!(DETAILED.iter().all(|&id| shown(&mut kit, id)));

    scenarios::choose(&mut kit, "setting-pointer-tuning", "setting-tuning-simple");
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).pointer_tuning,
        PointerTuning::Simple
    );
    assert!(shown(&mut kit, "setting-steadiness"));
}

fn playing(kit: &VrKit<'_, Settings>) -> usize {
    kit.kernel.status(0).audio.playing
}

/// From the Pointer page: goes back to the input category, then the sounds started by pointing at the row of the Pointer
/// page (coming from the sidebar) and by pressing it, which opens the page again.
fn cues(kit: &mut VrKit<'_, Settings>) -> (usize, usize) {
    kit.click("settings-back").hover("settings-general");
    // 同じ種類の音は 50ms（`Cue::min_gap`）以内に続けて鳴らないため、間隔を空ける
    std::thread::sleep(std::time::Duration::from_millis(60));
    let before = playing(kit);
    kit.hover("settings-pointer");
    let hover = playing(kit) - before;
    let before = playing(kit);
    kit.press(Action::Select).release(Action::Select);
    (hover, playing(kit) - before)
}

/// Tap and hover sounds are on by default, and each switch silences only its own sound. Pressing still works.
#[gpui::test]
fn sound_switches_silence_the_tap_and_hover_sounds(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-input").click("settings-pointer");
    assert_eq!(cues(&mut kit), (1, 1));

    kit.click("setting-tap-sound");
    assert!(!kit.app(|cx| preferences::get(cx)).tap_sound);
    assert_eq!(cues(&mut kit), (1, 0));

    kit.click("setting-hover-sound");
    let s = kit.app(|cx| preferences::get(cx));
    assert!(!s.hover_sound && !s.tap_sound);
    assert_eq!(cues(&mut kit), (0, 0));
    assert_eq!(
        kit.read(|v| (v.category, v.pages.clone())),
        (Category::Input, vec![Page::Pointer]),
        "still on the Pointer page"
    );

    kit.click("setting-tap-sound").click("setting-hover-sound");
    assert_eq!(cues(&mut kit), (1, 1));
}
