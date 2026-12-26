//! ミラーリングを表示するパネル（[`Mirror`]）と、ランチャーから起動したアプリのウィンドウを待つ画面。

use super::*;

/// アプリ起動後、ウィンドウ出現を待つタイムアウト。超過すると待機画面に「見つからない」と表示する（起動自体は完了済み）。
const LAUNCH_WAIT: Duration = Duration::from_secs(20);
/// 起動済みアプリのウィンドウをポーリングする間隔。
const LAUNCH_POLL: Duration = Duration::from_millis(500);
/// 表示していたウィンドウが閉じてから、同じアプリが出し直したウィンドウを待つ時間。過ぎたらパネルを閉じる。X11 のアプリは
/// ウィンドウを再生成することがあり、再生成したウィンドウは同じパネルで再表示する。
const REOPEN_WAIT: Duration = Duration::from_secs(2);
/// ミラーリングを表示するパネル。画像はカーネルが直接送信するため、描画するのは開始前・終了後の状態と、起動済みアプリのウィンドウ
/// 待機中（[`launch_spec`]）のみ。キャプチャー元ウィンドウがクローズされるとパネルもクローズする。
pub(crate) struct Mirror {
    panel: PanelId,
    /// キャプチャー元ソース（ウィンドウ待機中は `None`）。
    source: Option<Source>,
    /// 起動済みアプリのウィンドウ出現を待機中。
    waiting: Option<Waiting>,
    /// ミラーリング開始時にボタンを追加し、最小化時にドッキング解除してバーに保持するダッシュボード。
    dashboard: Option<WeakEntity<Dashboard>>,
    /// ミラーリングの再接続先を探索中（状態書き戻しごとの重複実行を防止）。
    ending: bool,
    watch_generation: u64,
    /// 閉じたウィンドウを待つ回（[`Self::close_unless_reopened`]）。映し直すと進め、待っていたパネルを閉じない。
    /// 後継のウィンドウの追跡（`watch_generation`）とは別に数える（追跡を始めるたびに、待つのを取り消さないように）。
    close_generation: u64,
    /// 閉じたウィンドウを待つ間、パネルを隠した（映し直すときに出す）。
    hidden_for_close: bool,
    /// ウィンドウの最小化でバーにしまった（`true` は、非表示を確認済み）。非表示を確認してから再表示したら、ミラーリングを再開始する
    /// （ウィンドウを戻す）。隠す指示が反映される前に出たとみなさないよう、隠れたのを見るまで待つ。
    minimized: Option<bool>,
}

/// 起動済みアプリのウィンドウ待機状態。
pub(crate) struct Waiting {
    app: InstalledApp,
    icon: Option<Arc<RenderImage>>,
    /// 待機を中止（[`LAUNCH_WAIT`] 内にウィンドウが出現しなかった）。
    gave_up: bool,
}

impl Mirror {
    pub(crate) fn new(
        panel: PanelId,
        source: Option<Source>,
        waiting: Option<Waiting>,
        dashboard: Option<WeakEntity<Dashboard>>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<PanelControl>(Self::follow_status)
            .detach();
        let view = cx.weak_entity();
        cx.default_global::<MirrorViews>().0.insert(panel, view);
        let mut this = Self {
            panel,
            source,
            waiting,
            dashboard,
            ending: false,
            watch_generation: 0,
            close_generation: 0,
            hidden_for_close: false,
            minimized: None,
        };
        if let Some(waiting) = &this.waiting {
            // nyaw の中のコンポジターに出たウィンドウは、ダッシュボードの監視（[`windows_opened`]）が渡す。
            expect_window(
                panel,
                Expected::App(waiting.app.clone()),
                cx.weak_entity(),
                cx,
            );
            this.wait_for_window(cx);
        } else {
            this.watch_successor(cx);
        }
        this
    }

