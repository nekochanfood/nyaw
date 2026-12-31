//! E2E for the shared settings parts (`ui::prefs`) on the Settings screen, with the VR laser: appearance (preview, theme,
//! the personal color history and the dialog that makes a custom color), the watch faces (the carousel on an arc),
//! accessibility, the keyboard (a preview of the keyboard, its type, the key sound and its volume) and the dashboard.
//! The watch faces and the keyboard are pages opened from their category (appearance, input).

use gpui::{Context, TestAppContext, px};
use kernel::subsystems::keyboard::{Database, KeyboardType, Layout};
use kernel::{PointerMode, Setting};
use preferences::{
    DASHBOARD_DISTANCE, DASHBOARD_DISTANCE_MAX, DASHBOARD_HEIGHT_MIN, DashboardStyle,
    KEYBOARD_SCALE_MAX, TEXT_SCALE_MAX, TEXT_SCALE_MIN, ThemeChoice, WristChoice, WristDesign,
    WristFace,
};
use settings::{Category, Page, Settings};
use testkit::{Action, Driver, Vec2, VrKit, on_every_runtime};

/// The category and the pages stacked on it.
fn at(kit: &mut VrKit<'_, Settings>) -> (Category, Vec<Page>) {
    kit.read(|v| (v.category, v.pages.clone()))
}

/// How dark the runtime shows the Settings panel (1 = as drawn; less while a child dialog is open).
fn tint(kit: &VrKit<'_, Settings>) -> f32 {
    kit.kernel.subsystems.backend.overlays[0].tint
}

#[gpui::test]
fn appearance_is_preview_then_theme_then_centered_colors(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-appearance");
    assert_eq!(kit.read(|v| v.category), Category::Appearance);
    let [preview, theme, first, last, custom] = [
        "theme-preview",
        "settings-theme",
        "accent-blue",
        "accent-teal",
        "accent-custom",
    ]
    .map(|s| kit.bounds(s));
    assert!(preview.bottom() <= theme.top(), "preview on top");
    assert!(theme.bottom() <= first.top(), "then theme, then colors");
    // The swatches and the custom button make one row, centered, with the custom button at the right end.
    let content = kit.bounds("settings-content");
    let middle = (first.left() + custom.right()) / 2.0;
    assert!((middle - content.center().x).abs() < px(2.0), "{middle:?}");
    assert!(custom.left() >= last.right());
    assert_eq!(custom.center().y, first.center().y);

    // The row opens the list of themes, a page of its own. Choosing one switches at once and stays on the page.
    kit.click("settings-theme").step().step();
    assert_eq!(at(&mut kit), (Category::Appearance, vec![Page::Theme]));
    let [dark, light, midnight] = ["dark", "light", "midnight"].map(|t| {
        kit.bounds(Box::leak(
            format!("setting-theme-net.chanfoo.nyaw.theme/{t}").into_boxed_str(),
        ))
    });
    assert!(dark.right() < light.left() && light.right() < midnight.left());
    assert_eq!((dark.top(), dark.size), (midnight.top(), midnight.size));
    kit.click("setting-theme-net.chanfoo.nyaw.theme/light");
    assert_eq!(kit.app(|cx| preferences::get(cx)).theme, ThemeChoice::Light);
    kit.click("setting-theme-net.chanfoo.nyaw.theme/midnight");
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).theme,
        ThemeChoice::Midnight
    );
    // A section folds and unfolds with its heading.
    kit.click("theme-section-default").step();
    assert!(
        kit.try_bounds("setting-theme-net.chanfoo.nyaw.theme/dark")
            .is_none(),
        "folded"
    );
    kit.click("theme-section-default").step();
    kit.bounds("setting-theme-net.chanfoo.nyaw.theme/dark");
    kit.click("settings-back").step().step();

    // Picking a swatch selects it and leaves the row as it is (the history only takes colors made by hand).
    assert_eq!(kit.app(|cx| preferences::get(cx)).personal_color, None);
    kit.click("accent-pink");
    let pink = kit
        .app(|cx| preferences::get(cx))
        .personal_color
        .expect("picked");
    assert_eq!(pink.hue, 350.0);
    assert_eq!(kit.app(|cx| preferences::get(cx)).color_history[0], None);
    assert_eq!(kit.bounds("accent-blue"), first);
}

