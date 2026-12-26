use super::*;
use kernel::DesktopStats;
use kernel::desktop::Error;
use kernel::desktop::{DEFAULT_FRAME_RATE, MAX_FRAME_RATE, Source, SourceKind, Sources, Status};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use ui::mirror::{MirrorState, mirror_screen};

/// キャプチャー元を選択し、独立パネルへのミラーリング・停止・再接続を検証する。
pub struct DesktopTest {
    panel: PanelId,
    sources: Vec<Source>,
    pending: Option<Sources>,
    error: Option<String>,
    viewer: Rc<Cell<Option<PanelId>>>,
    scroll: ScrollHandle,
    frame_rate: u32,
}

impl Default for DesktopTest {
    fn default() -> Self {
        Self {
            panel: 0,
            sources: Vec::new(),
            pending: None,
            error: None,
            viewer: Rc::default(),
            scroll: ScrollHandle::new(),
            frame_rate: DEFAULT_FRAME_RATE,
        }
    }
}

impl DesktopTest {
    pub fn new(panel: PanelId) -> Self {
        let mut this = Self {
            panel,
            ..Default::default()
        };
        this.refresh();
        this
    }

    fn refresh(&mut self) {
        match Sources::refresh() {
            Ok(pending) => {
                self.pending = Some(pending);
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

fn status_text(status: Option<&Status>, cx: &App) -> SharedString {
    match status {
        None => i18n::t(cx, "testing.desktop.idle"),
        Some(Status::Starting) => i18n::t(cx, "mirroring.starting"),
        Some(Status::Permission) => i18n::t(cx, "mirroring.permission"),
        Some(Status::Streaming) => i18n::t(cx, "mirroring.streaming"),
        Some(Status::Minimized) => i18n::t(cx, "mirroring.minimized"),
        Some(Status::Closed) => i18n::t(cx, "mirroring.closed"),
        Some(Status::Failed(error)) => i18n::tf(cx, "testing.desktop.failed", &[("error", &error)]),
    }
}

struct DesktopViewer {
    panel: PanelId,
}
impl Render for DesktopViewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let status = cx
            .try_global::<PanelControl>()
            .and_then(|c| c.panels.get(&self.panel))
            .and_then(|s| s.status.desktop.as_ref());
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::LG))
            .p(px(spacing::XL))
            .child(
                div()
                    .debug_selector(|| "desktop-viewer-status".into())
                    .child(status_text(status, cx)),
            )
    }
}

/// 統計オーバーレイのサイズ（m）と解像度（px）。テキストが収まる最小限とし、余白は透明にする。
const STATS_SIZE: Vec2 = Vec2::new(0.16, 0.1);
const STATS_RESOLUTION: (u32, u32) = (160, 100);

/// ミラーリングパネルの左上隅にオーバーレイする統計（FPS・レイテンシ・キャプチャー・転送・解像度）。行ごとに半透明の背景を敷く。
struct StreamStats {
    shown: Option<DesktopStats>,
}
impl StreamStats {
    /// `panel` のミラーリングの統計。統計が変わってもフレームループはほかのパネルを再描画しないので、自分で監視して再描画する。
    fn new(panel: PanelId, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<PanelControl>(move |this, cx| {
            let panels = &cx.global::<PanelControl>().panels;
            let now = panels.get(&panel).and_then(|s| s.status.desktop_stats);
            if this.shown != now {
                this.shown = now;
                cx.notify();
            }
        })
        .detach();
        Self { shown: None }
    }
}
impl Render for StreamStats {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::DARK;
        let lines = match self.shown {
            None => vec![i18n::t(cx, "testing.desktop.stats_measuring")],
            Some(s) => vec![
                i18n::tf(
                    cx,
                    "testing.desktop.stats_fps",
                    &[("fps", &format!("{:.1}", s.fps))],
                ),
                i18n::tf(
                    cx,
                    "testing.desktop.stats_latency",
                    &[("ms", &format!("{:.1}", s.latency_ms))],
                ),
                i18n::tf(
                    cx,
                    "testing.desktop.stats_capture",
                    &[("ms", &format!("{:.1}", s.capture_ms))],
                ),
                i18n::tf(
                    cx,
                    "testing.desktop.stats_upload",
                    &[("ms", &format!("{:.1}", s.upload_ms))],
                ),
                i18n::tf(
                    cx,
                    "testing.desktop.stats_size",
                    &[("width", &s.width), ("height", &s.height)],
                ),
            ],
        };
        div()
            .debug_selector(|| "desktop-stats".into())
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .text_color(rgba(theme.on_tooltip))
            .font(design::font::mono())
            .text_size(px(font_size::SM))
            .children(lines.into_iter().map(|line| {
                div()
                    .px(px(spacing::XS))
                    .bg(rgba(theme.tooltip & !0xff | 0x80))
                    .child(line)
            }))
    }
}

