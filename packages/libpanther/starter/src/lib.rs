//! MIT OR Apache-2.0 のクレートだけで作る最小の VR アプリ。パネルを 1 枚開き、ボタンで数を増やすか、終了する。
//!
//! アプリが用意するのは、画面（GPUI のビュー）、パネルの起動仕様（[`panels::PanelSpec`]）、アプリの動作
//! （[`panels::Shell`]）の 3 つである。起動は `src/main.rs` を参照する。

use gpui::{AnyElement, AnyView, App, Context, Window, div, prelude::*, px, rgb};
use kernel::vr::{Quat, Vec3};
use kernel::{PanelId, Pose, Vec2};
use panels::{PanelControl, PanelSpec, Shell};

/// パネルの大きさ（m）と解像度（px）。1px = 1mm。
const SIZE_M: Vec2 = Vec2::new(0.6, 0.4);
const SIZE_PX: (u32, u32) = (600, 400);

/// このアプリの動作。実装しないメソッドは、何もしない既定の動作になる。
pub struct Starter;

impl Shell for Starter {
    /// すべてのパネルの背景と文字の色を決める。
    fn root(&self, _: Option<PanelId>, view: AnyView, _: &mut Window, _: &mut App) -> AnyElement {
        div()
            .size_full()
            .bg(rgb(0x1c1e26))
            .text_color(rgb(0xf2f2f2))
            .child(view)
            .into_any_element()
    }
}

/// このアプリの動作を差し込む。フレームループを使わないテストが呼ぶ。
pub fn install(cx: &mut App) {
    panels::set_shell(Starter, cx);
}

/// 起動時に開くパネル。起動したときの目の前に置く。
pub fn spec() -> PanelSpec {
    PanelSpec::root(Pose::IDENTITY, |_, _, _| Counter::default())
        .sized(SIZE_M, SIZE_PX)
        .in_view(Pose::new(Vec3::new(0.0, -0.1, -1.0), Quat::IDENTITY))
}

/// 数を数える画面。
#[derive(Default)]
pub struct Counter {
    pub count: u32,
}

impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                // テストは、この名前で要素を指定する（testkit）。
                .debug_selector(move || id.into())
                .px(px(32.0))
                .py(px(16.0))
                .rounded(px(12.0))
                .bg(rgb(0x3a3f55))
                .hover(|s| s.bg(rgb(0x4b5270)))
                .child(label)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(24.0))
            .text_size(px(32.0))
            .child(format!("{}", self.count))
            .child(
                button("count-up", "Count up").on_click(cx.listener(|this, _, _, cx| {
                    this.count += 1;
                    cx.notify();
                })),
            )
            .child(button("quit", "Quit").on_click(|_, _, cx| {
                cx.default_global::<PanelControl>().quit = true;
            }))
    }
}
