//! `nyaw.hud`: 頭にゆるく付いてくる、視界の下寄りの細いパネル。プラグインは内容だけを返し、面の形、置く場所、付いてくる動き、
//! 内容を替えるときのフェードと伸び縮みは nyaw が決める。1つのプラグインに1枚まで。

use std::cell::Cell;
use std::rc::Rc;

use design::animation::{Motion, Transition};
use design::components;
use design::{Theme, drive, spacing};
use gpui::{
    AnyElement, App, BorrowAppContext, Context, IntoElement, Render, WeakEntity, Window, canvas,
    div, prelude::*, px,
};
use kernel::vr::{Pose, Vec2, Vec3};
use kernel::{LazyFollow, PanelCommand, PanelId};
use mlua::{Function, Value};
use ui::{PanelSpec, commands};

use crate::page::Invoke;
use crate::tree::{self, HudContent, Images, Node};
use crate::{Drawn, Origin, Plugins};

/// 頭から保つ距離（m）と、パネルの高さ（頭の高さから下へ。m）。
const DISTANCE: f32 = 0.9;
const HEIGHT: f32 = -0.4;
/// 1段のパネルの大きさ（px。影の余白を含む）と密度（px/m）。
const PANEL_PX: (u32, u32) = (
    720,
    (components::NAV_BAR_HEIGHT + 2.0 * components::PANEL_MARGIN) as u32,
);
const PX_PER_M: f32 = 1200.0;
/// 面の幅の上限（px。パネルいっぱい）。
const FULL_W: f32 = PANEL_PX.0 as f32 - 2.0 * components::PANEL_MARGIN;

/// パネルの追従。
fn follow() -> LazyFollow {
    LazyFollow::new(DISTANCE).at_height(HEIGHT).facing_head()
}

/// HUD を出す位置（頭から見た最初の姿勢と、頭にゆるく付いてくる追従）。フォーカスモードの表示も同じ所に出す。
pub fn hud_spot() -> (Pose, LazyFollow) {
    let at = Pose::new(
        Vec3::new(0.0, HEIGHT, -DISTANCE),
        kernel::vr::Quat::IDENTITY,
    );
    (at, follow().hud())
}

/// プラグインの HUD。
pub(crate) struct Hud {
    generation: u64,
    /// 開いた HUD の通し番号。開く前に別の HUD に替わっていたら、開いたパネルをすぐ閉じる。
    serial: u64,
    /// 開いたら入る。
    panel: Option<(PanelId, WeakEntity<HudPanel>)>,
}

/// プラグイン `key` が HUD を出しているか（まだ開いていないものも含む）。
pub(crate) fn exists(key: &str, cx: &App) -> bool {
    (cx.try_global::<Plugins>()).is_some_and(|p| p.huds.contains_key(key))
}

/// プラグイン `key` の、開いている HUD のパネル。
pub(crate) fn panel(key: &str, cx: &App) -> Option<PanelId> {
    let hud = cx.try_global::<Plugins>()?.huds.get(key)?;
    hud.panel.as_ref().map(|(panel, _)| *panel)
}

/// HUD を開く。出していれば、替える。
pub(crate) fn open(key: &str, generation: u64, render: Function, cx: &mut App) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    close(key, cx);
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let hud = Hud {
        generation,
        serial,
        panel: None,
    };
    cx.global_mut::<Plugins>().huds.insert(key.to_string(), hud);
    let (at, follow) = hud_spot();
    let owner = key.to_string();
    let spec = PanelSpec::root(at, move |panel, _, cx: &mut Context<HudPanel>| {
        let view = cx.weak_entity();
        let current = cx.update_global::<Plugins, _>(|plugins, _| {
            let hud = plugins.huds.get_mut(&owner).filter(|h| h.serial == serial);
            hud.map(|h| h.panel = Some((panel, view))).is_some()
        });
        // 見るだけの内容として開く。操作するものがあれば、最初に描くときに指せるようにする（`HudPanel::show`）。
        commands(panel, [PanelCommand::PassThrough(true)], cx);
        if !current {
            // 開く前にやめていれば、すぐ閉じる。
            cx.defer(move |cx| commands(panel, [PanelCommand::Close], cx));
        }
        HudPanel::new(owner.into(), generation, panel, render)
    })
    .in_view(at)
    .sized(
        Vec2::new(PANEL_PX.0 as f32, PANEL_PX.1 as f32) / PX_PER_M,
        PANEL_PX,
    )
    .without_nav_bar()
    .without_resize()
    .lazy_follow(follow);
    cx.default_global::<ui::PanelControl>().spawns.push(spec);
}

