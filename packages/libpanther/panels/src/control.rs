//! ビューとフレームループ間の受け渡し口（[`PanelControl`]）および、ビューから利用する操作（パネルへの要求・全体設定・ドック）。

use super::*;

/// パネル単位の操作要求キューと状態。
#[derive(Debug, Default)]
pub struct PanelState {
    pub commands: Vec<PanelCommand>,
    pub status: PanelStatus,
    /// 表示中は毎フレーム再描画する。連続アニメーションを行うビューが設定する。
    pub live: bool,
    /// 次フレームで 1 回再描画する。タイマー等で自発的に更新するビューが設定し、フレームループが消費する。
    /// フレームループは、描く理由（入力・状態や設定や共有の状態の変化・ビューの `cx.notify()`・部品の動き）があるときだけ
    /// 描く。時間の経過では描かないので、時計のように時間で変わる表示は、ビューが自分で頼む。
    pub redraw: bool,
    /// このパネルをレーザーで指している手の一覧。フレームループが [`sync_panel`] で毎フレーム更新する（変更時の再描画は不要）。
    /// コントローラ入力のフィルタ条件として使用（[`PanelControl::controllers`] の絞り込み）。
    pub pointing: Vec<Hand>,
    /// 取り付け先から見た相対姿勢（取り付け時のみ有効、掴んで離すと更新）と VR 上の大きさ（m、UI スケール除算済み）。
    /// フレームループが [`sync_panel`] で毎フレーム更新する（変更時の再描画は不要）。配置を記憶する画面が使用する。
    pub offset: Option<Pose>,
    pub size: Vec2,
    /// 確定した重なり順と奥行き。毎フレーム更新する（変更時の再描画は不要。表示する検証画面は `live` にする）。
    pub layer: PanelLayer,
    /// ナビゲーションバーの「…」で切り替える、利用者の指定。`pinned` は位置と大きさを変えさせない（掴む・角で大きさを
    /// 変える操作を止め、中身の操作はできる）。`blocked` は中身の操作も止める（レーザーが素通りする）。バーが反映する。
    pub pinned: bool,
    pub blocked: bool,
    /// 描き始めた絵の数と、読み戻して受け取った（大きさの合う）絵のうち最も新しいものが何枚目に描き始めた絵か（フレーム
    /// ループが数える。絵が変わらず送出を省いた絵も数える。読み戻しに失敗した絵は数えない）。`received` が描き始める前の
    /// `drawn` を超えれば、その後に描いた絵が届いている。描画の完了を待つテストが読む。
    pub drawn: u64,
    pub received: u64,
    /// 最後の再描画時点の全体設定（[`PanelControl::settings`] と、アプリの設定の版 `app_revision`、フレームループが書く
    /// 共有の状態の版 `data_revision`）。変更があれば再描画する。
    seen: (Settings, u64, u64),
    /// アプリの指定（[`Shell::dims`]）で暗くしている（カーネルに送った [`PanelCommand::Dim`]）。
    dimmed: bool,
    /// アプリの指定（[`Shell::keeps_awake`]）で、消さずに表示している（[`PanelCommand::StayAwake`]）。
    awake: bool,
}

/// パネルの確定した重なり（`kernel::Panel` の `draw_order`・`lifted`）。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PanelLayer {
    pub order: u32,
    pub lifted: f32,
}