#[gpui::test]
fn custom_color_dialog_dims_the_screen_and_adds_to_the_history(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-appearance");
    let (blue, teal) = (kit.bounds("accent-blue"), kit.bounds("accent-teal"));
    kit.click("accent-custom").step().step();
    let dialog = 1;
    assert_eq!(kit.kernel.status(dialog).parent, Some(0));
    assert!(tint(&kit) < 1.0, "the screen behind is dimmed");

    // Cancel changes nothing.
    kit.panel(dialog).click("color-cancel").step().step();
    assert!(kit.kernel.panel(dialog).closed);
    assert_eq!(tint(&kit), 1.0);
    assert_eq!(kit.app(|cx| preferences::get(cx)).personal_color, None);

    // Make a color: slide the hue to the left. Nothing changes until OK.
    kit.panel(0).click("accent-custom").step().step();
    let dialog = 2;
    kit.panel(dialog);
    kit.bounds("theme-preview");
    let handle = kit.bounds("accent-hue-handle").center();
    let from = Vec2::new(f32::from(handle.x), f32::from(handle.y));
    kit.point_at(from).press(Action::Select);
    for i in 1..=10 {
        kit.point_at(from - Vec2::new(8.0 * i as f32, 0.0));
    }
    kit.release(Action::Select).step();
    assert_eq!(kit.app(|cx| preferences::get(cx)).personal_color, None);
    kit.click("color-ok").step().step();
    assert!(kit.kernel.panel(dialog).closed);
    let made = kit
        .app(|cx| preferences::get(cx))
        .personal_color
        .expect("made");
    assert!(
        made.hue < 240.0,
        "hue moved from the default blue: {made:?}"
    );
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).color_history[0],
        Some(made)
    );

    // The made color takes the first place in the row: the presets shift right and the last one drops off.
    kit.panel(0).hover("settings-theme").step();
    let width = blue.size.width;
    assert_eq!(kit.bounds("accent-blue").left(), blue.left() + width);
    assert_eq!(kit.bounds("accent-green").left(), teal.left());
}

/// Holds the trigger on the middle of the carousel, moves sideways by `dx` px, and releases.
fn drag(kit: &mut VrKit<'_, Settings>, dx: f32) {
    let c = kit.bounds("watch-faces").center();
    let from = Vec2::new(f32::from(c.x), f32::from(c.y));
    kit.point_at(from).press(Action::Select);
    for i in 1..=10 {
        kit.point_at(from + Vec2::new(dx * i as f32 / 10.0, 0.0));
    }
    kit.release(Action::Select).step().step();
}

fn used(kit: &mut VrKit<'_, Settings>) -> WristChoice {
    kit.app(|cx| preferences::get(cx)).wrist_design
}

fn shown(kit: &mut VrKit<'_, Settings>) -> WristChoice {
    let used = used(kit);
    kit.read(|v| v.watch.shown(used, &crate::plugin_faces()))
}

#[gpui::test]
fn watch_faces_turn_loop_filter_and_set(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    let [chronometer, a, b] = kit.app(crate::install_plugin_faces);
    // The watch faces are a page of the appearance category.
    kit.click("settings-appearance").click("settings-watch");
    assert_eq!(at(&mut kit), (Category::Appearance, vec![Page::Watch]));
    // The face in use is in the middle, between the category above and its name and the button below.
    let [kind, faces, name, set] =
        ["watch-kind", "watch-faces", "watch-name", "watch-set"].map(|s| kit.bounds(s));
    assert!(kind.bottom() <= faces.top() && faces.bottom() <= name.top());
    assert!(name.bottom() <= set.top());
    let first = kit.bounds("watch-face-net.chanfoo.nyaw.extras.watch/chronometer");
    assert!((first.center().x - faces.center().x).abs() < px(1.0));
    // Its neighbors sit lower along the arc, at the same size: the built-in designs come first, then those of the plugins.
    let (left, right) = (
        kit.bounds("watch-face-net.chanfoo.nyaw.watch/ring"),
        kit.bounds("watch-face-com.example.faces/a"),
    );
    assert!(left.center().x < first.left() && right.center().x > first.right());
    assert!(right.center().y > first.center().y);
    assert!((right.size.width - first.size.width).abs() < px(1.0));
    // The carets sit on both sides of the name, below the faces.
    let (prev, next) = (kit.bounds("watch-prev"), kit.bounds("watch-next"));
    assert!(prev.right() < name.left() && next.left() > name.right());
    assert!(prev.top() >= faces.bottom() && (prev.center().y - next.center().y).abs() < px(1.0));
    // The space above the faces (to the category) and below them (to the row of the name) is the same.
    let above = faces.top() - kind.bottom();
    let below = prev.top().min(name.top()) - faces.bottom();
    assert!(
        above > px(0.0) && (above - below).abs() < px(1.0),
        "{above:?} / {below:?}"
    );

    // The button of the face in use cannot be pressed.
    kit.click("watch-set");
    assert_eq!(used(&mut kit), chronometer);
    // Turning only browses; the button sets what is in the middle.
    kit.click("watch-next");
    assert_eq!(shown(&mut kit), a);
    assert_eq!(used(&mut kit), chronometer);
    kit.click("watch-set");
    assert_eq!(used(&mut kit), a);
    // Going past the last design loops to the first.
    kit.click("watch-next");
    assert_eq!(shown(&mut kit), b);
    kit.click("watch-next");
    assert_eq!(shown(&mut kit), WristDesign::Numbers);

    // The category narrows the designs to those of that kind. Neither what was shown nor the one in use is among them: the
    // first one shows.
    scenarios::choose(&mut kit, "watch-kind", "watch-kind-digital");
    assert_eq!(kit.read(|v| v.watch.face), Some(WristFace::Digital));
    assert_eq!(shown(&mut kit), WristDesign::Ring);
    kit.click("watch-set");
    assert_eq!(used(&mut kit), WristDesign::Ring);

    // Among all designs again, holding and moving left brings the next design to the middle; pressing a neighbor does too.
    scenarios::choose(&mut kit, "watch-kind", "watch-kind-all");
    assert_eq!(shown(&mut kit), WristDesign::Numbers);
    drag(&mut kit, -150.0);
    assert_eq!(shown(&mut kit), WristDesign::Ring);
    kit.click("watch-face-net.chanfoo.nyaw.extras.watch/chronometer");
    assert_eq!(shown(&mut kit), chronometer);
    assert_eq!(used(&mut kit), WristDesign::Ring);

    // Leaving the page and coming back puts the design in use in the middle again, among all designs.
    scenarios::choose(&mut kit, "watch-kind", "watch-kind-analog");
    kit.click("settings-back");
    assert_eq!(at(&mut kit), (Category::Appearance, vec![]));
    kit.click("settings-watch");
    assert_eq!(kit.read(|v| v.watch.face), None);
    assert_eq!(shown(&mut kit), WristDesign::Ring);
}

