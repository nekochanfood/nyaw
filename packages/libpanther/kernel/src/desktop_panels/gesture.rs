//! ミラーリングを押して動かす間の入力に、アプリのジェスチャー（[`StreamGesture`]）を差し込む。

use super::*;
use desktop::SourceKind;
use std::any::Any;

/// ミラーリングを押して動かす間の入力に割り込む、アプリのジェスチャー。状態は、実装する型が持つ。
pub trait StreamGesture: Any + std::fmt::Debug {
    /// ミラーリングへの入力を、キャプチャー元へ送る前に受け取る。`true` を返した入力は、キャプチャー元へ送らない。
    fn input(&mut self, streams: &mut Streams, input: &StreamInput) -> bool;

    /// 毎 tick、ミラーリングの新しい状態を読んだ後。パネルを動かす前に呼ぶ。
    fn step(&mut self, streams: &mut Streams);

    /// `panel` の途中の操作を破棄する（ミラーリングが停止または切替、もう片方の手で押下）。接点はカーネルが取り消す。
    fn interrupted(&mut self, panel: PanelId);

    /// `panel` の上に、キャプチャー元のマウスカーソルを出さない。
    fn hides_cursor(&self, panel: PanelId) -> bool {
        let _ = panel;
        false
    }
}

/// ミラーリングへの入力（[`StreamGesture::input`]）。
#[derive(Debug, Clone, Copy)]
pub struct StreamInput {
    /// キャプチャー元のパネルへの入力。メニューへの入力も、キャプチャー元のパネルのピクセル座標にする。位置は面の外のこともある。
    pub event: UiEvent,
    /// 押したまま指している別のミラーリングと、その位置（面の幅・高さは1。面の外に出たメニューの上なら、その範囲の外）。
    pub over: Option<(PanelId, Vec2)>,
    /// キャプチャー元を指している（面の外に出たメニューを含む）。
    pub on_source: bool,
}

/// 差し込まれたジェスチャー。同じ入力に割り込むので、1つだけ差し込める。
#[derive(Debug, Default)]
pub struct StreamGestures(Option<Box<dyn StreamGesture>>);

impl StreamGestures {
    /// ジェスチャー `G`。まだなければ差し込む（ほかのジェスチャーが差し込まれていれば、置き換える）。
    pub fn get<G: StreamGesture + Default>(&mut self) -> &mut G {
        let found = (self.0.as_deref()).is_some_and(|g| (g as &dyn Any).is::<G>());
        if !found {
            self.0 = None;
        }
        let gesture = self.0.get_or_insert_with(|| Box::new(G::default()));
        (&mut **gesture as &mut dyn Any)
            .downcast_mut()
            .expect("直前に型を確かめた")
    }

    pub(super) fn interrupted(&mut self, panel: PanelId) {
        if let Some(gesture) = &mut self.0 {
            gesture.interrupted(panel);
        }
    }

    pub(super) fn hides_cursor(&self, panel: PanelId) -> bool {
        self.0.as_ref().is_some_and(|g| g.hides_cursor(panel))
    }
}

/// ジェスチャーから見た、開いているミラーリング。接点は、キャプチャー元で押したままにしている点（パネルのピクセル座標）。
pub struct Streams<'a> {
    panels: &'a mut std::collections::HashMap<PanelId, DesktopPanel>,
    pub overlay: &'a mut Overlay,
    pub vr: &'a mut dyn VrBackend,
}