/// ビューとフレームループ間の受け渡し口（GPUI グローバル）。ビューが `commands` にキューイングした操作を、
/// フレームループが [`sync_panel`] でオーバーレイに反映し `status` を書き戻す。
/// ビューの型に依存しないため、本番・testkit 共通で利用する。
#[derive(Default)]
pub struct PanelControl {
    pub panels: HashMap<PanelId, PanelState>,
    /// カーネルが解釈する全体設定（ポインタ、UI スケールなど）。フレームループが [`sync_settings`] で更新する。
    pub settings: Settings,
    /// アプリの設定が変わるたびに増える値（[`Shell::sync_settings`]）。
    app_revision: u64,
    /// フレームループが書く共有の状態のうち、ビューが監視せずに読むもの（再生中のメディアの表示・通知の一覧・画面の写し取りの
    /// 可否・OS のキーボード）が変わるたびに増える値。変わったら全パネルをすぐ描き直す（アイドルの推測再描画に頼らない）。
    data_revision: u64,
    /// ビューがキューイングする全体設定の変更要求（パネル非依存）。フレームループが [`sync_settings`] で反映する。
    pub setting_changes: Vec<Setting>,
    /// ビューがキューイングするシステムへの要求（メディア・OS の通知の操作。パネル非依存）。フレームループが
    /// [`sync_settings`] でカーネルへ渡す（[`Kernel::request`]）。
    pub requests: Vec<Request>,
    /// OS のフォアグラウンドアプリのキーボード状態（仮想キーボードが参照する）。
    /// `os_keyboard_wanted` が設定された後、フレームループが [`sync_settings`] でカーネルから転写する。
    pub os_keyboard: kernel::subsystems::os::keyboard::Settings,
    pub os_keyboard_wanted: bool,
    /// 両手のグリップで枠を出す（QR コードリーダーが読んでいる間。画面が書く）と、放して写し取った結果（フレーム
    /// ループが書き、QR コードリーダーが読んで空にする）、このランタイムで写し取れるか（フレームループが書く）。
    pub frame_gesture: bool,
    /// 今出している枠の大きさ（m。出していなければ `None`。フレームループが書き、音に使う）。
    pub framing: Option<kernel::Vec2>,
    pub capture_pending: bool,
    pub captures: Vec<kernel::Capture>,
    pub capture_available: bool,
    pub spawns: Vec<PanelSpec>,
    /// プロファイリングの有効・無効。ビューが切り替え、フレームループが計測とプロファイラパネルの開閉を同期する。
    /// パネルの閉じるボタンからも無効化される。
    pub profiling: bool,
    /// 手ごとのタッチ長押し進捗（0〜1、[`PointerBridge::hold_progress`]）。ポインタのリング表示に使用する。
    pub hold: HashMap<Hand, f32>,
    /// 長押しを待たずに押下する要素を指している手。入力の配送（[`dispatch_input`]）が書き、[`sync_press`] が読む。
    pub immediate: std::collections::HashSet<(PanelId, Hand)>,
    /// 手ごとの、ゲームへドラッグしている文字（[`Kernel::forwarding`]）。ドラッグの表示のパネルが描画する。
    pub forwarding: HashMap<Hand, kernel::Forwarding>,
    /// 運んだ中身をゲームへ送った配信パネル。フレームループが [`sync_panel`] で書き込み、[`Shell::game_dropped`] へ渡して空にする。
    pub game_drops: Vec<PanelId>,
    /// 手ごとのツールチップ文字列（ポイント先の要素が [`requests::tooltip::Tooltips`] に設定した内容）と、
    /// カーソルに対する表示位置（上下）。フレームループが [`sync_tooltips`] で書き込み、ツールチップパネルが描画する。
    pub tooltip: HashMap<Hand, gpui::SharedString>,
    pub anchor: HashMap<Hand, Anchor>,
    /// スケルタル入力が取得できている手と HMD の姿勢。フレームループが [`sync_panel`] で毎フレーム更新する。
    /// パネル固有の状態ではないため、変更時に再描画は行わない（必要なビューは `PanelState::live` で毎フレーム描画する）。
    pub hands: Vec<kernel::vr::HandSkeleton>,
    pub hmd: kernel::Pose,
    /// 手ごとの入力状態（判定の確認用）。`hands` と同様に毎フレーム更新する。
    pub controllers: Vec<kernel::ControllerState>,
    /// バッテリー残量を報告しているデバイス。`hands` と同様に毎フレーム更新する（変更時の再描画は不要）。
    pub batteries: Vec<kernel::vr::Battery>,
    /// 再生中のメディア（[`kernel::Kernel::now_playing`]）。`hands` と同様に毎フレーム更新する。
    pub media: Option<std::sync::Arc<kernel::subsystems::media::NowPlaying>>,
    /// 起動後に受信した OS 通知（[`kernel::Kernel::notifications`]、受信順）。`hands` と同様に毎フレーム更新する。
    pub notifications:
        std::sync::Arc<[std::sync::Arc<kernel::subsystems::notifications::Notification>]>,
    /// 両目の視野範囲（[`kernel::Kernel::fov`]）。HUD は `Fov::safe` の内側に配置する。`hands` と同様に毎フレーム更新する。
    pub fov: Option<kernel::Fov>,
    /// アプリの終了要求。フレームループがアプリを終了する（テストハーネスも同様）。
    pub quit: bool,
    /// 開いているパネル数（閉じたものを除く）と同時オープン上限（[`MAX_PANELS`] とランタイム上限の小さい方）。
    /// フレームループが毎フレーム更新する。
    pub open: usize,
    pub limit: usize,
    /// 持ち主パネルからナビゲーションバーへの対応。バーの起動時に登録する（持ち主の状態変化でバーを再描画するため）。
    pub nav_bars: HashMap<PanelId, PanelId>,
    /// ドック: 持ち主パネルと、上端に立てる角度（[`kernel::Parent::slot`]）。[`dock`] で使用する。
    pub dock: Option<(PanelId, f32)>,
    /// 現在ドックに装着されている画面（[`docked`] / [`docked_panel`] で有効性を検証してから参照する）。
    docked: Option<PanelId>,
}