#[gpui::test]
fn watch_faces_follow_a_touch_slide(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    let [chronometer, a, b] = kit.app(crate::install_plugin_faces);
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    kit.step();
    kit.click("settings-appearance").click("settings-watch");
    // With touch, holding and moving is a finger slide: left for the next design, right back again (and on past the first).
    drag(&mut kit, -150.0);
    assert_eq!(shown(&mut kit), a);
    for to in [
        chronometer,
        WristDesign::Ring.into(),
        WristDesign::Numbers.into(),
        b,
    ] {
        drag(&mut kit, 150.0);
        assert_eq!(shown(&mut kit), to);
    }
    // A tap on the button still presses it.
    kit.click("watch-set");
    assert_eq!(used(&mut kit), b);
}

/// Grabs the handle of slider `id` and moves it to `at` along its travel (0 = start, 1 = end), still holding.
fn grab_to(kit: &mut VrKit<'_, Settings>, id: &'static str, handle: &'static str, at: f32) {
    let (h, s) = (kit.bounds(handle), kit.bounds(id));
    let from = Vec2::new(f32::from(h.center().x), f32::from(h.center().y));
    let travel = f32::from(s.size.width - h.size.width);
    let to = f32::from(s.left() + h.size.width / 2.0) + at * travel;
    kit.point_at(from).press(Action::Select);
    for i in 1..=5 {
        kit.point_at(from + Vec2::new((to - from.x) * i as f32 / 5.0, 0.0));
    }
    kit.step();
}

const TEXT_SLIDER: (&str, &str) = (
    "setting-text-size-slider",
    "setting-text-size-slider-handle",
);
const UI_SLIDER: (&str, &str) = ("setting-ui-scale-slider", "setting-ui-scale-slider-handle");