impl Render for DesktopTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(result) = self.pending.as_ref().and_then(Sources::poll) {
            self.pending = None;
            match result {
                Ok(mut sources) => {
                    sources.sort_by(|a, b| a.name.cmp(&b.name));
                    self.sources = sources;
                    self.error = None;
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        let theme = Theme::current(cx);
        let viewer = self.viewer.get();
        let frame_rate = self.frame_rate;
        let view = cx.entity().downgrade();
        let status = viewer
            .and_then(|id| {
                cx.try_global::<PanelControl>()
                    .and_then(|c| c.panels.get(&id))
            })
            .filter(|s| !s.status.closed)
            .and_then(|s| s.status.desktop.as_ref());
        let status = status_text(status, cx);
        let rows = self
            .sources
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let kind = match source.kind {
                    SourceKind::Screen => i18n::t(cx, "testing.desktop.screen"),
                    SourceKind::Window => i18n::t(cx, "testing.desktop.window"),
                };
                let label = format!("{kind} · {}", source.name);
                let source = source.clone();
                let viewer = self.viewer.clone();
                let manager = self.panel;
                div().id(("desktop-source-row", index)).child(
                    button(&theme, "desktop-source", label, false)
                        .debug_selector(move || format!("desktop-source-{index}"))
                        .on_click(move |_, _, cx| {
                            if let Some(panel) = viewer.take() {
                                ui::command(panel, PanelCommand::Close, cx);
                            }
                            let source = source.clone();
                            let viewer = viewer.clone();
                            let title = source.name.clone();
                            cx.default_global::<PanelControl>().spawns.push(
                                PanelSpec::spawn(manager, move |panel, _, cx| {
                                    if let Some(previous) = viewer.replace(Some(panel)) {
                                        ui::command(previous, PanelCommand::Close, cx);
                                    }
                                    let panels = &cx.default_global::<PanelControl>().panels;
                                    let closed =
                                        panels.get(&manager).is_some_and(|p| p.status.closed);
                                    let command = if closed {
                                        PanelCommand::Close
                                    } else {
                                        PanelCommand::Stream(Some(source.clone()), frame_rate)
                                    };
                                    ui::command(panel, command, cx);
                                    if !closed {
                                        cx.default_global::<PanelControl>().spawns.push(
                                            PanelSpec::child(panel, true, move |_, _, cx| {
                                                StreamStats::new(panel, cx)
                                            })
                                            .hud()
                                            // 統計は表示専用の子パネル。ナビゲーションバーは不要。
                                            .without_nav_bar()
                                            .sized(STATS_SIZE, STATS_RESOLUTION),
                                        );
                                    }
                                    DesktopViewer { panel }
                                })
                                // ソース一覧（起動元）を隠さないよう、手前ではなく右側に配置する。
                                .in_view(Pose::new(Vec3::new(0.75, 0.0, -1.2), Quat::IDENTITY))
                                // ミラーリングパネルはソース名をタイトルに設定し、ナビゲーションバーで閉じる（ミラーリングも停止する）。
                                .titled_text(title)
                                // ミラー先のデスクトップ・ウィンドウへ入力できるよう、バーの左端に OS キーボードトグルを表示する。
                                .with_os_keyboard(),
                            );
                        }),
                )
            })
            .collect::<Vec<_>>();
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::LG))
            .p(px(spacing::XL))
            .child(div().child(i18n::t(cx, "testing.desktop.instructions")))
            .child(
                row()
                    .child(
                        div()
                            .debug_selector(|| "desktop-frame-rate-value".into())
                            .child(i18n::tf(
                                cx,
                                "testing.desktop.frame_rate",
                                &[("rate", &frame_rate)],
                            )),
                    )
                    .child(
                        components::slider(
                            &theme,
                            "desktop-frame-rate",
                            (frame_rate - 1) as f32 / (MAX_FRAME_RATE - 1) as f32,
                            move |value, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.frame_rate =
                                        1 + (value * (MAX_FRAME_RATE - 1) as f32).round() as u32;
                                    cx.notify();
                                });
                            },
                        )
                        .length(240.),
                    ),
            )
            .child(
                row()
                    .child(
                        button(
                            &theme,
                            "desktop-refresh",
                            i18n::t(cx, "testing.desktop.refresh"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh();
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            &theme,
                            "desktop-stop",
                            i18n::t(cx, "testing.desktop.stop"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(panel) = this.viewer.take() {
                                ui::command(panel, PanelCommand::Close, cx);
                            }
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "desktop-status".into())
                    .child(status),
            )
            .when(self.pending.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(spacing::SM))
                        .child(components::spinner(&theme, 16.0))
                        .child(i18n::t(cx, "testing.desktop.loading")),
                )
            })
            .when(
                self.pending.is_none() && self.sources.is_empty() && self.error.is_none(),
                |d| d.child(i18n::t(cx, "testing.desktop.empty")),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(div().child(i18n::tf(cx, "testing.desktop.failed", &[("error", &error)])))
            })
            .child(
                div()
                    .id("desktop-sources")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SM))
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext};
    use kernel::desktop::mock;

    #[gpui::test]
    fn source_selection_queues_a_stream_and_stop_closes_the_viewer(cx: &mut TestAppContext) {
        let source = mock::source("Test window", SourceKind::Window);
        let (_view, cx) = cx.add_window_view(|_, _| DesktopTest {
            sources: vec![source.clone()],
            ..Default::default()
        });
        cx.run_until_parked();
        let at = cx.debug_bounds("desktop-source-0").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.update(|window, cx| {
            let spec = cx
                .default_global::<PanelControl>()
                .spawns
                .pop()
                .expect("stream viewer requested");
            let _ = spec.build(1, window, cx);
            assert_eq!(
                cx.global::<PanelControl>().panels[&1].commands,
                [PanelCommand::Stream(Some(source), DEFAULT_FRAME_RATE)]
            );
        });
        let at = cx.debug_bounds("desktop-stop").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.update(|_, cx| {
            assert!(
                cx.global::<PanelControl>().panels[&1]
                    .commands
                    .contains(&PanelCommand::Close)
            )
        });
    }

    #[gpui::test]
    fn repeated_selection_keeps_one_viewer_and_closed_manager_does_not_start_capture(
        cx: &mut TestAppContext,
    ) {
        let source = mock::source("Test window", SourceKind::Window);
        let (_view, cx) = cx.add_window_view(|_, _| DesktopTest {
            sources: vec![source],
            ..Default::default()
        });
        cx.run_until_parked();
        let at = cx.debug_bounds("desktop-source-0").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        cx.update(|window, cx| {
            let specs = std::mem::take(&mut cx.default_global::<PanelControl>().spawns);
            assert_eq!(specs.len(), 2);
            for (index, spec) in specs.into_iter().enumerate() {
                let _ = spec.build(index + 1, window, cx);
            }
            assert!(
                cx.global::<PanelControl>().panels[&1]
                    .commands
                    .contains(&PanelCommand::Close)
            );
        });
        cx.simulate_click(at, Modifiers::none());
        cx.update(|window, cx| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(0)
                .or_default()
                .status
                .closed = true;
            let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
            let _ = spec.build(3, window, cx);
            assert_eq!(
                cx.global::<PanelControl>().panels[&3].commands,
                [PanelCommand::Close]
            );
        });
    }

    #[gpui::test]
    fn frame_rate_slider_is_applied_to_the_next_stream(cx: &mut TestAppContext) {
        let source = mock::source("Test window", SourceKind::Window);
        let (view, cx) = cx.add_window_view(|_, _| DesktopTest {
            sources: vec![source.clone()],
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.frame_rate), DEFAULT_FRAME_RATE);
        for (right, expected) in [(true, MAX_FRAME_RATE), (false, 1)] {
            let handle = cx
                .debug_bounds("desktop-frame-rate-handle")
                .unwrap()
                .center();
            let track = cx.debug_bounds("desktop-frame-rate").unwrap();
            let end = gpui::point(if right { track.right() } else { track.left() }, handle.y);
            cx.simulate_mouse_down(handle, gpui::MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
            assert_eq!(view.read_with(cx, |v, _| v.frame_rate), expected);
        }
        let at = cx.debug_bounds("desktop-source-0").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.update(|window, cx| {
            let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
            let _ = spec.build(1, window, cx);
            assert_eq!(
                cx.global::<PanelControl>().panels[&1].commands,
                [PanelCommand::Stream(Some(source), 1)]
            );
        });
    }
}

