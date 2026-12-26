//! ミラーリングで押したまま、キャプチャー元の面の外へ運ぶドラッグ。
//!
//! 別のミラーリングの面を指している間は、そのキャプチャー元の座標へ操作を送る。離せば、アプリと OS のドラッグ＆ドロップがそのまま
//! 行われる。何も無い所で離すと、実行中のゲームへ送る。選択した文字は、キャプチャー元の操作を取り消して
//! 入力する。ファイルや画像などの項目は、ドラッグしたままゲームのウィンドウへ運んで離す。キャプチャー元のドラッグは離すまで
//! 保つので、行き先は離した所で決まる。
//!
//! アプリはドラッグ中には問い合わせに応答しないことがあるので、選択は押した時点で読んでおく。Linux では、項目かは
//! 押した時点では分からないので、面の外へ運んでいる間に、アプリのドラッグの内容で確認する。

mod target;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use kernel::desktop::{self, Icon, Selection, SourceKind, Stream, TouchPhase};
use kernel::overlay::{Carry, PointerEvent};
use kernel::{Hand, PanelId, StreamGesture, StreamInput, Streams, Vec2, VrBackend, touch};
use target::{GameQuery, PickedGame, blockable, picked_game};

/// 面の外へ出たとみなす、面の端からの距離（m）。端の近くまで選択する操作では始めない。
const MARGIN: f32 = 0.04;
/// 選択の読み取り中でもドラッグの内容を確認し始めるまでの時間。選択の受信は続ける。
const READ_WAIT: Duration = Duration::from_secs(1);
/// 面の外で離してから、選択とゲームの照会を待つ上限。
const GAME_WAIT: Duration = Duration::from_secs(5);
/// 表示をやめてから幅を保つ時間。表示のフェードアウトより長くする。
const FADE_OUT: Duration = Duration::from_millis(400);
/// 指先に出す表示の、頭から 1m 先での幅（m）。頭からの距離に比例して大きくする（ナビゲーションバーと同じ）。
const CARD_WIDTH: f32 = 0.375;
/// 表示を描画するパネルのピクセル数（`Pointer::Drag` のパネル）。選択部分の画像は、キャプチャー元の面と同じ縮尺で出す。
const CARD_PX: f32 = 400.0;

/// 指先で運んでいるもの（[`GameDrag::carried`]）。
#[derive(Debug, Clone)]
pub struct Forwarding {
    pub text: Option<Arc<str>>,
    /// 選択部分の見た目。
    pub image: Option<Arc<Icon>>,
    pub target: DropTarget,
}

impl PartialEq for Forwarding {
    /// 同じ `Arc` の画像は同じ内容とみなす（毎フレーム比べるので、ピクセルまで比べない）。
    fn eq(&self, other: &Self) -> bool {
        let same_image = match (&self.image, &other.image) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (a, b) => a.is_none() && b.is_none(),
        };
        self.target == other.target && self.text == other.text && same_image
    }
}

/// 今離すとどうなるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// ウィンドウの操作がそのまま続く（別のミラーリングへのドロップを含む）。選択部分の複製だけを出す。
    Window,
    /// ゲームへ送る。
    Game,
    /// ゲームへ送るのを取り消す（取得元の面の中）。
    Cancel,
}

/// ミラーリングから文字やファイルを運ぶドラッグ。
#[derive(Debug, Default)]
pub struct GameDrag {
    /// キャプチャー元のパネルごとの、押している操作。
    drags: HashMap<PanelId, Forward>,
    /// 内容をゲームへ送ったキャプチャー元（[`Self::take_drops`]）。
    drops: Vec<PanelId>,
    /// 手ごとの、指先の表示と、表示をやめた時刻。
    shown: HashMap<Hand, (Carry, Option<Instant>)>,
    blocked: bool,
    checking: bool,
}