impl Streams<'_> {
    /// `panel` に流れているミラーリング。
    pub fn stream(&self, panel: PanelId) -> Option<&Stream> {
        let p = self.panels.get(&panel)?;
        p.stream.as_ref().filter(|_| p.status == Status::Streaming)
    }

    /// `panel` のキャプチャー元の種類。
    pub fn kind(&self, panel: PanelId) -> Option<SourceKind> {
        Some(self.panels.get(&panel)?.source.as_ref()?.kind)
    }

    /// `panel` のキャプチャー元を操作している手。
    pub fn hand(&self, panel: PanelId) -> Option<Hand> {
        self.panels.get(&panel).map(|p| p.active)
    }

    /// `panel` の面のサイズ（ピクセル）。
    pub fn size(&self, panel: PanelId) -> Vec2 {
        let (w, h) = self.overlay.panel(panel).resolution;
        Vec2::new(w as f32, h as f32)
    }

    /// `hand` の接点。
    pub fn contact(&self, panel: PanelId, hand: Hand) -> Option<Vec2> {
        self.panels.get(&panel)?.contacts[index(hand)]
    }

    /// `hand` の接点を、キャプチャー元へ何も送らずに解放する。この後の操作は、受け取った側が送る。
    pub fn take_contact(&mut self, panel: PanelId, hand: Hand) -> Option<Vec2> {
        self.panels.get_mut(&panel)?.contacts[index(hand)].take()
    }

    /// `hand` の接点があれば、`to` へ動かす。面の外は端にする。
    pub fn move_contact(&mut self, panel: PanelId, hand: Hand, to: Vec2) {
        let to = to.clamp(Vec2::ZERO, self.size(panel));
        if let Some(p) = self.panels.get_mut(&panel)
            && let Some(contact) = &mut p.contacts[index(hand)]
        {
            *contact = to;
            p.hovered[index(hand)] = Some(to);
            self.touch(panel, hand, TouchPhase::Move, to);
        }
    }

    /// `hand` の接点があれば、`at` で離す。面の外は端にする。
    pub fn release_contact(&mut self, panel: PanelId, hand: Hand, at: Vec2) {
        if self.take_contact(panel, hand).is_some() {
            self.touch(panel, hand, TouchPhase::Up, at);
        }
    }

    /// `hand` の接点があれば、取り消す。
    pub fn cancel_contact(&mut self, panel: PanelId, hand: Hand) {
        if let Some(at) = self.take_contact(panel, hand) {
            self.touch(panel, hand, TouchPhase::Cancel, at);
        }
    }

    fn touch(&self, panel: PanelId, hand: Hand, phase: TouchPhase, at: Vec2) {
        let at = (at / self.size(panel)).clamp(Vec2::ZERO, Vec2::ONE);
        if let Some(stream) = self.panels.get(&panel).and_then(|p| p.stream.as_ref())
            && let Err(error) = stream.touch(touch(hand, phase, at))
        {
            logger::warn!("desktop input failed", panel = panel, error = error);
        }
    }
}

/// キャプチャー元の位置 `at`（幅・高さは1。面の外も含む）での、`hand` の接点。
pub fn touch(hand: Hand, phase: TouchPhase, at: Vec2) -> Touch {
    Touch {
        id: index(hand) as u32,
        phase,
        x: at.x,
        y: at.y,
    }
}

impl<B: VrBackend> Kernel<B> {
    /// ミラーリングに差し込むジェスチャー。
    pub fn stream_gestures_mut(&mut self) -> &mut StreamGestures {
        &mut self.stream_gestures
    }

    /// 開いているミラーリング。
    pub fn streams(&mut self) -> Streams<'_> {
        self.gesture_and_streams().1
    }

    /// `panel` のキャプチャー元を `source` とみなす（キャプチャー元の種類で動作を分けるジェスチャーのテスト用）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_desktop_source(&mut self, panel: PanelId, source: desktop::Source) {
        self.desktop_panels.get_mut(&panel).expect("配信中").source = Some(source);
    }

    fn gesture_and_streams(&mut self) -> (&mut StreamGestures, Streams<'_>) {
        let streams = Streams {
            panels: &mut self.desktop_panels,
            overlay: &mut self.overlay,
            vr: &mut self.subsystems.backend,
        };
        (&mut self.stream_gestures, streams)
    }

    pub(super) fn step_stream_gesture(&mut self) {
        let (gestures, mut streams) = self.gesture_and_streams();
        if let Some(gesture) = &mut gestures.0 {
            gesture.step(&mut streams);
        }
    }

    /// ミラーリングへの入力を、差し込まれたジェスチャーに渡す。`true` の入力はキャプチャー元へ送らない。位置を面の中に収める前に呼ぶ。
    pub(super) fn route_stream_gesture(&mut self, event: &UiEvent) -> bool {
        if self.stream_gestures.0.is_none() {
            return false;
        }
        let Some((source, area)) = self.desktop_panel_at(event.panel) else {
            return false;
        };
        // メニューは押下中の入力を受け続けるので、その面の中にいればキャプチャー元を指している。
        let on_menu = area.is_some()
            && match event.event {
                PointerEvent::Move { pos } | PointerEvent::Up { pos } => {
                    pos.cmpge(Vec2::ZERO).all() && pos.cmple(self.face(event.panel)).all()
                }
                _ => false,
            };
        let mut translated = *event;
        self.translate_desktop_event(&mut translated, source, area, false);
        let pointed = self.overlay.drag_over(event.hand).and_then(|(id, pos)| {
            let (parent, area) = self.desktop_panel_at(id)?;
            Some((parent, self.desktop_position(id, area, pos)))
        });
        let (gestures, mut streams) = self.gesture_and_streams();
        let input = StreamInput {
            event: translated,
            over: pointed.filter(|(id, _)| *id != source && streams.stream(*id).is_some()),
            on_source: on_menu || pointed.is_some_and(|(id, _)| id == source),
        };
        (gestures.0.as_mut()).is_some_and(|gesture| gesture.input(&mut streams, &input))
    }

    pub(super) fn face(&self, panel: PanelId) -> Vec2 {
        let (w, h) = self.overlay.panel(panel).resolution;
        Vec2::new(w as f32, h as f32)
    }
}

#[cfg(test)]
mod tests;
