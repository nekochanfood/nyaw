//! ドラッグプレビュー（[`DragPreview`]）を、押下中の手のドラッグ専用パネルにのみ描画する。

use super::*;

/// ドラッグプレビューの描画先ウィンドウ（[`Pointer::Drag`] パネル）。未設定時（novr）は全ウィンドウで描画する。
#[derive(Default)]
pub(crate) struct DragWindows(pub(crate) Vec<AnyWindowHandle>);

impl gpui::Global for DragWindows {}

/// ドラッグ中のビュー（`on_drag` の返り値）を包むラッパー。GPUI は全ウィンドウにマウス位置で描画するが、
/// VR ではカーソル側のウィンドウ（[`Pointer::Drag`]）のみに描画する。パネル外でもウィンドウ間で可視。
pub struct DragPreview(AnyView);

/// `.on_drag(value, |_, _, _, cx| panels::drag_preview(cx, MyPreview))` のように使う。
pub fn drag_preview<V: Render>(cx: &mut App, view: V) -> Entity<DragPreview> {
    let view = cx.new(|_| view).into();
    cx.new(|_| DragPreview(view))
}

impl Render for DragPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let here = window.window_handle();
        let shown = cx
            .try_global::<DragWindows>()
            .is_none_or(|d| d.0.is_empty() || d.0.contains(&here));
        div().when(shown, |d| d.child(self.0.clone()))
    }
}

/// `panel` で開始されたドラッグのプレビューを、押下中の手の [`Pointer::Drag`] パネルに表示する。
/// サイズは元パネルと同一縮尺（1m あたりのピクセル数）に合わせる。
pub(crate) fn start_drag(
    kernel: &mut Kernel,
    bridges: &HashMap<(PanelId, Hand), PointerBridge>,
    windows: &[(PanelId, AnyWindowHandle)],
    panel: PanelId,
) -> Option<(Hand, PanelId)> {
    let hand = bridges
        .iter()
        .find(|((p, _), b)| *p == panel && b.pressed)
        .map(|((_, h), _)| *h)?;
    let (dp, _) = windows.iter().find(|(id, _)| {
        !kernel.panel(*id).closed && kernel.panel(*id).pointer == Some((hand, Pointer::Drag))
    })?;
    let src = kernel.panel(panel);
    let px_per_m = src.resolution.0 as f32 / src.size.x;
    let width = kernel.panel(*dp).resolution.0 as f32 / px_per_m;
    kernel.set_drag(hand, Some(width));
    Some((hand, *dp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::*;

    /// ドラッグの表示は、押している手のドラッグ専用パネルに出す。押している手がないか、その手のパネルが閉じていれば出さない。
    #[gpui::test]
    fn a_drag_is_shown_on_the_panel_of_the_pressing_hand(cx: &mut TestAppContext) {
        let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
        let source = kernel
            .add_panel("source", Pose::IDENTITY, Vec2::new(0.5, 0.3), (1000, 600))
            .unwrap();
        let mut windows = Vec::new();
        for (i, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default())
                .pointer(hand, Pointer::Drag);
            windows.push(
                cx.update(|cx| open_panel(&mut kernel, spec, i, cx))
                    .unwrap(),
            );
        }
        let (left, right) = (windows[0].0, windows[1].0);
        let mut bridges = HashMap::new();
        for hand in [Hand::Left, Hand::Right] {
            bridges.insert((source, hand), PointerBridge::default());
        }
        assert_eq!(start_drag(&mut kernel, &bridges, &windows, source), None);

        bridges.get_mut(&(source, Hand::Right)).unwrap().pressed = true;
        assert_eq!(
            start_drag(&mut kernel, &bridges, &windows, source),
            Some((Hand::Right, right))
        );
        assert_eq!(
            start_drag(&mut kernel, &bridges, &windows, left),
            None,
            "another panel is pressed"
        );

        kernel.apply(right, PanelCommand::Animated(false));
        kernel.apply(right, PanelCommand::Close);
        assert_eq!(start_drag(&mut kernel, &bridges, &windows, source), None);
    }
}
