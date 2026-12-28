//! nyaw の画面を testkit のキットで操作する E2E テスト（`tests/`）。キットは nyaw の動作（`ui::install`）を差し込んで
//! 作る。

use gpui::{Context, Render, TestAppContext, Window};
use kernel::vr::VrBackend;
use testkit::{DesktopKit, Driver, NoVrKit, VrKit};

/// nyaw の動作を差し込んだ [`VrKit`]。
pub fn vr<'a, V: Render>(
    cx: &'a mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> VrKit<'a, V> {
    cx.update(ui::install);
    VrKit::new(cx, build)
}

/// nyaw の動作を差し込んだ [`NoVrKit`]。
pub fn novr<'a, V: Render>(
    cx: &'a mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> NoVrKit<'a, V> {
    cx.update(ui::install);
    NoVrKit::new(cx, build)
}

/// nyaw の動作を差し込んだ [`DesktopKit`]。
pub fn desktop<'a, V: Render>(
    cx: &'a mut TestAppContext,
    vr: Box<dyn VrBackend>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> DesktopKit<'a, V> {
    cx.update(ui::install);
    DesktopKit::with_backend(cx, vr, build)
}

/// 今のパネルの `button` を押し、開いたポップオーバー（別のパネル）の `item` を選ぶ。選んだ後は、元のパネルを操作の対象に戻す。
pub fn choose<V, D: Driver<V>>(kit: &mut D, button: &'static str, item: &'static str) {
    let from = kit.find(button).expect("the button is on no open panel");
    kit.select_panel(from).click(button).step().step();
    let popover = kit.find(item).expect("the popover is not open");
    assert_ne!(popover, from, "the popover is a panel of its own");
    kit.select_panel(popover).click(item).step().step();
    assert_eq!(kit.find(item), None, "choosing closes the popover");
    kit.select_panel(from);
}
