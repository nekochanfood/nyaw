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
    /// 指している別の配信と、その面の上の位置（0〜1）。
    over: Option<(PanelId, Vec2)>,
    /// 面の外へ出たか、別の配信を指した（ここから、運んでいるものを表示する）。
    crossed: bool,
    state: State,
}

enum State {
    /// 押した所の選択を読んでいる。`game` は押したときにゲームが動いていた。`released` は、送る可能性があるまま、
    /// 読み終える前にトリガーを何も無い所で離した。
    Reading {
        selection: Receiver<Selection>,
        since: Instant,
        game: bool,
        released: bool,
    },
    Read(Carried),
}

#[derive(Default)]
struct Carried {
    text: Option<Arc<str>>,
    image: Option<Arc<Icon>>,
    /// 運んでいるのは文字の選択ではなく、ファイルや画像などの項目。
    item: bool,
    /// 押したときに、ゲームが動いていた。
    game: bool,
}

impl Carried {
    /// 何も無い所で離すと、ゲームへ送る。
    fn sends(&self) -> bool {
        self.game && (self.item || self.text.is_some())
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
    /// 面の外への移動を取得元へ送らずに保つ。
    fn holds(&self) -> bool {
        self.crossed
            && match &self.state {
                State::Reading { game, .. } => *game,
                State::Read(carried) => carried.sends(),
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
    let at = at.clamp(Vec2::ZERO, Vec2::ONE);
    Touch {
        id: index(hand) as u32,
        phase,
        x: at.x,
        y: at.y,
    }
}

/// 実行中のゲームのプロセス ID。ランタイムが 1 つに決めて知らせる（OpenVR）か、候補が 1 つだけのときはそれ。OpenXR は
/// ほかのオーバーレイも候補に入るので、複数のときは、ウィンドウを持つものがちょうど 1 つの場合だけ決める。
/// 決められない場合は送らない（別のアプリへ文字を入力しないため）。照会中の候補がある間も決めない
/// （未確認を「ウィンドウなし」として数えると、sway のゲームより別の候補を選んでしまうため）。
fn game(vr: &mut dyn VrBackend) -> Option<u32> {
    pick_game(&vr.scene_apps(), desktop::window_presence)
}

fn pick_game(candidates: &[u32], window: impl Fn(u32) -> Option<bool>) -> Option<u32> {
    match candidates {
        [] => None,
        [only] => Some(*only),
        many => {
            let mut windowed = None;
            for &pid in many {
                match window(pid) {
                    Some(true) => {
                        if windowed.is_some() {
                            return None;
                        }
                        windowed = Some(pid);
                    }
                    Some(false) => {}
                    None => return None,
                }
            }
            windowed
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
    vr: &mut dyn VrBackend,
    stream: &Stream,
    contact: &mut Option<Vec2>,
    f: &Forward,
    carried: &Carried,
    size: Vec2,
) {
    let game = game(vr);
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
        return;
    }
    if held {
        check(stream.touch(touch(f.hand, TouchPhase::Move, origin)));
        check(stream.touch(touch(f.hand, TouchPhase::Cancel, origin)));
    }
    if let (Some(text), Some(game)) = (&carried.text, game) {
        stream.type_into(game, text);
    }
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
                None if outside(f.pos, self.face(id), 0.0) => DropTarget::Game,
                None => DropTarget::Cancel,
            };
            Some(Forwarding {
                text: carried.text.clone(),
                image: carried.image.clone(),
                target,
            })
        })
    }

    fn face(&self, panel: PanelId) -> Vec2 {
        let (w, h) = self.overlay.panel(panel).resolution;
        Vec2::new(w as f32, h as f32)
    }

    /// 面の外へ運ぶドラッグの入力を処理する。`true` の入力は取得元へそのまま送らない。座標を面の中に収める前に呼ぶ。
    pub(super) fn route_forward(&mut self, event: &UiEvent) -> bool {
        let source = event.panel;
        // 指している別の配信。
        let over = self
            .overlay
            .drag_over(event.hand)
            .filter(|(id, _)| *id != source)
            .and_then(|(id, pos)| {
                let streaming = self
                    .desktop_panels
                    .get(&id)
                    .is_some_and(|p| p.stream.is_some() && p.status == Status::Streaming);
                streaming.then(|| (id, pos / self.face(id)))
            });
        let Some(size) = self
            .desktop_panels
            .contains_key(&source)
            .then(|| self.face(source))
        else {
            return false;
        };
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
        route(vr, panel, event, over.zip(onto), size, margin)
    }

