//! 配信で押したまま、取得元の面の外へ運ぶドラッグ（[`Kernel::forwarding`]）。
//!
//! 別の配信の面を指している間は、その取得元の座標へ操作を送る。離せば、アプリと OS のドラッグ＆ドロップがそのまま
//! 行われる。何も無い所で離すと、実行中のゲーム（OpenVR だけが分かる）へ送る。選択した文字は、取得元の操作を取り消して
//! 入力する。ファイルや画像などの項目は、ドラッグしたままゲームのウィンドウへ運んで離す。取得元のドラッグは離すまで
//! 保つので、行き先は離した所で決まる。
//!
//! アプリはドラッグ中には問い合わせに応答しないことがあるので、選択は押した時点で読んでおく。Linux では、項目かは
//! 押した時点では分からないので、面の外へ運んでいる間に、アプリのドラッグの中身で確かめる。

use super::*;
use desktop::{Icon, Selection};
use std::sync::mpsc::{Receiver, TryRecvError};

/// 面の外へ出たとみなす、面の端からの距離（m）。端の近くまで選択する操作では始めない。
const MARGIN: f32 = 0.04;
/// 押してから選択の読み取りを待つ上限。ゲームがあれば、読み終えるまで面の外への移動を送らないので、応答しない
/// アプリで長く止めない。
const READ_WAIT: Duration = Duration::from_secs(1);
/// 面の外で離してから、ゲームの照会を待つ上限。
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
    /// 指している別の配信と、その位置（面の幅・高さは 1。面の外のポップアップも含む）。
    over: Option<(PanelId, Vec2)>,
    /// 取得元のポップアップなど、親の面の外でも取得元を指している。
    on_source: bool,
    /// 面の外へ出たか、別の配信を指した（ここから、運んでいるものを表示する）。
    crossed: bool,
    /// 送る可能性があるまま、確定する前にトリガーを何も無い所で離した（確定後に送る）。
    released: Option<Instant>,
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
}

impl Carried {
    /// 何も無い所で離すと、ゲームへ送る。
    fn sends(&self) -> bool {
        self.game == Some(true) && (self.item || self.text.is_some())
    }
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
        self.released.is_some_and(|at| at.elapsed() >= GAME_WAIT)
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
                State::Read(carried) => {
                    carried.game != Some(false) && (carried.item || carried.text.is_some())
                }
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
}

impl PickedGame {
    /// ゲームの有無だけにする（照会中は `None`）。
    fn flag(self) -> Option<bool> {
        match self {
            PickedGame::One(_) => Some(true),
            PickedGame::None => Some(false),
            PickedGame::Pending => None,
        }
    }
}

/// 実行中のゲームのプロセス ID。ランタイムが 1 つに決めて知らせる（OpenVR）か、候補が 1 つだけのときはそれ。OpenXR は
/// ほかのオーバーレイも候補に入るので、複数のときは、ウィンドウを持つものがちょうど 1 つの場合だけ決める。
/// 決められない場合は送らない（別のアプリへ文字を入力しないため）。照会中の候補がある間も決めない
/// （未確認を「ウィンドウなし」として数えると、sway のゲームより別の候補を選んでしまうため）。
fn picked_game(vr: &mut dyn VrBackend) -> PickedGame {
    pick_game(&vr.scene_apps(), desktop::window_presence)
}