/// The accessibility category: a text sample on top, then four equal rows. Text size applies while dragging, UI scale
/// only previews while dragging and applies on release, bold and reduce motion are switches. None of them changes another.
#[gpui::test]
fn accessibility_is_a_sample_then_text_size_ui_scale_and_bold(cx: &mut TestAppContext) {
    use kernel::{UI_SCALE_MAX, UI_SCALE_MIN};
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-accessibility");
    assert_eq!(at(&mut kit), (Category::Accessibility, vec![]));
    let [preview, sample, text, ui, bold, motion] = [
        "a11y-preview",
        "a11y-sample",
        "setting-text-size",
        "setting-ui-scale",
        "setting-bold-text",
        "setting-reduce-motion",
    ]
    .map(|s| kit.bounds(s));
    assert!(preview.bottom() <= text.top(), "the sample is on top");
    assert!(sample.top() >= preview.top() && sample.bottom() <= preview.bottom());
    assert!(
        text.bottom() <= ui.top() && ui.bottom() <= bold.top() && bold.bottom() <= motion.top()
    );
    assert_eq!(
        (text.size, ui.size, bold.size),
        (ui.size, bold.size, motion.size),
        "equal rows"
    );

    // Text size: applies while the handle is held, snapped to the steps. The sample grows inside its box, and
    // neither the box nor the slider under the laser moves.
    let slider = kit.bounds(TEXT_SLIDER.0);
    grab_to(&mut kit, TEXT_SLIDER.0, TEXT_SLIDER.1, 1.0);
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).text_scale,
        TEXT_SCALE_MAX
    );
    let grown = kit.bounds("a11y-sample");
    assert!(grown.size.height > sample.size.height && grown.size.width > sample.size.width);
    assert!(grown.top() >= preview.top() && grown.bottom() <= preview.bottom());
    assert_eq!(kit.bounds("a11y-preview"), preview);
    assert_eq!(kit.bounds(TEXT_SLIDER.0), slider);
    assert_eq!(kit.bounds("setting-ui-scale").size, ui.size);
    kit.release(Action::Select).step();
    grab_to(&mut kit, TEXT_SLIDER.0, TEXT_SLIDER.1, 0.0);
    kit.release(Action::Select).step();
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).text_scale,
        TEXT_SCALE_MIN
    );
    let small = kit.bounds("a11y-sample");
    assert!(small.size.height < sample.size.height);
    let s = kit.kernel.settings();
    let p = kit.app(|cx| preferences::get(cx));
    assert_eq!((s.ui_scale, p.bold_text), (1.0, false), "the others stay");

    // Bold: the row is a switch.
    kit.click("setting-bold-text");
    let s = kit.kernel.settings();
    let p = kit.app(|cx| preferences::get(cx));
    assert_eq!(
        (p.bold_text, p.text_scale, s.ui_scale),
        (true, TEXT_SCALE_MIN, 1.0)
    );
    kit.click("setting-bold-text");
    assert!(!kit.app(|cx| preferences::get(cx)).bold_text);

    // Reduce motion: a switch, off by default. It reaches both the components (GPUI) and the panels (kernel).
    assert!(!kit.app(|cx| preferences::get(cx)).reduce_motion);
    kit.click("setting-reduce-motion");
    kit.step();
    assert!(kit.app(|cx| preferences::get(cx)).reduce_motion);
    assert!(design::drive::reduced());
    assert!(
        !kit.app(|cx| preferences::get(cx)).bold_text,
        "the others stay"
    );
    kit.click("setting-reduce-motion");
    kit.step();
    assert!(!kit.app(|cx| preferences::get(cx)).reduce_motion);
    assert!(!design::drive::reduced());

    // UI scale: the panel would move under the laser, so while the handle is held only the sample is zoomed to the
    // size it will have. Letting go applies it: the panel itself grows, and the sample is back at its own size.
    let (size, resolution) = (kit.kernel.panel(0).size, kit.kernel.panel(0).resolution);
    let before = kit.bounds("a11y-sample");
    grab_to(&mut kit, UI_SLIDER.0, UI_SLIDER.1, 1.0);
    assert_eq!(kit.kernel.settings().ui_scale, 1.0, "not while dragging");
    assert_eq!(kit.kernel.panel(0).size, size);
    let zoomed = kit.bounds("a11y-sample");
    let ratio = f32::from(zoomed.size.width) / f32::from(before.size.width);
    assert!((ratio - UI_SCALE_MAX).abs() < 0.1, "{ratio}");
    kit.release(Action::Select).step().step();
    assert_eq!(kit.kernel.settings().ui_scale, UI_SCALE_MAX);
    assert!(
        kit.kernel
            .panel(0)
            .size
            .abs_diff_eq(size * UI_SCALE_MAX, 1e-5)
    );
    assert_eq!(kit.kernel.panel(0).resolution, resolution, "same layout");
    assert_eq!(kit.bounds("a11y-sample").size, before.size);
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).text_scale,
        TEXT_SCALE_MIN
    );

    // Both at their far ends, in every combination, the screen still works: the rows stay inside the content and
    // every control still answers the laser.
    for (text_at, ui_at) in [(1.0, 0.0), (0.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        grab_to(&mut kit, TEXT_SLIDER.0, TEXT_SLIDER.1, text_at);
        kit.release(Action::Select).step();
        grab_to(&mut kit, UI_SLIDER.0, UI_SLIDER.1, ui_at);
        kit.release(Action::Select).step().step();
        let s = kit.kernel.settings();
        let p = kit.app(|cx| preferences::get(cx));
        let want_text = TEXT_SCALE_MIN + text_at * (TEXT_SCALE_MAX - TEXT_SCALE_MIN);
        let want_ui = UI_SCALE_MIN + ui_at * (UI_SCALE_MAX - UI_SCALE_MIN);
        assert!((p.text_scale - want_text).abs() < 1e-5, "{text_at} {ui_at}");
        assert!((s.ui_scale - want_ui).abs() < 1e-5, "{text_at} {ui_at}");
        let content = kit.bounds("settings-content");
        for row in [
            "setting-text-size",
            "setting-ui-scale",
            "setting-bold-text",
            "setting-reduce-motion",
        ] {
            let b = kit.bounds(row);
            assert!(b.left() >= content.left() && b.right() <= content.right());
            assert_eq!(b.size, text.size, "{row}: {text_at} {ui_at}");
        }
        let on = kit.app(|cx| preferences::get(cx)).bold_text;
        kit.click("setting-bold-text");
        assert_eq!(
            kit.app(|cx| preferences::get(cx)).bold_text,
            !on,
            "{text_at} {ui_at}"
        );
    }
}

