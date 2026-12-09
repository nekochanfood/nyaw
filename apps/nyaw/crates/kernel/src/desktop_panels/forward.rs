//! 配信で押したまま、取得元の面の外へ運ぶドラッグ（[`Kernel::forwarding`]）。
//!
//! 別の配信の面を指している間は、その取得元の座標へ操作を送る。離せば、アプリと OS のドラッグ＆ドロップがそのまま
//! 行われる。何も無い所で離すと、実行中のゲームへ送る。選択した文字は、取得元の操作を取り消して
//! 入力する。ファイルや画像などの項目は、ドラッグしたままゲームのウィンドウへ運んで離す。取得元のドラッグは離すまで
//! 保つので、行き先は離した所で決まる。
//!
//! アプリはドラッグ中には問い合わせに応答しないことがあるので、選択は押した時点で読んでおく。Linux では、項目かは
//! 押した時点では分からないので、面の外へ運んでいる間に、アプリのドラッグの中身で確かめる。

use super::*;
use desktop::{Icon, Selection, SourceKind};
use std::sync::mpsc::{Receiver, TryRecvError};

/// 面の外へ出たとみなす、面の端からの距離（m）。端の近くまで選択する操作では始めない。
const MARGIN: f32 = 0.04;
/// 選択の読み取り中でもドラッグの中身を確認し始めるまでの時間。選択の受信は続ける。
const READ_WAIT: Duration = Duration::from_secs(1);
/// 面の外で離してから、選択とゲームの照会を待つ上限。
const GAME_WAIT: Duration = Duration::from_secs(5);
/// 運んでいるものの表示の（幅, 距離）と、表示をやめた時刻。
pub(crate) type CarryHold = Option<(Carry, Option<Instant>)>;
/// 表示をやめてから幅を保つ時間（ms）。表示のフェードアウト（`Motion::Exit`）より長くする。
const FADE_OUT_MS: u64 = 400;
/// 指先に出す表示の、頭から 1m 先での幅（m）。頭からの距離に比例して大きくする（ナビゲーションバーと同じ）。
const CARD_WIDTH: f32 = 0.375;
/// 表示を描くパネルの画素数（`Pointer::Drag` のパネル）。選択部分の絵は、取得元の面と同じ縮尺で出す。
const CARD_PX: f32 = 400.0;

/// 指先で運んでいるもの（[`Kernel::forwarding`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct Forwarding {
    pub text: Option<Arc<str>>,
    /// 選択部分の見た目。
    pub image: Option<Arc<Icon>>,
    pub target: DropTarget,
}

/// 今離すとどうなるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// ウィンドウの操作がそのまま続く（別の配信へのドロップを含む）。選択部分の複製だけを出す。
    Window,
    /// ゲームへ送る。
    Game,
    /// ゲームへ送るのを取り消す（取得元の面の中）。
    Cancel,
}

pub(crate) struct Forward {
    hand: Hand,
    /// 押した点と、今指している点（取得元の画素。面の外も含む）。
    origin: Vec2,
    pos: Vec2,
    /// ゲームへ送る可能性があるため、取得元に届けていない面外への移動。
    held_move: Option<Vec2>,
    /// 指している別の配信と、その位置（面の幅・高さは 1。面の外のポップアップも含む）。
    over: Option<(PanelId, Vec2)>,
    /// 取得元のポップアップなど、親の面の外でも取得元を指している。
    on_source: bool,
    /// 面の外へ出たか、別の配信を指した（ここから、運んでいるものを表示する）。
    crossed: bool,
    /// 離した時刻と送り先。照会中は送り先がまだ無い。
    released: Option<(Instant, Option<u32>)>,
    lookup: GameQuery,
    state: State,
}

enum State {
    /// 押した所の選択を読んでいる。`game` は押したときのゲームの有無（照会中は `None`）。
    Reading {
        selection: Receiver<Selection>,
        since: Instant,
        game: Option<bool>,
    },
    Read(Carried),
}

#[derive(Default)]
struct Carried {
    text: Option<Arc<str>>,
    image: Option<Arc<Icon>>,
    /// 運んでいるのは文字の選択ではなく、ファイルや画像などの項目。
    item: bool,
    /// 押したときのゲームの有無（照会中は `None`。確定するまで `false` にしない）。
    game: Option<bool>,
    /// 読み取り上限を超えた選択の残り。届いたら取り込む（Windows の読み取りはアプリの応答待ちで上限を超えうる）。
    late: Option<Receiver<Selection>>,
}

impl Carried {
    /// ゲームへ送れる中身があるか。行き先は離したときに決める。
    fn sends(&self) -> bool {
        self.item || self.text.is_some()
    }

    fn may_send(&self) -> bool {
        self.sends() || self.late.is_some()
    }
}

/// 配信パネルの取得元種別（画面かウィンドウか）。
fn source_kind(panel: &DesktopPanel) -> Option<SourceKind> {
    panel.source.as_ref().map(|s| s.kind)
}

/// ドラッグを始めたアプリの絵と、運んでいる中身がファイルかを取り込む。
fn observe(carried: &mut Carried, stream: &Stream) {
    if carried.image.is_none() {
        carried.image = stream.drag_image().map(Arc::new);
    }
    // ファイルのドラッグなら、残っていた選択の文字は送らない。
    if !carried.item && stream.dragging_item() {
        carried.item = true;
        carried.text = None;
    }
}

impl Forward {
    fn release_expired(&self) -> bool {
        self.released
            .is_some_and(|(at, _)| at.elapsed() >= GAME_WAIT)
    }

    fn cancel_release(&self, stream: &Stream, contact: &mut Option<Vec2>, size: Vec2) {
        if let Some(at) = contact.take() {
            check(stream.touch(touch(self.hand, TouchPhase::Cancel, at / size)));
        }
    }

    /// 面の外への移動を取得元へ送らずに保つ。ゲームの照会が未確定の間も保ち、確定後に送れるようにする。
    fn holds(&self) -> bool {
        self.crossed
            && match &self.state {
                State::Reading { game, .. } => *game != Some(false),
                State::Read(carried) => carried.game != Some(false) && carried.may_send(),
            }
    }

    pub(super) fn carrying(&self) -> bool {
        self.crossed
            && matches!(
                &self.state,
                State::Read(c) if c.text.is_some() || c.image.is_some() || c.item
            )
    }
}

/// `pos` が、`size` 画素の面から `margin` 画素より外にある。
fn outside(pos: Vec2, size: Vec2, margin: f32) -> bool {
    pos.cmplt(Vec2::splat(-margin)).any() || pos.cmpgt(size + Vec2::splat(margin)).any()
}

/// 面の上の位置 `at`（0〜1。外は端にする）の接点。
fn touch(hand: Hand, phase: TouchPhase, at: Vec2) -> Touch {
    touch_at(hand, phase, at.clamp(Vec2::ZERO, Vec2::ONE))
}

fn touch_at(hand: Hand, phase: TouchPhase, at: Vec2) -> Touch {
    Touch {
        id: index(hand) as u32,
        phase,
        x: at.x,
        y: at.y,
    }
}

/// 実行中のゲームの候補の確定結果。`Pending` は照会が終わっていないため、まだ決められない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickedGame {
    One(u32),
    None,
    Pending,
    /// 送り先を特定できないが、離したら案内を出す（GNOME で拡張が動いていない。[`Kernel::set_game_blocked`]）。
    /// 特定を待たず、ゲームがあるものとして扱う。
    Blocked,
}

