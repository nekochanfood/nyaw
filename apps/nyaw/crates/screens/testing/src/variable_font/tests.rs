use super::*;
use crate::test_util::*;

/// スライダーの範囲と初期値は、フォントの `fvar` の範囲と、本文の設定（ウェイトのほかはフォントの既定値）に一致する。
#[test]
fn controls_match_the_axes_of_the_font() {
    let font = include_bytes!("../../../../design/fonts/GenInterfaceJP-Variable.ttf");
    let face = ttf_parser::Face::parse(font, 0).unwrap();
    let mut test = VariableFontTest::new();
    for axis in face.variation_axes() {
        let tag = axis.tag.to_string();
        let control = CONTROLS.iter().find(|c| c.name == tag).unwrap();
        assert_eq!((control.min, control.max), (axis.min_value, axis.max_value));
        if tag != "wght" {
            assert_eq!(*(control.value)(&mut test), axis.def_value, "{tag}");
        }
    }
}

/// スライダーと、名前の付いたオプティカルサイズのボタンで値が変わる。
#[gpui::test]
fn sliders_and_presets_set_the_axes(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| VariableFontTest::new());
    cx.simulate_resize(gpui::size(px(TESTING_PX.0 as f32), px(TESTING_PX.1 as f32)));
    let click = |cx: &mut gpui::VisualTestContext, id| {
        let at = cx.debug_bounds(id).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
    };
    click(cx, "variable-font-display");
    assert_eq!(view.read_with(cx, |t, _| t.optical_size), 32.0);
    click(cx, "variable-font-wght");
    assert_eq!(view.read_with(cx, |t, _| t.weight), 450.0);
    // ウェイトの一覧の末尾まで、パネルに収まる
    let last = cx.debug_bounds("variable-font-800").unwrap();
    assert!(last.bottom() < px(TESTING_PX.1 as f32), "{last:?}");
}