/// With touch, holding and moving on the handle is a finger slide. The UI scale still applies only on release.
#[gpui::test]
fn ui_scale_applies_when_a_touch_slide_ends(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    kit.step();
    kit.click("settings-accessibility");
    let size = kit.kernel.panel(0).size;
    grab_to(&mut kit, UI_SLIDER.0, UI_SLIDER.1, 0.0);
    assert_eq!(kit.kernel.settings().ui_scale, 1.0);
    assert_eq!(kit.kernel.panel(0).size, size);
    kit.release(Action::Select).step().step();
    assert_eq!(kit.kernel.settings().ui_scale, kernel::UI_SCALE_MIN);
    assert!(
        kit.kernel
            .panel(0)
            .size
            .abs_diff_eq(size * kernel::UI_SCALE_MIN, 1e-5)
    );
}

/// The Settings screen with its keyboard preview already showing `layout` (neither the thread that loads the layouts
/// nor the layout of the OS is waited for).
fn with_keyboard(layout: &str, cx: &mut Context<Settings>) -> Settings {
    let layout = Layout::new(layout, "");
    let keyboard = Database::load().unwrap().keyboard(&layout).unwrap();
    let settings = Settings::new(0);
    let keys = ui::prefs::new_keyboard_preview(0, cx);
    keys.update(cx, |view, cx| {
        view.source = ui::keyboard::LayoutSource::Fixed;
        view.select_layout(layout, cx);
        view.keyboard = Some(keyboard);
        view.loading = false;
    });
    assert!(settings.keyboard_preview.set(keys).is_ok());
    settings
}

/// How many sounds pressing the preview key `key` starts. The laser rests on the key first, so its hover sound is not
/// counted. Nothing renders the audio here, so every sound that started is still counted as playing.
fn key_sounds(kit: &mut VrKit<'_, Settings>, key: &'static str) -> usize {
    kit.hover(key);
    let before = kit.kernel.status(0).audio.playing;
    kit.press(Action::Select).release(Action::Select);
    kit.kernel.status(0).audio.playing - before
}

const VOLUME_SLIDER: (&str, &str) = (
    "setting-key-volume-slider",
    "setting-key-volume-slider-handle",
);