impl PickedGame {
    /// ゲームの有無だけにする（照会中は `None`）。
    fn flag(self) -> Option<bool> {
        match self {
            PickedGame::One(_) | PickedGame::Blocked => Some(true),
            PickedGame::None => Some(false),
            PickedGame::Pending => None,
        }
    }
}

#[derive(Default)]
struct GameQuery {
    windows: Option<desktop::WindowQuery>,
    primary: Option<PrimaryCheck>,
    confirmed: Option<u32>,
    /// ウィンドウの照会が終わり、主アプリを二度目に確かめているか。
    primary_rechecked: bool,
}

impl GameQuery {
    fn poll(
        &mut self,
        candidates: Option<Vec<u32>>,
        check_primary: impl FnOnce() -> Option<Receiver<Option<Vec<u32>>>>,
        windows: impl FnOnce(&mut Option<desktop::WindowQuery>, &[u32]) -> Option<Option<u32>>,
    ) -> PickedGame {
        if let Some(primary) = &self.primary {
            match primary.poll(candidates.as_deref()) {
                PickedGame::One(pid) => {
                    if self.primary_rechecked {
                        return PickedGame::One(pid);
                    }
                    self.confirmed = Some(pid);
                    self.primary = None;
                    self.windows = None;
                }
                other => return other,
            }
        }
        let picked = pick_game(candidates.as_deref(), |pids| {
            windows(&mut self.windows, pids)
        });
        if let Some(pid) = self.confirmed {
            return match picked {
                PickedGame::One(current) if current != pid => PickedGame::None,
                PickedGame::One(current) => {
                    if self.primary_rechecked {
                        return PickedGame::One(current);
                    }
                    // ウィンドウの照会のあいだに主アプリが変わっていたら止めるため、主アプリをもう一度確かめる。
                    if let Some(candidates) = candidates
                        && let Some(result) = check_primary()
                    {
                        self.primary = Some(PrimaryCheck {
                            pid: current,
                            candidates,
                            result,
                        });
                        self.primary_rechecked = true;
                        return PickedGame::Pending;
                    }
                    PickedGame::One(current)
                }
                other => other,
            };
        }
        if let PickedGame::One(pid) = picked
            && let Some(candidates) = candidates
            && let Some(result) = check_primary()
        {
            self.primary = Some(PrimaryCheck {
                pid,
                candidates,
                result,
            });
            return PickedGame::Pending;
        }
        picked
    }
}

struct PrimaryCheck {
    pid: u32,
    candidates: Vec<u32>,
    result: Receiver<Option<Vec<u32>>>,
}

impl PrimaryCheck {
    fn poll(&self, current: Option<&[u32]>) -> PickedGame {
        match self.result.try_recv() {
            Ok(Some(fresh)) if fresh == self.candidates && current == Some(&self.candidates) => {
                PickedGame::One(self.pid)
            }
            Err(TryRecvError::Empty) => PickedGame::Pending,
            _ => PickedGame::None,
        }
    }
}

/// 転送を確定するときは、候補全体のウィンドウを調べ、主アプリを再確認して同じ PID に決まるか確かめ、ウィンドウを調べ直した後にもう一度主アプリを再確認する。
fn picked_game(vr: &mut dyn VrBackend, query: Option<&mut GameQuery>) -> PickedGame {
    if let Some(pid) = vr.scene_app() {
        return PickedGame::One(pid);
    }
    let candidates = vr.forwarding_apps();
    let Some(query) = query else {
        return pick_game(candidates.as_deref(), |candidates| match candidates {
            [pid] => Some(Some(*pid)),
            many => pick_window(many, desktop::window_presence),
        });
    };
    query.poll(
        candidates,
        || vr.check_forwarding_apps(),
        desktop::WindowQuery::poll_for,
    )
}

/// 送り先を特定できないとき（`blocked`）は、特定を待たずに [`PickedGame::Blocked`] にする。特定できたときはそのまま。
/// 特定できるかを確認している間（`checking`）は、送り先が見つからなくても `Pending` にして、確認が終わるまで離した
/// 操作を保持する（確認が終わってから、案内するか通常の解放かを決める）。
fn blockable(blocked: bool, checking: bool, picked: PickedGame) -> PickedGame {
    match picked {
        PickedGame::One(_) => picked,
        _ if blocked => PickedGame::Blocked,
        PickedGame::None if checking => PickedGame::Pending,
        _ => picked,
    }
}

fn pick_game(
    identified: Option<&[u32]>,
    windows: impl FnOnce(&[u32]) -> Option<Option<u32>>,
) -> PickedGame {
    let Some(candidates) = identified.filter(|pids| !pids.is_empty()) else {
        return PickedGame::None;
    };
    match windows(candidates) {
        Some(Some(pid)) => PickedGame::One(pid),
        Some(None) => PickedGame::None,
        None => PickedGame::Pending,
    }
}

fn pick_window(candidates: &[u32], window: impl Fn(u32) -> Option<bool>) -> Option<Option<u32>> {
    let mut windowed = None;
    let mut pending = false;
    for &pid in candidates {
        match window(pid) {
            Some(true) => {
                if windowed.is_some() {
                    return Some(None);
                }
                windowed = Some(pid);
            }
            Some(false) => {}
            None => pending = true,
        }
    }
    (!pending).then_some(windowed)
}

fn check(result: Result<(), desktop::Error>) {
    if let Err(error) = result {
        logger::warn!("desktop input failed", error = error);
    }
}

/// 取り出したパネルを戻し忘れないように持つ。処理の途中で panic しても、落とすときに元の HashMap へ戻す。
struct Held<'a> {
    panels: &'a mut std::collections::HashMap<PanelId, DesktopPanel>,
    id: PanelId,
    panel: Option<DesktopPanel>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if let Some(panel) = self.panel.take() {
            self.panels.insert(self.id, panel);
        }
    }
}

/// 拡張が無く、ゲームへ送れないときの離し方。文字は、取得元の操作を押した点へ戻して取り消す（選択した文字を、アプリが
/// 端へ移動させないようにする。ゲームへ送るときと同じ）。入力はしない。項目は何もせず、取得元の操作をそのまま離す。
fn abandon(
    stream: &Stream,
    contact: &mut Option<Vec2>,
    hand: Hand,
    origin: Vec2,
    carried: &Carried,
) {
    if !carried.item && contact.take().is_some() {
        check(stream.touch(touch_at(hand, TouchPhase::Move, origin)));
        check(stream.touch(touch_at(hand, TouchPhase::Cancel, origin)));
    }
}

/// ゲームへ送る。文字は、取得元の操作を取り消して入力する。押した点へ戻してから取り消すのは、選択した文字をドラッグ
/// しているアプリが、端へ移動させないようにするため。項目は、取得元の操作をゲームのウィンドウへ運んで離す。
fn send_to_game(
    game: u32,
    stream: &Stream,
    contact: &mut Option<Vec2>,
    hand: Hand,
    origin: Vec2,
    carried: &Carried,
) {
    let held = contact.take().is_some();
    if carried.item && held {
        check(stream.drop_into(touch(hand, TouchPhase::Up, origin), game));
        return;
    }
    if held {
        check(stream.touch(touch_at(hand, TouchPhase::Move, origin)));
        check(stream.touch(touch_at(hand, TouchPhase::Cancel, origin)));
    }
    if let Some(text) = &carried.text {
        stream.type_into(game, text);
    }
}

