//! Layer 4: nyaw の UI 層。パネルの基盤（`panels`）に、nyaw の画面で共有する部品と動作を差し込む。画面クレートは、
//! 基盤の項目もこのクレートを通して参照する。

pub use panels::*;
pub mod agent;
pub mod apps;
mod attach;
mod cue;
mod dialog;
mod game_drop;
mod link;
pub mod mirror;
mod mode;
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
pub use mode::{ComposeRing, FocusMode, compose_mode, compose_ring, focus_mode};
pub use nav_bar::*;
pub use nyaw::*;
pub use popover::{PopoverAlign, PopoverItem, popover_button};
pub use quit::{QuitDialog, QuitDialogBuild, ShowApp, ShowEmbeddedApp, quit_app, quit_dialog};
pub use virtual_keyboard as keyboard;
pub use wrist_screen::{WristScreen, register_wrist_screen, wrist_screens};

#[cfg(test)]
mod test_util;
