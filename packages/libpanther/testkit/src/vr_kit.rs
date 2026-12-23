//! E2E for VR mode. Holds all layers (mock VR -> input -> overlay -> UI -> GPUI) as a whole,
//! so VR-specific features such as the laser, controller models, hands, panel operations and what is rendered in VR can also be verified.
//! The UI's rendering result is also sent to the VR mock every frame (rendering uses the CPU rasterizer in [`crate::raster`]).

use gpui::{Bounds, Context, Pixels, Render, TestAppContext, VisualTestContext, Window};
use kernel::subsystems::ime::Ime;
use kernel::vr::{
    RawController,
    mock::{MockBackend, MockTexture},
};
use kernel::{Kernel, PanelId};

use crate::panels::Panels;
use crate::watch::Watch;
use crate::{Action, Driver, Hand, Pose, Quat, Vec2, Vec3};

/// The virtual controller model used when none is specified.
pub const DEFAULT_PROFILE: &str = "valve/index_controller";
const PANEL_POS: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// Number of ticks for a grab-move to smoothly catch up (with some margin).
const DRAG_SETTLE: usize = 60;

/// What counts as "in front of the user" for [`VrKit::check_usable`] (degrees): from the gaze to the panel's center
/// (about half of a narrow headset's vertical field of view), from the panel's normal to the head, and from the
/// panel's horizontal axis, as seen on the view plane, to the line between the eyes.
const OFF_GAZE_DEG: f32 = 45.0;
const TURNED_AWAY_DEG: f32 = 45.0;
const ROLLED_DEG: f32 = 15.0;
/// How many times [`VrKit::check_usable`] aims again at a panel that moved while it aimed, and how far (m) the center may
/// move in that frame for the laser to still count as on it.
const AIM_TRIES: usize = 4;
const AIM_SETTLED_M: f32 = 0.001;

/// A virtual controller. Converts the actions being pressed into raw input appropriate for the model and feeds them to the VR mock.
struct VirtualController {
    hand: Hand,
    profile: String,
    /// Render model name reported by the runtime (empty = unknown).
    model: String,
    aim: Pose,
    held: Vec<Action>,
    /// How far the stick (trackpad) is tilted.
    stick: Vec2,
    /// Raw inputs set with [`VrKit::input`].
    inputs: Vec<(String, f32)>,
}

/// Resting pose of the hands (slightly below the head, left and right). The laser is aimed from here at the target.
fn rest(hand: Hand, head: Pose) -> Pose {
    let at = match hand {
        Hand::Left => Vec3::new(-0.2, -0.3, 0.0),
        Hand::Right => Vec3::new(0.2, -0.3, 0.0),
    };
    head * Pose::new(at, Quat::IDENTITY)
}

/// Operates through the VR runtime (mock).
pub struct VrKit<'a, V: 'static> {
    cx: &'a mut VisualTestContext,
    panels: Panels<V>,
    /// May be inspected directly (e.g. to check the panel pose sent to the VR side).
    pub kernel: Kernel<MockBackend>,
    panel: PanelId,
    controllers: Vec<VirtualController>,
    active: Hand,
}

impl<'a, V: Render> VrKit<'a, V> {
    /// Starts the `build` view as the first panel, placed 1m straight ahead. Panel resolution = window size.
    pub fn new(
        cx: &'a mut TestAppContext,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> Self {
        let (view, cx) = cx.add_window_view(build);
        cx.run_until_parked();
        // Turn off hand-jitter smoothing, since it would make pointing miss at the instant of aiming (the smoothing itself is checked in overlay unit tests).
        let mut config = kernel::config::Config::default();
        config.overlay.pointer_smoothing = Some(0.0);
        // Operation scenarios are written for the mouse (the default touch mode is checked in pointer_mode.rs).
        config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
        let mut kernel = Kernel::with_backend(MockBackend::default(), config);
        let mut panels = Panels::new(Watch::from_env());
        let pose = Pose::new(PANEL_POS, Quat::IDENTITY);
        let panel = panels.add(cx, &mut kernel, pose, None, Some(view));
        let mut kit = Self {
            cx,
            panels,
            kernel,
            panel,
            controllers: Vec::new(),
            active: Hand::Right,
        };
        kit.step(); // send the first frame to VR up front
        kit
    }

