//! ナビゲーションバーの「…」から開くポップオーバー（[`NavMenu`]。ピン留め・入力のブロック・配置）と、その配置
//! メニュー（[`PlaceMenu`]。手へのアタッチ・ダッシュボードへのドッキング / ドッキング解除）、それらの状態の反映（[`hold`]）。

use super::*;
use design::{Theme, components, font_size, icons, spacing};
use std::{cell::Cell, rc::Rc};

/// ポップオーバーのウィンドウ幅（px、バーと同一密度）。「ダッシュボードから外す」が省略なく収まる幅。
const MENU_WIDTH: f32 = 380.0;
/// ポップオーバーを持ち主のパネル（とバー）よりどれだけ手前に浮かせるか（m、1m 先での値で距離に応じて拡大）。
/// 持ち主と重なる位置に表示するため、同一平面ではめり込みが生じる。
const MENU_LIFT: f32 = 0.03;

/// `panel` を保持している手を返す（手に装着されていなければ `None`）。
pub(crate) fn in_hand(panel: PanelId, cx: &App) -> Option<Hand> {
    let state = cx.try_global::<PanelControl>()?.panels.get(&panel)?;
    match state.status.attached {
        Some(Device::Controller(hand)) => Some(hand),
        _ => None,
    }
}

/// ナビゲーションバーが持ち主に送った状態（[`hold`]）。
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Held {
    /// 持ち主をグラブできなくしている（[`PanelCommand::Lock`]）。
    locked: bool,
    /// 持ち主のコンテンツの入力を止めている（[`PanelCommand::BlockInput`]）。
    blocked: bool,
    /// 持ち主のナビゲーションバーを操作できなくしている（[`PanelCommand::PassThrough`]。指しても広げない）。
    pub(crate) bar_blocked: bool,
    /// 持ち主を呼び出しに従わせている（[`PanelCommand::FollowSummon`]）。
    follows: bool,
}

/// `owner` がダッシュボードにアタッチされている（ドックの持ち主の子になっている）か。
pub(crate) fn attached_to_dock(owner: PanelId, cx: &App) -> bool {
    let Some(ctl) = cx.try_global::<PanelControl>() else {
        return false;
    };
    let parent = ctl.panels.get(&owner).and_then(|p| p.status.parent);
    parent.is_some() && parent == ctl.dock.map(|(o, _)| o)
}

/// 持ち主 `owner` に、グラブ可否・コンテンツが入力を受けるかを反映する。`held` は送った状態（変わった分だけ送る）。
/// 持ち主のナビゲーションバーが状態変化するたびに呼び出す。
///
/// 「呼び出し中」は、ダッシュボードを出している間とコンポーズモードの間（[`PanelControl::summoned`]）。
///
/// - ダッシュボードにアタッチされている間はピン留めも入力のブロックも使えない（指定は外す）。
/// - ピン留めしていなければ、呼び出しに従わせる（呼び出しを終えると隠れ、次の呼び出しで頭の前に出る）。ドッキングしたパネルと
///   手に保持しているパネルは、カーネルが隠さない。
/// - ピン留め中（[`PanelState::pinned`]）と、手に保持している間は、呼び出し中でなければグラブできなくする（位置・
///   向き・大きさを変えさせない）。グラブ中にロックすると、ロックがそのグラブを取り消して元に戻す（`wrist` と同一動作）。
/// - 入力をブロック中（[`PanelState::blocked`]）はコンテンツの入力を止める。レーザーは指し、グラブすることはできる
///   （グラブできなくするのはピン留め）。
/// - ピン留め中と入力をブロック中は、呼び出し中でなければ、バーをレーザーが素通りする（押すことも指すこともできない）。
pub(crate) fn hold(owner: PanelId, held: &mut Held, cx: &mut App) {
    let shows = cx.try_global::<PanelControl>().is_some_and(|c| c.summoned);
    let in_hand = in_hand(owner, cx).is_some();
    // 状態を書くのは変わるときだけ（書くとバーの再描画とこの関数がまた呼ばれる）。
    let flags = |cx: &App| {
        cx.try_global::<PanelControl>()
            .and_then(|c| c.panels.get(&owner))
            .map_or((false, false), |s| (s.pinned, s.blocked))
    };
    if attached_to_dock(owner, cx) && flags(cx) != (false, false) {
        let state = cx
            .default_global::<PanelControl>()
            .panels
            .entry(owner)
            .or_default();
        (state.pinned, state.blocked) = (false, false);
    }
    let (pinned, blocked) = flags(cx);
    let want = Held {
        locked: (pinned || in_hand) && !shows,
        blocked,
        bar_blocked: (pinned || blocked) && !shows,
        follows: !pinned,
    };
    let was = std::mem::replace(held, want);
    if want.locked != was.locked {
        command(owner, PanelCommand::Lock(want.locked), cx);
    }
    if want.blocked != was.blocked {
        command(owner, PanelCommand::BlockInput(want.blocked), cx);
    }
    if want.follows != was.follows {
        command(owner, PanelCommand::FollowSummon(want.follows), cx);
    }
    if want.bar_blocked != was.bar_blocked
        && let Some(&bar) = cx.default_global::<PanelControl>().nav_bars.get(&owner)
    {
        command(bar, PanelCommand::PassThrough(want.bar_blocked), cx);
    }
}