    /// ミラーリングの状態に合わせる。表示していたウィンドウが閉じたらパネルを閉じ（同じアプリがすぐ出し直したウィンドウは再表示
    /// する）、最小化されたらバーにしまう（出したらミラーリングを再開始してウィンドウを戻す）。
    fn follow_status(&mut self, cx: &mut Context<Self>) {
        let Some((status, hidden)) = cx
            .global::<PanelControl>()
            .panels
            .get(&self.panel)
            .filter(|p| !p.status.closed)
            .map(|p| (p.status.desktop.clone(), p.status.hidden))
        else {
            return;
        };
        match self.minimized {
            Some(false) if hidden => self.minimized = Some(true),
            Some(true) if !hidden && status == Some(Status::Minimized) => {
                self.retry(cx);
                return;
            }
            _ => {}
        }
        if matches!(
            status,
            Some(Status::Starting | Status::Permission | Status::Streaming)
        ) {
            self.ending = false;
            return;
        }
        if self.ending {
            return;
        }
        let window = self
            .source
            .as_ref()
            .is_some_and(|s| s.kind == SourceKind::Window);
        match status {
            Some(Status::Minimized) => {
                self.ending = true;
                self.watch_generation += 1;
                // デスクトップのタスクバーと同じく、ダッシュボードのバーにしまう。
                if let Some(dashboard) = self.dashboard.clone() {
                    self.minimized = Some(false);
                    let panel = self.panel;
                    let _ = dashboard.update(cx, |d, cx| d.minimize(panel, cx));
                }
                ui::notify(self.panel, cx);
            }
            Some(Status::Closed | Status::Failed(_)) if window => {
                self.ending = true;
                ui::notify(self.panel, cx);
                let gone = match &status {
                    Some(Status::Failed(error)) => {
                        error.reason() == kernel::desktop::Reason::WindowUnavailable
                    }
                    _ => true,
                };
                if gone && self.source.as_ref().is_some_and(Source::concrete) {
                    self.close_unless_reopened(cx);
                }
                self.watch_successor(cx);
            }
            _ => {}
        }
    }