impl<B: VrBackend> Kernel<B> {
    /// 配信で運んだ中身をゲームへ送った配信パネル（送った順。取り出すと空になる）。UI 層が、送れない環境で案内を出す。
    pub fn take_game_drops(&mut self) -> Vec<PanelId> {
        let mut dropped: Vec<PanelId> = self
            .desktop_panels
            .iter_mut()
            .filter_map(|(&id, p)| std::mem::take(&mut p.game_dropped).then_some(id))
            .collect();
        dropped.sort_unstable();
        dropped
    }

    /// `hand` が指先で運んでいるもの。表示は UI 層が描く（`Pointer::Drag` のパネル）。
    /// 画面同士の移動では出さない。OS が描くドラッグの絵がカーソルに追従して映像に入るため、複製は要らない。
    pub fn forwarding(&self, hand: Hand) -> Option<Forwarding> {
        self.forwarding_source(hand)
            .map(|(_, _, forwarding)| forwarding)
    }

    fn forwarding_source(&self, hand: Hand) -> Option<(PanelId, &Forward, Forwarding)> {
        self.desktop_panels.iter().find_map(|(&id, p)| {
            let f = p
                .forward
                .as_ref()
                .filter(|f| f.hand == hand && f.carrying())?;
            let State::Read(carried) = &f.state else {
                return None;
            };
            if let Some((dest, _)) = f.over
                && source_kind(p) == Some(SourceKind::Screen)
                && self.desktop_panels.get(&dest).and_then(source_kind) == Some(SourceKind::Screen)
            {
                return None;
            }
            let target = match f.over {
                Some(_) => DropTarget::Window,
                None if carried.game != Some(true) || !carried.sends() => DropTarget::Window,
                None if !f.on_source && outside(f.pos, self.face(id), 0.0) => DropTarget::Game,
                None => DropTarget::Cancel,
            };
            Some((
                id,
                f,
                Forwarding {
                    text: carried.text.clone(),
                    image: carried.image.clone(),
                    target,
                },
            ))
        })
    }

    pub(super) fn face(&self, panel: PanelId) -> Vec2 {
        let (w, h) = self.overlay.panel(panel).resolution;
        Vec2::new(w as f32, h as f32)
    }

    /// 面の外へ運ぶドラッグの入力を処理する。`true` の入力は取得元へそのまま送らない。座標を面の中に収める前に呼ぶ。
    pub(super) fn route_forward(&mut self, event: &UiEvent) -> bool {
        let Some((source, area)) = self.desktop_panel_at(event.panel) else {
            return false;
        };
        let on_captured_popup = area.is_some()
            && match event.event {
                PointerEvent::Move { pos } | PointerEvent::Up { pos } => {
                    !outside(pos, self.face(event.panel), 0.0)
                }
                _ => false,
            };
        let mut event = *event;
        self.translate_desktop_event(&mut event, source, area, false);
        let pointed = self.overlay.drag_over(event.hand).and_then(|(id, pos)| {
            let (parent, area) = self.desktop_panel_at(id)?;
            Some((parent, self.desktop_position(id, area, pos)))
        });
        let on_source = on_captured_popup || pointed.is_some_and(|(id, _)| id == source);
        let over = pointed.filter(|(id, _)| {
            *id != source
                && self
                    .desktop_panels
                    .get(id)
                    .is_some_and(|p| p.stream.is_some() && p.status == Status::Streaming)
        });
        let size = self.face(source);
        let margin = MARGIN * size.x / self.overlay.panel(source).size.x;
        let (blocked, checking) = (self.game_blocked, self.game_checking);
        let vr = &mut self.subsystems.backend;
        // 取得元と移動先を同時に借りるので、取得元を一度取り出す。戻し忘れは Held が落とすときに回収する。
        let Some(panel) = self.desktop_panels.remove(&source) else {
            return false;
        };
        let mut held = Held {
            panels: &mut self.desktop_panels,
            id: source,
            panel: Some(panel),
        };
        let onto = over.and_then(|(id, _)| held.panels.get(&id)?.stream.as_ref());
        let Some(panel) = held.panel.as_mut() else {
            return false;
        };
        route(
            |query| blockable(blocked, checking, picked_game(vr, query)),
            panel,
            &event,
            over.zip(onto),
            size,
            margin,
            on_source,
        )
    }

    /// 読み終えた選択を反映する。
    pub(super) fn poll_forward(&mut self) {
        let (blocked, checking) = (self.game_blocked, self.game_checking);
        self.poll_forward_with(|vr, query| blockable(blocked, checking, picked_game(vr, query)));
    }

    /// 送り先のゲームを特定できないか（GNOME で拡張が動いていない）。真の間、運んだ中身はゲームへ送るものとして表示し、
    /// 離すと送らずに [`Kernel::take_game_drops`] へ載せる（UI 層が案内を出す）。ドラッグの途中で真になったときは、
    /// 送り先がないと決めていた運び（ゲームの照会は拡張が動いていないと確定しない）も、送るものとして扱い直す。
    pub fn set_game_blocked(&mut self, blocked: bool) {
        if blocked && !self.game_blocked {
            for f in self
                .desktop_panels
                .values_mut()
                .filter_map(|p| p.forward.as_mut())
            {
                match &mut f.state {
                    State::Reading { game, .. } => *game = Some(true),
                    State::Read(carried) => carried.game = Some(true),
                }
            }
        }
        self.game_blocked = blocked;
    }

    /// 送り先のゲームを特定できるかを確認している間か（GNOME の拡張が動いているかの、最初の確認が終わっていない）。
    /// 真の間、送り先が見つからなくても、離した操作を捨てずに保持する。確認が終わると [`Kernel::set_game_blocked`] で
    /// 結果が届く。
    pub fn set_game_checking(&mut self, checking: bool) {
        self.game_checking = checking;
    }

    /// 配信の中身を運んでいる操作（押している間）があるか。
    pub fn forward_active(&self) -> bool {
        self.desktop_panels.values().any(|p| p.forward.is_some())
    }