/// HUD を閉じる。
pub(crate) fn close(key: &str, cx: &mut App) {
    let hud = cx.global_mut::<Plugins>().huds.remove(key);
    if let Some((panel, _)) = hud.and_then(|h| h.panel) {
        commands(panel, [PanelCommand::Close], cx);
    }
}

/// プラグイン `key` の関数を呼び終えた: HUD を再描画する。止めたかリロードしたプラグインの HUD は閉じる。
pub(crate) fn sync(key: &str, cx: &mut App) {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return;
    };
    let Some(hud) = plugins.huds.get(key) else {
        return;
    };
    let running = (plugins.list.iter().find(|p| p.key() == key))
        .is_some_and(|p| p.running(hud.generation).is_some());
    if !running {
        return close(key, cx);
    }
    if let Some((panel, view)) = hud.panel.clone() {
        let _ = view.update(cx, |_, cx| ui::notify(panel, cx));
    }
}

/// 最後に描いた内容。
struct Shown {
    key: String,
    width: Option<f32>,
    pointable: bool,
    rows: usize,
    main: Node,
}

/// HUD のパネル。面（カード）をパネルの中央に置き、内容の `key` が替わると、前の内容をフェードアウトしてから新しい内容を
/// フェードインし、その間に面の幅を新しい幅へ伸び縮みさせる。
pub(crate) struct HudPanel {
    key: Rc<str>,
    generation: u64,
    panel: PanelId,
    render: Function,
    shown: Option<Shown>,
    /// 替わる前の内容（フェードアウトする）。
    previous: Option<Node>,
    /// 替わる前の面の幅（px）と、替わり具合（0から1）。
    from_width: f32,
    change: Transition,
    /// 幅を内容に合わせる面の、直前に描いた幅（px）。
    fit_width: Rc<Cell<f32>>,
}

impl HudPanel {
    fn new(key: Rc<str>, generation: u64, panel: PanelId, render: Function) -> Self {
        Self {
            key,
            generation,
            panel,
            render,
            shown: None,
            previous: None,
            from_width: FULL_W,
            change: Transition::rest(1.0),
            fit_width: Rc::new(Cell::new(FULL_W)),
        }
    }

    /// 今の面の幅（px）と、替わり具合、替わっている途中か。
    fn width(&self) -> (f32, f32, bool) {
        let (t, moving) = self.change.at(drive::now());
        let to = (self.shown.as_ref().and_then(|s| s.width)).unwrap_or(self.fit_width.get());
        (self.from_width + (to - self.from_width) * t, t, moving)
    }

    /// 描く内容を `hud` にする。指せるかどうかと付いてくる動きを合わせ、`key` が替わっていれば、動きを始めて段の数も合わせる。
    fn show(&mut self, hud: &HudContent, main: Node, cx: &mut Context<Self>) {
        let next = Shown {
            key: hud.key.clone(),
            width: hud.width.map(|w| w.min(FULL_W)),
            pointable: hud.pointable,
            rows: hud.rows.len(),
            main,
        };
        let same = self.shown.as_ref().is_some_and(|s| s.key == next.key);
        let from = self.width().0;
        let before = self.shown.replace(next);
        let next = self.shown.as_ref().expect("set above");
        let (rows, pointable) = match &before {
            Some(before) => (before.rows, before.pointable),
            None => (0, false),
        };
        let mut changes = Vec::new();
        if !same && rows != next.rows && (before.is_some() || next.rows > 0) {
            let more = next.rows as f32 * (components::NAV_BAR_HEIGHT + spacing::SM);
            changes.push(PanelCommand::Resize(PANEL_PX.0, PANEL_PX.1 + more as u32));
        }
        if pointable != next.pointable {
            // 指して操作するものは、頭の小さな動きに付いてこないようにする。見るだけのものは、レーザーを素通りさせる
            // （後ろのパネルを指せ、ゲームへの入力も止めない）。
            let follow = if next.pointable {
                follow()
            } else {
                follow().hud()
            };
            changes.push(PanelCommand::LazyFollow(Some(follow)));
            changes.push(PanelCommand::PassThrough(!next.pointable));
        }
        commands(self.panel, changes, cx);
        let Some(before) = before.filter(|_| !same) else {
            return;
        };
        self.from_width = from;
        self.previous = Some(before.main);
        self.change = Transition::rest(0.0);
        self.change
            .go(1.0, Motion::Move, drive::now(), drive::animated(cx));
    }
}