/// ドック（[`PanelControl::dock`]）が有効（閉じられても隠されてもいない）であれば、その持ち主と角度を返す。
pub fn dock_slot(cx: &App) -> Option<(PanelId, f32)> {
    let ctl = cx.try_global::<PanelControl>()?;
    ctl.dock.filter(|(owner, _)| {
        !ctl.panels
            .get(owner)
            .is_some_and(|p| p.status.closed || p.status.hidden)
    })
}

/// 現在ドックに装着されている画面。
pub fn docked(cx: &App) -> Option<PanelId> {
    let (owner, _) = dock_slot(cx)?;
    let ctl = cx.global::<PanelControl>();
    ctl.docked.filter(|id| {
        ctl.panels
            .get(id)
            .is_none_or(|p| !p.status.closed && p.status.parent.is_none_or(|p| p == owner))
    })
}

/// 現在ドックに装着されている画面（表示用）。持ち主が隠れていても、閉じていない装着中の画面を返す。
/// ドッキング操作の可否は [`docked`]（隠れた持ち主では無効）が担い、こちらは選択中の表示だけに使う。
/// 隠している間も選択中であることには変わりがないため、非表示アニメーションの最中や、
/// 出し直しの最中に選択表示が外れない。
pub fn docked_panel(cx: &App) -> Option<PanelId> {
    let ctl = cx.try_global::<PanelControl>()?;
    let (owner, _) = ctl
        .dock
        .filter(|(owner, _)| !ctl.panels.get(owner).is_some_and(|p| p.status.closed))?;
    ctl.docked.filter(|id| {
        ctl.panels
            .get(id)
            .is_none_or(|p| !p.status.closed && p.status.parent.is_none_or(|p| p == owner))
    })
}

/// `panel` をドックに装着する（持ち主に追従し、掴むと持ち主ごと移動する）。既存の装着画面は閉じる。
/// ドックが利用不可の場合は何もしない。
pub fn dock(panel: PanelId, cx: &mut App) {
    let Some((owner, tilt)) = dock_slot(cx) else {
        return;
    };
    if let Some(previous) = docked(cx).filter(|&p| p != panel) {
        command(previous, PanelCommand::Close, cx);
    }
    cx.default_global::<PanelControl>().docked = Some(panel);
    let parent = kernel::Parent {
        panel: owner,
        carry: true,
        docked: true,
        slot: Some(tilt),
        ..Default::default()
    };
    command(panel, PanelCommand::Parent(Some(parent)), cx);
}