    /// 読み終えた選択を反映する。
    pub(super) fn poll_forward(&mut self) {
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
            let State::Reading {
                selection,
                since,
                game,
                released,
            } = &f.state
            else {
                continue;
            };
            let selection = match selection.try_recv() {
                Ok(selection) => selection,
                Err(TryRecvError::Empty) if since.elapsed() < READ_WAIT => continue,
                Err(_) => Selection::default(),
            };
            let released = *released;
            let mut carried = Carried {
                game: *game,
                text: selection.text.map(Into::into),
                image: selection.image.map(Arc::new),
                item: selection.item,
            };
            if f.crossed {
                observe(&mut carried, stream);
            }
            let (w, h) = self.overlay.panel(id).resolution;
            let size = Vec2::new(w as f32, h as f32);
            let contact = &mut panel.contacts[index(f.hand)];
            if released {
                if carried.sends() {
                    send_to_game(vr, stream, contact, f, &carried, size);
                } else if contact.take().is_some() {
                    // 送るものが無いので、離した操作を届ける。
                    check(stream.touch(touch(f.hand, TouchPhase::Up, f.pos / size)));
                }
                panel.forward = None;
                continue;
            }
            // 送るものが無ければ、止めていた移動を届ける。
            if f.crossed && !carried.sends() && f.over.is_none() {
                check(stream.touch(touch(f.hand, TouchPhase::Move, f.pos / size)));
            }
            f.state = State::Read(carried);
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
    vr: &mut dyn VrBackend,
    panel: &mut DesktopPanel,
    event: &UiEvent,
    over: Option<((PanelId, Vec2), &Stream)>,
    size: Vec2,
    margin: f32,
) -> bool {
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
            crossed: false,
            state: State::Reading {
                selection: stream.selection((pos / size).into()),
                since: Instant::now(),
                game: game(vr).is_some(),
                released: false,
            },
        });
        return false;
    }
    let Some(f) = panel.forward.as_mut().filter(|f| f.hand == event.hand) else {
        return false;
    };
    // 離した後の入力（面を外れた通知を含む）は、読み終えるまで取得元へ送らない。
    if let State::Reading { released: true, .. } = f.state {
        return true;
    }
    match event.event {
        PointerEvent::Move { pos } => {
            f.pos = pos;
            f.over = over.map(|(at, _)| at);
            f.crossed |= over.is_some() || outside(pos, size, margin);
            if f.crossed
                && let State::Read(carried) = &mut f.state
            {
                observe(carried, stream);
            }
            if let Some(((_, at), onto)) = over {
                check(stream.drag_to(touch(f.hand, TouchPhase::Move, at), onto));
                return true;
            }
            f.holds() && outside(pos, size, margin)
        }
        PointerEvent::Up { pos } => {
            f.pos = pos;
            // 別の配信の上で離した。そこへ落とす。
            if let Some(((_, at), onto)) = over {
                check(stream.drag_to(touch(f.hand, TouchPhase::Up, at), onto));
                *contact = None;
                panel.forward = None;
                return true;
            }
            if f.crossed && outside(pos, size, 0.0) {
                match &mut f.state {
                    State::Reading {
                        game: true,
                        released,
                        ..
                    } => {
                        *released = true;
                        return true;
                    }
                    // 離す直前に、項目かどうかを最新の状態で確かめる（最後の Move の後の変化を取り落とさない）。
                    State::Read(carried) => observe(carried, stream),
                    _ => {}
                }
                if let State::Read(carried) = &f.state
                    && carried.sends()
                {
                    send_to_game(vr, stream, contact, f, carried, size);
                    panel.forward = None;
                    return true;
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
        _ => over.is_some() || (f.holds() && outside(f.pos, size, margin)),
    }
}

#[cfg(test)]
mod tests {
    use super::pick_game;

    #[test]
    fn the_game_is_the_only_candidate_with_a_window() {
        let windows = |pid: u32| Some(pid == 30);
        assert_eq!(pick_game(&[], windows), None);
        // ランタイムが 1 つに決めて知らせたもの（OpenVR）は、そのまま使う。
        assert_eq!(pick_game(&[10], |_| None), Some(10));
        // ほかのオーバーレイ（ウィンドウなし）が混ざっても、ウィンドウを持つ 1 つに決まる。
        assert_eq!(pick_game(&[10, 20, 30], windows), Some(30));
        // 決められないときは送らない（別のアプリへ文字を入力しないため）。
        assert_eq!(pick_game(&[10, 20], windows), None);
        assert_eq!(pick_game(&[30, 40], |_| Some(true)), None);
        // 照会中の候補（`None`）がある間は、ほかにウィンドウを持つ候補があっても決めない。
        // 未確認を「なし」と数えると、sway のゲームではなく別の候補へ送ってしまう。
        let pending = |pid: u32| if pid == 10 { None } else { Some(true) };
        assert_eq!(pick_game(&[10, 20], pending), None);
        assert_eq!(pick_game(&[10, 20], |_| None), None);
    }
}
