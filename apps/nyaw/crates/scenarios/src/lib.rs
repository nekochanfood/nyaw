//! nyaw の画面を testkit のキットで操作する E2E テスト（`tests/`）。キットは nyaw の動作（`ui::install`）を差し込んで
//! 作る。

use gpui::{Context, Render, TestAppContext, Window};
use kernel::vr::VrBackend;
use testkit::{DesktopKit, NoVrKit, VrKit};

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