    /// Adds a panel with the same screen type. Pass the return value to [`Self::panel`] to select the target.
    pub fn add_panel(
        &mut self,
        pose: Pose,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> PanelId {
        let (view, cx) = self.cx.cx.add_window_view(build);
        let id = self
            .panels
            .add(cx, &mut self.kernel, pose, None, Some(view));
        self.step();
        id
    }

    /// Selects the panel used for subsequent operations and reads.
    pub fn panel(&mut self, panel: PanelId) -> &mut Self {
        assert!(panel < self.panels.windows.len(), "no panel {panel}");
        self.panel = panel;
        self
    }

    /// Switches the hand used for subsequent operations (right hand by default).
    pub fn hand(&mut self, hand: Hand) -> &mut Self {
        self.active = hand;
        self
    }

    /// Switches the controller model of the current hand.
    pub fn profile(&mut self, id: &str) -> &mut Self {
        self.ctrl().profile = id.to_owned();
        self
    }

    /// Makes the current hand report this render model (as SteamVR does), to pose as a specific controller.
    pub fn render_model(&mut self, name: &str) -> &mut Self {
        self.ctrl().model = name.to_owned();
        self
    }

    /// Runs `f` with the app (to read or write GPUI globals, such as the app's preferences).
    pub fn app<R>(&mut self, f: impl FnOnce(&mut gpui::App) -> R) -> R {
        self.cx.update(|_, cx| f(cx))
    }

    /// The bounds in the window of the element tagged with `debug_selector`.
    pub fn bounds(&mut self, selector: &'static str) -> Bounds<Pixels> {
        self.try_bounds(selector)
            .unwrap_or_else(|| panic!("element {selector:?} is not rendered"))
    }

    /// Like [`Self::bounds`], but `None` when the element is not rendered (to check that something is gone).
    pub fn try_bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        VisualTestContext::from_window(self.panels.windows[self.panel], &self.cx.cx)
            .debug_bounds(selector)
    }

    /// The open panel that shows `selector` (for screens the app opened itself, whose ids the test doesn't know).
    pub fn find(&mut self, selector: &'static str) -> Option<PanelId> {
        (0..self.panels.windows.len()).find(|&id| {
            !self.kernel.panel(id).closed
                && VisualTestContext::from_window(self.panels.windows[id], &self.cx.cx)
                    .debug_bounds(selector)
                    .is_some()
        })
    }

    /// Moves the head to `head` (sitting, lying on the back or a side, ...) and steps one frame. The hands come along to
    /// their resting position as seen from the head.
    pub fn move_head(&mut self, head: Pose) -> &mut Self {
        self.kernel.subsystems.backend.frame.hmd = head;
        for c in &mut self.controllers {
            c.aim = rest(c.hand, head);
        }
        self.step()
    }

    /// Whether the user can read and operate `panel` from where the head is now, without looking for it: it is shown near
    /// the center of the view, faces the head, is level as seen from the head, and the current hand's laser reaches its
    /// center (nothing covers it). `Err` says what is wrong.
    pub fn check_usable(&mut self, panel: PanelId) -> Result<(), String> {
        let status = self.kernel.status(panel);
        if status.closed || status.hidden {
            return Err("not shown".into());
        }
        // Checked before aiming too, so that a panel that is not in front does not get hovered.
        self.check_facing(panel)?;
        // While the trigger is held, the laser stays on the panel it pressed (capture), so it can't show whether
        // something covers this panel. Without it, the laser lands on the nearest panel along the ray.
        if self
            .kernel
            .controllers()
            .iter()
            .any(|c| c.hand == self.active && c.select)
        {
            return Err("the trigger is held, so what covers it can't be told".into());
        }
        // Aiming steps a frame, and a panel that follows the head moves on every frame. Aim again until the laser is on
        // the center the panel has now, and check the angles on that same pose.
        let mut center = self.kernel.panel(panel).pose.position;
        for _ in 0..AIM_TRIES {
            self.aim_at(center);
            let now = self.kernel.panel(panel).pose.position;
            if now.distance(center) <= AIM_SETTLED_M {
                self.check_facing(panel)?;
                // Not `status().pointed`, which is also true while the laser is on a popover over the panel.
                if !self.kernel.pointing_hands(panel).contains(&self.active) {
                    return Err("the laser does not reach its center".into());
                }
                return Ok(());
            }
            center = now;
        }
        Err("it keeps moving, so the laser can't be aimed at its center".into())
    }

