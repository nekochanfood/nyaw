//! パネル下部のナビゲーションバー（[`NavBar`]）。

use super::*;
use gpui::{App, Context, Window, div, prelude::*};
use kernel::{PanelCommand, PanelId, Pose, Vec2};

/// ナビゲーションバーのウィンドウサイズ（px）。帯（[`design::components::NAV_BAR_HEIGHT`]）の周囲に影の余白を含む。
pub(crate) const NAV_BAR_PX: (u32, u32) = (
    480 + 2 * design::components::PANEL_MARGIN as u32,
    design::components::NAV_BAR_HEIGHT as u32 + 2 * design::components::PANEL_MARGIN as u32,
);

/// ナビゲーションバーの頭部から 1m 先での幅（m）。帯の高さがツールチップの2倍に見える縮尺。
/// オーバーレイ層が距離に比例して拡大するため、距離によらず見た目のサイズは一定。
pub(crate) const NAV_BAR_M: f32 = NAV_BAR_PX.0 as f32 * 2.0 * design::components::TOOLTIP_HEIGHT_M
    / design::components::NAV_BAR_HEIGHT;

/// ナビゲーションバーウィンドウ（影余白込み）の頭部から 1m 先での高さ（m）。オーバーレイ層が距離に比例して拡大する。
pub const NAV_BAR_HEIGHT_M: f32 = NAV_BAR_M * NAV_BAR_PX.1 as f32 / NAV_BAR_PX.0 as f32;

/// パネル `owner` に付けるバーの起動仕様。
pub(crate) fn spec(owner: PanelId, bar: Bar) -> PanelSpec {
    PanelSpec::root(Pose::IDENTITY, move |id, _, cx| {
        cx.default_global::<PanelControl>()
            .nav_bars
            .insert(owner, id);
        // 前の持ち主が付けた差し替え（[`retitle`]）を引き継がない。
        if let Some(titles) = cx.try_global::<Retitled>()
            && titles.0.contains_key(&owner)
        {
            cx.global_mut::<Retitled>().0.remove(&owner);
        }
        cx.observe_global::<PanelControl>(|bar: &mut NavBar, cx| {
            let was = bar.held.bar_blocked;
            attach::hold(bar.owner, &mut bar.held, cx);
            if bar.held.bar_blocked != was {
                cx.notify();
            }
        })
        .detach();
        NavBar {
            id,
            owner,
            title: bar.title,
            title_menu: bar.title_menu,
            os_keyboard: bar.os_keyboard,
            dockable: bar.dockable,
            minimize: bar.minimize,
            source_minimize: bar.source_minimize,
            close_source: bar.close_source,
            open: design::animation::Transition::rest(0.0),
            held: Default::default(),
        }
    })
    .sized(Vec2::new(NAV_BAR_M, NAV_BAR_HEIGHT_M), NAV_BAR_PX)
}

/// 起動後に差し替えたタイトル（[`retitle`]。持ち主のパネルごと）。
#[derive(Default)]
struct Retitled(std::collections::HashMap<PanelId, gpui::SharedString>);

impl gpui::Global for Retitled {}

/// パネル `owner` のナビゲーションバーのタイトルを `text` に差し替える（[`PanelSpec::titled_text`] で開いたタイトルを、
/// ミラーリングの切り替えなどで実行時に変える）。バーは次のフレームで再描画する。
pub fn retitle(owner: PanelId, text: impl Into<gpui::SharedString>, cx: &mut App) {
    cx.default_global::<Retitled>().0.insert(owner, text.into());
    if let Some(&bar) = cx.default_global::<PanelControl>().nav_bars.get(&owner) {
        redraw(bar, cx);
    }
}

/// パネル `owner` のナビゲーションバーに出すタイトル。差し替えたもの（[`retitle`]）があればそれ、無ければ開いたときのもの。
pub fn title_of(owner: PanelId, title: Option<&Title>, cx: &App) -> gpui::SharedString {
    if let Some(text) = cx.try_global::<Retitled>().and_then(|t| t.0.get(&owner)) {
        return text.clone();
    }
    match title {
        Some(Title::Key(k)) => i18n::t(cx, k),
        Some(Title::Text(t)) => t.clone(),
        None => Default::default(),
    }
}