fn pick_game(candidates: &[u32], window: impl Fn(u32) -> Option<bool>) -> PickedGame {
    match candidates {
        [] => PickedGame::None,
        [only] => PickedGame::One(*only),
        many => {
            let mut windowed = None;
            for &pid in many {
                match window(pid) {
                    Some(true) => {
                        if windowed.is_some() {
                            return PickedGame::None;
                        }
                        windowed = Some(pid);
                    }
                    Some(false) => {}
                    None => return PickedGame::Pending,
                }
            }
            match windowed {
                Some(pid) => PickedGame::One(pid),
                None => PickedGame::None,
            }
        }
    }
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

/// ゲームへ送る。文字は、取得元の操作を取り消して入力する。押した点へ戻してから取り消すのは、選択した文字をドラッグ
/// しているアプリが、端へ移動させないようにするため。項目は、取得元の操作をゲームのウィンドウへ運んで離す。
fn send_to_game(
    picked: PickedGame,
    stream: &Stream,
    contact: &mut Option<Vec2>,
    f: &Forward,
    carried: &Carried,
    size: Vec2,
) -> bool {
    let game = match picked {
        PickedGame::One(pid) => Some(pid),
        PickedGame::None => None,
        PickedGame::Pending => return false,
    };
    if game.is_none() {
        logger::warn!("the game closed before it was sent");
    }
    let held = contact.take().is_some();
    let origin = f.origin / size;
    if carried.item
        && let Some(game) = game
        && held
    {
        check(stream.drop_into(touch(f.hand, TouchPhase::Up, origin), game));
        return true;
    }
    if held {
        check(stream.touch(touch(f.hand, TouchPhase::Move, origin)));
        check(stream.touch(touch(f.hand, TouchPhase::Cancel, origin)));
    }
    if let (Some(text), Some(game)) = (&carried.text, game) {
        stream.type_into(game, text);
    }
    true
}

impl<B: VrBackend> Kernel<B> {
    /// `hand` が指先で運んでいるもの。表示は UI 層が描く（`Pointer::Drag` のパネル）。
    pub fn forwarding(&self, hand: Hand) -> Option<Forwarding> {
        self.desktop_panels.iter().find_map(|(&id, p)| {
            let f = p
                .forward
                .as_ref()
                .filter(|f| f.hand == hand && f.carrying())?;
            let State::Read(carried) = &f.state else {
                return None;
            };
            let target = match f.over {
                Some(_) => DropTarget::Window,
                None if !carried.sends() => DropTarget::Window,
                None if !f.on_source && outside(f.pos, self.face(id), 0.0) => DropTarget::Game,
                None => DropTarget::Cancel,
            };
            Some(Forwarding {
                text: carried.text.clone(),
                image: carried.image.clone(),
                target,
            })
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
            || picked_game(vr),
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
        self.poll_forward_with(|vr| picked_game(vr));
    }

    fn poll_forward_with(&mut self, mut pick: impl FnMut(&mut B) -> PickedGame) {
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
            let just_read = if let State::Reading {
                selection,
                since,
                game,
            } = &mut f.state
            {
                let selection = match selection.try_recv() {
                    Ok(selection) => selection,
                    Err(TryRecvError::Empty) if since.elapsed() < READ_WAIT => {
                        if game.is_none() {
                            *game = pick(vr).flag();
                        }
                        continue;
                    }
                    Err(_) => Selection::default(),
                };
                let mut carried = Carried {
                    game: *game,
                    text: selection.text.map(Into::into),
                    image: selection.image.map(Arc::new),
                    item: selection.item,
                };
                if f.crossed {
                    observe(&mut carried, stream);
                }
                f.state = State::Read(carried);
                true
            } else {
                false
            };
            let State::Read(carried) = &mut f.state else {
                unreachable!();
            };
            let unknown = carried.game.is_none();
            let picked = (unknown || (f.released.is_some() && carried.sends())).then(|| pick(vr));
            if unknown {
                carried.game = picked.and_then(PickedGame::flag);
            }
            if f.released.is_some() {
                if carried.game.is_none() {
                    continue;
                }
                if carried.sends() {
                    let State::Read(carried) = &f.state else {
                        unreachable!();
                    };
                    if !send_to_game(
                        picked.expect("game queried for release"),
                        stream,
                        contact,
                        f,
                        carried,
                        size,
                    ) {
                        continue;
                    }
                } else if contact.take().is_some() {
                    check(stream.touch(touch(f.hand, TouchPhase::Up, f.pos / size)));
                }
                panel.forward = None;
            } else if (just_read || unknown)
                && carried.game.is_some()
                && f.crossed
                && !carried.sends()
                && f.over.is_none()
            {
                // 送るものが無ければ、止めていた移動を届ける。
                check(stream.touch(touch(f.hand, TouchPhase::Move, f.pos / size)));
            }
        }
    }

    /// `hand` の指先に出す表示。取得元の面の中（取り消す場所）では出さない。
    fn carry(&self, hand: Hand) -> Option<Carry> {
        let forwarding = self
            .forwarding(hand)
            .filter(|f| f.target != DropTarget::Cancel)?;
        let source = self.desktop_panels.iter().find_map(|(&id, p)| {
            p.forward
                .as_ref()
                .is_some_and(|f| f.hand == hand)
                .then_some(id)
        })?;
        let panel = self.overlay.panel(source);
        // 取得元の面と同じ距離（頭から面まで）に置く。
        let distance = (panel.pose.position - self.overlay.hmd().position)
            .length()
            .clamp(0.5, 3.0);
        // 別の配信へ運ぶ選択部分の絵は、取得元の面と同じ縮尺のまま（距離に比例させない）。
        Some(match (forwarding.target, &forwarding.image) {
            (DropTarget::Window, Some(_)) => Carry {
                width: CARD_PX * panel.size.x / panel.resolution.0 as f32,
                distance,
                relative: false,
            },
            _ => Carry {
                width: CARD_WIDTH,
                distance,
                relative: true,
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
    mut pick: impl FnMut() -> PickedGame,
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
            over: None,
            on_source: false,
            crossed: false,
            released: None,
            state: State::Reading {
                selection: stream.selection((pos / size).into()),
                since: Instant::now(),
                game: pick().flag(),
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
            if let Some(((_, at), onto)) = over {
                check(stream.drag_to(touch_at(f.hand, TouchPhase::Move, at), onto));
                return true;
            }
            f.holds() && outside(pos, margin)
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
                match &mut f.state {
                    // ゲームが確定していない間も離しを保留し、確定後に送る。
                    State::Reading { game, .. } if *game != Some(false) => {
                        f.released = Some(Instant::now());
                        return true;
                    }
                    State::Reading { .. } => {}
                    // 離す直前に、項目かどうかを最新の状態で確かめる（最後の Move の後の変化を取り落とさない）。
                    State::Read(carried) => observe(carried, stream),
                }
                if let State::Read(carried) = &f.state {
                    if carried.game.is_none() {
                        f.released = Some(Instant::now());
                        return true;
                    }
                    if carried.sends() {
                        if send_to_game(pick(), stream, contact, f, carried, size) {
                            panel.forward = None;
                        } else {
                            f.released = Some(Instant::now());
                        }
                        return true;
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
    fn a_pending_release_is_sent_only_if_the_game_is_found_before_the_deadline() {
        for expired in [false, true] {
            let (mut kernel, id, control) = setup();
            let size = kernel.face(id);
            let hand = Hand::Right;
            let origin = size * 0.5;
            let outside = Vec2::new(size.x * 2.0, origin.y);
            let event = |event| UiEvent {
                panel: id,
                hand,
                event,
            };
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(!route(
                || PickedGame::One(42),
                panel,
                &event(PointerEvent::Down { pos: origin }),
                None,
                size,
                0.0,
                false,
            ));
            panel.contacts[index(hand)] = Some(origin);
            assert!(route(
                || PickedGame::One(42),
                panel,
                &event(PointerEvent::Move { pos: outside }),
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
            kernel.poll_forward_with(|_| PickedGame::One(42));

            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert!(route(
                || PickedGame::Pending,
                panel,
                &event(PointerEvent::Up { pos: outside }),
                None,
                size,
                0.0,
                false,
            ));
            assert!(route(
                || PickedGame::Pending,
                panel,
                &event(PointerEvent::Leave),
                None,
                size,
                0.0,
                false,
            ));
            kernel.poll_forward_with(|_| PickedGame::Pending);
            let panel = kernel.desktop_panels.get_mut(&id).unwrap();
            assert_eq!(panel.contacts[index(hand)], Some(origin));
            assert!(control.touches().is_empty());
            assert!(control.typed().is_empty());

            if expired {
                panel.forward.as_mut().unwrap().released = Some(Instant::now() - GAME_WAIT);
            }
            kernel.poll_forward_with(|_| PickedGame::One(42));
            let panel = &kernel.desktop_panels[&id];
            assert!(panel.forward.is_none());
            assert!(panel.contacts[index(hand)].is_none());
            let phases: Vec<_> = control.touches().iter().map(|t| t.phase).collect();
            if expired {
                assert_eq!(phases, [TouchPhase::Cancel]);
                assert!(control.typed().is_empty());
            } else {
                assert_eq!(phases, [TouchPhase::Move, TouchPhase::Cancel]);
                assert_eq!(control.typed(), [(42, "hello".into())]);
            }
        }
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
            || PickedGame::Pending,
            panel,
            &event(PointerEvent::Down { pos: origin }),
            None,
            size,
            0.0,
            false,
        );
        panel.contacts[index(hand)] = Some(origin);
        assert!(route(
            || PickedGame::Pending,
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
        kernel.poll_forward_with(|_| PickedGame::Pending);
        assert!(control.touches().is_empty());
        kernel.poll_forward_with(|_| PickedGame::None);
        let touches = control.touches();
        assert_eq!(touches.len(), 1);
        assert_eq!((touches[0].phase, touches[0].x), (TouchPhase::Move, 1.0));
        kernel.poll_forward_with(|_| PickedGame::None);
        assert!(control.touches().is_empty());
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
                || PickedGame::One(42),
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
        kernel.poll_forward_with(|_| PickedGame::One(42));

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
                || PickedGame::One(42),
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
        kernel.poll_forward_with(|_| PickedGame::One(42));
        assert!(control.typed().is_empty());
        assert!(control.touches().is_empty());
        assert!(kernel.forwarding(hand).is_none());
    }

    #[test]
    fn the_game_is_the_only_candidate_with_a_window() {
        let windows = |pid: u32| Some(pid == 30);
        assert_eq!(pick_game(&[], windows), PickedGame::None);
        // ランタイムが 1 つに決めて知らせたもの（OpenVR）は、そのまま使う。
        assert_eq!(pick_game(&[10], |_| None), PickedGame::One(10));
        // ほかのオーバーレイ（ウィンドウなし）が混ざっても、ウィンドウを持つ 1 つに決まる。
        assert_eq!(pick_game(&[10, 20, 30], windows), PickedGame::One(30));
        // 決められないときは送らない（別のアプリへ文字を入力しないため）。
        assert_eq!(pick_game(&[10, 20], windows), PickedGame::None);
        assert_eq!(pick_game(&[30, 40], |_| Some(true)), PickedGame::None);
        // 照会中の候補（`None`）がある間は、ほかにウィンドウを持つ候補があっても決めない。
        // 未確認を「なし」と数えると、sway のゲームではなく別の候補へ送ってしまう。
        let pending = |pid: u32| if pid == 10 { None } else { Some(true) };
        assert_eq!(pick_game(&[10, 20], pending), PickedGame::Pending);
        assert_eq!(pick_game(&[20, 10], pending), PickedGame::Pending);
        assert_eq!(pick_game(&[10, 20], |_| None), PickedGame::Pending);
    }
}