/// ミラーリング画面（[`ui::mirror`]）の全状態を比較する画面。操作用の [`MirrorTest`] と、実物と同一表示の [`MirrorPreview`] の
/// 2枚のパネルで構成される（重複なし）。[`spawn_mirror_test`] が両方を生成する。
/// 操作パネルの上段は状態選択、下段は「キャプチャー失敗」の理由別表示（理由の分類は `kernel::desktop::Reason`）。
#[derive(Default)]
pub struct MirrorShared {
    pub(crate) state: RefCell<Option<MirrorState>>,
    /// プレビューパネル（生成後に設定される）。操作側が状態を変更した際に再描画を要求する対象。
    preview: Cell<Option<PanelId>>,
}

impl MirrorShared {
    pub(crate) fn shown(&self) -> MirrorState {
        self.state
            .borrow()
            .clone()
            .unwrap_or(MirrorState::Launching)
    }
}

/// 操作パネルとプレビューパネルを並べて生成する。
pub fn spawn_mirror_test(panel: PanelId) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        let shared = Rc::new(MirrorShared::default());
        let control = cx.default_global::<PanelControl>();
        control.spawns.push({
            let shared = shared.clone();
            PanelSpec::spawn(panel, move |_, _, _| MirrorTest { shared })
                .titled("testing.open.mirror")
        });
        control.spawns.push(
            PanelSpec::spawn(panel, move |id, _, _| {
                shared.preview.set(Some(id));
                MirrorPreview { shared }
            })
            // 操作パネルを隠さないよう、右側に配置する。
            .in_view(Pose::new(Vec3::new(0.75, 0.0, -1.2), Quat::IDENTITY))
            .titled("testing.open.mirror"),
        );
    }
}

