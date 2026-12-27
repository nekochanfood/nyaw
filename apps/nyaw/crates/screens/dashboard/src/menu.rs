//! メニューのポップオーバー（[`Menu`]。デバッグ・設定・終了。終了は確認ダイアログ `ui::QuitDialog` を表示する）。

#[cfg(any(test, feature = "test-support"))]
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// メニューポップオーバーの幅（px）。
const MENU_WIDTH_PX: u32 = 320;

#[cfg(any(test, feature = "test-support"))]
static HIDE_DEBUG_MENU: AtomicBool = AtomicBool::new(false);

/// 開発ビルドでもメニューの「デバッグ」を隠して本番と同じ項目にする（撮影やテスト用）。
#[cfg(any(test, feature = "test-support"))]
pub fn hide_debug_menu() {
    HIDE_DEBUG_MENU.store(true, Ordering::Relaxed);
}

/// メニューにデバッグ（Testing）を表示するか。開発用画面のため、リリースビルドでは無効化する。
fn debug_menu() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if HIDE_DEBUG_MENU.load(Ordering::Relaxed) {
        return false;
    }
    cfg!(debug_assertions)
}

/// メニューポップオーバーのサイズと解像度（2行のリストが収まる）。
pub(crate) fn menu_px() -> (u32, u32) {
    let rows = if debug_menu() { 3.0 } else { 2.0 };
    (
        MENU_WIDTH_PX,
        (rows * components::MENU_ITEM_HEIGHT
            + 2.0 * components::MENU_PADDING
            + 2.0 * components::PANEL_MARGIN) as u32,
    )
}

/// 終了確認ダイアログの視界内における配置位置。
const QUIT_DIALOG_POSE: Pose = Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY);

pub(crate) fn menu_m() -> Vec2 {
    let px = menu_px();
    Vec2::new(
        px.0 as f32 * SIZE_M.x / RES_PX.0 as f32,
        px.1 as f32 * SIZE_M.x / RES_PX.0 as f32,
    )
}

/// メニューをドッキング画面よりどれだけ手前に配置するか（m）。
const MENU_LIFT: f32 = 0.03;

/// 中央にある幅 `bar_width` px のカプセルと、幅 `width`（m。余白を含む）のポップオーバーの端が揃うときの、中心どうしの間隔（m）。
fn edge_shift(bar_width: f32, width: f32) -> f32 {
    let bar = (bar_width + 2.0 * components::PANEL_MARGIN) * BAR_M.x / BAR_PX.0 as f32;
    (bar - width) / 2.0
}

/// メニューポップオーバーのバーからの相対位置: バーのカプセル（幅 `bar_width` px）の左端の上に、
/// ドッキング画面と同じく垂直に立て、画面よりわずかに手前に配置する。
pub(crate) fn menu_offset(bar_width: f32) -> Pose {
    let (size, res) = (menu_m(), menu_px());
    popover_offset(-edge_shift(bar_width, size.x), size, res)
}

/// ミラーリングの一覧ポップオーバーの位置: バーのカプセル（幅 `bar_width` px）の右端に右端を揃える。
pub(crate) fn overflow_offset(bar_width: f32, rows: usize) -> Pose {
    let (size, res) = overflow_size(rows);
    popover_offset(edge_shift(bar_width, size.x), size, res)
}

/// バーの上に垂直に立てるポップオーバー（サイズ `size`・解像度 `res`）の、バー中心からの相対位置（`x` は横方向の位置）。
fn popover_offset(x: f32, size: Vec2, res: (u32, u32)) -> Pose {
    let margin = |size: Vec2, res: (u32, u32)| components::PANEL_MARGIN * size.y / res.1 as f32;
    let rotation = Quat::from_rotation_x(BAR_TILT);
    let top = Vec3::new(x, BAR_M.y / 2.0 - margin(BAR_M, BAR_PX), 0.0);
    let lift = kernel::overlay::SLOT_GAP + size.y / 2.0 - margin(size, res);
    Pose::new(top + rotation * Vec3::new(0.0, lift, MENU_LIFT), rotation)
}

/// `rows` 行の一覧ポップオーバーのサイズと解像度。
pub(crate) fn overflow_size(rows: usize) -> (Vec2, (u32, u32)) {
    let height = rows as f32 * components::MENU_ITEM_HEIGHT
        + 2.0 * components::MENU_PADDING
        + 2.0 * components::PANEL_MARGIN;
    let res = (MENU_WIDTH_PX, height as u32);
    let scale = SIZE_M.x / RES_PX.0 as f32;
    (Vec2::new(res.0 as f32 * scale, res.1 as f32 * scale), res)
}