    /// The angle part of [`Self::check_usable`]: near the center of the view, facing the head, and level.
    fn check_facing(&self, panel: PanelId) -> Result<(), String> {
        let (head, p) = (self.kernel.hmd(), self.kernel.panel(panel));
        let to = p.pose.position - head.position;
        let deg = |a: Vec3, b: Vec3| a.angle_between(b).to_degrees();
        // The panel's horizontal axis as seen on the view plane, so that a panel turned sideways is not taken for rolled.
        let across = head.orientation.inverse() * (p.pose.orientation * Vec3::X);
        for (what, angle, limit) in [
            ("off the gaze", deg(head.forward(), to), OFF_GAZE_DEG),
            (
                "turned away from the head",
                deg(p.pose.orientation * Vec3::Z, -to),
                TURNED_AWAY_DEG,
            ),
            (
                "rolled",
                across.y.atan2(across.x).to_degrees().abs(),
                ROLLED_DEG,
            ),
        ] {
            if angle.is_nan() || angle > limit {
                return Err(format!("{angle:.0}° {what} (up to {limit:.0}°)"));
            }
        }
        Ok(())
    }

    /// Aims the laser at a pixel on the panel and steps one frame.
    pub fn point_at(&mut self, px: Vec2) -> &mut Self {
        let target = self.kernel.panel(self.panel).pixel_to_world(px);
        self.aim_at(target)
    }

    /// Aims the laser at a point in tracking space (also off the panel) and steps one frame.
    pub fn aim_at(&mut self, target: Vec3) -> &mut Self {
        let c = self.ctrl();
        let dir = (target - c.aim.position).normalize();
        c.aim.orientation = Quat::from_rotation_arc(Vec3::NEG_Z, dir);
        self.step()
    }

    /// Moves the current hand's controller to `aim` and steps one frame.
    pub fn move_hand(&mut self, aim: Pose) -> &mut Self {
        self.ctrl().aim = aim;
        self.step()
    }

    pub fn press(&mut self, action: Action) -> &mut Self {
        let c = self.ctrl();
        if !c.held.contains(&action) {
            c.held.push(action);
        }
        self.step()
    }

    pub fn release(&mut self, action: Action) -> &mut Self {
        self.ctrl().held.retain(|&a| a != action);
        self.step()
    }

    /// Sets a raw input of the current hand and steps one frame, for states that no [`Action`] expresses (a thumb
    /// resting on a button, a half-pulled trigger). It stays until set again; 0 removes it.
    pub fn input(&mut self, name: &str, value: f32) -> &mut Self {
        let inputs = &mut self.ctrl().inputs;
        inputs.retain(|(n, _)| n != name);
        if value != 0.0 {
            inputs.push((name.to_owned(), value));
        }
        self.step()
    }

    /// Steps until a grab-move or a resize by a corner has caught up with the hand.
    pub fn settle(&mut self) -> &mut Self {
        for _ in 0..DRAG_SETTLE {
            self.step();
        }
        self
    }

    /// Grabs the panel center, translates the hand until the panel center reaches `to`, then releases.
    pub fn drag_panel(&mut self, to: Vec3) -> &mut Self {
        let p = self.kernel.panel(self.panel);
        let center = Vec2::new(p.resolution.0 as f32, p.resolution.1 as f32) / 2.0;
        let delta = to - p.pose.position;
        self.point_at(center).press(Action::Grab);
        self.ctrl().aim.position += delta;
        // Grab-move catches up smoothly, so keep holding until it catches up.
        for _ in 0..DRAG_SETTLE {
            self.step();
        }
        self.release(Action::Grab)
    }

    /// Reads what the frame loop handed to the views (tooltips, hold progress, panel status, ...).
    pub fn panel_control<R>(&mut self, f: impl FnOnce(&panels::PanelControl) -> R) -> R {
        self.cx
            .update(|_, cx| f(cx.default_global::<panels::PanelControl>()))
    }

    pub fn panel_pose(&self) -> Pose {
        self.kernel.panel(self.panel).pose
    }

    /// Feeds the virtual controller state to the VR mock, steps one frame with the same `panels::pump` as production, and dispatches to GPUI.
    pub fn step(&mut self) -> &mut Self {
        self.kernel.subsystems.backend.frame.controllers =
            self.controllers.iter().map(raw).collect();
        self.panels.step(self.cx, &mut self.kernel);
        self
    }

    /// The texture most recently sent to the VR panel.
    pub fn texture(&self) -> &MockTexture {
        self.kernel.subsystems.backend.overlays
            [self.kernel.panel(self.panel).overlay_id().0 as usize]
            .texture
            .as_ref()
            .expect("VrKit::new sends the first frame")
    }