    fn poll_forward_with(
        &mut self,
        mut pick: impl FnMut(&mut B, Option<&mut GameQuery>) -> PickedGame,
    ) {
        let vr = &mut self.subsystems.backend;
        for (&id, panel) in &mut self.desktop_panels {
            let Some(f) = &mut panel.forward else {
                continue;
            };
            let Some(stream) = panel
                .stream
                .as_ref()
                .filter(|_| panel.status == Status::Streaming)
            else {
                // 配信が流れていない間は、残った接点を取り消してから転送状態を落とす。
                if let Some(stream) = &panel.stream
                    && let Some(at) = panel.contacts[index(f.hand)].take()
                {
                    let (w, h) = self.overlay.panel(id).resolution;
                    let size = Vec2::new(w as f32, h as f32);
                    check(stream.touch(touch(f.hand, TouchPhase::Cancel, at / size)));
                }
                panel.forward = None;
                continue;
            };
            let (w, h) = self.overlay.panel(id).resolution;
            let size = Vec2::new(w as f32, h as f32);
            let contact = &mut panel.contacts[index(f.hand)];
            if f.release_expired() {
                f.cancel_release(stream, contact, size);
                panel.forward = None;
                continue;
            }
            // 送れる中身が揃った瞬間。これより前に始めた照会の結果では送り先を確定しない。
            let mut sendable = false;
            if let State::Reading {
                selection: rx,
                since,
                game,
            } = &mut f.state
            {
                let (selection, timed_out) = match rx.try_recv() {
                    Ok(selection) => (selection, false),
                    Err(TryRecvError::Empty) if since.elapsed() < READ_WAIT => {
                        match f.released {
                            Some((at, None)) => match pick(vr, Some(&mut f.lookup)) {
                                PickedGame::One(pid) => {
                                    f.released = Some((at, Some(pid)));
                                    // 選択が届いたら、新しい一覧で同じ送り先かを確認する。
                                    f.lookup = GameQuery::default();
                                }
                                PickedGame::Pending | PickedGame::Blocked => {}
                                PickedGame::None => {
                                    if contact.take().is_some() {
                                        check(stream.touch(touch(
                                            f.hand,
                                            TouchPhase::Up,
                                            f.pos / size,
                                        )));
                                    }
                                    panel.forward = None;
                                }
                            },
                            None if game.is_none() => *game = pick(vr, None).flag(),
                            _ => {}
                        }
                        continue;
                    }
                    // 上限を超えたら空として扱うが、受信側は残して後から取り込む。
                    Err(TryRecvError::Empty) => (Selection::default(), true),
                    Err(_) => (Selection::default(), false),
                };
                let mut carried = Carried {
                    game: *game,
                    text: selection.text.map(Into::into),
                    image: selection.image.map(Arc::new),
                    item: selection.item,
                    late: timed_out.then(|| std::mem::replace(rx, std::sync::mpsc::channel().1)),
                };
                if f.crossed {
                    observe(&mut carried, stream);
                }
                sendable = carried.sends();
                f.state = State::Read(carried);
            }
            let State::Read(carried) = &mut f.state else {
                unreachable!();
            };
            // 上限を超えて遅れた選択が届いたら、空きを埋めて（表示と転送に）使う。
            if carried.late.is_some() {
                let arrived = carried.late.as_ref().unwrap().try_recv();
                match arrived {
                    Ok(selection) => {
                        let before = carried.sends();
                        carried.late = None;
                        if !carried.item && carried.text.is_none() {
                            carried.text = selection.text.map(Into::into);
                        }
                        if carried.image.is_none() {
                            carried.image = selection.image.map(Arc::new);
                        }
                        carried.item |= selection.item;
                        sendable = !before && carried.sends();
                        if f.crossed {
                            observe(carried, stream);
                        }
                    }
                    Err(TryRecvError::Empty) => {}
                    Err(_) => carried.late = None,
                }
            }
            if sendable && matches!(f.released, Some((_, None))) {
                f.lookup = GameQuery::default();
            }
            if let Some((at, game)) = f.released {
                if carried.may_send() {
                    let mut blocked_drop = false;
                    let target = match game {
                        // 選択が届く前に確定した送り先は、新しく照会して同じか確かめる。
                        Some(_) if !carried.sends() => continue,
                        Some(game) => match pick(vr, Some(&mut f.lookup)) {
                            PickedGame::Pending => continue,
                            PickedGame::One(pid) if pid == game => Some(pid),
                            _ => None,
                        },
                        None => match pick(vr, Some(&mut f.lookup)) {
                            PickedGame::Pending => continue,
                            PickedGame::One(pid) if !carried.sends() => {
                                f.released = Some((at, Some(pid)));
                                f.lookup = GameQuery::default();
                                continue;
                            }
                            // 離してからの照会で送り先が確定したばかりなので、そのまま送る。
                            PickedGame::One(pid) => Some(pid),
                            // 遅れた選択がまだ届かない間は、届いてから案内するか決める（`GAME_WAIT` まで待つ）。
                            PickedGame::Blocked if !carried.sends() && carried.late.is_some() => {
                                continue;
                            }
                            PickedGame::Blocked => {
                                blocked_drop = carried.sends();
                                None
                            }
                            PickedGame::None => None,
                        },
                    };
                    if let Some(pid) = target {
                        send_to_game(pid, stream, contact, f.hand, f.origin / size, carried);
                        panel.game_dropped = true;
                    } else if blocked_drop {
                        abandon(stream, contact, f.hand, f.origin / size, carried);
                        panel.game_dropped = true;
                    }
                }
                if contact.take().is_some() {
                    check(stream.touch(touch(f.hand, TouchPhase::Up, f.pos / size)));
                }
                panel.forward = None;
            } else {
                if carried.game.is_none() {
                    carried.game = pick(vr, None).flag();
                }
                if !f.holds()
                    && let Some(pos) = f.held_move.take()
                    && contact.is_some()
                {
                    let at = pos.clamp(Vec2::ZERO, size);
                    *contact = Some(at);
                    panel.hovered[index(f.hand)] = Some(at);
                    check(stream.touch(touch(f.hand, TouchPhase::Move, at / size)));
                }
            }
        }
    }

    /// `hand` の指先に出す表示。取得元の面の中（取り消す場所）では出さない。
    fn carry(&self, hand: Hand) -> Option<Carry> {
        let (source, f, forwarding) = self.forwarding_source(hand)?;
        if forwarding.target == DropTarget::Cancel {
            return None;
        }
        let over = f.over.map(|(dest, _)| dest);
        let panel = self.overlay.panel(source);
        // 取得元の面と同じ距離（頭から面まで）に置く。
        let distance = (panel.pose.position - self.overlay.hmd().position)
            .length()
            .clamp(0.5, 3.0);
        // 別の配信へ運ぶ選択部分の絵は、取得元の面と同じ縮尺のまま（距離に比例させない）。
        // 行き先の配信パネルを指していれば表示はその面に張り付き、ゲームへ送るときは指先に浮く。
        Some(match (forwarding.target, &forwarding.image) {
            (DropTarget::Window, Some(_)) => Carry {
                width: CARD_PX * panel.size.x / panel.resolution.0 as f32,
                distance,
                relative: false,
                over,
            },
            _ => Carry {
                width: CARD_WIDTH,
                distance,
                relative: true,
                over,
            },
        })
    }

    /// 運んでいる手の指先に、表示（`Pointer::Drag` のパネル）を出し、離したら消す。表示をやめても、フェードアウトが
    /// 終わるまで幅を保つ（描くのは UI 層）。
    pub(super) fn show_forward(&mut self) {
        for hand in [Hand::Left, Hand::Right] {
            let slot = index(hand);
            let carry = match (self.carry(hand), self.forward_shown[slot]) {
                (Some(carry), _) => {
                    self.forward_shown[slot] = Some((carry, None));
                    Some(carry)
                }
                (None, Some((carry, left))) => {
                    let left = left.unwrap_or_else(Instant::now);
                    let fading = left.elapsed() < Duration::from_millis(FADE_OUT_MS);
                    self.forward_shown[slot] = fading.then_some((carry, Some(left)));
                    fading.then_some(carry)
                }
                (None, None) => None,
            };
            self.overlay.set_carry(hand, carry);
        }
    }
}