#[derive(Debug)]
struct Forward {
    hand: Hand,
    /// 押した点と、今指している点（キャプチャー元のピクセル。面の外も含む）。
    origin: Vec2,
    pos: Vec2,
    /// ゲームへ送る可能性があるため、キャプチャー元に通知していない面外への移動。
    held_move: Option<Vec2>,
    /// 指している別のミラーリング。
    over: Option<PanelId>,
    /// 画面のミラーリングから、別の画面のミラーリングを指している。
    between_screens: bool,
    /// キャプチャー元の外（面の外で、キャプチャー元のメニューの上でもない所）を指している。
    beyond: bool,
    /// 面の外へ出たか、別のミラーリングを指した（ここから、運んでいるものを表示する）。
    crossed: bool,
    /// 離した時刻と送信先。照会中は送信先がまだ無い。
    released: Option<(Instant, Option<u32>)>,
    lookup: GameQuery,
    state: State,
}

#[derive(Debug)]
enum State {
    /// 押した所の選択を読んでいる。`game` は押したときのゲームの有無（照会中は `None`）。
    Reading {
        selection: Receiver<Selection>,
        since: Instant,
        game: Option<bool>,
    },
    Read(Carried),
}

#[derive(Debug, Default)]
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
    /// ゲームへ送れる内容があるか。行き先は離したときに決める。
    fn sends(&self) -> bool {
        self.item || self.text.is_some()
    }

    fn may_send(&self) -> bool {
        self.sends() || self.late.is_some()
    }

    /// ドラッグを始めたアプリの画像と、運んでいる内容がファイルかを取り込む。
    fn observe(&mut self, stream: &Stream) {
        if self.image.is_none() {
            self.image = stream.drag_image().map(Arc::new);
        }
        // ファイルのドラッグなら、残っていた選択の文字は送らない。
        if !self.item && stream.dragging_item() {
            self.item = true;
            self.text = None;
        }
    }
}

impl Forward {
    fn release_expired(&self) -> bool {
        (self.released).is_some_and(|(at, _)| at.elapsed() >= GAME_WAIT)
    }

    /// 面の外への移動を取得元へ送らずに保つ。ゲームの照会が未確定の間も保ち、確定後に送れるようにする。
    fn holds(&self) -> bool {
        self.crossed
            && match &self.state {
                State::Reading { game, .. } => *game != Some(false),
                State::Read(carried) => carried.game != Some(false) && carried.may_send(),
            }
    }

    /// 運んでいる内容（面の外へ出て、内容が分かっているとき）。
    fn carried(&self) -> Option<&Carried> {
        match &self.state {
            State::Read(c) if self.crossed => {
                (c.text.is_some() || c.image.is_some() || c.item).then_some(c)
            }
            _ => None,
        }
    }