/// メニューの項目: デバッグ（開発ビルドだけ）・設定と、末尾にアプリ終了。
pub(crate) fn menu_entries(cx: &App) -> Vec<Entry> {
    let entry = |key: &'static str, icon, label, act| Entry {
        key: key.into(),
        glyph: Glyph::Icon(icon),
        label: i18n::t(cx, label),
        primary: false,
        top: false,
        act,
    };
    let page = |key, icon, label, page| entry(key, icon, label, Act::Page(page));
    let debug =
        debug_menu().then(|| page("menu-debug", &icons::BUG, "dashboard.debug", Page::Debug));
    (debug.into_iter())
        .chain([
            page(
                "menu-settings",
                &icons::GEAR,
                "dashboard.settings",
                Page::Settings,
            ),
            entry("menu-quit", &icons::POWER, "quit.label", Act::Quit),
        ])
        .collect()
}

/// アプリ終了の確認ダイアログを開く。起動元のパネル `from` のメニューは即座にクローズするため、その子ではなく視界の
/// 中央に配置する。
pub(crate) fn confirm_quit(from: PanelId, window: &Window, cx: &mut App) {
    let spec = ui::quit_dialog(window, cx, ui::quit_app, |build| {
        PanelSpec::spawn(from, build).in_view(QUIT_DIALOG_POSE)
    });
    cx.default_global::<PanelControl>().spawns.push(spec);
}

/// メニューポップオーバー: デバッグ・設定（選択するとその画面をドッキングする）と、末尾にアプリ終了（確認ダイアログを表示）。
/// 選択するとクローズする。背景は描画せず、リストのカードがそのままポップオーバーとなる。
pub struct Menu {
    pub(crate) panel: PanelId,
    pub(crate) dashboard: WeakEntity<Dashboard>,
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let items = menu_entries(cx).into_iter().map(|e| {
            let (dashboard, panel) = (self.dashboard.clone(), self.panel);
            let quit = e.act == Act::Quit;
            components::menu_item_with(&theme, e.key, e.glyph.draw(font_size::LG), e.label)
                .when(quit, |b| b.text_color(rgba(theme.danger_text)))
                .on_click(move |_, window, cx| {
                    close(panel, cx);
                    let act = e.act.clone();
                    let _ = dashboard.update(cx, |d, cx| d.act(act, panel, window, cx));
                })
        });
        components::card_panel(&theme)
            .rounded(px(components::MENU_RADIUS))
            .child(components::menu(&theme, items))
    }
}

/// ミラーリングの一覧ポップオーバー。バーに並べきれないミラーリングと、ミラーリングパネルのナビゲーションバーのタイトルから開く、
/// 同じ種類のミラーリングの切り替え先を表示する。バーから開いた一覧では、選択するとそのミラーリングをドッキング（ドッキング中なら
/// 非表示化）してクローズする。タイトルから開いた一覧では、開いた元のパネルのまま選んだミラーリングに切り替える（[`Dashboard::switch_in`]）。
/// 行が多い（[`ui::BAR_POPOVER_MAX_ROWS`] を超える）ときは、ポップオーバーの高さに収めてスクロールする。
pub struct StreamMenu {
    pub(crate) panel: PanelId,
    pub(crate) dashboard: WeakEntity<Dashboard>,
    /// 並べたミラーリング。
    pub(crate) streams: Vec<Stream>,
    /// タイトルから開いたときの、開いた元のミラーリングパネル。そのミラーリングは選択中のマークを付け、押してもクローズするだけ。
    pub(crate) current: Option<PanelId>,
}

impl Render for StreamMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let items = self.streams.iter().map(|stream| {
            let (key, panel, dashboard) = (stream.key.clone(), self.panel, self.dashboard.clone());
            let current = self.current;
            let on = current.is_some() && stream.panel() == current;
            let glyph = match (stream.kind, &stream.icon) {
                (SourceKind::Window, Some(icon)) => {
                    img(icon.clone()).size(px(font_size::LG)).into_any_element()
                }
                (SourceKind::Window, None) => design::icon(&icons::APP_WINDOW)
                    .size(px(font_size::LG))
                    .into_any_element(),
                (SourceKind::Screen, _) => design::icon(&icons::MONITOR)
                    .size(px(font_size::LG))
                    .into_any_element(),
            };
            components::menu_item_with(&theme, key.clone(), glyph, stream.name.clone())
                // 行が多いときも縮めず、超過分はスクロールで見せる。
                .flex_shrink_0()
                .children(on.then(|| design::icon(&icons::CHECK).size(px(font_size::MD))))
                .on_click(move |_, _, cx| {
                    close(panel, cx);
                    // タイトルから開いた一覧は、開いた元のパネルのまま、選んだミラーリングへ切り替える。
                    match current {
                        Some(_) if on => {}
                        Some(owner) => {
                            let _ = dashboard.update(cx, |d, cx| d.switch_in(owner, &key, cx));
                        }
                        None => {
                            let _ = dashboard.update(cx, |d, cx| d.activate(&key, cx));
                        }
                    }
                })
        });
        components::card_panel(&theme)
            .rounded(px(components::MENU_RADIUS))
            .child(
                components::menu(&theme, items)
                    .id("stream-menu")
                    .max_h_full()
                    .overflow_y_scroll(),
            )
    }
}

#[cfg(test)]
mod tests;