/// `panel` をドックから取り外して独立させる（その場に残り、持ち主が閉じても存続する）。
pub fn undock(panel: PanelId, cx: &mut App) {
    let ctl = cx.default_global::<PanelControl>();
    if ctl.docked == Some(panel) {
        ctl.docked = None;
    }
    command(panel, PanelCommand::Parent(None), cx);
}

/// `owner` の上端をドックとして登録する（`tilt` 分の角度で起こして立てる。[`dock`] で使用）。
/// ドック対応画面（[`PanelSpec::dockable`]）は掴んで引き抜き、近づけて離すと装着される（オーバーレイ層のマグネット）。
pub fn offer_dock(owner: PanelId, tilt: f32, cx: &mut App) {
    cx.default_global::<PanelControl>().dock = Some((owner, tilt));
    command(owner, PanelCommand::DockSlot(Some(tilt)), cx);
}

/// ドックの着脱変更（[`Kernel::take_dock_changes`]）を装着記録に反映し、ドック持ち主の
/// ボタン強調状態と該当画面のナビゲーションバー（取り外し・復帰ボタン）を再描画させる。
/// 画面がドックに吸い付いた・抜けたとき（[`Kernel::take_dock_snaps`]）は、アプリに知らせる（[`Shell::dock_snapped`]）。
fn sync_docking<B: VrBackend>(kernel: &mut Kernel<B>, cx: &mut App) {
    for (panel, docked) in kernel.take_dock_snaps() {
        shell(cx).dock_snapped(panel, docked, cx);
    }
    let changes = kernel.take_dock_changes();
    for &(panel, docked) in &changes {
        let ctl = cx.default_global::<PanelControl>();
        if docked {
            ctl.docked = Some(panel);
        } else if ctl.docked == Some(panel) {
            ctl.docked = None;
        }
        let owner = ctl.dock.map(|(o, _)| o);
        let bar = ctl.nav_bars.get(&panel).copied();
        for p in owner.into_iter().chain(bar) {
            redraw(p, cx);
        }
    }
    if !changes.is_empty() {
        cx.refresh_windows();
    }
}

impl gpui::Global for PanelControl {}

/// 割り当て前の ID に届いた要求が、新しいパネルに渡らないようにする。
pub fn prepare_panel(panel: PanelId, cx: &mut App) {
    cx.default_global::<PanelControl>().panels.remove(&panel);
}

/// `panel` への操作をキューイングする（フレームループが次の [`sync_panel`] でカーネルに反映する）。
/// まだ割り当てられていない ID に送られた要求は、その ID のパネルが起動するときに破棄する。
pub fn command(panel: PanelId, command: PanelCommand, cx: &mut App) {
    commands(panel, [command], cx);
}

/// [`command`] の複数版。キューイングされた順に反映する。
pub fn commands(panel: PanelId, commands: impl IntoIterator<Item = PanelCommand>, cx: &mut App) {
    let state = cx.default_global::<PanelControl>().panels.entry(panel);
    state.or_default().commands.extend(commands);
}

/// `panel` の次フレームでの 1 回再描画を要求する（[`PanelState::redraw`]）。
pub fn redraw(panel: PanelId, cx: &mut App) {
    let state = cx.default_global::<PanelControl>().panels.entry(panel);
    state.or_default().redraw = true;
}

/// 自発的に更新したビュー（タイマー・非同期処理の結果）からの `cx.notify()`。
/// フレームループはビューの notify を検知できないため、[`redraw`] も併せて要求する。
pub fn notify<V: 'static>(panel: PanelId, cx: &mut Context<V>) {
    cx.notify();
    redraw(panel, cx);
}

/// 全体設定の変更をキューイングする（フレームループが次の [`sync_settings`] で反映する）。
pub fn set(setting: Setting, cx: &mut App) {
    let control = cx.default_global::<PanelControl>();
    control.setting_changes.push(setting);
}

/// システムへの要求をキューイングする（フレームループが次の [`sync_settings`] でカーネルへ渡す）。
pub fn request(request: Request, cx: &mut App) {
    cx.default_global::<PanelControl>().requests.push(request);
}