/// `owner` を `hand` に装着する。親（ドック先のダッシュボード等）に属している場合は取り外して独立させる（子は親に追従するため）。
fn attach(owner: PanelId, hand: Hand, cx: &mut App) {
    let ctl = cx.global::<PanelControl>();
    if ctl
        .panels
        .get(&owner)
        .is_some_and(|p| p.status.parent.is_some())
    {
        undock(owner, cx);
    }
    command(owner, PanelCommand::AttachToHand(hand), cx);
}

/// `owner` のドック状態。`Some(true)` = ドック中（取り外し可）、`Some(false)` = 未装着でドックが空き（装着可）。
/// どちらにも該当しなければ `None`。
fn dock_state(owner: PanelId, cx: &App) -> Option<bool> {
    let parent = cx
        .try_global::<PanelControl>()?
        .panels
        .get(&owner)
        .and_then(|p| p.status.parent);
    let slot = dock_slot(cx);
    let inside = parent.is_some() && parent == slot.map(|(o, _)| o);
    (inside || slot.is_some()).then_some(inside)
}

/// 「…」ポップオーバーの起動仕様。`owner` のナビゲーションバー上に、カード左端を帯の左端（「…」側）に揃え、
/// やや手前に浮かせて表示する（[`bar_popover`]）。`dockable` は「配置…」で開くメニューに渡す。`docked`（ダッシュボードに
/// アタッチされている）なら、ピン留めと入力のブロックは出さず、行は「配置…」だけ。
pub(crate) fn menu_spec(owner: PanelId, dockable: bool, docked: bool) -> PanelSpec {
    bar_popover(
        owner,
        BarSide::Left,
        if docked { 1 } else { 3 },
        move |panel, _, cx| NavMenu::new(panel, owner, dockable, cx),
    )
}

/// 「配置…」のメニューの起動仕様。「…」メニュー `menu`（VR 上の大きさ `menu_size`、m）の子のポップオーバーとして、
/// カードの右に `SM` 空けて並べ、下端をそろえて開く（「…」メニューは帯の左端に開くので、空いているのは右）。
/// 同じ密度で描く。`dockable` の場合はドック着脱行も表示する（操作可能な場合のみ）。
/// `opened` には開いたメニューのパネルを入れる。開く前に `opened` を解放していれば（もう不要）、開かない。
pub(crate) fn place_spec(
    owner: PanelId,
    menu: PanelId,
    menu_size: Vec2,
    dockable: bool,
    opened: Rc<Cell<Option<PanelId>>>,
    cx: &App,
) -> PanelSpec {
    let hand = in_hand(owner, cx);
    let docked = dockable.then(|| dock_state(owner, cx)).flatten();
    let rows = 2 + hand.is_some() as usize + docked.is_some() as usize;
    let height = popover_height(rows);
    let m = menu_size.x / MENU_WIDTH;
    // 「…」メニューのウィンドウ中心から見たこのメニューのウィンドウ中心（px、上が正）。
    let at = Vec2::new(
        MENU_WIDTH - 2.0 * components::PANEL_MARGIN + spacing::SM,
        (height - menu_size.y / m) / 2.0,
    );
    // 開く要求（このクロージャ）と `NavMenu` が持つ。`NavMenu` が解放したら不要。
    let wanted = Rc::downgrade(&opened);
    PanelSpec::popover(menu, move |panel, _, _| {
        opened.set(Some(panel));
        PlaceMenu {
            panel: menu,
            owner,
            hand,
            docked,
        }
    })
    .sized(
        Vec2::new(MENU_WIDTH, height) * m,
        (MENU_WIDTH as u32, height as u32),
    )
    .offset(Pose::new((at * m).extend(0.0), Quat::IDENTITY))
    .without_resize()
    .while_wanted(move || wanted.strong_count() > 1)
}