/// [`Kernel::route_forward`] の本体。`over` は指している別の配信の（パネル, 位置）と、そのストリーム。
fn route(
    mut pick: impl FnMut(Option<&mut GameQuery>) -> PickedGame,
    panel: &mut DesktopPanel,
    event: &UiEvent,
    over: Option<((PanelId, Vec2), &Stream)>,
    size: Vec2,
    margin: f32,
    on_source: bool,
) -> bool {
    let outside = |pos, margin| !on_source && outside(pos, size, margin);
    let Some(stream) = panel
        .stream
        .as_ref()
        .filter(|_| panel.status == Status::Streaming && event.hand == panel.active)
    else {
        return false;
    };
    let contact = &mut panel.contacts[index(event.hand)];
    if let PointerEvent::Down { pos } = event.event {
        // 前の押下の選択を読み終える前に押し直したら、残した接点を取り消す。
        if let Some(f) = &panel.forward
            && let Some(at) = contact.take()
        {
            check(stream.touch(touch(f.hand, TouchPhase::Cancel, at / size)));
        }
        panel.forward = Some(Forward {
            hand: event.hand,
            origin: pos,
            pos,
            held_move: None,
            over: None,
            on_source: false,
            crossed: false,
            released: None,
            lookup: GameQuery::default(),
            state: State::Reading {
                selection: stream.selection((pos / size).into()),
                since: Instant::now(),
                game: pick(None).flag(),
            },
        });
        return false;
    }
    let Some(f) = panel.forward.as_mut().filter(|f| f.hand == event.hand) else {
        return false;
    };
    // 離した後の入力（面を外れた通知を含む）は、確定するまで取得元へ送らない。
    if f.released.is_some() {
        if f.release_expired() {
            f.cancel_release(stream, contact, size);
            panel.forward = None;
        }
        return true;
    }
    match event.event {
        PointerEvent::Move { pos } => {
            f.pos = pos;
            f.over = over.map(|(at, _)| at);
            f.on_source = on_source;
            f.crossed |= over.is_some() || outside(pos, margin);
            if f.crossed
                && let State::Read(carried) = &mut f.state
            {
                observe(carried, stream);
            }
            let hold = over.is_none() && f.holds() && outside(pos, margin);
            f.held_move = hold.then_some(pos);
            if let Some(((_, at), onto)) = over {
                check(stream.drag_to(touch_at(f.hand, TouchPhase::Move, at), onto));
                return true;
            }
            hold
        }
        PointerEvent::Up { pos } => {
            f.pos = pos;
            // 別の配信の上で離した。そこへ落とす。
            if let Some(((_, at), onto)) = over {
                check(stream.drag_to(touch_at(f.hand, TouchPhase::Up, at), onto));
                *contact = None;
                panel.forward = None;
                return true;
            }
            if f.crossed && outside(pos, 0.0) {
                let can_forward = match &mut f.state {
                    State::Reading { .. } => true,
                    State::Read(carried) => {
                        // 離す直前に、項目かどうかを最新の状態で確かめる。
                        observe(carried, stream);
                        carried.may_send()
                    }
                };
                if can_forward {
                    match pick(Some(&mut f.lookup)) {
                        PickedGame::One(pid) => {
                            if let State::Read(carried) = &f.state
                                && carried.sends()
                            {
                                send_to_game(
                                    pid,
                                    stream,
                                    contact,
                                    f.hand,
                                    f.origin / size,
                                    carried,
                                );
                                panel.game_dropped = true;
                                panel.forward = None;
                            } else {
                                f.released = Some((Instant::now(), Some(pid)));
                                f.lookup = GameQuery::default();
                            }
                            return true;
                        }
                        PickedGame::Pending => {
                            f.released = Some((Instant::now(), None));
                            return true;
                        }
                        PickedGame::Blocked => {
                            let State::Read(carried) = &f.state else {
                                // 選択を読み終えるのを待って、案内を出すか決める。
                                f.released = Some((Instant::now(), None));
                                return true;
                            };
                            if !carried.sends() {
                                f.released = Some((Instant::now(), None));
                                return true;
                            }
                            abandon(stream, contact, f.hand, f.origin / size, carried);
                            panel.game_dropped = true;
                            // 項目は、取得元の操作をそのまま離す。
                            let item = carried.item;
                            panel.forward = None;
                            return !item;
                        }
                        PickedGame::None => {}
                    }
                }
            }
            panel.forward = None;
            false
        }
        // 面を指せなくなった（コントローラーを見失った、パネルを掴んだ）。
        PointerEvent::Leave => {
            panel.forward = None;
            false
        }
        // 別の配信の上と、ゲームへ送る文字を持って面の外にいる間の、ほかのボタンとスクロールは送らない。
        _ => over.is_some() || (f.holds() && outside(f.pos, margin)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_panels::tests::setup;

    #[test]
    fn primary_recheck_rejects_changed_or_unidentified_candidates() {
        for (fresh, current, expected) in [
            (Some(vec![42]), vec![42], PickedGame::One(42)),
            (Some(vec![41]), vec![41], PickedGame::None),
            (Some(vec![42, 43]), vec![42, 43], PickedGame::None),
            (Some(vec![42]), vec![41], PickedGame::None),
            (None, vec![42], PickedGame::None),
        ] {
            let (send, result) = std::sync::mpsc::channel();
            let check = PrimaryCheck {
                pid: 42,
                candidates: vec![42],
                result,
            };
            assert_eq!(check.poll(Some(&current)), PickedGame::Pending);
            send.send(fresh).unwrap();
            assert_eq!(check.poll(Some(&current)), expected);
        }
    }

    #[test]
    fn forwarding_rechecks_windows_after_primary_confirmation() {
        for window in [Some(42), None, Some(43)] {
            let mut query = GameQuery::default();
            let (send, result) = std::sync::mpsc::channel();
            let (resend, reresult) = std::sync::mpsc::channel();
            let candidates = || Some(vec![42, 43]);
            let no_primary = || panic!("primary is already being checked");
            assert_eq!(
                query.poll(candidates(), || Some(result), |_, _| Some(Some(42))),
                PickedGame::Pending
            );
            assert_eq!(
                query.poll(candidates(), no_primary, |_, _| panic!(
                    "primary is pending"
                )),
                PickedGame::Pending
            );
            send.send(candidates()).unwrap();
            assert_eq!(
                query.poll(candidates(), no_primary, |_, pids| {
                    assert_eq!(pids, [42, 43]);
                    None
                }),
                PickedGame::Pending
            );
            if window == Some(42) {
                assert_eq!(
                    query.poll(candidates(), || Some(reresult), |_, _| Some(window)),
                    PickedGame::Pending
                );
                assert_eq!(
                    query.poll(candidates(), no_primary, |_, _| panic!(
                        "primary is pending"
                    )),
                    PickedGame::Pending
                );
                resend.send(candidates()).unwrap();
                assert_eq!(
                    query.poll(candidates(), no_primary, |_, _| panic!(
                        "primary is confirmed"
                    )),
                    PickedGame::One(42)
                );
            } else {
                assert_eq!(
                    query.poll(candidates(), no_primary, |_, _| Some(window)),
                    PickedGame::None
                );
            }
        }
    }

    #[test]
    fn a_primary_change_after_the_window_check_stops_forwarding() {
        for fresh_changed in [true, false] {
            let mut query = GameQuery::default();
            let (send, result) = std::sync::mpsc::channel();
            let (resend, reresult) = std::sync::mpsc::channel();
            let candidates = || Some(vec![42, 43]);
            let no_primary = || panic!("primary is already being checked");
            assert_eq!(
                query.poll(candidates(), || Some(result), |_, _| Some(Some(42))),
                PickedGame::Pending
            );
            send.send(candidates()).unwrap();
            assert_eq!(
                query.poll(candidates(), no_primary, |_, pids| {
                    assert_eq!(pids, [42, 43]);
                    None
                }),
                PickedGame::Pending
            );
            assert_eq!(
                query.poll(candidates(), || Some(reresult), |_, _| Some(Some(42))),
                PickedGame::Pending
            );
            if fresh_changed {
                resend.send(Some(vec![43])).unwrap();
                assert_eq!(
                    query.poll(candidates(), no_primary, |_, _| panic!(
                        "primary is pending"
                    )),
                    PickedGame::None
                );
            } else {
                resend.send(candidates()).unwrap();
                assert_eq!(
                    query.poll(Some(vec![42, 43, 44]), no_primary, |_, _| panic!(
                        "primary is pending"
                    )),
                    PickedGame::None
                );
            }
        }
    }

    #[test]
    fn a_deferred_release_uses_only_the_game_picked_at_release() {
        for (at_release, current, expired, selection_first) in [
            (PickedGame::One(42), PickedGame::One(42), false, false),
            (PickedGame::One(42), PickedGame::One(41), false, false),
            (PickedGame::One(42), PickedGame::None, false, false),
            (PickedGame::One(42), PickedGame::One(42), true, false),
            (PickedGame::Pending, PickedGame::One(42), false, false),
            (PickedGame::Pending, PickedGame::One(41), false, false),
            (PickedGame::Pending, PickedGame::One(41), false, true),
        ] {
            let (mut kernel, id, control) = setup();
            let size = kernel.face(id);
            let hand = Hand::Right;
            // A popup can extend beyond the parent panel.
            let origin = Vec2::new(size.x * 1.25, size.y * 0.5);
            let outside = Vec2::new(size.x * 2.0, origin.y);
            let dispatch = |panel: &mut DesktopPanel, game, event| {
                route(
                    |_| game,
                    panel,
                    &UiEvent {
                        panel: id,
                        hand,
                        event,
                    },
                    None,
                    size,
                    0.0,
                    matches!(event, PointerEvent::Down { .. }),
                )
            };
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(!dispatch(
                panel,
                PickedGame::One(41),
                PointerEvent::Down { pos: origin }
            ));
            panel.contacts[index(hand)] = Some(origin);
            assert!(dispatch(
                panel,
                PickedGame::One(41),
                PointerEvent::Move { pos: outside }
            ));
            assert!(dispatch(
                panel,
                at_release,
                PointerEvent::Up { pos: outside }
            ));
            assert!(dispatch(panel, PickedGame::Pending, PointerEvent::Leave));
            if at_release == PickedGame::Pending && !selection_first {
                // The release-time lookup resolves before the selection arrives.
                kernel.poll_forward_with(|_, _| PickedGame::One(42));
            }

            assert_eq!(
                control.answer_selection(&Selection {
                    text: Some("hello".into()),
                    ..Default::default()
                }),
                1
            );
            let mut picks = if selection_first {
                vec![PickedGame::One(42)]
            } else {
                vec![PickedGame::Pending]
            }
            .into_iter();
            kernel.poll_forward_with(|_, _| picks.next().unwrap());
            assert!(picks.next().is_none());
            if selection_first {
                // 選択が届いたその照会で確定したばかりの送り先へ、もう一周させずに送る。
                let panel = &kernel.desktop_panels[&id];
                assert!(panel.forward.is_none());
                assert_eq!(panel.contacts[index(hand)], None);
                assert_eq!(
                    control.touches(),
                    [
                        touch_at(hand, TouchPhase::Move, origin / size),
                        touch_at(hand, TouchPhase::Cancel, origin / size),
                    ]
                );
                assert_eq!(control.typed(), [(42, "hello".into())]);
                continue;
            }
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert_eq!(panel.contacts[index(hand)], Some(origin));
            assert!(control.touches().is_empty());
            assert!(control.typed().is_empty());

            if expired {
                panel.forward.as_mut().unwrap().released =
                    Some((Instant::now() - GAME_WAIT, Some(42)));
            }
            kernel.poll_forward_with(|_, _| current);
            let panel = &kernel.desktop_panels[&id];
            assert!(panel.forward.is_none());
            assert!(panel.contacts[index(hand)].is_none());
            let touches = control.touches();
            if expired {
                assert_eq!(touches[0].phase, TouchPhase::Cancel);
                assert_eq!(touches.len(), 1);
                assert!(control.typed().is_empty());
            } else if current == PickedGame::One(42) {
                assert_eq!(
                    touches,
                    [
                        touch_at(hand, TouchPhase::Move, origin / size),
                        touch_at(hand, TouchPhase::Cancel, origin / size),
                    ]
                );
                assert_eq!(control.typed(), [(42, "hello".into())]);
            } else {
                assert_eq!(touches, [touch(hand, TouchPhase::Up, outside / size)]);
                assert!(control.typed().is_empty());
            }
        }
    }

    #[test]
    fn a_move_returned_to_the_source_is_not_replayed_after_an_empty_read() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        let dispatch = |panel: &mut DesktopPanel, event, on_source| {
            route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                0.0,
                on_source,
            )
        };
        assert!(!dispatch(panel, PointerEvent::Down { pos: origin }, true));
        panel.contacts[index(hand)] = Some(origin);
        let out = Vec2::new(size.x * 2.0, origin.y);
        assert!(dispatch(panel, PointerEvent::Move { pos: out }, false));
        let popup = Vec2::new(size.x * 1.25, origin.y);
        assert!(!dispatch(panel, PointerEvent::Move { pos: popup }, true));
        assert_eq!(control.answer_selection(&Selection::default()), 1);
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        assert!(control.touches().is_empty());
    }

    #[test]
    fn an_empty_selection_does_not_wait_for_a_game_lookup() {
        for (answered_before_up, disconnected) in [(false, false), (true, false), (true, true)] {
            let (mut kernel, id, control) = setup();
            let size = kernel.face(id);
            let hand = Hand::Right;
            let origin = size * 0.5;
            let outside = Vec2::new(size.x * 2.0, origin.y);
            let dispatch = |kernel: &mut Kernel<vr::mock::MockBackend>, event| {
                route(
                    |_| PickedGame::Pending,
                    kernel.desktop_panels.get_mut(&id).unwrap(),
                    &UiEvent {
                        panel: id,
                        hand,
                        event,
                    },
                    None,
                    size,
                    0.0,
                    false,
                )
            };

            assert!(!dispatch(&mut kernel, PointerEvent::Down { pos: origin }));
            kernel.desktop_panels.get_mut(&id).unwrap().contacts[index(hand)] = Some(origin);
            assert!(dispatch(&mut kernel, PointerEvent::Move { pos: outside }));
            let f = kernel
                .desktop_panels
                .get_mut(&id)
                .unwrap()
                .forward
                .as_mut()
                .unwrap();
            let State::Reading { since, .. } = &mut f.state else {
                panic!("selection is still pending");
            };
            *since -= READ_WAIT;
            kernel.poll_forward_with(|_, _| PickedGame::Pending);
            assert!(control.touches().is_empty());
            assert!(dispatch(&mut kernel, PointerEvent::Move { pos: outside }));
            if answered_before_up {
                if disconnected {
                    let f = kernel
                        .desktop_panels
                        .get_mut(&id)
                        .unwrap()
                        .forward
                        .as_mut()
                        .unwrap();
                    let State::Read(carried) = &mut f.state else {
                        panic!("selection read passed the wait threshold");
                    };
                    carried.late = Some(std::sync::mpsc::channel().1);
                } else {
                    assert_eq!(control.answer_selection(&Selection::default()), 1);
                }
                kernel.poll_forward_with(|_, _| PickedGame::Pending);
                assert_eq!(
                    control.touches(),
                    [touch(hand, TouchPhase::Move, outside / size)]
                );
                assert!(!dispatch(&mut kernel, PointerEvent::Up { pos: outside }));
            } else {
                assert!(dispatch(&mut kernel, PointerEvent::Up { pos: outside }));
                assert_eq!(control.answer_selection(&Selection::default()), 1);
                kernel.poll_forward_with(|_, _| panic!("an empty selection needs no game lookup"));
                assert_eq!(
                    control.touches(),
                    [touch(hand, TouchPhase::Up, outside / size)]
                );
            }
            assert!(kernel.desktop_panels[&id].forward.is_none());
            assert!(control.typed().is_empty());
        }
    }

    /// 選択を読む間に始まった照会は、選択が届いたら捨てて照会し直す（その間に候補のウィンドウが変わりうる）。
    #[test]
    fn a_lookup_started_before_the_selection_arrived_is_not_trusted() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let outside = Vec2::new(size.x * 2.0, origin.y);
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        for event in [
            PointerEvent::Down { pos: origin },
            PointerEvent::Move { pos: outside },
            PointerEvent::Up { pos: outside },
        ] {
            route(
                |_| PickedGame::Pending,
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                0.0,
                false,
            );
            panel.contacts[index(hand)] = Some(origin);
        }
        kernel.poll_forward_with(|_, query| {
            query.unwrap().confirmed = Some(42);
            PickedGame::Pending
        });
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, query| {
            assert_eq!(query.unwrap().confirmed, None);
            PickedGame::One(42)
        });
        assert_eq!(control.typed(), [(42, "hello".into())]);
    }

    /// 送り先を特定できず（案内の対象）、選択が上限を超えて遅れている間に離しても、届くまで待ってから案内する。
    #[test]
    fn a_blocked_release_waits_for_a_late_selection() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let outside = Vec2::new(size.x * 2.0, origin.y);
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        let dispatch = |panel: &mut DesktopPanel, event| {
            route(
                |_| PickedGame::Blocked,
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                0.0,
                false,
            )
        };
        dispatch(panel, PointerEvent::Down { pos: origin });
        panel.contacts[index(hand)] = Some(origin);
        dispatch(panel, PointerEvent::Move { pos: outside });
        let f = panel.forward.as_mut().unwrap();
        let State::Reading { since, .. } = &mut f.state else {
            panic!("selection is still pending");
        };
        *since -= READ_WAIT;
        kernel.poll_forward_with(|_, _| PickedGame::Blocked);
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        dispatch(panel, PointerEvent::Up { pos: outside });
        kernel.poll_forward_with(|_, _| PickedGame::Blocked);
        assert!(kernel.take_game_drops().is_empty());
        assert!(kernel.desktop_panels[&id].forward.is_some());
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, _| PickedGame::Blocked);
        assert_eq!(kernel.take_game_drops().len(), 1);
        assert!(control.typed().is_empty());
    }

    #[test]
    fn a_late_negative_lookup_replays_the_held_move_once() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        let event = |event| UiEvent {
            panel: id,
            hand,
            event,
        };
        route(
            |_| PickedGame::Pending,
            panel,
            &event(PointerEvent::Down { pos: origin }),
            None,
            size,
            0.0,
            false,
        );
        panel.contacts[index(hand)] = Some(origin);
        assert!(route(
            |_| PickedGame::Pending,
            panel,
            &event(PointerEvent::Move {
                pos: Vec2::new(size.x * 2.0, origin.y)
            }),
            None,
            size,
            0.0,
            false,
        ));
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, _| PickedGame::Pending);
        assert!(control.touches().is_empty());
        kernel.poll_forward_with(|_, _| PickedGame::None);
        let touches = control.touches();
        assert_eq!(touches.len(), 1);
        assert_eq!((touches[0].phase, touches[0].x), (TouchPhase::Move, 1.0));
        kernel.poll_forward_with(|_, _| PickedGame::None);
        assert!(control.touches().is_empty());
    }

    /// 選択の読み取りが上限（[`READ_WAIT`]）を超えて遅れて届いても、ドラッグ中なら表示と転送に使う。
    /// Windows の読み取りはアプリの応答待ちで上限を超えうるため、捨てずに後から取り込む。
    #[test]
    fn a_selection_arriving_after_the_read_wait_still_shows_the_preview() {
        late_text_preview(false, Some("hello"), None);
    }

    #[test]
    fn a_late_text_selection_does_not_replace_an_observed_item() {
        late_text_preview(true, None, None);
    }

    #[test]
    fn a_release_after_the_read_wait_can_still_forward_late_text() {
        for at_release in [PickedGame::One(42), PickedGame::Pending] {
            late_text_preview(false, Some("hello"), Some(at_release));
        }
    }

    fn late_text_preview(item: bool, expected_text: Option<&str>, release: Option<PickedGame>) {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let outside = Vec2::new(size.x * 2.0, origin.y);
        let dispatch = |panel: &mut DesktopPanel, game, event| {
            route(
                |_| game,
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                0.0,
                false,
            )
        };
        {
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(!dispatch(
                panel,
                PickedGame::One(42),
                PointerEvent::Down { pos: origin }
            ));
            panel.contacts[index(hand)] = Some(origin);
            if let Some(f) = panel.forward.as_mut()
                && let State::Reading { since, .. } = &mut f.state
            {
                *since = Instant::now() - std::time::Duration::from_secs(2);
            }
            assert!(dispatch(
                panel,
                PickedGame::One(42),
                PointerEvent::Move { pos: outside }
            ));
        }
        control.set_dragging_item(item);
        // 上限を超えた時点では、ドラッグ中の項目だけを表示する。
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        assert_eq!(kernel.forwarding(hand).is_some(), item);
        assert!(control.touches().is_empty());
        if let Some(at_release) = release {
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(dispatch(
                panel,
                at_release,
                PointerEvent::Up { pos: outside }
            ));
            kernel.poll_forward_with(|_, _| {
                assert_eq!(at_release, PickedGame::Pending);
                PickedGame::One(42)
            });
            assert!(control.touches().is_empty());
            assert!(control.typed().is_empty());
        }
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        if release.is_some() {
            kernel.poll_forward_with(|_, _| PickedGame::Pending);
            assert!(control.touches().is_empty());
            assert!(control.typed().is_empty());
        }
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        if release.is_none() {
            let carried = kernel.forwarding(hand).expect("運んでいる内容が表示される");
            assert_eq!(carried.target, DropTarget::Game);
            assert_eq!(carried.text.as_deref(), expected_text);
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(dispatch(
                panel,
                PickedGame::One(42),
                PointerEvent::Up { pos: outside }
            ));
        }
        if item {
            assert!(control.typed().is_empty());
            assert_eq!(
                control.drops(),
                [(touch(hand, TouchPhase::Up, origin / size).id, 42)]
            );
        } else {
            assert_eq!(control.typed(), [(42, "hello".into())]);
        }
    }

    /// 別の配信パネルの上では、表示の行き先としてそのパネルを渡す（面に張り付けるため）。
    #[test]
    fn the_carry_names_the_destination_panel_it_is_over() {
        use crate::vr::{Quat, Vec3};
        use desktop::{Frame, Status, Update};
        let (mut kernel, id, control) = setup();
        let other = kernel
            .add_panel(
                "other",
                crate::Pose::new(Vec3::new(1.5, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(other, PanelCommand::Animated(false));
        let (stream, onto) = desktop::mock::window_stream(9);
        kernel.set_desktop_stream(other, stream).unwrap();
        onto.publish(Update {
            status: Status::Streaming,
            frame: Some(std::sync::Arc::new(
                Frame::new(4, 2, vec![128; 32]).unwrap(),
            )),
        });
        kernel.tick();
        // Put the waiting panel first in iteration order so it cannot mask a source mismatch.
        let (id, other, control) = if kernel.desktop_panels.keys().next() == Some(&id) {
            (other, id, onto)
        } else {
            (id, other, control)
        };
        let size = kernel.face(id);
        let other_size = kernel.face(other);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let outside = Vec2::new(size.x * 2.0, origin.y);
        assert!(!route(
            |_| PickedGame::Pending,
            kernel.desktop_panels.get_mut(&other).unwrap(),
            &UiEvent {
                panel: other,
                hand,
                event: PointerEvent::Down {
                    pos: other_size * 0.5
                },
            },
            None,
            other_size,
            0.0,
            false,
        ));
        {
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            let event = |event| UiEvent {
                panel: id,
                hand,
                event,
            };
            assert!(!route(
                |_| PickedGame::One(42),
                panel,
                &event(PointerEvent::Down { pos: origin }),
                None,
                size,
                0.0,
                false,
            ));
            panel.contacts[index(hand)] = Some(origin);
        }
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        {
            let [Some(panel), Some(other_panel)] =
                kernel.desktop_panels.get_disjoint_mut([&id, &other])
            else {
                panic!("both panels are streaming");
            };
            let onto_stream = other_panel.stream.as_ref().unwrap();
            assert!(route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event: PointerEvent::Move { pos: outside },
                },
                Some(((other, Vec2::new(0.5, 0.5)), onto_stream)),
                size,
                0.0,
                false,
            ));
        }
        assert_eq!(
            kernel.forwarding(hand).map(|f| f.target),
            Some(DropTarget::Window)
        );
        assert_eq!(kernel.carry(hand).map(|c| c.over), Some(Some(other)));
    }

    /// 画面同士の移動では複製の表示を出さない（OS のドラッグ絵が映像に入るため）。落下自体は届く。
    #[test]
    fn a_screen_to_screen_drag_shows_no_preview_but_still_drops() {
        use crate::vr::{Quat, Vec3};
        use desktop::{Frame, Status, Update};
        let (mut kernel, id, control) = setup();
        kernel.desktop_panels.get_mut(&id).unwrap().source =
            Some(desktop::mock::source("screen", SourceKind::Screen));
        let other = kernel
            .add_panel(
                "other",
                crate::Pose::new(Vec3::new(1.5, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(other, PanelCommand::Animated(false));
        let (stream, onto) = desktop::mock::stream();
        kernel.set_desktop_stream(other, stream).unwrap();
        onto.publish(Update {
            status: Status::Streaming,
            frame: Some(std::sync::Arc::new(
                Frame::new(4, 2, vec![128; 32]).unwrap(),
            )),
        });
        kernel.tick();
        kernel.desktop_panels.get_mut(&other).unwrap().source =
            Some(desktop::mock::source("screen", SourceKind::Screen));
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let outside = Vec2::new(size.x * 2.0, origin.y);
        let other_panel = kernel.desktop_panels.remove(&other).unwrap();
        {
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(!route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event: PointerEvent::Down { pos: origin },
                },
                None,
                size,
                0.0,
                false,
            ));
            panel.contacts[index(hand)] = Some(origin);
        }
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("hello".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        {
            let onto_stream = other_panel.stream.as_ref().unwrap();
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            let over = ((other, Vec2::new(0.5, 0.5)), onto_stream);
            assert!(route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event: PointerEvent::Move { pos: outside },
                },
                Some(over),
                size,
                0.0,
                false,
            ));
        }
        kernel.desktop_panels.insert(other, other_panel);
        assert_eq!(kernel.forwarding(hand), None, "画面同士では表示しない");
        assert!(kernel.carry(hand).is_none());
        let other_panel = kernel.desktop_panels.remove(&other).unwrap();
        {
            let onto_stream = other_panel.stream.as_ref().unwrap();
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            let over = ((other, Vec2::new(0.5, 0.5)), onto_stream);
            assert!(route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event: PointerEvent::Up { pos: outside },
                },
                Some(over),
                size,
                0.0,
                false,
            ));
        }
        let drags = control.drags();
        let drops: Vec<_> = drags
            .iter()
            .filter(|(t, target)| *target == Some(1) && t.phase == TouchPhase::Up)
            .collect();
        assert_eq!(drops.len(), 1, "行き先の画面へ届く: {drags:?}");
    }

    #[test]
    fn releasing_within_the_edge_margin_does_not_start_forwarding() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let margin = 4.0;
        let at_edge = Vec2::new(size.x + margin, origin.y);
        let dispatch = |kernel: &mut Kernel<vr::mock::MockBackend>, event| {
            route(
                |_| PickedGame::One(42),
                kernel.desktop_panels.get_mut(&id).unwrap(),
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                margin,
                false,
            )
        };

        assert!(!dispatch(&mut kernel, PointerEvent::Down { pos: origin }));
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("selection".into()),
                ..Default::default()
            }),
            1
        );
        kernel.poll_forward_with(|_, _| PickedGame::One(42));

        assert!(!dispatch(&mut kernel, PointerEvent::Move { pos: at_edge }));
        assert!(kernel.forwarding(hand).is_none());
        assert!(!dispatch(&mut kernel, PointerEvent::Up { pos: at_edge }));
        assert!(control.typed().is_empty());
    }

    #[test]
    fn pressing_again_cancels_the_old_release_before_its_selection_arrives() {
        let (mut kernel, id, control) = setup();
        let size = kernel.face(id);
        let hand = Hand::Right;
        let origin = size * 0.5;
        let out = Vec2::new(size.x * 2.0, origin.y);
        let panel = kernel.desktop_panels.get_mut(&id).unwrap();
        let dispatch = |panel: &mut DesktopPanel, event| {
            route(
                |_| PickedGame::One(42),
                panel,
                &UiEvent {
                    panel: id,
                    hand,
                    event,
                },
                None,
                size,
                0.0,
                false,
            )
        };

        assert!(!dispatch(panel, PointerEvent::Down { pos: origin }));
        panel.contacts[index(hand)] = Some(origin);
        assert!(dispatch(panel, PointerEvent::Move { pos: out }));
        assert!(dispatch(panel, PointerEvent::Up { pos: out }));

        assert!(!dispatch(panel, PointerEvent::Down { pos: origin }));
        assert_eq!(
            control.touches(),
            [touch(hand, TouchPhase::Cancel, origin / size)]
        );
        assert!(panel.contacts[index(hand)].is_none());
        assert_eq!(
            control.answer_selection(&Selection {
                text: Some("selection".into()),
                ..Default::default()
            }),
            2
        );
        kernel.poll_forward_with(|_, _| PickedGame::One(42));
        assert!(control.typed().is_empty());
        assert!(control.touches().is_empty());
        assert!(kernel.forwarding(hand).is_none());
    }

    #[test]
    fn unidentified_openxr_clients_are_not_used_for_forwarding() {
        fn windows(_: &[u32]) -> Option<Option<u32>> {
            panic!("no identified candidates to query");
        }
        assert_eq!(pick_game(None, windows), PickedGame::None);
        assert_eq!(pick_game(Some(&[]), windows), PickedGame::None);
        assert_eq!(pick_game(Some(&[10]), |_| None), PickedGame::Pending);
        assert_eq!(
            pick_game(Some(&[10]), |_| Some(Some(10))),
            PickedGame::One(10)
        );
    }

    #[test]
    fn the_game_is_the_only_candidate_with_a_window() {
        let windows = |pid: u32| Some(pid == 30);
        assert_eq!(pick_window(&[10, 20, 30], windows), Some(Some(30)));
        assert_eq!(pick_window(&[10, 20], windows), Some(None));
        assert_eq!(pick_window(&[30, 40], |_| Some(true)), Some(None));
        let pending = |pid: u32| if pid == 10 { None } else { Some(true) };
        assert_eq!(pick_window(&[10, 20], pending), None);
        assert_eq!(pick_window(&[20, 10], pending), None);
    }
}