/// 高さがナビゲーションバーと同じ、丸い面。
fn capsule(theme: &Theme) -> gpui::Div {
    components::card_panel_fit(theme)
        .rounded(px(design::radius::FULL))
        .relative()
        .flex_none()
        .h(px(components::NAV_BAR_HEIGHT))
        .overflow_hidden()
}

impl Render for HudPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render = self.render.clone();
        let generation = self.generation;
        let drawn = crate::run(
            &self.key,
            None,
            cx,
            "the HUD was closed",
            Node::parse_hud,
            |vm, plugin, lang| match plugin == generation {
                true => vm.call::<Value>(&render, (), lang).map(Some),
                false => Ok(None),
            },
        );
        let Ok(Drawn {
            node: mut hud,
            images,
            media,
            ..
        }) = drawn
        else {
            // 描くときのエラーでプラグインが止まったか、リロードした。
            let key = self.key.clone();
            cx.defer(move |cx| sync(&key, cx));
            return div();
        };
        let theme = Theme::current(cx);
        let origin = Origin {
            panel: self.panel,
            media,
        };
        let invoke = Invoke::new(self.key.clone(), generation, origin);
        let element = |node: Node, images: &Images| -> AnyElement {
            tree::element(node, &theme, &invoke, images)
        };
        let main = hud.rows.pop().expect("checked by parse_hud");
        self.show(&hud, main.clone(), cx);
        let (width, t, moving) = self.width();
        if moving {
            drive::keep_drawing(window, cx);
        }
        let center = div().size_full().flex().items_center().justify_center();
        if hud.width.is_none() {
            // 幅を内容に合わせ、次の内容へ替わり始める幅として測っておく。
            let measured = self.fit_width.clone();
            let measure = canvas(
                move |bounds, _, _| measured.set(f32::from(bounds.size.width)),
                |_, _, _, _| {},
            );
            return center.px(px(components::PANEL_MARGIN)).child(
                capsule(&theme)
                    .debug_selector(|| "hud-card".into())
                    .max_w_full()
                    .child(div().h_full().child(element(main, &images)))
                    .child(measure.absolute().inset_0()),
            );
        }
        // 前の内容は前半で消し、新しい内容は後半で出す（重ねて見せない）。前の内容が無ければ、新しい内容をそのまま出す。
        let (fade_out, fade_in) = match &self.previous {
            Some(_) if hud.fade => (
                (1.0 - t * 2.0).clamp(0.0, 1.0),
                (t * 2.0 - 1.0).clamp(0.0, 1.0),
            ),
            _ => (0.0, 1.0),
        };
        let layer = |opacity: f32, node: Node| {
            (opacity > 0.0).then(|| {
                (div().absolute().inset_0().opacity(opacity)).child(element(node, &images))
            })
        };
        let card = capsule(&theme)
            .debug_selector(|| "hud-card".into())
            .w(px(width))
            .children(self.previous.clone().and_then(|p| layer(fade_out, p)))
            .children(layer(fade_in, main));
        let rows = hud.rows.into_iter().map(|row| {
            capsule(&theme)
                .w(px(width))
                .flex()
                .items_center()
                .px(px(spacing::MD))
                .opacity(fade_in)
                .child(element(row, &images))
        });
        center
            .flex_col()
            .gap(px(spacing::SM))
            .children(rows)
            .child(card)
    }
}