/// ナビゲーションバーの内容: 持ち主のタイトルと閉じるボタン（持ち主を閉じるとバーも閉じる）。持ち主（またはバー）に
/// レーザーがポイントされていない間は丸い線に収縮し、ポイント時に帯に展開する（[`design::components::nav_bar`] の `open`）。
/// 操作できない間（[`attach::hold`]）は線のまま。
pub(crate) struct NavBar {
    pub(crate) id: PanelId,
    pub(crate) owner: PanelId,
    pub(crate) title: Option<Title>,
    /// タイトルを押せるボタンにして、押したら呼ぶ処理（[`PanelSpec::title_menu`]）。
    pub(crate) title_menu: Option<TitleMenu>,
    /// 閉じるボタンの左に OS キーボードのトグルボタンを表示する。
    pub(crate) os_keyboard: bool,
    /// 「…」ポップオーバーにドック着脱行を表示する。
    pub(crate) dockable: bool,
    /// 右端の閉じるボタンを最小化ボタンに置き換える。
    pub(crate) minimize: Option<Minimize>,
    pub(crate) source_minimize: Option<Minimize>,
    /// 閉じるボタンで、ミラーリングしているウィンドウを閉じるようアプリに要求する（[`PanelCommand::CloseSource`]）。
    pub(crate) close_source: bool,
    /// 展開度（0 = 線、1 = 帯）と、目標値・アニメーション状態。
    pub(crate) open: design::animation::Transition,
    /// 持ち主に送った、グラブ不可・入力停止の状態（[`attach::hold`]）。
    pub(crate) held: attach::Held,
}

impl Render for NavBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = design::drive::now();
        // 案内がこのバーのボタンを説明している間は、指していなくても広げておく（畳んだ線の上にリングを描かない）。
        let shown = crate::tour::lights(self.id, cx);
        // ポイント状態は `sync_panel` が状態に書き込み、変更時にこのバーを再描画する。
        let pointed = cx
            .try_global::<PanelControl>()
            .and_then(|c| c.panels.get(&self.id))
            .is_some_and(|s| s.status.pointed);
        // 操作できない間は、持ち主を指しても広げない（ボタンを押せるように見せない）。
        let to = if (pointed && !self.held.bar_blocked) || shown {
            1.0
        } else {
            0.0
        };
        // 展開・収縮ともに ease-in-out で遷移する。
        let animated = design::drive::animated(cx);
        self.open
            .go(to, design::animation::Motion::Morph, now, animated);
        let (open, moving) = self.open.at(now);
        // アニメーション中のみ毎フレーム再描画する。
        cx.default_global::<PanelControl>()
            .panels
            .entry(self.id)
            .or_default()
            .live = moving;
        let owner = self.owner;
        let title = title_of(owner, self.title.as_ref(), cx);
        let theme = design::Theme::current(cx);
        // OS キーボードトグル。表示中（持ち主向けキーボードが存在する間）は強調色。
        // キーボードの表示・非表示時に `keyboard` がこのバーを再描画するため、キーボードの X ボタンで閉じても色が復帰する。
        let os_keyboard = self.os_keyboard.then(|| {
            let on = keyboard::keyboard_visible(owner, cx);
            design::components::icon_button(
                &theme,
                "nav-keyboard",
                &design::icons::KEYBOARD,
                i18n::t(cx, "keyboard.os_button"),
                if on {
                    design::components::Variant::Primary
                } else {
                    design::components::Variant::Default
                },
            )
            .on_click(move |_, _, cx| {
                keyboard::toggle_os_keyboard(owner, cx);
            })
        });
        // 「…」: ピン留め・入力のブロック・配置を選ぶポップオーバーを起動する。全パネル共通。
        let dockable = self.dockable;
        let more = design::components::icon_button(
            &theme,
            "nav-more",
            &design::icons::DOTS_THREE,
            i18n::t(cx, "common.more"),
            design::components::Variant::Default,
        )
        .on_click(move |_, _, cx| {
            let spec = attach::menu_spec(owner, dockable, attach::attached_to_dock(owner, cx));
            crate::dialog::spawn(spec, cx);
        });
        let minimize = self.minimize.clone();
        let minimized = minimize.is_some();
        let close = if self.close_source {
            PanelCommand::CloseSource
        } else {
            PanelCommand::Close
        };
        // 「…」は左端。ほかのボタンは右寄せで、閉じるボタンの左に、左から OS キーボードトグル・キャプチャー元最小化ボタンの順に配置。
        let beside_close = self.source_minimize.clone().map(|minimize| {
            design::components::icon_button(
                &theme,
                "nav-minimize-source",
                &design::icons::MINUS,
                i18n::t(cx, "common.minimize"),
                design::components::Variant::Default,
            )
            .on_click(move |_, _, cx| minimize(owner, cx))
        });
        let title = design::components::NavTitle::new(title);
        let title = match self.title_menu.clone() {
            Some(menu) => title.on_click(move |_, _, cx| menu(owner, cx)),
            None => title,
        };
        div().size_full().child(design::components::nav_bar(
            &theme,
            open,
            title,
            minimized,
            i18n::t(
                cx,
                if minimized {
                    "common.minimize"
                } else {
                    "common.close"
                },
            ),
            move |_, _, cx| match &minimize {
                Some(minimize) => minimize(owner, cx),
                None => command(owner, close.clone(), cx),
            },
            vec![more],
            os_keyboard.into_iter().chain(beside_close).collect(),
        ))
    }
}

#[cfg(test)]
mod tests;