/// 現在の全体設定（フレームループが書き戻した値、未設定時は既定値）。
pub fn settings(cx: &App) -> Settings {
    let control = cx.try_global::<PanelControl>();
    control.map(|c| c.settings).unwrap_or_default()
}

/// ビューがキューイングした操作要求を `panel` に反映し、状態を書き戻す。変更があればウィンドウを再描画する（`true` を返す）。
/// 全体設定（[`sync_settings`]）とドック着脱（[`sync_docking`]）も内部で反映するため、呼び出し側はパネルごとにこの関数のみ
/// 呼べばよい。入力配送後・描画前に毎フレーム呼び出す。
pub fn sync_panel<B: VrBackend>(kernel: &mut Kernel<B>, panel: PanelId, cx: &mut App) -> bool {
    sync_settings(kernel, cx);
    sync_docking(kernel, cx);
    // 拡張が動いているかの確認は、配信の中身を運んでいる間だけ行う（確認は別スレッドで、D-Bus を待つ）。
    let forwarding = kernel.forward_active();
    let blocked = forwarding && shell(cx).game_blocked(cx);
    kernel.set_game_blocked(blocked);
    // 初めての確認が終わるまでは、離した操作を保持する（確認を始めるのは `game_blocked` なので、その後に問う）。
    let checking = forwarding && shell(cx).game_checking(cx);
    kernel.set_game_checking(checking);
    let ctl = cx.default_global::<PanelControl>();
    ctl.hands = kernel.hands().to_vec();
    ctl.hmd = kernel.hmd();
    ctl.controllers = kernel.controllers().to_vec();
    ctl.batteries = kernel.batteries().to_vec();
    let media = kernel.now_playing();
    let notifications = kernel.notifications();
    if !same_media(&ctl.media, &media) || *ctl.notifications != *notifications {
        ctl.data_revision += 1;
    }
    ctl.media = media;
    ctl.notifications = notifications;
    ctl.fov = kernel.fov();
    ctl.game_drops.extend(kernel.take_game_drops());
    let seen = (ctl.settings, ctl.app_revision, ctl.data_revision);
    // ドラッグの表示のパネルは、手の文字が変わったら描き直す。
    let mut carried = false;
    if let Some((hand, kernel::Pointer::Drag)) = kernel.panel(panel).pointer {
        let now = kernel.forwarding(hand);
        // 絵の画素全体を毎回比べない（同じ Arc なら同じ内容として扱う）。
        carried = match (ctl.forwarding.get(&hand), &now) {
            (Some(a), Some(b)) => {
                !(a.target == b.target
                    && a.text == b.text
                    && match (&a.image, &b.image) {
                        (None, None) => true,
                        (Some(x), Some(y)) => std::sync::Arc::ptr_eq(x, y) || x == y,
                        _ => false,
                    })
            }
            (a, b) => a.is_some() != b.is_some(),
        };
        match now {
            Some(forwarding) => ctl.forwarding.insert(hand, forwarding),
            None => ctl.forwarding.remove(&hand),
        };
    }
    let shell = shell(cx);
    // レーザーなどの表示専用のパネルは暗くしない。
    let dim = shell.dims(panel, cx) && kernel.panel(panel).pointer.is_none();
    let awake = shell.keeps_awake(panel, cx) && kernel.panel(panel).nav_bar_of.is_some();
    let ctl = cx.default_global::<PanelControl>();
    let ctl = ctl.panels.entry(panel).or_default();
    if ctl.dimmed != dim {
        ctl.dimmed = dim;
        ctl.commands.push(PanelCommand::Dim(dim));
    }
    if ctl.awake != awake {
        ctl.awake = awake;
        ctl.commands.push(PanelCommand::StayAwake(awake));
    }
    ctl.pointing = kernel.pointing_hands(panel);
    for c in ctl.commands.drain(..) {
        kernel.apply(panel, c);
    }
    let p = kernel.panel(panel);
    ctl.offset = p.attached.as_ref().map(|(_, offset)| *offset);
    ctl.size = p.size / kernel.ui_scale();
    ctl.layer = PanelLayer {
        order: p.draw_order(),
        lifted: p.lifted(),
    };
    let status = kernel.status(panel);
    if ctl.status == status && ctl.seen == seen && !carried {
        return false;
    }
    let before = std::mem::replace(&mut ctl.status, status);
    let shared = ctl.seen != seen || carried || shared_change(&before, &ctl.status);
    ctl.seen = seen;
    let after = ctl.status.clone();
    shell.panel_changed(panel, &before, &after, cx);
    // パネル固有の状態だけが変わったときは、このパネルを描き直すだけでよい（`true` を返すと呼び出し側が描く）。全ウィンドウを
    // refresh すると、どのパネルでも GPUI がキャッシュしたビューまで組み直す（キーのホバー音の再生と停止のたびに、
    // キーボードの刻印をすべて組み直していた）。
    if shared {
        cx.refresh_windows();
    }
    true
}