/// The keyboard category: a preview of the keyboard on top, then its type, its size, the spacing of its keys, the key
/// sound and the volume of that sound. The preview is a smaller copy that follows the settings below it: it takes the
/// shape of the chosen type, the spacing of the keys, and its keys sound (or stay silent) as the key sound is set. It
/// types nowhere. The size is for the summoned keyboard only, as the preview is not life-size.
#[gpui::test]
fn keyboard_is_a_preview_then_type_size_spacing_key_sound_and_volume(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| with_keyboard("us", cx));
    // The keyboard's looks are a page under the keyboard page of the input category.
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboard-looks");
    assert_eq!(
        at(&mut kit),
        (Category::Input, vec![Page::Keyboard, Page::KeyboardLooks])
    );
    let [preview, kind, size, spacing, sound, sound_kind, volume] = [
        "keyboard-preview",
        "setting-keyboard",
        "setting-keyboard-size",
        "setting-key-gap",
        "setting-key-sound",
        "setting-key-sound-kind",
        "setting-key-volume",
    ]
    .map(|s| kit.bounds(s));
    assert!(preview.bottom() <= kind.top(), "the preview is on top");
    assert!(kind.bottom() <= size.top() && size.bottom() <= spacing.top());
    assert!(spacing.bottom() <= sound.top() && sound.bottom() <= sound_kind.top());
    assert!(sound_kind.bottom() <= volume.top());
    assert_eq!((kind.size, sound.size), (sound.size, volume.size));
    // On by default, at full volume.
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!((s.key_sound, s.key_sound_volume), (true, 1.0));

    // The preview is not life-size. Like the summoned keyboard, the keys lie on a card that surrounds them; the card
    // is as large as its box allows and sits in the middle of it, with the keys in the shape of their type.
    let fits = |kit: &mut VrKit<'_, Settings>, kind: KeyboardType| {
        let (card, keys) = (
            kit.bounds("keyboard-preview-card"),
            kit.bounds("virtual-keyboard"),
        );
        assert!(card.left() >= preview.left() && card.right() <= preview.right());
        assert!(card.top() >= preview.top() - px(0.01), "{kind:?}: {card:?}");
        assert!(card.bottom() <= preview.bottom() + px(0.01), "{kind:?}");
        let off = card.center() - preview.center();
        assert!(off.x.abs() < px(1.0) && off.y.abs() < px(1.0), "{kind:?}");
        let free =
            (preview.size.width - card.size.width).min(preview.size.height - card.size.height);
        assert!(free < px(1.0), "{kind:?}: as large as fits");
        assert!(
            keys.left() > card.left() && keys.top() > card.top(),
            "{kind:?}"
        );
        assert!(keys.right() < card.right() && keys.bottom() < card.bottom());
        let unit = f32::from(keys.size.width) / kind.width();
        assert!(unit < 64.0, "{kind:?}: smaller than life-size (1u = 64 px)");
        assert!((f32::from(keys.size.height) - kind.height() * unit).abs() < 1.0);
    };
    // Tenkeyless by default: the function keys and the arrows, no numeric keypad.
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).keyboard,
        KeyboardType::Tenkeyless
    );
    fits(&mut kit, KeyboardType::Tenkeyless);
    assert!(kit.try_bounds("key-KP7").is_none() && kit.try_bounds("key-FK01").is_some());
    assert!(kit.try_bounds("key-UP").is_some());
    // Only the keys and their card: the controls of the keyboard test screen and the close button of the summoned
    // keyboard are not here. The preview draws the close key only as a picture that can't be pressed.
    assert!(kit.try_bounds("keyboard-auto").is_none());
    assert!(kit.try_bounds("close-keyboard").is_none());
    assert!(kit.try_bounds("keyboard-preview-close").is_some());

    // Choosing a type reshapes the preview to fit again, and neither its box nor the rows under the laser move.
    for (option, chosen) in [
        ("setting-keyboard-full", KeyboardType::Full),
        ("setting-keyboard-compact", KeyboardType::Compact),
    ] {
        scenarios::choose(&mut kit, "setting-keyboard", option);
        assert_eq!(kit.app(|cx| preferences::get(cx)).keyboard, chosen);
        fits(&mut kit, chosen);
        assert_eq!(kit.bounds("keyboard-preview"), preview);
        assert_eq!(kit.bounds("setting-keyboard"), kind);
    }
    assert!(kit.try_bounds("key-KP7").is_none() && kit.try_bounds("key-PRSC").is_none());
    assert!(kit.try_bounds("key-FK01").is_some());

    // A key of the preview can be pressed and sounds. It is a dummy: no keyboard is summoned and nothing is typed.
    let overlays = kit.kernel.subsystems.backend.overlays.len();
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 1);
    kit.step();
    assert_eq!(kit.kernel.subsystems.backend.overlays.len(), overlays);
    assert_eq!(
        at(&mut kit),
        (Category::Input, vec![Page::Keyboard, Page::KeyboardLooks])
    );

    // Key sound off: the same key is silent, and the volume row goes away without moving the rows above.
    kit.click("setting-key-sound");
    assert!(!kit.app(|cx| preferences::get(cx)).key_sound);
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 0);
    assert!(kit.try_bounds("setting-key-volume").is_none());
    assert_eq!(kit.bounds("setting-key-sound"), sound);
    kit.click("setting-key-sound");
    assert!(kit.app(|cx| preferences::get(cx)).key_sound);
    assert_eq!(kit.bounds("setting-key-volume"), volume);
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 1);

    // Volume: applies while the handle is held, snapped to steps of 10%. The others stay. (Each drag is longer than
    // the slop that keeps a press where it started.)
    grab_to(&mut kit, VOLUME_SLIDER.0, VOLUME_SLIDER.1, 0.32);
    assert!((kit.app(|cx| preferences::get(cx)).key_sound_volume - 0.3).abs() < 1e-5);
    kit.release(Action::Select).step();
    assert!((kit.app(|cx| preferences::get(cx)).key_sound_volume - 0.3).abs() < 1e-5);
    assert_eq!(kit.bounds("setting-key-volume"), volume);
    grab_to(&mut kit, VOLUME_SLIDER.0, VOLUME_SLIDER.1, 1.0);
    kit.release(Action::Select).step();
    assert_eq!(kit.app(|cx| preferences::get(cx)).key_sound_volume, 1.0);
    grab_to(&mut kit, VOLUME_SLIDER.0, VOLUME_SLIDER.1, 0.0);
    kit.release(Action::Select).step();
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!((s.key_sound_volume, s.key_sound), (0.0, true));
    assert_eq!(s.keyboard, KeyboardType::Compact);

    // Size and spacing are 100% by default, in steps of 10%. The preview keeps its size; with no spacing, its keys touch.
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!((s.keyboard_scale, s.key_gap), (1.0, 1.0));
    let (shown, key) = (kit.bounds("keyboard-preview-card"), kit.bounds("key-AC01"));
    assert!(f32::from(kit.bounds("key-AC02").left() - key.right()) > 1.0);
    for (slider, at) in [
        ("setting-keyboard-size-slider", 1.0),
        ("setting-key-gap-slider", 0.0),
    ] {
        let handle = Box::leak(format!("{slider}-handle").into_boxed_str());
        grab_to(&mut kit, slider, handle, at);
        kit.release(Action::Select).step();
    }
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!((s.keyboard_scale, s.key_gap), (KEYBOARD_SCALE_MAX, 0.0));
    assert_eq!(
        (s.key_sound_volume, s.keyboard),
        (0.0, KeyboardType::Compact)
    );
    assert_eq!(kit.bounds("keyboard-preview-card"), shown);
    let key = kit.bounds("key-AC01");
    let next = kit.bounds("key-AC02");
    // 左端と幅はそれぞれピクセルに丸められるため、接するキーの間は 1px までずれる。
    assert!(
        f32::from(next.left() - key.right()).abs() <= 1.0,
        "{key:?} {next:?}"
    );
}