    /// 選択を受け取る。送れる内容が今そろったら `Some(true)`、まだ届かなければ `None`。
    fn read_selection(&mut self, stream: &Stream) -> Option<bool> {
        match &mut self.state {
            State::Reading {
                selection: rx,
                since,
                game,
            } => {
                let (selection, timed_out) = match rx.try_recv() {
                    Ok(selection) => (selection, false),
                    Err(TryRecvError::Empty) if since.elapsed() < READ_WAIT => return None,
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
                if self.crossed {
                    carried.observe(stream);
                }
                let sends = carried.sends();
                self.state = State::Read(carried);
                Some(sends)
            }
            // 上限を超えて遅れた選択が届いたら、空きを埋めて（表示と転送に）使う。
            State::Read(carried) => match carried.late.as_ref().map(Receiver::try_recv) {
                Some(Ok(selection)) => {
                    let before = carried.sends();
                    carried.late = None;
                    if !carried.item && carried.text.is_none() {
                        carried.text = selection.text.map(Into::into);
                    }
                    if carried.image.is_none() {
                        carried.image = selection.image.map(Arc::new);
                    }
                    carried.item |= selection.item;
                    let sendable = !before && carried.sends();
                    if self.crossed {
                        carried.observe(stream);
                    }
                    Some(sendable)
                }
                Some(Err(TryRecvError::Disconnected)) => {
                    carried.late = None;
                    Some(false)
                }
                _ => Some(false),
            },
        }
    }

    /// 1 tick 進める。操作が終わったら `false`。内容をゲームへ送るか、送れずに解放したら `drops` に載せる。
    fn step(
        &mut self,
        source: PanelId,
        streams: &mut Streams,
        pick: &mut impl FnMut(&mut dyn VrBackend, Option<&mut GameQuery>) -> PickedGame,
        drops: &mut Vec<PanelId>,
    ) -> bool {
        let hand = self.hand;
        if streams.stream(source).is_none() || self.release_expired() {
            streams.cancel_contact(source, hand);
            return false;
        }
        let stream = streams.stream(source).expect("直前に確かめた");
        let Some(sendable) = self.read_selection(stream) else {
            return self.step_unread(source, streams, pick);
        };
        // 送れる内容が揃うより前に始めた照会の結果では、送信先を確定しない。
        if sendable && matches!(self.released, Some((_, None))) {
            self.lookup = GameQuery::default();
        }
        let State::Read(carried) = &mut self.state else {
            unreachable!("選択は読み終えている");
        };
        let Some((at, game)) = self.released else {
            if carried.game.is_none() {
                carried.game = pick(streams.vr, None).flag();
            }
            if !self.holds()
                && let Some(pos) = self.held_move.take()
            {
                streams.move_contact(source, hand, pos);
            }
            return true;
        };
        if carried.may_send() {
            // 選択が届く前に確定した送信先は、届いてから新しく照会して同じか確認する。
            if game.is_some() && !carried.sends() {
                return true;
            }
            match (pick(streams.vr, Some(&mut self.lookup)), game) {
                (PickedGame::Pending, _) => return true,
                (PickedGame::One(pid), Some(game)) if pid != game => {}
                (PickedGame::One(pid), None) if !carried.sends() => {
                    self.released = Some((at, Some(pid)));
                    self.lookup = GameQuery::default();
                    return true;
                }
                (PickedGame::One(pid), _) => {
                    send_to_game(pid, streams, source, hand, self.origin, carried);
                    drops.push(source);
                }
                // 遅れた選択がまだ届かない間は、届いてから案内するか決める（`GAME_WAIT` まで待つ）。
                (PickedGame::Blocked, None) if !carried.sends() => return true,
                (PickedGame::Blocked, None) => {
                    abandon(streams, source, hand, self.origin, carried);
                    drops.push(source);
                }
                (PickedGame::Blocked, Some(_)) | (PickedGame::None, _) => {}
            }
        }
        streams.release_contact(source, hand, self.pos);
        false
    }

    /// 選択がまだ届かない間の1 tick。操作が終わったら `false`。
    fn step_unread(
        &mut self,
        source: PanelId,
        streams: &mut Streams,
        pick: &mut impl FnMut(&mut dyn VrBackend, Option<&mut GameQuery>) -> PickedGame,
    ) -> bool {
        let State::Reading { game, .. } = &mut self.state else {
            return true;
        };
        match self.released {
            Some((at, None)) => match pick(streams.vr, Some(&mut self.lookup)) {
                PickedGame::One(pid) => {
                    self.released = Some((at, Some(pid)));
                    // 選択が届いたら、新しい一覧で同じ送信先かを確認する。
                    self.lookup = GameQuery::default();
                }
                PickedGame::Pending | PickedGame::Blocked => {}
                PickedGame::None => {
                    streams.release_contact(source, self.hand, self.pos);
                    return false;
                }
            },
            None if game.is_none() => *game = pick(streams.vr, None).flag(),
            _ => {}
        }
        true
    }
}

/// `pos` が、`size` ピクセルの面から `margin` ピクセルより外にある。
fn outside(pos: Vec2, size: Vec2, margin: f32) -> bool {
    pos.cmplt(Vec2::splat(-margin)).any() || pos.cmpgt(size + Vec2::splat(margin)).any()
}

fn check(result: Result<(), desktop::Error>) {
    if let Err(error) = result {
        logger::warn!("desktop input failed", error = error);
    }
}

/// 取得元の操作を、押した点へ戻して取り消す。選択した文字をドラッグしているアプリが、端へ移動させないようにするため。
fn undo_press(streams: &mut Streams, source: PanelId, hand: Hand, origin: Vec2) {
    let at = origin / streams.size(source);
    if streams.take_contact(source, hand).is_some()
        && let Some(stream) = streams.stream(source)
    {
        check(stream.touch(touch(hand, TouchPhase::Move, at)));
        check(stream.touch(touch(hand, TouchPhase::Cancel, at)));
    }
}

/// 拡張が無く、ゲームへ送れないときの離し方。文字は、入力せずに取得元の操作を取り消す。項目は何もせず、取得元の操作を
/// そのまま離す。
fn abandon(streams: &mut Streams, source: PanelId, hand: Hand, origin: Vec2, carried: &Carried) {
    if !carried.item {
        undo_press(streams, source, hand, origin);
    }
}

/// ゲームへ送る。文字は、取得元の操作を取り消して入力する。項目は、取得元の操作をゲームのウィンドウへ運んで離す。
fn send_to_game(
    game: u32,
    streams: &mut Streams,
    source: PanelId,
    hand: Hand,
    origin: Vec2,
    carried: &Carried,
) {
    if carried.item && streams.take_contact(source, hand).is_some() {
        let at = (origin / streams.size(source)).clamp(Vec2::ZERO, Vec2::ONE);
        if let Some(stream) = streams.stream(source) {
            check(stream.drop_into(touch(hand, TouchPhase::Up, at), game));
        }
        return;
    }
    undo_press(streams, source, hand, origin);
    if let Some(text) = &carried.text
        && let Some(stream) = streams.stream(source)
    {
        stream.type_into(game, text);
    }
}

impl GameDrag {
    /// 内容をゲームへ送った（送れずに解放した場合を含む）キャプチャー元のパネル。取り出すと空になる。画面が、送れない環境で案内を出す。
    pub fn take_drops(&mut self) -> Vec<PanelId> {
        std::mem::take(&mut self.drops)
    }