/// `rows` 行（最大 [`BAR_POPOVER_MAX_ROWS`]）のメニューのポップオーバーのウィンドウの高さ（px、影の余白込み）。
fn popover_height(rows: usize) -> f32 {
    rows.min(BAR_POPOVER_MAX_ROWS) as f32 * components::MENU_ITEM_HEIGHT
        + 2.0 * (components::MENU_PADDING + components::PANEL_MARGIN)
}

/// ポップオーバーを揃えるナビゲーションバーの端。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarSide {
    Left,
    Right,
}

/// ポップオーバーの最大行数。これを超える分は呼び出し側の内容がスクロールする。
pub const BAR_POPOVER_MAX_ROWS: usize = 8;

/// `owner` のナビゲーションバー上に開く、`rows` 行（最大 [`BAR_POPOVER_MAX_ROWS`]）のメニューのポップオーバー。
/// カードの `side` の端を帯の同じ端に揃え、帯の上端の `SM` 上に、やや手前に浮かせる。バーと同一密度で描画し、
/// 頭からの距離に応じて拡大する（[`PanelSpec::over_nav_bar`]）。行の高さはメニュー行（[`components::menu_item`]）と同じ。
pub fn bar_popover<V: Render>(
    owner: PanelId,
    side: BarSide,
    rows: usize,
    build: impl FnOnce(PanelId, &mut Window, &mut Context<V>) -> V + 'static,
) -> PanelSpec {
    let margin = components::PANEL_MARGIN;
    let height = popover_height(rows);
    let bar = Vec2::new(NAV_BAR_PX.0 as f32, NAV_BAR_PX.1 as f32);
    // バーのウィンドウ中心から見たポップオーバーのウィンドウ中心（px、上が正）。
    // 端を揃えるとカードの端が帯の端に合い、カード下端は帯上端の `SM` 上に位置する。
    let edge = (bar.x - MENU_WIDTH) / 2.0;
    let at = Vec2::new(
        match side {
            BarSide::Left => -edge,
            BarSide::Right => edge,
        },
        bar.y / 2.0 - margin + spacing::SM - margin + height / 2.0,
    );
    let m = NAV_BAR_M / bar.x;
    PanelSpec::popover(owner, build)
        .sized(
            Vec2::new(MENU_WIDTH, height) * m,
            (MENU_WIDTH as u32, height as u32),
        )
        .offset(Pose::new((at * m).extend(MENU_LIFT), Quat::IDENTITY))
        .over_nav_bar(NAV_BAR_M)
        .without_resize()
}

/// 「…」ポップオーバー。ピン留めと入力のブロックを切り替え（有効なら右にチェック）、閉じる。「配置…」は指すか押すと
/// 横に [`PlaceMenu`] を開き、ほかの行を指すか、どちらのメニューも指さなくなると閉じる（[`NavMenu::follow_pointer`]）。
pub struct NavMenu {
    panel: PanelId,
    owner: PanelId,
    dockable: bool,
    /// 開いた時点でダッシュボードにアタッチされていたか（行数と解像度を決める。変わったら閉じる）。
    docked: bool,
    /// 閉じる要求を出した（出した後の通知で重ねて出さない）。
    closing: bool,
    /// 開いた（開こうとしている）配置のメニュー（[`place_spec`] の `opened`）。
    place: Option<Rc<Cell<Option<PanelId>>>>,
}

