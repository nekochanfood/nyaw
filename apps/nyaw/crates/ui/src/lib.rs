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
pub mod prefs;
mod quit;
pub mod swipe;
pub mod tour;
mod wrist_screen;
pub use attach::{BAR_POPOVER_MAX_ROWS, BarSide, NavMenu, bar_popover};
pub use cue::{TICK_SOUND, TICK_VOLUME};
pub use nav_bar::*;
pub use nyaw::*;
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