    /// ミラーリングを押している操作があるか。
    pub fn active(&self) -> bool {
        !self.drags.is_empty()
    }

    /// 送信先のゲームを特定できないか（GNOME で拡張が動いていない）。`true` の間、運んだ内容はゲームへ送るものとして表示し、
    /// 離すと送らずに [`Self::take_drops`] へ載せる（画面が案内を出す）。ドラッグの途中で `true` になったときは、
    /// 送信先がないと決めていた運び（ゲームの照会は拡張が動いていないと確定しない）も、送るものとして扱い直す。
    pub fn set_blocked(&mut self, blocked: bool) {
        if blocked && !self.blocked {
            for f in self.drags.values_mut() {
                match &mut f.state {
                    State::Reading { game, .. } => *game = Some(true),
                    State::Read(carried) => carried.game = Some(true),
                }
            }
        }
        self.blocked = blocked;
    }

    /// 送信先のゲームを特定できるかを確認している間か（GNOME の拡張が動いているかの、最初の確認が終わっていない）。
    /// `true` の間、送信先が見つからなくても、離した操作を捨てずに保持する。結果は [`Self::set_blocked`] で受け取る。
    pub fn set_checking(&mut self, checking: bool) {
        self.checking = checking;
    }

    /// `hand` が指先で運んでいるもの。画面が描画する（`Pointer::Drag` のパネル）。
    /// 画面同士の移動では出さない。OS が描画するドラッグの画像がマウスカーソルに追従して映像に入るため、複製は要らない。
    pub fn carried(&self, hand: Hand) -> Option<Forwarding> {
        self.carried_from(hand).map(|(_, _, f)| f)
    }

    fn carried_from(&self, hand: Hand) -> Option<(PanelId, &Forward, Forwarding)> {
        self.drags.iter().find_map(|(&id, f)| {
            let carried = (f.carried()).filter(|_| f.hand == hand && !f.between_screens)?;
            let target = match f.over {
                Some(_) => DropTarget::Window,
                None if carried.game != Some(true) || !carried.sends() => DropTarget::Window,
                None if f.beyond => DropTarget::Game,
                None => DropTarget::Cancel,
            };
            let forwarding = Forwarding {
                text: carried.text.clone(),
                image: carried.image.clone(),
                target,
            };
            Some((id, f, forwarding))
        })
    }