impl NavMenu {
    /// パネル `panel` に置く、持ち主 `owner` の「…」メニュー。`dockable` は配置のメニューに渡す。
    /// ふだんは [`menu_spec`] がバーの上に開く。主パネルに置けば、どのランタイムでも同じ操作を確認できる（シナリオ）。
    pub fn new(panel: PanelId, owner: PanelId, dockable: bool, cx: &mut Context<Self>) -> Self {
        // 指している所はフレームループが状態に書き込む（変わると通知される）。
        cx.observe_global::<PanelControl>(Self::follow_pointer)
            .detach();
        Self {
            panel,
            owner,
            dockable,
            docked: attached_to_dock(owner, cx),
            closing: false,
            place: None,
        }
    }

    /// 配置のメニューを開いている（開こうとしている）か。
    pub fn placing(&self) -> bool {
        self.place.is_some()
    }

    /// 配置のメニューを開く。開いているか開こうとしていれば何もしない。外を押して閉じていれば、また、開く要求が
    /// 捨てられていれば（開けるパネル数の上限。要求ごと `opened` が解放される）開き直す。開いたか返す。
    fn open_place(&mut self, cx: &mut App) -> bool {
        let ctl = cx.default_global::<PanelControl>();
        let closed = |id: PanelId| ctl.panels.get(&id).is_some_and(|p| p.status.closed);
        if self.place.as_ref().is_some_and(|p| match p.get() {
            Some(id) => !closed(id),
            None => Rc::strong_count(p) > 1,
        }) {
            return false;
        }
        // 大きさはフレームループが書き込む。まだ無ければ、開いたときの大きさ（バーの 1m 先での密度）。
        let size = ctl
            .panels
            .get(&self.panel)
            .map(|p| p.size)
            .filter(|s| s.x > 0.0)
            .unwrap_or(
                Vec2::new(MENU_WIDTH, popover_height(3)) * (NAV_BAR_M / NAV_BAR_PX.0 as f32),
            );
        let opened = Rc::new(Cell::new(None));
        let spec = place_spec(
            self.owner,
            self.panel,
            size,
            self.dockable,
            opened.clone(),
            cx,
        );
        cx.default_global::<PanelControl>().spawns.push(spec);
        self.place = Some(opened);
        true
    }

    /// このメニューを指していなければ、配置のメニューを閉じる（「配置…」から外へ外れたとき）。子のポップオーバーの
    /// 配置のメニューを指している間は、このメニューも指している扱い（`Overlay::pointed`）。
    fn follow_pointer(&mut self, cx: &mut Context<Self>) {
        // 行数に合わせた大きさで開いているので、アタッチ状態が変わったら閉じる（開き直せば合う）。ピン留め中か
        // 入力をブロック中に呼び出しを終えたら、バーと同じく操作させないので閉じる。
        let held = cx
            .global::<PanelControl>()
            .panels
            .get(&self.owner)
            .is_some_and(|p| p.pinned || p.blocked);
        if attached_to_dock(self.owner, cx) != self.docked
            || (held && !cx.global::<PanelControl>().summoned)
        {
            if !std::mem::replace(&mut self.closing, true) {
                command(self.panel, PanelCommand::Close, cx);
            }
            return;
        }
        let pointed = cx
            .global::<PanelControl>()
            .panels
            .get(&self.panel)
            .is_some_and(|p| p.status.pointed);
        // 開き終えるまでは待つ（指していないことを確認する前に閉じない）。
        let opened = self.place.as_ref().is_some_and(|p| p.get().is_some());
        if opened && !pointed && self.close_place(cx) {
            cx.notify();
        }
    }

    /// 配置のメニューを閉じる。閉じたか返す。
    fn close_place(&mut self, cx: &mut App) -> bool {
        let Some(place) = self.place.take() else {
            return false;
        };
        if let Some(id) = place.get() {
            command(id, PanelCommand::Close, cx);
        }
        true
    }
}

