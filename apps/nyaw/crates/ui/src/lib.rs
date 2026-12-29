//! Layer 4: nyaw の UI 層。パネルの基盤（`panels`）に、nyaw の画面で共有する部品と動作を差し込む。画面クレートは、
//! 基盤の項目もこのクレートを通して参照する。

pub use panels::*;
pub mod agent;
pub mod apps;
mod attach;
mod cue;
mod game_drop;
mod link;
pub mod mirror;
mod nav_bar;
pub mod notification;
mod nyaw;
mod popover;
pub mod prefs;
mod quit;
pub mod swipe;
pub mod tour;
mod wrist_screen;
pub use attach::{BAR_POPOVER_MAX_ROWS, BarSide, NavMenu, bar_popover};
pub use cue::{TICK_SOUND, TICK_VOLUME, vibrate};
pub use nav_bar::*;
pub use nyaw::*;
pub use popover::{PopoverAlign, PopoverItem, popover_button};
pub use quit::{QuitDialog, QuitDialogBuild, ShowApp, ShowEmbeddedApp, quit_app, quit_dialog};
pub use virtual_keyboard as keyboard;
pub use wrist_screen::{WristScreen, register_wrist_screen, wrist_screens};

use std::time::Instant;

use gpui::{AnyElement, AnyView, App, Context, PlatformInput, Window, div, prelude::*, px};
use kernel::vr::{Hand, Quat};
use kernel::{Device, Kernel, PanelCommand, PanelId, PanelStatus, Pose, Vec2};
use profiler::Profiler;

#[cfg(test)]
mod test_util;

/// フォーカスモード（[`focus_mode`]）。切り替えるのは app_shell で、ほかの画面は読むだけにする。
#[derive(Debug, Default)]
pub struct FocusMode(pub bool);

impl gpui::Global for FocusMode {}

/// フォーカスモード中か。この間は手首の時計だけを表示し、ダッシュボードと通知を出さない。保存せず、起動するとオフで始まる。
pub fn focus_mode(cx: &App) -> bool {
    cx.try_global::<FocusMode>().is_some_and(|f| f.0)
}

/// コンポーズモードのボタンのパネル（[`compose_ring`]）。開いた app_shell が書き、ほかの画面は読むだけにする。
#[derive(Debug)]
pub struct ComposeRing(pub PanelId);

impl gpui::Global for ComposeRing {}

/// コンポーズモードの間か（コンパクトのスタイルで呼び出している間）。
pub fn compose_mode(cx: &App) -> bool {
    preferences::get(cx).dashboard_style == preferences::DashboardStyle::Compact
        && cx.try_global::<PanelControl>().is_some_and(|c| c.summoned)
}

/// コンポーズモードの間に出ている、手首の文字盤の周りのボタンのパネル。
pub fn compose_ring(cx: &App) -> Option<PanelId> {
    let ring = cx.try_global::<ComposeRing>()?.0;
    let status = &cx.try_global::<PanelControl>()?.panels.get(&ring)?.status;
    (compose_mode(cx) && !status.hidden && !status.closed).then_some(ring)
}