    /// `hand` の指先に出す表示。取得元の面の中（取り消す場所）では出さない。
    fn carry(&self, hand: Hand, streams: &Streams) -> Option<Carry> {
        let (source, f, forwarding) = self.carried_from(hand)?;
        if forwarding.target == DropTarget::Cancel {
            return None;
        }
        let panel = streams.overlay.panel(source);
        // 取得元の面と同じ距離（頭から面まで）に置く。
        let distance = (panel.pose.position - streams.overlay.hmd().position)
            .length()
            .clamp(0.5, 3.0);
        // 別のミラーリングへ運ぶ選択部分の画像は、キャプチャー元の面と同じ縮尺のまま（距離に比例させない）。
        // 行き先のミラーリングパネルを指していれば表示はその面に吸着し、ゲームへ送るときは指先に浮く。
        let copied = forwarding.target == DropTarget::Window && forwarding.image.is_some();
        Some(Carry {
            width: if copied {
                CARD_PX * panel.size.x / panel.resolution.0 as f32
            } else {
                CARD_WIDTH
            },
            distance,
            relative: !copied,
            over: f.over,
        })
    }

    /// 運んでいる手の指先に、表示（`Pointer::Drag` のパネル）を出し、離したら消す。表示をやめても、フェードアウトが
    /// 終わるまで幅を保つ（描くのは画面）。
    fn show(&mut self, streams: &mut Streams) {
        for hand in [Hand::Left, Hand::Right] {
            let next = match (self.carry(hand, streams), self.shown.get(&hand)) {
                (Some(carry), _) => Some((carry, None)),
                (None, Some(&(carry, left))) => {
                    let left = left.unwrap_or_else(Instant::now);
                    (left.elapsed() < FADE_OUT).then_some((carry, Some(left)))
                }
                (None, None) => None,
            };
            streams
                .overlay
                .set_carry(hand, next.map(|(carry, _)| carry));
            match next {
                Some(next) => self.shown.insert(hand, next),
                None => self.shown.remove(&hand),
            };
        }
    }

    fn step_with(
        &mut self,
        streams: &mut Streams,
        mut pick: impl FnMut(&mut dyn VrBackend, Option<&mut GameQuery>) -> PickedGame,
    ) {
        let drops = &mut self.drops;
        self.drags
            .retain(|&source, f| f.step(source, streams, &mut pick, drops));
    }