/// The kind of the key sound is chosen from a dropdown: the standard one, or one that a plugin adds. The row goes away
/// with the key sound.
#[gpui::test]
fn the_kind_of_key_sound_is_chosen_from_a_dropdown(cx: &mut TestAppContext) {
    const ROW: &str = "setting-key-sound-kind";
    let mut kit = scenarios::vr(cx, |_, cx| {
        plugins::load_extras(cx);
        with_keyboard("us", cx)
    });
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboard-looks");
    let chosen = |kit: &mut VrKit<'_, Settings>| {
        kit.app(|cx| {
            let sounds = cx.global::<ui::keyboard::KeySounds>().clone();
            (preferences::get(cx).key_sound_kind.key(), sounds)
        })
    };
    let standard = chosen(&mut kit);
    assert_eq!(standard.1, ui::keyboard::KeySounds::default());
    let membrane = "setting-key-sound-kind-net.chanfoo.nyaw.extras.key-sound/membrane";
    scenarios::choose(&mut kit, ROW, membrane);
    let (kind, sounds) = chosen(&mut kit);
    assert_eq!(kind, "net.chanfoo.nyaw.extras.key-sound/membrane");
    assert_ne!(sounds, standard.1);
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 1);
    scenarios::choose(&mut kit, ROW, "setting-key-sound-kind-standard");
    assert_eq!(chosen(&mut kit), standard);
    kit.click("setting-key-sound");
    assert!(kit.try_bounds(ROW).is_none());
}

/// With touch (the default on the Settings screen), a tap on a key of the preview presses it, and it sounds.
#[gpui::test]
fn keyboard_preview_keys_sound_on_a_touch_tap(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| with_keyboard("jp", cx));
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    kit.step();
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboard-looks");
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 1);
    assert_eq!(
        key_sounds(&mut kit, "key-HENK"),
        1,
        "a key of the JIS layout"
    );
    kit.click("setting-key-sound");
    assert_eq!(key_sounds(&mut kit, "key-AC01"), 0);
}

const DISTANCE_SLIDER: (&str, &str) = (
    "setting-dashboard-distance-slider",
    "setting-dashboard-distance-slider-handle",
);
const HEIGHT_SLIDER: (&str, &str) = (
    "setting-dashboard-height-slider",
    "setting-dashboard-height-slider-handle",
);

/// The dashboard category: its distance and height (relative to the head), two equal rows. The defaults are 1.3m ahead at
/// height 0 (a little below eye level). The Settings screen sits on the dashboard and would move under the laser, so dragging only
/// shows the value and letting go applies it.
#[gpui::test]
fn dashboard_distance_and_height_apply_on_release(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    // The dashboard rows are a group of the display category, below the style (the same part as in the setup wizard).
    kit.click("settings-display");
    assert_eq!(at(&mut kit), (Category::Display, vec![]));
    for (id, style) in [
        ("setting-style-compact", DashboardStyle::Compact),
        ("setting-style-immersive", DashboardStyle::Immersive),
    ] {
        kit.click(id);
        assert_eq!(kit.app(|cx| preferences::get(cx)).dashboard_style, style);
        // The dashboard group shows only with the immersive style.
        let shown = kit.find("setting-dashboard-distance").is_some();
        assert_eq!(shown, style == DashboardStyle::Immersive);
    }
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!(
        (s.dashboard_distance, s.dashboard_height),
        (DASHBOARD_DISTANCE, 0.0)
    );
    let [distance, height] =
        ["setting-dashboard-distance", "setting-dashboard-height"].map(|s| kit.bounds(s));
    assert!(distance.bottom() <= height.top());
    assert_eq!(distance.size, height.size, "equal rows");

    grab_to(&mut kit, DISTANCE_SLIDER.0, DISTANCE_SLIDER.1, 1.0);
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!(
        s.dashboard_distance, DASHBOARD_DISTANCE,
        "not while dragging"
    );
    kit.release(Action::Select).step().step();
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).dashboard_distance,
        DASHBOARD_DISTANCE_MAX
    );

    grab_to(&mut kit, HEIGHT_SLIDER.0, HEIGHT_SLIDER.1, 0.0);
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).dashboard_height,
        0.0,
        "not while dragging"
    );
    kit.release(Action::Select).step().step();
    let s = kit.app(|cx| preferences::get(cx));
    assert_eq!(
        (s.dashboard_distance, s.dashboard_height),
        (DASHBOARD_DISTANCE_MAX, DASHBOARD_HEIGHT_MIN),
        "each keeps the other"
    );
}