    /// Color (0xRRGGBB) of logical pixel `px` on the panel as shown on the VR panel.
    pub fn vr_color_at_px(&self, px: Vec2) -> u32 {
        let tex = self.texture();
        let (rw, rh) = self.kernel.panel(self.panel).resolution;
        let x = ((px.x / rw as f32 * tex.width as f32) as u32).min(tex.width - 1);
        let y = ((px.y / rh as f32 * tex.height as f32) as u32).min(tex.height - 1);
        let [r, g, b, _] = tex.pixel(x, y);
        u32::from_be_bytes([0, r, g, b])
    }

    fn ctrl(&mut self) -> &mut VirtualController {
        let (hand, head) = (self.active, self.kernel.subsystems.backend.frame.hmd);
        let i = match self.controllers.iter().position(|c| c.hand == hand) {
            Some(i) => i,
            None => {
                self.controllers.push(VirtualController {
                    hand,
                    profile: DEFAULT_PROFILE.to_owned(),
                    model: String::new(),
                    aim: rest(hand, head),
                    held: Vec::new(),
                    stick: Vec2::ZERO,
                    inputs: Vec::new(),
                });
                self.controllers.len() - 1
            }
        };
        &mut self.controllers[i]
    }
}

fn raw(c: &VirtualController) -> RawController {
    let mut inputs = c
        .held
        .iter()
        .map(|&a| {
            let name = kernel::subsystems::input::source(&c.profile, a)
                .unwrap_or_else(|| panic!("{} has no input corresponding to {a:?}", c.profile));
            (name.to_owned(), 1.0)
        })
        .collect::<Vec<_>>();
    if c.stick != Vec2::ZERO {
        let (x, y) = kernel::subsystems::input::scroll_source(&c.profile)
            .unwrap_or_else(|| panic!("{} has no input corresponding to scrolling", c.profile));
        inputs.extend([(x.to_owned(), c.stick.x), (y.to_owned(), c.stick.y)]);
    }
    inputs.extend(c.inputs.iter().cloned());
    // A runtime reports the grip as 0 while it is not squeezed; a missing grip means that the input was lost.
    if let Some(grip) = kernel::subsystems::input::source(&c.profile, Action::Grab)
        && inputs.iter().all(|(name, _)| name != grip)
    {
        inputs.push((grip.to_owned(), 0.0));
    }
    RawController {
        hand: c.hand,
        profile: c.profile.clone(),
        model: c.model.clone(),
        aim: c.aim,
        inputs,
    }
}

impl<V: Render> Driver<V> for VrKit<'_, V> {
    /// Aims the laser at the center of an element.
    fn hover(&mut self, selector: &'static str) -> &mut Self {
        let c = self.bounds(selector).center();
        self.point_at(Vec2::new(c.x.into(), c.y.into()))
    }

    /// Aims at the center of an element and presses then releases the select button.
    fn click(&mut self, selector: &'static str) -> &mut Self {
        self.hover(selector)
            .press(Action::Select)
            .release(Action::Select)
    }

    /// Aims at the center of an element and holds the select button down.
    fn down(&mut self, selector: &'static str) -> &mut Self {
        self.hover(selector).press(Action::Select)
    }

    fn up(&mut self) -> &mut Self {
        self.release(Action::Select)
    }

    /// Aims at the center of an element and tilts the stick vertically for one frame only.
    fn scroll(&mut self, selector: &'static str, lines: f32) -> &mut Self {
        self.hover(selector);
        self.ctrl().stick = Vec2::new(0.0, lines);
        self.step();
        self.ctrl().stick = Vec2::ZERO;
        self.step()
    }

    fn read<R>(&mut self, f: impl FnOnce(&V) -> R) -> R {
        self.panels.views[self.panel]
            .as_ref()
            .expect("screen type mismatch")
            .read_with(self.cx, |v, _| f(v))
    }

    /// The color shown on the VR panel.
    fn color_at(&mut self, selector: &'static str) -> u32 {
        let c = self.bounds(selector).center();
        self.vr_color_at_px(Vec2::new(c.x.into(), c.y.into()))
    }

    fn app<R>(&mut self, f: impl FnOnce(&mut gpui::App) -> R) -> R {
        VrKit::app(self, f)
    }

    fn step(&mut self) -> &mut Self {
        VrKit::step(self)
    }

    fn select_panel(&mut self, panel: PanelId) -> &mut Self {
        self.panel(panel)
    }

    fn try_bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        VrKit::try_bounds(self, selector)
    }

    fn set_ime(&mut self, ime: Ime) {
        self.kernel.set_ime(ime);
    }
    fn find(&mut self, selector: &'static str) -> Option<PanelId> {
        VrKit::find(self, selector)
    }
}