/// 選択した状態を、実際のダッシュボードのミラーリング画面と同一のレイアウトで表示する。
pub struct MirrorPreview {
    pub(crate) shared: Rc<MirrorShared>,
}

impl Render for MirrorPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let state = self.shared.shown();
        let action = state.action().map(|action| {
            button(&theme, "mirror-test-action", action.label(cx), false).into_any_element()
        });
        mirror_screen(&theme, &state, action, cx).debug_selector(|| "mirror-test-screen".into())
    }
}

/// 理由別のサンプルエラー（実際のメッセージを使用するため、分類の不整合をここで検出できる）。
fn failure_samples() -> [(&'static str, Error); 8] {
    use kernel::desktop::failure::*;
    [
        (
            "mirror-case-failed-windowunavailable",
            Error(WINDOW_HIDDEN.into()),
        ),
        ("mirror-case-failed-unsupported", Error(UNSUPPORTED.into())),
        ("mirror-case-failed-nopixels", Error(NO_PIXELS.into())),
        (
            "mirror-case-failed-invalidbounds",
            Error(INVALID_BOUNDS.into()),
        ),
        ("mirror-case-failed-graphics", Error(D3D_DEVICE.into())),
        ("mirror-case-failed-denied", Error(DENIED.into())),
        ("mirror-case-failed-notshared", Error(NOT_SHARED.into())),
        (
            "mirror-case-failed-other",
            Error("unexpected failure (0x80004005)".into()),
        ),
    ]
}

const MIRROR_STATES: [(MirrorState, &str); 7] = [
    (MirrorState::Launching, "mirror-case-launching"),
    (MirrorState::LaunchFailed, "mirror-case-launch-failed"),
    (MirrorState::Starting, "mirror-case-starting"),
    (MirrorState::Permission, "mirror-case-permission"),
    (MirrorState::Streaming, "mirror-case-streaming"),
    (MirrorState::Minimized, "mirror-case-minimized"),
    (MirrorState::Closed, "mirror-case-closed"),
];

/// 状態を選択する操作パネル。
pub struct MirrorTest {
    pub(crate) shared: Rc<MirrorShared>,
}

impl Render for MirrorTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let shown = self.shared.shown();
        let choose = |state: MirrorState, shared: Rc<MirrorShared>| {
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                *shared.state.borrow_mut() = Some(state.clone());
                if let Some(preview) = shared.preview.get() {
                    ui::redraw(preview, cx);
                }
            }
        };
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::LG))
            .p(px(spacing::XL))
            .child(row().flex_wrap().children(MIRROR_STATES.map(|(state, id)| {
                button(&theme, id, state.title(cx), state == shown)
                    .on_click(choose(state, self.shared.clone()))
            })))
            .child(
                row()
                    .flex_wrap()
                    .children(failure_samples().map(|(id, error)| {
                        let state = MirrorState::Failed(error);
                        let label = state.reason(cx).unwrap_or_default();
                        button(&theme, id, label, state == shown)
                            .on_click(choose(state, self.shared.clone()))
                    })),
            )
    }
}