    /// 映していたウィンドウが閉じた。待つ間はパネルを隠し（デスクトップでウィンドウが閉じたのと同じく、すぐ消える）、
    /// 同じアプリが [`REOPEN_WAIT`] の間にウィンドウを出し直せば、出してそれを映す（[`windows_opened`]）。出さなければ
    /// パネルを閉じる。
    fn close_unless_reopened(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.source.clone() else {
            return;
        };
        if !self.hidden_for_close {
            self.hidden_for_close = true;
            commands(self.panel, [PanelCommand::Hide(true)], cx);
            // ボタンも、パネルと同じくすぐ消す（出し直されたら戻す）。
            if let Some(dashboard) = &self.dashboard {
                let panel = self.panel;
                let _ = dashboard.update(cx, |d, cx| d.hold_stream(panel, cx));
            }
        }
        self.close_generation += 1;
        let generation = self.close_generation;
        expect_window(self.panel, Expected::Reopen(old), cx.weak_entity(), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REOPEN_WAIT).await;
            let _ = this.update(cx, |m, cx| {
                if m.ending && m.close_generation == generation {
                    forget_expected(m.panel, cx);
                    commands(m.panel, [PanelCommand::Close], cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn restart(&mut self, source: Source, cx: &mut Context<Self>) {
        self.watch_generation += 1;
        self.close_generation += 1;
        self.minimized = None;
        if std::mem::take(&mut self.hidden_for_close) {
            commands(self.panel, [PanelCommand::Hide(false)], cx);
            if let Some(dashboard) = &self.dashboard {
                let panel = self.panel;
                let _ = dashboard.update(cx, |d, cx| d.release_stream(panel, cx));
            }
        }
        forget_expected(self.panel, cx);
        self.source = Some(source.clone());
        if let Some(mirrors) = cx.try_global::<Mirrors>() {
            let mut mirrors = mirrors.0.clone();
            if let Some((current, _, _)) = mirrors.iter_mut().find(|(_, id, _)| *id == self.panel) {
                *current = source.clone();
            }
            cx.set_global(Mirrors(mirrors));
        }
        commands(self.panel, [stream(source, cx)], cx);
        ui::notify(self.panel, cx);
        self.watch_successor(cx);
    }

    /// このパネルのまま `source` のミラーリングに切り替える（ナビゲーションバーのタイトルの一覧。[`Dashboard::switch_in`]）。
    /// 起動を待っていたパネルなら、待つのをやめる。ダッシュボードの更新の最中に呼ぶので、ダッシュボードには触れない。
    pub(crate) fn switch_source(&mut self, source: Source, cx: &mut Context<Self>) {
        self.waiting = None;
        self.ending = false;
        self.hidden_for_close = false;
        let registered = cx
            .try_global::<Mirrors>()
            .is_some_and(|m| m.0.iter().any(|(_, id, _)| *id == self.panel));
        if !registered {
            cx.default_global::<Mirrors>()
                .0
                .push((source.clone(), self.panel, false));
        }
        self.restart(source, cx);
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        self.ending = true;
        self.restart(source, cx);
    }

    /// 起動直後にメインウィンドウが別ウィンドウへ遷移するアプリを追跡する。既存の他ウィンドウは候補としない。
    /// 後継を探す価値のないウィンドウ（[`kernel::desktop::Capabilities::successor`]。nyaw の中のコンポジターのもの）は
    /// 追わない（同じアプリの別のウィンドウを後継と取り違える）。
    fn watch_successor(&mut self, cx: &mut Context<Self>) {
        if !kernel::desktop::capabilities().successor {
            return;
        }
        let Some(source) = self
            .source
            .clone()
            .filter(|s| s.kind == SourceKind::Window && s.concrete())
        else {
            return;
        };
        self.watch_generation += 1;
        let generation = self.watch_generation;
        cx.spawn(async move |this, cx| {
            let Ok(pending) = Sources::refresh() else {
                return;
            };
            let known = loop {
                if let Some(result) = pending.poll() {
                    break result;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            };
            let Ok(known) = known else { return };
            let started = Instant::now();
            while started.elapsed() < LAUNCH_WAIT {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let active = this.update(cx, |m, _| {
                    m.watch_generation == generation
                        && m.source.as_ref().is_some_and(|s| s.same_target(&source))
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
                let Ok(pending) = Sources::refresh() else {
                    continue;
                };
                let sources = loop {
                    if let Some(result) = pending.poll() {
                        break result;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                };
                if let Ok(sources) = sources
                    && let Some(next) = source.successor(&known, &sources)
                {
                    let _ = this.update(cx, |m, cx| {
                        if m.watch_generation == generation {
                            m.restart(next, cx);
                        }
                    });
                    return;
                }
            }
        })
        .detach();
    }

    /// 起動済みアプリのウィンドウをポーリングし、検出したらミラーリングを開始する。[`LAUNCH_WAIT`] 内に出現しなければ中止する。
    fn wait_for_window(&self, cx: &mut Context<Self>) {
        let Some(app) = self.waiting.as_ref().map(|w| w.app.clone()) else {
            return;
        };
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LAUNCH_POLL).await;
                let found = match Sources::refresh() {
                    Ok(pending) => loop {
                        if let Some(result) = pending.poll() {
                            break result
                                .ok()
                                .and_then(|s| s.into_iter().find(|s| s.owned_by(&app)));
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                    },
                    Err(_) => None,
                };
                let gave_up = started.elapsed() > LAUNCH_WAIT;
                let done = this.update(cx, |m, cx| match found {
                    Some(source) => {
                        m.found(source, cx);
                        true
                    }
                    None if gave_up => {
                        if let Some(w) = &mut m.waiting {
                            w.gave_up = true;
                        }
                        ui::notify(m.panel, cx);
                        true
                    }
                    None => false,
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// 待機中のウィンドウ `source` が出現した: このパネルでミラーリングを開始し、ダッシュボードにミラーリングボタンを追加する。
    pub(crate) fn found(&mut self, source: Source, cx: &mut Context<Self>) {
        // ダッシュボードの監視とポーリングの両方が見つけることがある。先に見つけたほうだけを使う。
        let Some(waiting) = self.waiting.take() else {
            return;
        };
        forget_expected(self.panel, cx);
        let icon = waiting.icon;
        self.source = Some(source.clone());
        start_mirror(self.panel, source, icon, self.dashboard.clone(), false, cx);
        ui::notify(self.panel, cx);
        self.watch_successor(cx);
    }
}

impl Render for Mirror {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let state = match &self.waiting {
            Some(w) if w.gave_up => MirrorState::LaunchFailed,
            Some(_) => MirrorState::Launching,
            None => MirrorState::from_status(
                cx.try_global::<PanelControl>()
                    .and_then(|c| c.panels.get(&self.panel))
                    .and_then(|s| s.status.desktop.clone()),
            ),
        };
        let selector = if self.waiting.is_some() {
            "mirror-waiting"
        } else {
            "mirror-status"
        };
        let action = state.action().map(|action| {
            components::button(&theme, action.id(), action.label(cx), Variant::Default)
                .on_click(cx.listener(|this, _, _, cx| this.retry(cx)))
                .into_any_element()
        });
        mirror_screen(&theme, &state, action, cx).debug_selector(move || selector.into())
    }
}

/// パネル `panel` で `source` のミラーリングを開始する: ミラー一覧に登録し、ミラーリングを要求し、`dashboard` があればミラーリングボタンを追加する。
fn start_mirror(
    panel: PanelId,
    source: Source,
    icon: Option<Arc<RenderImage>>,
    dashboard: Option<WeakEntity<Dashboard>>,
    resident: bool,
    cx: &mut App,
) {
    // クローズ済みを除外し、新しいソースを登録する。
    let closed = |id: &PanelId| {
        cx.try_global::<PanelControl>()
            .and_then(|c| c.panels.get(id))
            .is_some_and(|p| p.status.closed)
    };
    let mut mirrors: Vec<_> = cx
        .try_global::<Mirrors>()
        .map(|m| {
            m.0.iter()
                .filter(|(_, id, _)| !closed(id))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    mirrors.push((source.clone(), panel, resident && dashboard.is_some()));
    cx.set_global(Mirrors(mirrors));
    let (name, kind) = (SharedString::from(source.name.clone()), source.kind);
    commands(panel, [stream(source, cx)], cx);
    if let Some(dashboard) = dashboard {
        let _ = dashboard.update(cx, |d, cx| {
            d.add_stream(panel, kind, name, icon, resident, cx)
        });
    }
}

/// 起動済みアプリ `app` の画面仕様: 生成時はアイコン・名前・「起動中」を表示して待機し、ウィンドウ出現後に
/// ミラーリングを開始する（[`Mirror::wait_for_window`]）。`dashboard` があればドッキングして開く（ランチャーと入れ替わる）。
pub(crate) fn launch_spec(
    app: InstalledApp,
    icon: Option<Arc<RenderImage>>,
    dashboard: Option<WeakEntity<Dashboard>>,
    from: PanelId,
    docked: bool,
) -> PanelSpec {
    let title = app.name.clone();
    let stash = dashboard.clone();
    let spec = PanelSpec::spawn(from, move |panel, _, cx: &mut Context<Mirror>| {
        if docked {
            match &dashboard {
                Some(dashboard) => dock_opened(dashboard, panel, cx),
                None => ui::dock(panel, cx),
            }
        }
        // 起動を押した時点でバーにボタンを出す（ウィンドウが出るまで待たない）。
        if let Some(dashboard) = &dashboard {
            let name = SharedString::from(app.name.clone());
            let icon = icon.clone();
            let _ = dashboard.update(cx, |d, cx| {
                d.add_stream(panel, SourceKind::Window, name, icon, false, cx)
            });
        }
        let waiting = Waiting {
            app,
            icon,
            gave_up: false,
        };
        Mirror::new(panel, None, Some(waiting), dashboard, cx)
    });
    // ドッキング対象は、起動元の手前ではなくドッキングスロットに合わせて正面に配置する。
    let spec = if docked {
        spec.in_view(SCREEN_POSE)
    } else {
        spec
    };
    let spec = window_controls(spec.sized(SIZE_M, RES_PX))
        .titled_text(title)
        .dockable()
        .with_os_keyboard();
    match stash {
        Some(dashboard) => with_stream_menu(
            spec.source_minimizable({
                let dashboard = dashboard.clone();
                move |id, cx| {
                    let _ = dashboard.update(cx, |d, cx| d.minimize(id, cx));
                }
            }),
            dashboard,
            SourceKind::Window,
        ),
        None => spec,
    }
}

/// ナビゲーションバーのタイトルを押すと、ダッシュボードの同じ種類（`kind`。ディスプレイかアプリ）のミラーリングの一覧を開く
/// （[`Dashboard::open_stream_menu`]）。ダッシュボードのバーに並ぶミラーリングだけが対象で、付属するウィンドウなどは押せない。
fn with_stream_menu(
    spec: PanelSpec,
    dashboard: WeakEntity<Dashboard>,
    kind: SourceKind,
) -> PanelSpec {
    spec.title_menu(move |owner, cx| {
        let _ = dashboard.update(cx, |d, cx| d.open_stream_menu(owner, kind, cx));
    })
}

/// ミラーリング中パネルの一覧とそのソース・常駐フラグ。同一画面・ウィンドウは1枚のみミラーリングする（[`mirror_of`]）。
#[derive(Default)]
struct Mirrors(Vec<(Source, PanelId, bool)>);

impl gpui::Global for Mirrors {}

/// ミラーリングパネルのビュー（[`Mirror`]。パネルごと）。タイトルの一覧で、開いた元のパネルのミラーリングを切り替えるのに使う。
#[derive(Default)]
struct MirrorViews(std::collections::HashMap<PanelId, WeakEntity<Mirror>>);

impl gpui::Global for MirrorViews {}

/// ミラーリングパネル `panel` のビュー（閉じていれば `None`）。
pub(crate) fn mirror_view(panel: PanelId, cx: &App) -> Option<WeakEntity<Mirror>> {
    let closed = cx
        .try_global::<PanelControl>()
        .and_then(|c| c.panels.get(&panel))
        .is_some_and(|p| p.status.closed);
    if closed {
        return None;
    }
    cx.try_global::<MirrorViews>()?.0.get(&panel).cloned()
}

/// ミラーリングパネル `panel` が表示している取得元（起動を待っている間や、閉じたパネルは `None`）。
pub(crate) fn source_of(panel: PanelId, cx: &App) -> Option<Source> {
    let closed = cx
        .try_global::<PanelControl>()
        .and_then(|c| c.panels.get(&panel))
        .is_some_and(|p| p.status.closed);
    if closed {
        return None;
    }
    cx.try_global::<Mirrors>()?
        .0
        .iter()
        .find(|(_, id, _)| *id == panel)
        .map(|(source, ..)| source.clone())
}

/// ミラーリングパネル `panel` を閉じる（別のパネルが同じ取得元を表示するため）。閉じたのが反映される前でも、その取得元を表示している
/// パネルとして扱わないよう、すぐに一覧から外す。そのパネル向けの OS キーボードも解除する。
pub(crate) fn close_mirror(panel: PanelId, cx: &mut App) {
    if let Some(mirrors) = cx.try_global::<Mirrors>()
        && mirrors.0.iter().any(|(_, id, _)| *id == panel)
    {
        cx.global_mut::<Mirrors>()
            .0
            .retain(|(_, id, _)| *id != panel);
    }
    if cx
        .try_global::<MirrorViews>()
        .is_some_and(|v| v.0.contains_key(&panel))
    {
        cx.global_mut::<MirrorViews>().0.remove(&panel);
    }
    forget_expected(panel, cx);
    if cx
        .try_global::<ui::keyboard::InputRouting>()
        .and_then(|r| r.active)
        .is_some_and(|s| s.target == panel)
    {
        ui::keyboard::dismiss_keyboard(cx);
    }
    commands(panel, [PanelCommand::Close], cx);
}

/// `source` をミラーリング中でクローズされていないパネルと、常駐（起動時に生成された画面）かどうか。
// ponytail: 生成は次フレームのため、同一フレームで2回押下すると2枚開く。問題になれば生成前の分も計上する。
pub(crate) fn mirror_of(source: &Source, cx: &App) -> Option<(PanelId, bool)> {
    let panels = &cx.try_global::<PanelControl>()?.panels;
    cx.try_global::<Mirrors>()?
        .0
        .iter()
        .find(|(s, id, _)| {
            s.same_target(source) && !panels.get(id).is_some_and(|p| p.status.closed)
        })
        .map(|&(_, id, resident)| (id, resident))
}

/// `source` と同じアプリのウィンドウをミラーリングしている、閉じていないパネル。
pub(crate) fn mirror_of_app(source: &Source, cx: &App) -> Option<PanelId> {
    let panels = &cx.try_global::<PanelControl>()?.panels;
    cx.try_global::<Mirrors>()?
        .0
        .iter()
        .rev()
        .find(|(s, id, _)| s.same_app(source) && !panels.get(id).is_some_and(|p| p.status.closed))
        .map(|&(_, id, _)| id)
}

/// 付属するウィンドウ `source`（[`Source::floating`]）を付ける本体のパネル（同じアプリの、付属ではないウィンドウを映して
/// 表示しているもののうち最初に開いたもの）と、そのアプリの付属するウィンドウを映しているパネルの数。
pub(crate) fn main_mirror_of(source: &Source, cx: &App) -> Option<(PanelId, usize)> {
    let panels = &cx.try_global::<PanelControl>()?.panels;
    let open = |id: &PanelId| !panels.get(id).is_some_and(|p| p.status.closed);
    let same: Vec<_> = cx
        .try_global::<Mirrors>()?
        .0
        .iter()
        .filter(|(s, id, _)| s.same_app(source) && open(id))
        .collect();
    let main = same
        .iter()
        .find(|(s, id, _)| !s.floating && !panels.get(id).is_some_and(|p| p.status.hidden))?;
    Some((main.1, same.iter().filter(|(s, ..)| s.floating).count()))
}

/// 付属するウィンドウ `source` を映すパネル。本体のパネル `main` の面に付き（[`PanelSpec::attached_to`]）、
/// ナビゲーションバーには閉じるボタン（ウィンドウに無いことがある）と OS キーボードのトグルだけを出し、最小化と
/// ドックのボタン、ダッシュボードのバーのボタンは持たない。`n` 枚目（0が最初）は右下へずらす。
pub(crate) fn attached_spec(
    source: Source,
    icon: Option<Arc<RenderImage>>,
    main: PanelId,
    n: usize,
) -> PanelSpec {
    let n = n as f32;
    // 奥行きは [`PanelSpec::attached_to`] が面に合わせる。
    let offset = Pose::new(Vec3::new(0.15 * n, -0.1 * n, 0.0), Quat::IDENTITY);
    let title = source.name.clone();
    let spec = PanelSpec::spawn(main, move |panel, _, cx: &mut Context<Mirror>| {
        start_mirror(panel, source.clone(), icon, None, false, cx);
        Mirror::new(panel, Some(source), None, None, cx)
    })
    .sized(SIZE_M, RES_PX)
    .offset(offset)
    .attached_to(main)
    .titled_text(title)
    .with_os_keyboard();
    window_controls(spec)
}

/// `source` をミラーリングするパネルの起動仕様。`docked` ならランチャーと入れ替わりにドッキングし、
/// そうでなければ起動元画面 `from` の手前に重ねて開く。
/// `resident`（`dashboard` がある場合）は常駐ミラーリング: 非表示で開き、`docked` なら続けてドッキングして表示する。
/// ナビゲーションバーではクローズせずドッキング解除して非表示にする。
/// タイトルはソース名で、ナビゲーションバーでクローズするとミラーリングも停止する。
pub(crate) fn mirror_spec(
    source: Source,
    icon: Option<Arc<RenderImage>>,
    dashboard: Option<WeakEntity<Dashboard>>,
    from: PanelId,
    resident: bool,
    docked: bool,
) -> PanelSpec {
    let source_title = source.name.clone();
    let source_kind = source.kind;
    let minimize = dashboard.clone().filter(|_| resident);
    let stash = dashboard.clone();
    let build = move |panel: PanelId, _: &mut Window, cx: &mut Context<Mirror>| {
        start_mirror(panel, source.clone(), icon, dashboard.clone(), resident, cx);
        if resident {
            commands(panel, [PanelCommand::Hide(true)], cx);
            // 非表示で開いてからドッキングして表示する（[`Dashboard::toggle_stream`]）。
            if docked && let Some(dashboard) = &dashboard {
                let _ = dashboard.update(cx, |d, cx| d.show_stream(panel, cx));
            }
        } else if docked {
            match &dashboard {
                Some(dashboard) => dock_opened(dashboard, panel, cx),
                None => ui::dock(panel, cx),
            }
        }
        Mirror::new(panel, Some(source), None, dashboard, cx)
    };
    let spec = PanelSpec::spawn(from, build);
    // ドッキング対象は、起動元の手前ではなくドッキングスロットに合わせて正面に配置する。
    let spec = if docked || resident {
        spec.in_view(SCREEN_POSE)
    } else {
        spec
    };
    let spec = match minimize {
        Some(dashboard) => spec.minimizable(move |id, cx| {
            let _ = dashboard.update(cx, |d, cx| d.minimize(id, cx));
        }),
        None => spec,
    };
    // ミラーリングは横幅を維持してアスペクト比を合わせるため、幅をドッキング画面と揃える。
    let spec = spec
        .sized(SIZE_M, RES_PX)
        .titled_text(source_title)
        .dockable()
        // ミラーリング中のデスクトップ・ウィンドウへ入力できるよう、ナビゲーションバーの左端に OS キーボードのトグルを表示する。
        .with_os_keyboard();
    match stash {
        Some(dashboard) => {
            let spec = if source_kind == SourceKind::Window {
                window_controls(spec).source_minimizable({
                    let dashboard = dashboard.clone();
                    move |id, cx| {
                        let _ = dashboard.update(cx, |d, cx| d.minimize(id, cx));
                    }
                })
            } else {
                spec
            };
            with_stream_menu(spec, dashboard, source_kind)
        }
        None => spec,
    }
}

/// ウィンドウのミラーリングの操作: 閉じるボタンでウィンドウを閉じ（[`PanelSpec::closes_source`]）、角でパネルの大きさを
/// 変えるとウィンドウの大きさも変える（[`PanelCommand::CornerResize`]）。OS が対応している場合だけ。
fn window_controls(spec: PanelSpec) -> PanelSpec {
    let capabilities = kernel::desktop::capabilities();
    let spec = if capabilities.close {
        spec.closes_source()
    } else {
        spec
    };
    if capabilities.resize {
        spec.corner_resize(WINDOW_MIN_PX, WINDOW_MAX_PX)
    } else {
        spec
    }
}

/// 角で変えられるウィンドウの大きさ（ピクセル）。
const WINDOW_MIN_PX: (u32, u32) = (320, 240);
const WINDOW_MAX_PX: (u32, u32) = (3840, 2160);

/// ウィンドウを待っているミラーリングパネル（[`expect_window`]）。nyaw の中のコンポジターに出たウィンドウを、ダッシュボードの
/// 監視が新しいパネルより先に渡す。
#[derive(Default)]
pub(crate) struct Expecting(Vec<(PanelId, Expected, WeakEntity<Mirror>)>);

impl gpui::Global for Expecting {}

/// 待っているウィンドウ。
#[derive(Clone)]
pub(crate) enum Expected {
    /// 起動したアプリの最初のウィンドウ（[`launch_spec`]）。
    App(InstalledApp),
    /// 閉じたウィンドウ（これ）と同じアプリが出し直したウィンドウ（[`Mirror::close_unless_reopened`]）。
    Reopen(Source),
}

impl Expected {
    fn matches(&self, source: &Source) -> bool {
        match self {
            Self::App(app) => !source.floating && source.owned_by(app),
            Self::Reopen(old) => {
                source.kind == SourceKind::Window
                    && old.floating == source.floating
                    && old.same_app(source)
            }
        }
    }
}

fn expect_window(panel: PanelId, expected: Expected, mirror: WeakEntity<Mirror>, cx: &mut App) {
    let list = &mut cx.default_global::<Expecting>().0;
    list.retain(|(p, _, _)| *p != panel);
    list.push((panel, expected, mirror));
}

fn forget_expected(panel: PanelId, cx: &mut App) {
    if let Some(list) = cx.try_global::<Expecting>()
        && list.0.iter().any(|(p, _, _)| *p == panel)
    {
        cx.global_mut::<Expecting>()
            .0
            .retain(|(p, _, _)| *p != panel);
    }
}

/// `source` を待っているパネルがあれば、そこで映す（渡したら `true`）。先に待ち始めたパネルから順に渡す。
pub(crate) fn hand_to_expecting(source: &Source, cx: &mut App) -> bool {
    loop {
        let Some(at) = cx
            .try_global::<Expecting>()
            .and_then(|e| e.0.iter().position(|(_, x, _)| x.matches(source)))
        else {
            return false;
        };
        let (_, expected, mirror) = cx.global_mut::<Expecting>().0.remove(at);
        let source = source.clone();
        let handed = mirror.update(cx, |m, cx| match expected {
            Expected::App(_) => m.found(source, cx),
            Expected::Reopen(_) => m.restart(source, cx),
        });
        if handed.is_ok() {
            return true;
        }
    }
}

#[cfg(test)]
mod tests;