    /// [`StreamGesture::input`] の本体。
    fn input_with(
        &mut self,
        streams: &mut Streams,
        input: &StreamInput,
        mut pick: impl FnMut(&mut dyn VrBackend, Option<&mut GameQuery>) -> PickedGame,
    ) -> bool {
        let (source, hand) = (input.event.panel, input.event.hand);
        let Some(stream) = streams.stream(source) else {
            return false;
        };
        if streams.hand(source) != Some(hand) {
            return false;
        }
        let size = streams.size(source);
        let margin = MARGIN * size.x / streams.overlay.panel(source).size.x;
        let outside = |pos, margin| !input.on_source && outside(pos, size, margin);
        if let PointerEvent::Down { pos } = input.event.event {
            let selection = stream.selection((pos / size).into());
            let forward = Forward {
                hand,
                origin: pos,
                pos,
                held_move: None,
                over: None,
                between_screens: false,
                beyond: false,
                crossed: false,
                released: None,
                lookup: GameQuery::default(),
                state: State::Reading {
                    selection,
                    since: Instant::now(),
                    game: pick(streams.vr, None).flag(),
                },
            };
            // 前の押下の選択を読み終える前に押し直したら、残した接点を取り消す。
            if self.drags.insert(source, forward).is_some() {
                streams.cancel_contact(source, hand);
            }
            return false;
        }
        let Some(f) = self.drags.get_mut(&source).filter(|f| f.hand == hand) else {
            return false;
        };
        // 離した後の入力（面を外れた通知を含む）は、確定するまで取得元へ送らない。
        if f.released.is_some() {
            if f.release_expired() {
                streams.cancel_contact(source, hand);
                self.drags.remove(&source);
            }
            return true;
        }
        // 指している別のミラーリングへ、キャプチャー元の接点を運ぶ。
        let drag_over = |streams: &Streams, phase| {
            if let Some((dest, at)) = input.over
                && let Some((from, onto)) = streams.stream(source).zip(streams.stream(dest))
            {
                check(from.drag_to(touch(hand, phase, at), onto));
            }
        };
        match input.event.event {
            PointerEvent::Move { pos } => {
                f.pos = pos;
                f.over = input.over.map(|(dest, _)| dest);
                let is_screen = |id| streams.kind(id) == Some(SourceKind::Screen);
                f.between_screens = f
                    .over
                    .is_some_and(|dest| is_screen(source) && is_screen(dest));
                f.beyond = outside(pos, 0.0);
                f.crossed |= input.over.is_some() || outside(pos, margin);
                if f.crossed
                    && let State::Read(carried) = &mut f.state
                {
                    carried.observe(stream);
                }
                let hold = input.over.is_none() && f.holds() && outside(pos, margin);
                f.held_move = hold.then_some(pos);
                drag_over(streams, TouchPhase::Move);
                hold || input.over.is_some()
            }
            PointerEvent::Up { pos } => {
                f.pos = pos;
                // 別のミラーリングの上で離した。そこへ落とす。
                if input.over.is_some() {
                    drag_over(streams, TouchPhase::Up);
                    streams.take_contact(source, hand);
                    self.drags.remove(&source);
                    return true;
                }
                if f.crossed && outside(pos, 0.0) {
                    // 離す直前に、項目かどうかを最新の状態で確認する。
                    if let State::Read(carried) = &mut f.state {
                        carried.observe(stream);
                    }
                    let carried = match &f.state {
                        State::Read(carried) => Some(carried),
                        State::Reading { .. } => None,
                    };
                    if carried.is_none_or(Carried::may_send) {
                        let ready = carried.filter(|c| c.sends());
                        match (pick(streams.vr, Some(&mut f.lookup)), ready) {
                            (PickedGame::One(pid), Some(carried)) => {
                                send_to_game(pid, streams, source, hand, f.origin, carried);
                                self.drops.push(source);
                                self.drags.remove(&source);
                                return true;
                            }
                            (PickedGame::One(pid), None) => {
                                f.released = Some((Instant::now(), Some(pid)));
                                f.lookup = GameQuery::default();
                                return true;
                            }
                            // 照会か、選択を読み終えるのを待って、案内を出すか決める。
                            (PickedGame::Pending, _) | (PickedGame::Blocked, None) => {
                                f.released = Some((Instant::now(), None));
                                return true;
                            }
                            (PickedGame::Blocked, Some(carried)) => {
                                abandon(streams, source, hand, f.origin, carried);
                                // 項目は、取得元の操作をそのまま離す。
                                let item = carried.item;
                                self.drops.push(source);
                                self.drags.remove(&source);
                                return !item;
                            }
                            (PickedGame::None, _) => {}
                        }
                    }
                }
                self.drags.remove(&source);
                false
            }
            // 面を指せなくなった（コントローラーを見失った、パネルを掴んだ）。
            PointerEvent::Leave => {
                self.drags.remove(&source);
                false
            }
            // 別のミラーリングの上と、ゲームへ送る文字を持って面の外にいる間の、ほかのボタンとスクロールは送らない。
            _ => input.over.is_some() || (f.holds() && outside(f.pos, margin)),
        }
    }
}

impl StreamGesture for GameDrag {
    fn input(&mut self, streams: &mut Streams, input: &StreamInput) -> bool {
        let (blocked, checking) = (self.blocked, self.checking);
        self.input_with(streams, input, |vr, query| {
            blockable(blocked, checking, picked_game(vr, query))
        })
    }

    fn step(&mut self, streams: &mut Streams) {
        let (blocked, checking) = (self.blocked, self.checking);
        self.step_with(streams, |vr, query| {
            blockable(blocked, checking, picked_game(vr, query))
        });
        self.show(streams);
    }

    fn interrupted(&mut self, panel: PanelId) {
        self.drags.remove(&panel);
    }

    fn hides_cursor(&self, panel: PanelId) -> bool {
        self.drags
            .get(&panel)
            .is_some_and(|f| f.carried().is_some())
    }
}

#[cfg(test)]
mod tests;
