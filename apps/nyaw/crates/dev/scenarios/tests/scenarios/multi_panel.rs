use gpui::{MouseButton, PlatformInput, TestAppContext};
use kernel::vr::{RawController, mock::MockBackend};
use kernel::{Device, Kernel};
use std::collections::HashMap;
use testing::{BUTTON_ACTIVE_BG, BUTTON_BG, Testing};
use testkit::{Driver, Hand, Pose, Quat, Vec2, Vec3, VrKit};
use ui::PointerBridge;

#[gpui::test]
fn panels_have_separate_views_controls_and_textures(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel");
    let second = 1;
    // The summoned panel and its navigation bar.
    assert_eq!(kit.kernel.subsystems.backend.overlays.len(), 3);

    kit.panel(second)
        .click("click-me")
        .click("attach-hmd")
        // Wait for the panel to move to where it was attached before pressing the next one.
        .step()
        .click("lock")
        .click("click-me");
    assert_eq!(kit.read(|h| h.clicks), 2);
    assert_eq!(kit.kernel.status(second).attached, Some(Device::Hmd));
    assert!(kit.kernel.panel(second).locked);
    assert_eq!(kit.color_at("lock"), BUTTON_ACTIVE_BG);

    kit.panel(0);
    assert_eq!(kit.read(|h| h.clicks), 0);
    assert_eq!(kit.kernel.status(0).attached, None);
    assert!(!kit.kernel.panel(0).locked);
    assert_eq!(kit.color_at("lock"), BUTTON_BG);
    assert_ne!(
        kit.kernel.subsystems.backend.overlays[0].texture,
        kit.kernel.subsystems.backend.overlays[1].texture
    );
}

#[gpui::test]
fn desktop_panels_can_spawn_attach_and_lock_independently(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel");
    kit.select_panel(1)
        .click("click-me")
        .click("attach-hmd")
        .click("lock")
        .click("click-me");
    assert_eq!(kit.read(|h| h.clicks), 2);
    assert_eq!(kit.kernel.status(1).attached, Some(Device::Hmd));
    assert!(kit.kernel.panel(1).locked);

    kit.select_panel(0);
    assert_eq!(kit.read(|h| h.clicks), 0);
    assert_eq!(kit.kernel.status(0).attached, None);
    assert!(!kit.kernel.panel(0).locked);
}

#[test]
fn hands_keep_independent_pressed_state_on_same_panel() {
    // This checks that presses are tracked per hand, so use the mouse mode, which sends the press at the instant of pressing.
    let mut config = kernel::Config::default();
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    let mut kernel = Kernel::with_backend(MockBackend::default(), config);
    kernel
        .add_panel(
            "shared",
            Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY),
            Vec2::ONE,
            (100, 100),
        )
        .unwrap();
    kernel.subsystems.backend.frame.controllers = [Hand::Right, Hand::Left]
        .map(|hand| RawController {
            hand,
            profile: "valve/index_controller".into(),
            model: String::new(),
            aim: Pose::IDENTITY,
            inputs: if hand == Hand::Right {
                vec![("trigger/value".into(), 1.0)]
            } else {
                vec![]
            },
        })
        .to_vec();
    let mut bridges: HashMap<_, PointerBridge> = HashMap::new();
    ui::pump(&mut kernel, &mut bridges);
    // Move is not sent when stationary, so move both hands slightly.
    for c in &mut kernel.subsystems.backend.frame.controllers {
        c.aim = Pose::new(Vec3::new(0.1, 0.0, 0.0), Quat::IDENTITY);
    }
    let moves: Vec<_> = ui::pump(&mut kernel, &mut bridges)
        .into_iter()
        .filter_map(|(_, _, input)| match input {
            PlatformInput::MouseMove(e) => Some(e.pressed_button),
            _ => None,
        })
        .collect();
    assert_eq!(moves, [Some(MouseButton::Left), None]);
}

/// Carries to the neighboring panel's drop target between `down` and `up` (the drag visual is visible across panels).
fn drag_to_next_panel(kit: &mut VrKit<'_, Testing>, wait: std::time::Duration) {
    let next = kit.add_panel(
        Pose::new(Vec3::new(1.2, 0.0, -1.0), Quat::IDENTITY),
        |_, _| Testing::new(1),
    );
    kit.panel(0).down("drag-chip");
    // With touch, it only becomes a drag after a long press without moving.
    let until = std::time::Instant::now() + wait;
    while std::time::Instant::now() < until {
        kit.step();
    }
    // Move over the original panel (past the overlay's click slop) to start the drag, then carry it to the neighboring panel.
    let c = kit.bounds("drag-chip").center();
    for dx in [10.0, 20.0, 30.0, 120.0] {
        kit.point_at(Vec2::new(f32::from(c.x) + dx, c.y.into()));
    }
    kit.panel(next).hover("drop-zone").up();
    assert_eq!(
        kit.read(|h| h.dropped),
        1,
        "could drop onto the neighboring panel"
    );
    assert_eq!(kit.panel(0).read(|h| h.dropped), 0);
}

#[gpui::test]
fn mouse_drags_and_drops_across_panels(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    drag_to_next_panel(&mut kit, std::time::Duration::ZERO);
}

#[gpui::test]
fn touch_long_press_drags_and_drops_across_panels(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.kernel
        .set(kernel::Setting::PointerMode(kernel::PointerMode::Touch));
    drag_to_next_panel(
        &mut kit,
        ui::LONG_PRESS + std::time::Duration::from_millis(100),
    );
}
