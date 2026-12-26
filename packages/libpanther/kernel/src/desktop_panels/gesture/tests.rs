use super::*;
use crate::desktop_panels::tests::{hand, phases, setup};

/// 面の外への移動を取得元へ送らず、離したら取り消す。
#[derive(Debug, Default)]
struct KeepInside {
    steps: usize,
    interrupted: Vec<PanelId>,
    inputs: Vec<PointerEvent>,
}

impl StreamGesture for KeepInside {
    fn input(&mut self, streams: &mut Streams, input: &StreamInput) -> bool {
        self.inputs.push(input.event.event);
        let (panel, hand) = (input.event.panel, input.event.hand);
        match input.event.event {
            PointerEvent::Move { .. } => !input.on_source,
            PointerEvent::Up { .. } if !input.on_source => {
                streams.cancel_contact(panel, hand);
                true
            }
            _ => false,
        }
    }

    fn step(&mut self, _: &mut Streams) {
        self.steps += 1;
    }

    fn interrupted(&mut self, panel: PanelId) {
        self.interrupted.push(panel);
    }
}

/// 差し込んだジェスチャーが受け取った入力はキャプチャー元へ届かず、ジェスチャーが接点を動かせる。ミラーリングを切り替えると途中の操作を破棄させる。
#[test]
fn a_gesture_takes_inputs_before_the_source() {
    let (mut kernel, panel, control) = setup();
    kernel.stream_gestures_mut().get::<KeepInside>();
    hand(&mut kernel, 0.0, true);
    kernel.tick();
    assert!(phases(&control).contains(&TouchPhase::Down));
    hand(&mut kernel, 0.9, true);
    kernel.tick();
    assert_eq!(phases(&control), []);
    hand(&mut kernel, 0.9, false);
    kernel.tick();
    assert_eq!(phases(&control), [TouchPhase::Cancel]);
    let (stream, _control) = desktop::mock::stream();
    kernel.set_desktop_stream(panel, stream).unwrap();
    let width = kernel.panel(panel).resolution.0 as f32;
    let gesture = kernel.stream_gestures_mut().get::<KeepInside>();
    assert_eq!(gesture.steps, 3);
    assert_eq!(gesture.interrupted, [panel]);
    let outside = |e: &PointerEvent| matches!(e, PointerEvent::Move { pos } if pos.x > width);
    assert!(gesture.inputs.iter().any(outside), "面の外の位置のまま届く");
}