impl Render for NavMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, owner) = (self.panel, self.owner);
        let state = cx
            .default_global::<PanelControl>()
            .panels
            .entry(owner)
            .or_default();
        let (pinned, blocked) = (state.pinned, state.blocked);
        // 開いた時点でダッシュボードにアタッチされていれば、ピン留めも入力のブロックも使えない（行は「配置…」だけ）。
        let docked = self.docked;
        let toggle = |id, glyph, key, on: bool, flag: fn(&mut PanelState) -> &mut bool| {
            components::menu_item(&theme, id, glyph, i18n::t(cx, key))
                .children(on.then(|| design::icon(&icons::CHECK).size(px(font_size::MD))))
                .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| {
                    if this.close_place(cx) {
                        cx.notify();
                    }
                }))
                .on_click(move |_, _, cx| {
                    *flag(
                        cx.default_global::<PanelControl>()
                            .panels
                            .entry(owner)
                            .or_default(),
                    ) = !on;
                    command(panel, PanelCommand::Close, cx);
                })
        };
        let pin = toggle("nav-pin", &icons::PUSH_PIN, "panel.menu.pin", pinned, |s| {
            &mut s.pinned
        });
        let block = toggle(
            "nav-block",
            &icons::PROHIBIT,
            "panel.menu.block_input",
            blocked,
            |s| &mut s.blocked,
        );
        let place = components::list_item(
            &theme,
            "nav-place",
            &icons::ARROWS_OUT_CARDINAL,
            i18n::t(cx, "panel.menu.place"),
        )
        .selected(self.place.is_some())
        // 指したことは `on_mouse_move` で受ける（`on_hover` はボタンがツールチップに使う）。押しても開く。
        .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| {
            if this.open_place(cx) {
                cx.notify();
            }
        }))
        .on_click(cx.listener(|this, _, _, cx| {
            if this.open_place(cx) {
                cx.notify();
            }
        }));
        components::card_panel(&theme)
            .rounded(px(components::MENU_RADIUS))
            .child(components::menu(
                &theme,
                (!docked)
                    .then_some([pin, block])
                    .into_iter()
                    .flatten()
                    .chain([place]),
            ))
    }
}

/// 「配置…」のメニュー。左手・右手への装着（装着中の手にマーク）、手からの取り外し（その場に残す）、ドック着脱を操作する。
/// 項目選択で自動的に閉じる。
struct PlaceMenu {
    /// 選んだら閉じるパネル（親の「…」メニュー。閉じると子のこのメニューも閉じる）。
    panel: PanelId,
    owner: PanelId,
    /// ポップオーバーを開いた時点で装着していた手。
    hand: Option<Hand>,
    /// ポップオーバーを開いた時点の [`dock_state`]（着脱行を表示しない場合は `None`）。
    docked: Option<bool>,
}

impl Render for PlaceMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, owner) = (self.panel, self.owner);
        let item = |id, hand, key| {
            let on = self.hand == Some(hand);
            components::menu_item(&theme, id, &icons::HAND, i18n::t(cx, key))
                .children(on.then(|| design::icon(&icons::CHECK).size(px(font_size::MD))))
                .on_click(move |_, _, cx| {
                    if !on {
                        attach(owner, hand, cx);
                    }
                    command(panel, PanelCommand::Close, cx);
                })
        };
        let left = item("hand-left", Hand::Left, "panel.hand.left");
        let right = item("hand-right", Hand::Right, "panel.hand.right");
        let detach = self.hand.map(|_| {
            components::menu_item(
                &theme,
                "hand-detach",
                &icons::LINK_BREAK,
                i18n::t(cx, "panel.hand.detach"),
            )
            .on_click(move |_, _, cx| {
                command(owner, PanelCommand::Detach, cx);
                command(panel, PanelCommand::Close, cx);
            })
        });
        let docking = self.docked.map(|inside| {
            let (id, glyph, key) = if inside {
                ("nav-undock", &icons::ARROW_SQUARE_OUT, "panel.dock.undock")
            } else {
                ("nav-dock", &icons::CARET_LINE_DOWN, "panel.dock.dock")
            };
            components::menu_item(&theme, id, glyph, i18n::t(cx, key)).on_click(move |_, _, cx| {
                if inside {
                    undock(owner, cx);
                    dock_sound(owner, false, cx);
                } else {
                    // 装着音は、どこから呼び戻しても同じく鳴るよう、オーバーレイが通知する（[`Shell::dock_snapped`]）。
                    dock(owner, cx);
                }
                command(panel, PanelCommand::Close, cx);
            })
        });
        components::card_panel(&theme)
            .rounded(px(components::MENU_RADIUS))
            .child(components::menu(
                &theme,
                [left, right].into_iter().chain(detach).chain(docking),
            ))
    }
}

#[cfg(test)]
mod tests;