const DIM_SLIDER: (&str, &str) = (
    "setting-dashboard-dim-slider",
    "setting-dashboard-dim-slider-handle",
);

/// Below the height, the dashboard group sets how dark the space behind the dashboard gets (50% by default). Unlike the
/// distance and the height, it does not move the Settings screen, so it applies while the handle is held, in steps of 10%.
/// (Each drag is longer than the slop that keeps a press where it started.)
#[gpui::test]
fn dashboard_dimming_applies_while_dragging(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-display");
    let [height, dim] =
        ["setting-dashboard-height", "setting-dashboard-dim"].map(|s| kit.bounds(s));
    assert!(height.bottom() <= dim.top());
    assert_eq!(height.size, dim.size, "equal rows");
    assert_eq!(kit.kernel.settings().veil_opacity, kernel::overlay::VEIL);

    grab_to(&mut kit, DIM_SLIDER.0, DIM_SLIDER.1, 0.0);
    assert_eq!(kit.kernel.settings().veil_opacity, 0.0, "while dragging");
    kit.release(Action::Select).step();
    grab_to(&mut kit, DIM_SLIDER.0, DIM_SLIDER.1, 0.72);
    kit.release(Action::Select).step();
    let s = kit.kernel.settings();
    let p = kit.app(|cx| preferences::get(cx));
    assert!((s.veil_opacity - 0.7).abs() < 1e-5, "{}", s.veil_opacity);
    assert_eq!(
        p.dashboard_distance,
        preferences::DASHBOARD_DISTANCE,
        "the placement stays"
    );
}

/// Below the watch faces sits the wake angle: how far off the front of the head the watch still lights up.
#[gpui::test]
fn the_wake_angle_sits_below_the_watch_faces(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, _| Settings::new(0));
    kit.click("settings-appearance").click("settings-watch");
    let (set, angle) = (kit.bounds("watch-set"), kit.bounds("setting-gaze-angle"));
    assert!(set.bottom() <= angle.top(), "under the faces");
}

/// Right below the wake angle, the watch switches between 24-hour (the default) and 12-hour time.
#[gpui::test]
fn the_time_format_sits_below_the_wake_angle(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, _| Settings::new(0));
    kit.click("settings-appearance").click("settings-watch");
    let (angle, format) = (
        kit.bounds("setting-gaze-angle"),
        kit.bounds("setting-hour-format"),
    );
    assert!(angle.bottom() <= format.top());
    for (option, hour12) in [
        ("setting-hour-format-12", true),
        ("setting-hour-format-24", false),
    ] {
        scenarios::choose(&mut kit, "setting-hour-format", option);
        assert_eq!(kit.app(|cx| preferences::get(cx)).wrist_hour12, hour12);
    }
}

fn wake_angle(kit: &mut impl Driver<Settings>) -> f32 {
    kit.app(|cx| ui::settings(cx).gaze_angle_deg)
}

/// The wake angle starts at 45° and follows its handle while held (15°–90° in steps of 5°). It does not move the
/// screen, so it applies while the handle is held.
fn the_wake_angle_follows_its_slider(kit: &mut impl Driver<Settings>) {
    kit.click("settings-appearance").click("settings-watch");
    assert_eq!(wake_angle(kit), kernel::overlay::GAZE_ANGLE_DEG);
    // The value is shown left of the track, so carrying the handle onto it goes past the left end: 15°.
    kit.down("setting-gaze-angle-slider-handle")
        .hover("setting-gaze-angle-value")
        .hover("setting-gaze-angle-value");
    assert_eq!(wake_angle(kit), 15.0, "while held");
    kit.up();
    assert_eq!(wake_angle(kit), 15.0, "kept on release");
}

on_every_runtime!(
    the_wake_angle_follows_its_slider,
    |_, _| Settings::new(0),
    ui::install
);

/// アニメーションを止めている間は、カテゴリーの切り替えやスイッチ操作のような画面変化が再描画を要求しない。
/// 止めていなければ要求する（比較のため）。新しいアニメーションが設定を迂回すると、このテストが失敗する。
#[gpui::test]
fn reduced_motion_makes_screen_changes_ask_for_no_redraws(cx: &mut TestAppContext) {
    fn asked(reduced: bool, cx: &mut TestAppContext) -> u32 {
        let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
        kit.app(|cx| {
            cx.set_global(design::Motion::default());
            preferences::set(preferences::Preference::ReduceMotion(reduced), cx);
        });
        kit.step();
        kit.click("settings-accessibility");
        kit.click("setting-bold-text");
        kit.click("settings-display");
        kit.app(|cx| cx.global::<design::Motion>().asked)
    }
    assert!(
        asked(false, cx) > 0,
        "止めていなければ、動きが描き直しを要求する"
    );
    assert_eq!(asked(true, cx), 0);
}