/// 再生中のメディアの表示が同じか。再生位置（`position`・`at`）は比べない（再生中の画面が毎秒自分で見る）。
fn same_media(
    a: &Option<std::sync::Arc<kernel::subsystems::media::NowPlaying>>,
    b: &Option<std::sync::Arc<kernel::subsystems::media::NowPlaying>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            std::sync::Arc::ptr_eq(a, b)
                || (a.title == b.title
                    && a.artist == b.artist
                    && a.album == b.album
                    && a.playing == b.playing
                    && a.duration == b.duration
                    && a.app == b.app
                    && a.art == b.art
                    && a.backdrop == b.backdrop
                    && a.light == b.light
                    && a.controls == b.controls
                    && a.sessions == b.sessions)
        }
        _ => false,
    }
}

/// `before` から `after` への変化に、他のパネルにも表示されうる状態が含まれるか。描画解像度・レーザーが指しているか・
/// ドックの一行・角の線・スピーカーはそのパネル固有の状態で、他のパネルは描き直さなくてよい。
pub(crate) fn shared_change(before: &PanelStatus, after: &PanelStatus) -> bool {
    PanelStatus {
        lod: after.lod,
        pointed: after.pointed,
        dock_hint: after.dock_hint,
        corner_held: after.corner_held,
        audio: after.audio,
        ..before.clone()
    } != *after
}

/// ビューがキューイングした全体設定の変更とシステムへの要求をカーネルに反映し、現在の設定を書き戻す。アプリの設定も
/// ここで反映する（[`Shell::sync_settings`]）。どちらかに変更があれば `true`。
pub fn sync_settings<B: VrBackend>(kernel: &mut Kernel<B>, cx: &mut App) -> bool {
    let ctl = cx.default_global::<PanelControl>();
    for s in ctl.setting_changes.drain(..) {
        kernel.set(s);
    }
    for r in ctl.requests.drain(..) {
        kernel.request(r);
    }
    if ctl.os_keyboard_wanted {
        let os_keyboard = kernel.os_keyboard();
        ctl.data_revision += u64::from(ctl.os_keyboard != os_keyboard);
        ctl.os_keyboard = os_keyboard;
    }
    kernel.set_frame_gesture(ctl.frame_gesture);
    ctl.framing = kernel.framing().map(|f| f.size);
    ctl.capture_pending = kernel.capture_pending();
    ctl.captures.extend(kernel.take_captures());
    let capture_available = kernel.capture_available();
    ctl.data_revision += u64::from(ctl.capture_available != capture_available);
    ctl.capture_available = capture_available;
    let settings = kernel.settings();
    let changed = ctl.settings != settings;
    ctl.settings = settings;
    let app_changed = shell(cx).sync_settings(kernel.app_config(), kernel.config_store(), cx);
    if app_changed {
        cx.default_global::<PanelControl>().app_revision += 1;
    }
    kernel.set_style(shell(cx).style());
    kernel.set_reduced_motion(shell(cx).reduced_motion(cx));
    changed || app_changed
}

#[cfg(test)]
mod tests;
