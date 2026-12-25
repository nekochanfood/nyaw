//! VR アプリのパネルの基盤。各オーバーレイパネルを GPUI の非表示ウィンドウで描画し、レーザーイベントを GPUI のマウス入力へ
//! 変換して、描画結果をカーネルに返す。アプリの見た目、素材、画面は持たず、[`Shell`] を通して受け取る。
//!
//! アプリは [`Shell`] を実装し、[`run_shell`] にカーネル、最初のパネル（[`PanelSpec`]）と一緒に渡す。

pub use kernel::rendering::gpui::{
    Frame, capture, collect, read_back, set_render_lod, share, take_unread,
};
mod budget;
mod control;
mod drag;
mod panel_window;
mod pointer;
mod profiler_panel;
mod root;
mod run;
mod shell;
mod spec;

pub use control::*;
pub use drag::*;
pub use panel_window::{open_panel_window, panel_window_options, render_image};
pub use pointer::*;
use profiler_panel::*;
pub use root::PanelRoot;
pub use run::*;
use shell::shell;
pub use shell::{Bar, Shell, set_shell};
pub use spec::*;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, AnyView, AnyWindowHandle, App, Context, Entity, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta,
    ScrollWheelEvent, TouchPhase, Window, div, prelude::*, px, rgb,
};
use kernel::subsystems::input::ClickButton;
use kernel::vr::{Hand, Quat, Vec3};
use kernel::{
    Anchor, Device, Kernel, PanelCommand, PanelId, PanelStatus, Pointer, PointerEvent, PointerMode,
    Pose, Request, Setting, Settings, Vec2, VrBackend,
};
use profiler::{Profiler, ProfilerView, Stages};

#[cfg(test)]
mod test_util;

const PANEL_PX: (u32, u32) = (800, 600);

/// 入力用パネル（[`PanelSpec::typing`]）を配置する基準点。開いた瞬間の頭からの前方距離と、
/// コントローラ不検出時の高さ（m）。左右は呼び出し元に合わせるため `x` は未使用。
const TYPING_AT: Vec3 = Vec3::new(0.0, -0.4, -0.8);
/// 入力も状態変化もないパネルの再描画間隔。時計のように自発的に更新するビューはこの周期で反映される。
// ponytail: GPUI がウィンドウの dirty フラグを公開していないため推測で再描画する。公開されれば dirty 時のみに限定可能。
pub(crate) const IDLE_REDRAW: Duration = Duration::from_millis(250);
/// 同時に開けるパネルの上限（閉じたパネルは除外）。OpenVR ランタイム全体の上限 128 枚から
/// レーザーや他アプリのオーバーレイ分を確保する。ランタイム固有の上限がこれより小さい場合はそちらを適用し、
/// 超過分は開かずエラーとする。
pub const MAX_PANELS: usize = 64;
