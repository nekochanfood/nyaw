//! バー（[`Dashboard`]）: メニュー・クイック設定・再生中・ランチャー・アップデートのボタンと、開いたミラーリングのボタン。
//! 押下で画面をドッキングし、再押下でクローズする。ミラーリングは蓄積され、選択すると既にドッキング中のものは非表示にして取り外す。

use super::*;

#[cfg(any(test, feature = "test-support"))]
static BAR_BUTTON_U: std::sync::Mutex<
    std::collections::BTreeMap<PanelId, std::collections::BTreeMap<&'static str, f32>>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());
#[cfg(any(test, feature = "test-support"))]
static LAST_BAR_PANEL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 最後に描画されたダッシュボードのバー上のボタン中心（ウィンドウ幅に対する 0..=1 の横位置。撮影・テスト用）。
#[cfg(any(test, feature = "test-support"))]
pub fn bar_button_u(name: &str) -> Option<f32> {
    let panel = LAST_BAR_PANEL.load(std::sync::atomic::Ordering::Relaxed);
    bar_button_u_for(panel, name)
}

/// 指定したパネル `panel` の最後に描画されたバー上のボタン中心（0..=1 の横位置。テスト用）。
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn bar_button_u_for(panel: PanelId, name: &str) -> Option<f32> {
    BAR_BUTTON_U.lock().unwrap().get(&panel)?.get(name).copied()
}

/// 撮影・テスト用にボタンの実際の描画中心（横位置 0..=1）を記録するラッパー。本番ビルドでは素通しする。
fn track_bar_button(
    panel: PanelId,
    name: Option<&'static str>,
    el: impl IntoElement,
) -> AnyElement {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(name) = name {
        return div()
            .relative()
            .flex_none()
            .child(
                gpui::canvas(
                    move |bounds, window, _| {
                        let width = f32::from(window.viewport_size().width).max(1.0);
                        let u = f32::from(bounds.center().x) / width;
                        LAST_BAR_PANEL.store(panel, std::sync::atomic::Ordering::Relaxed);
                        BAR_BUTTON_U
                            .lock()
                            .unwrap()
                            .entry(panel)
                            .or_default()
                            .insert(name, u);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(el)
            .into_any_element();
    }
    let _ = (panel, name);
    el.into_any_element()
}

/// 開いた画面 `id` をドッキングする。ドッキングしていたミラーリングは、閉じずにしまう（ほかの画面は、入れ替わりに閉じる）。
/// 開くのを要求したときではなく、パネルができてから呼ぶ。枚数の上限で開けなければ今の画面を残し、待つ間にドッキングし替えたミラーリングも
/// 閉じずにしまうため。
pub(crate) fn dock_opened(dashboard: &WeakEntity<Dashboard>, id: PanelId, cx: &mut App) {
    let _ = dashboard.update(cx, |d, cx| d.stash_docked(cx));
    ui::dock(id, cx);
    make_room(id, cx);
}

impl Dashboard {
    pub(crate) fn new(
        panel: PanelId,
        settings: Summon,
        debug: Summon,
        cx: &mut Context<Self>,
    ) -> Self {
        tick_every_minute(panel, cx);
        cx.set_global(Active(cx.weak_entity()));
        cx.observe_global::<PanelControl>(Self::close_on_outside_press)
            .detach();
        cx.observe_global::<PanelControl>(Self::follow_placement)
            .detach();
        cx.observe_global::<PanelControl>(Self::follow_style)
            .detach();
        // セットアップの後などに頼まれたら、チュートリアルを始める（`tutorial.rs`）。
        cx.observe_global::<PanelControl>(Self::follow_tutorial)
            .detach();
        // QR コードリーダーの読み取りと結果のパネル（`qr.rs`）。
        cx.observe_global::<PanelControl>(Self::follow_qr).detach();
        // 件数は未読通知数。
        cx.observe_global::<ui::notification::Read>(|this, cx| ui::notify(this.panel, cx))
            .detach();
        // トーストのカードを押下すると通知センター（クイック設定の一覧）を開く（非表示なら表示する）。
        cx.observe_global::<ui::notification::Center>(Self::open_center)
            .detach();
        // ミラーリングパネルがクローズされたら、1秒の定期更新を待たずにすぐボタンを除去する。
        cx.observe_global::<PanelControl>(|this, cx| {
            // 除去してから再描画を要求する（除去前に要求すると、要求自体がこの監視を呼び続ける）。
            let before = this.streams.len();
            this.prune_streams(cx);
            if this.streams.len() != before {
                ui::notify(this.panel, cx);
            }
        })
        .detach();
        cx.observe_global::<PanelControl>(|this, cx| {
            if this.center_waiting && !this.hidden(cx) {
                this.center_waiting = false;
                this.dock_center(cx);
            }
        })
        .detach();
        // 新規リリースの有無は起動時と、常駐して開いたままでも検知できるよう定期的に確認する（あればバーにボタンを表示）。
        // 更新できないビルド、開発ビルド、テストでは確認しない（更新できる開発ビルドでは、設定から手動で実行できる）。
        cx.observe_global::<updater::Updater>(|this, cx| ui::notify(this.panel, cx))
            .detach();
        let mut previous = (
            preferences::get(cx).update_channel,
            preferences::get(cx).auto_download,
        );
        cx.observe_global::<preferences::State>(move |this, cx| {
            let p = preferences::get(cx);
            let next = (p.update_channel, p.auto_download);
            if next != previous {
                previous = next;
                updater::auto_update(cx);
                ui::notify(this.panel, cx);
            }
        })
        .detach();
        if !cfg!(debug_assertions) && updater::supported(cx) {
            cx.spawn(async move |this, cx| {
                while this.update(cx, |_, cx| updater::check_now(cx)).is_ok() {
                    cx.background_executor().timer(updater::RECHECK).await;
                }
            })
            .detach();
        }
        // アプリ一覧の取得には数秒かかるため、起動時に事前取得する（ランチャー表示時に即座に使用可能にする）。
        let fetch = fetch_apps(cx);
        cx.spawn(async move |_, cx| match fetch.await {
            Ok(apps) => {
                cx.update(|cx| {
                    if !cx.has_global::<AppCatalog>() {
                        cx.set_global(AppCatalog(apps));
                    }
                });
            }
            Err(e) => logger::warn!("cannot list installed apps", error = e),
        })
        .detach();
        // モニター一覧の取得完了後、すべてのモニターのボタンをバーに並べる。ミラーリングパネルは初めて押したときに作る。
        // テストでは取得しない（OS 一覧の到着タイミングがテストの同期と競合し、ミラーリングの開閉状態が非決定的になる）。
        let preload = if cfg!(test) {
            None
        } else {
            Sources::refresh().ok()
        };
        // 再生中の画面と、`media` の権限を持つプラグイン（`nyaw.media.open_app`）から、再生中のアプリのウィンドウを
        // 開けるようにする。どちらも同じ一覧を使う。
        let media_windows = MediaWindows::new(cx.weak_entity(), panel);
        plugins::set_media_apps(media_windows.clone(), cx);
        if let Some(pending) = preload {
            cx.spawn(async move |this, cx| {
                let sources = loop {
                    if let Some(result) = pending.poll() {
                        break result;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                };
                match sources {
                    Ok(sources) => {
                        let _ = this.update(cx, |d, cx| d.list_screens(sources, cx));
                    }
                    Err(e) => logger::warn!("cannot list screens to mirror", error = e),
                }
            })
            .detach();
        }
        // 終了ダイアログの「開く」。
        let dashboard = cx.weak_entity();
        cx.set_global(ui::ShowEmbeddedApp(std::rc::Rc::new(move |id, cx| {
            show_app(id, dashboard.clone(), cx);
        })));
        // nyaw の中のコンポジターに出たウィンドウ（起動したアプリが開いた新しいウィンドウ）を、パネルで開く。
        // テストでは監視しない（[`windows_opened`] を直接呼ぶ）。
        if !cfg!(test) && kernel::desktop::embedded_windows_supported() {
            watch_windows(cx);
        }
        Self {
            panel,
            settings,
            debug,
            streams: Vec::new(),
            held: Vec::new(),
            menu: None,
            pages: Vec::new(),
            outside: None,
            placement: None,
            style: None,
            compose: None,
            prev_streams: Vec::new(),
            prev_media: false,
            prev_pins: Vec::new(),
            prev_update: false,
            prev_sep: false,
            overflow_menu: None,
            width: BAR_PX.0,
            scroll: ScrollHandle::new(),
            // 静止している間は再描画されない（出たままのバーを、次に描画したときに出し直さない）。隠した後の出し直しは `hidden` が担う。
            enter: Entering::new(!design::drive::driven(cx)).without_idle_replay(),
            center_asked: cx
                .try_global::<ui::notification::Center>()
                .map_or(0, |c| c.asked),
            center_waiting: false,
            tutorial: None,
            tour_asked: cx.try_global::<ui::tour::Tour>().map_or(0, |t| t.asked),
            tour_waiting: false,
            qr: qr::Reader::default(),
            media_windows,
        }
    }

    /// 通知センターの開閉要求（トーストのカード押下）を処理する。ダッシュボードを表示して一覧をドッキングする。
    /// ロックダウン中は無視する。
    fn open_center(&mut self, cx: &mut Context<Self>) {
        let asked = cx.global::<ui::notification::Center>().asked;
        if asked == self.center_asked {
            return;
        }
        self.center_asked = asked;
        if cx.global::<PanelControl>().settings.lockdown || ui::tour::running(cx) {
            return;
        }
        // コンパクトではバーを出さず、クイック設定を独立して開く（出ていれば、そのまま）。
        if compact(cx) {
            self.reveal_page(Page::QuickSettings, cx);
            return;
        }
        if self.hidden(cx) {
            // 表示は次フレームで行われ、非表示中はドッキングできない（画面が浮いたままになる）。表示後にドッキングする。
            show(self.panel, cx);
            self.center_waiting = true;
            return;
        }
        self.dock_center(cx);
    }

    /// 通知センター（クイック設定）をドッキングする（既にドッキング済みの場合は何もしない）。
    fn dock_center(&mut self, cx: &mut Context<Self>) {
        if self.current(cx) != Some(Page::QuickSettings) {
            self.toggle(Page::QuickSettings, cx);
        }
        ui::notify(self.panel, cx);
    }

    pub(crate) fn hidden(&self, cx: &App) -> bool {
        cx.global::<PanelControl>()
            .panels
            .get(&self.panel)
            .is_some_and(|p| p.status.hidden)
    }

    /// ダッシュボードを閉じているか。イマーシブではバーが隠れている間、コンパクトではコンポーズモードでない間。
    pub(crate) fn closed_now(&self, cx: &App) -> bool {
        if compact(cx) {
            !ui::compose_mode(cx)
        } else {
            self.hidden(cx)
        }
    }

    /// 開いているメニューのポップオーバー（外側押下でクローズ済みなら `None`）。
    pub(crate) fn open_menu(&self, cx: &App) -> Option<PanelId> {
        open_popover(self.menu, cx)
    }

    /// 並べきれないミラーリング（[`MAX_STREAM_BUTTONS`] 個を超えた分）。
    fn overflow(&self) -> &[Stream] {
        &self.streams[shown_streams(self.streams.len())..]
    }

    /// 並べきれないミラーリングの一覧ポップオーバーを開閉する（バーの右端に揃える）。
    fn toggle_overflow(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = open_popover(self.overflow_menu, cx) {
            close(id, cx);
            self.overflow_menu = None;
        } else {
            let streams = self.overflow().to_vec();
            let (bar, dashboard) = (self.panel, cx.weak_entity());
            let rows = streams.len();
            let (size, res) = overflow_size(rows);
            let bar_width = f32::from(self.scroll.bounds().size.width);
            let spec = PanelSpec::popover(bar, move |id, _, cx: &mut Context<StreamMenu>| {
                let _ = dashboard.update(cx, |d, _| d.overflow_menu = Some(id));
                StreamMenu {
                    panel: id,
                    dashboard,
                    streams,
                    current: None,
                }
            })
            .sized(size, res)
            .offset(overflow_offset(bar_width, rows))
            .without_resize();
            cx.default_global::<PanelControl>().spawns.push(spec);
        }
        ui::notify(self.panel, cx);
    }

    /// ミラーリングパネル `owner` のナビゲーションバーのタイトルから、同じ種類（`kind`。ディスプレイかアプリ）のミラーリングの一覧を開く。
    /// 選ぶと `owner` のまま、そのミラーリングに切り替わる（[`Self::switch_in`]）。
    pub(crate) fn open_stream_menu(
        &mut self,
        owner: PanelId,
        kind: SourceKind,
        cx: &mut Context<Self>,
    ) {
        let streams: Vec<_> = self
            .streams
            .iter()
            .filter(|s| s.kind == kind)
            .cloned()
            .collect();
        let dashboard = cx.weak_entity();
        let spec = ui::bar_popover(
            owner,
            ui::BarSide::Left,
            streams.len(),
            move |id, _, _: &mut Context<StreamMenu>| StreamMenu {
                panel: id,
                dashboard,
                streams,
                current: Some(owner),
            },
        );
        cx.default_global::<PanelControl>().spawns.push(spec);
    }

    /// メニューを開閉する。表示中にボタンを押下すると外側押下として扱われ、オーバーレイがクローズする。
    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        // バーは内容幅で中央配置され、幅はミラーリング等で変動する。現在のバーの左端に合わせて開く。
        let offset = menu_offset(f32::from(self.scroll.bounds().size.width));
        let bar = self.panel;
        if let Some(id) = self.open_menu(cx) {
            close(id, cx);
            self.menu = None;
        } else {
            let dashboard = cx.weak_entity();
            let spec = PanelSpec::popover(bar, move |id, _, cx: &mut Context<Menu>| {
                let _ = dashboard.update(cx, |d, _| d.menu = Some(id));
                Menu {
                    panel: id,
                    dashboard,
                }
            })
            .sized(menu_m(), menu_px())
            .offset(offset)
            .without_resize();
            cx.default_global::<PanelControl>().spawns.push(spec);
        }
        ui::notify(self.panel, cx);
    }

    /// ミラーリング `panel` を開いた（ドッキング・非表示化は呼び出し側が行う。`resident` なら常駐ミラーリングで、非表示で開いた）。バーにボタンを追加する。
    pub(crate) fn add_stream(
        &mut self,
        panel: PanelId,
        kind: SourceKind,
        name: SharedString,
        icon: Option<Arc<RenderImage>>,
        resident: bool,
        cx: &mut Context<Self>,
    ) {
        // 起動を押した時点でボタンを出したパネル（[`launch_spec`]）は、ウィンドウが出たら名前とアイコンを替える。
        if let Some(stream) = self.streams.iter_mut().find(|s| s.panel() == Some(panel)) {
            stream.name = name;
            if icon.is_some() {
                stream.icon = icon;
            }
            ui::notify(self.panel, cx);
            return;
        }
        // 先にボタンを並べたモニターは、同じ項目にパネルを割り当てる。
        let listed = self.streams.iter_mut().find(|s| {
            matches!(&s.target, Target::Source(source)
                if mirror_of(source, cx).is_some_and(|(id, _)| id == panel))
        });
        match listed {
            Some(stream) => {
                stream.target = Target::Panel(panel);
                stream.stashed = resident;
            }
            None => self.streams.push(Stream {
                key: stream_key(panel),
                target: Target::Panel(panel),
                kind,
                name,
                icon,
                stashed: resident,
            }),
        }
        ui::notify(self.panel, cx);
    }

    /// すべてのモニターのボタンを常駐ミラーリングとしてバーに並べる。ミラーリングパネルは作らない（[`Self::activate`]）。
    /// 起動直後の GPU メモリーとキャプチャーを節約する。既にミラーリング中のモニターは並べない。
    fn list_screens(&mut self, mut sources: Vec<Source>, cx: &mut Context<Self>) {
        sources.sort_by(|a, b| a.name.cmp(&b.name));
        let screens = sources
            .into_iter()
            .filter(|s| s.kind == SourceKind::Screen && s.concrete() && mirror_of(s, cx).is_none());
        let screens: Vec<_> = screens.collect();
        self.streams
            .extend(screens.into_iter().enumerate().map(|(i, source)| Stream {
                key: format!("dashboard-screen-{i}").into(),
                kind: source.kind,
                name: source.name.clone().into(),
                icon: None,
                stashed: true,
                target: Target::Source(source),
            }));
        ui::notify(self.panel, cx);
    }

    /// まだミラーリングパネルを作っていない取得元 `source`（モニターや、パネルを譲った取得元）のボタンがバーにあるか。
    pub(crate) fn lists_source(&self, source: &Source) -> bool {
        self.streams
            .iter()
            .any(|s| matches!(&s.target, Target::Source(listed) if listed.same_target(source)))
    }

    /// バーのミラーリングボタン `key` を押した。パネルがあればドッキングとドッキング解除を切り替え、まだなければミラーリングパネルを作ってドッキングする
    /// （モニターは常駐ミラーリング。パネルを譲ったウィンドウは、ほかのウィンドウと同じく常駐しないミラーリング）。
    pub(crate) fn activate(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(stream) = self.streams.iter().find(|s| s.key.as_ref() == key) else {
            return;
        };
        match stream.target.clone() {
            Target::Panel(id) => self.toggle_stream(id, cx),
            Target::Source(source) => {
                let resident = source.kind == SourceKind::Screen;
                let icon = stream.icon.clone();
                let dashboard = Some(cx.weak_entity());
                let spec = mirror_spec(source, icon, dashboard, self.panel, resident, true);
                cx.default_global::<PanelControl>().spawns.push(spec);
            }
        }
    }

    /// ミラーリングパネル `owner` のナビゲーションバーのタイトルの一覧で、ミラーリングのボタン `key` を選んだ。新しいパネルを出さず、
    /// `owner` のまま選んだ取得元にミラーリングを切り替える（ドッキングしていても独立していても、パネルはその場に残る）。
    /// - 選んだ取得元をほかのパネルが映していれば、そのパネルは閉じずに、`owner` が映していた取得元を映させて最小化する
    ///   （同じ取得元を2枚で映さない）。バーでは、`owner` が映していた取得元のボタンがそのパネルを指す。
    /// - バーでは、選んだ取得元のボタンが `owner` を指す（はめていれば、強調するボタンが移る）。ほかに映しているパネルが
    ///   無ければ、`owner` が映していた取得元のボタンは、パネルを作る前のボタンとしてバーに残す（押せば、また開ける）。
    ///
    /// ロックダウン中は切り替えない。
    pub(crate) fn switch_in(&mut self, owner: PanelId, key: &str, cx: &mut Context<Self>) {
        if cx.global::<PanelControl>().settings.lockdown {
            return;
        }
        let Some(at) = self.streams.iter().position(|s| s.key.as_ref() == key) else {
            return;
        };
        let chosen = &self.streams[at];
        if chosen.panel() == Some(owner) {
            return;
        }
        let source = match &chosen.target {
            Target::Source(source) => source.clone(),
            // 起動を待っている（まだウィンドウが無い）パネルは、映すものが無いので切り替えない。
            Target::Panel(panel) => match source_of(*panel, cx) {
                Some(source) => source,
                None => return,
            },
        };
        let Some(mirror) = mirror_view(owner, cx) else {
            return;
        };
        let name = chosen.name.clone();
        let previous = source_of(owner, cx).filter(Source::concrete);
        let from = self.streams.iter().position(|s| s.panel() == Some(owner));
        // 選んだ取得元を映しているほかのパネル。
        let replaced = chosen
            .panel()
            .or_else(|| mirror_of(&source, cx).map(|(id, _)| id))
            .filter(|&id| id != owner);
        // ほかのパネルは閉じずに、`owner` が映していた取得元と入れ替えて最小化する（同じ取得元を2枚で映さない）。
        // 入れ替えるものが無い（起動を待っていた）か、バーにボタンが無いパネルからなら、ほかのパネルを閉じる。
        let minimized = match (replaced, &previous, from) {
            (Some(replaced), Some(previous), Some(from)) => match mirror_view(replaced, cx) {
                Some(view) => {
                    let _ = view.update(cx, |m, cx| m.switch_source(previous.clone(), cx));
                    ui::retitle(replaced, self.streams[from].name.clone(), cx);
                    Some(replaced)
                }
                None => None,
            },
            _ => None,
        };
        if let Some(replaced) = replaced
            && minimized.is_none()
        {
            close_mirror(replaced, cx);
        }
        let _ = mirror.update(cx, |m, cx| m.switch_source(source, cx));
        ui::retitle(owner, name, cx);
        let stashed = from.is_some_and(|i| self.streams[i].stashed);
        let chosen = &mut self.streams[at];
        chosen.target = Target::Panel(owner);
        chosen.stashed = stashed;
        if let Some(from) = from {
            let stream = &mut self.streams[from];
            match (minimized, previous) {
                (Some(replaced), _) => stream.target = Target::Panel(replaced),
                (None, Some(previous)) => {
                    stream.target = Target::Source(previous);
                    stream.stashed = true;
                }
                (None, None) => {
                    self.streams.remove(from);
                }
            }
        }
        if let Some(replaced) = minimized {
            self.stash(replaced, cx);
        }
        ui::notify(self.panel, cx);
    }

    /// まだパネルを作っていない取得元のうち、閉じたウィンドウ `closed` のボタンをバーから外す。
    pub(crate) fn forget_sources(&mut self, closed: &[Source], cx: &mut Context<Self>) {
        let before = self.streams.len();
        self.streams.retain(|s| {
            !matches!(&s.target, Target::Source(listed)
                if listed.kind == SourceKind::Window && closed.iter().any(|c| c.same_target(listed)))
        });
        if self.streams.len() != before {
            ui::notify(self.panel, cx);
        }
    }

    /// ドッキング中のミラーリングを、クローズせず非表示にして取り外す（ボタンで再表示可能）。ミラーリングでなければ何もしない
    /// （他の画面は、次にドッキングする画面と入れ替わりにクローズされる）。
    pub(crate) fn stash_docked(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = ui::docked(cx) {
            self.stash(id, cx);
        }
    }

    /// 常駐ミラーリング `id` をドッキング解除して非表示にする（ナビゲーションバーの最小化ボタン）。ドッキング中でも独立状態でも、非表示にしてバーに残す。
    pub(crate) fn minimize(&mut self, id: PanelId, cx: &mut Context<Self>) {
        self.stash(id, cx);
        ui::notify(self.panel, cx);
    }

    /// ミラーリング `id` を、クローズせず非表示にして取り外す。ミラーリングでなければ何もしない。
    pub(crate) fn stash(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let Some(stream) = self.streams.iter_mut().find(|s| s.panel() == Some(id)) else {
            return;
        };
        stream.stashed = true;
        // OS キーボードは残し、しまったウィンドウを前面化して入力しないよう、このミラーリングから切り離す。
        ui::keyboard::detach_os_keyboard(id, cx);
        // 先に非表示にしてから取り外す（表示したまま取り外すと、離脱アニメーションが見えてしまう）。
        commands(id, [PanelCommand::Hide(true)], cx);
        ui::undock(id, cx);
    }

    /// ミラーリング `id` をドッキングする（ドッキング中のミラーリングは非表示化し、他の画面はクローズする）。既にドッキング済みなら非表示化する。
    pub fn toggle_stream(&mut self, id: PanelId, cx: &mut Context<Self>) {
        // コンパクトでは、ドッキングせずに独立したパネルのまま表示・非表示にする。
        if compact(cx) {
            if self.stream_shown(id, cx) {
                self.stash(id, cx);
            } else {
                self.reveal_stream(id, cx);
            }
            ui::notify(self.panel, cx);
            return;
        }
        let previous = ui::docked(cx);
        let docked = previous == Some(id);
        // ミラーリング間の切り替え時は、表示中の OS キーボードを次のミラーリングに引き渡す（しまうときに切り離される前に行う）。
        if !docked
            && let Some(previous) = previous
            && [previous, id]
                .iter()
                .all(|p| self.streams.iter().any(|s| s.panel() == Some(*p)))
        {
            ui::keyboard::hand_over_os_keyboard(previous, id, cx);
        }
        self.stash_docked(cx);
        if !docked && let Some(stream) = self.streams.iter_mut().find(|s| s.panel() == Some(id)) {
            stream.stashed = false;
            // 非表示のままドッキングしてから表示する。先に表示すると、非表示時の位置（その後ダッシュボードを移動していれば遠方）から
            // ドッキング位置へスライド・回転して入ってくる。
            ui::dock(id, cx);
            // ミラーリング対象のウィンドウを OS 上で前面化する（そのまま操作できるようにする）。
            commands(
                id,
                [
                    PanelCommand::FitHeight(SIZE_M.y),
                    PanelCommand::Hide(false),
                    PanelCommand::FocusSource,
                ],
                cx,
            );
            make_room(id, cx);
        }
        ui::notify(self.panel, cx);
    }

    /// ミラーリング `id` が、しまわずに見えているか。
    pub(crate) fn stream_shown(&self, id: PanelId, cx: &App) -> bool {
        let hidden = (cx.global::<PanelControl>().panels.get(&id)).is_some_and(|p| p.status.hidden);
        !hidden
            && self
                .streams
                .iter()
                .any(|s| s.panel() == Some(id) && !s.stashed)
    }

    /// しまっていたミラーリング `id` を、ドッキングせずに、画面が立つ所（[`screen_placed`]）へ出す（コンパクト）。
    fn reveal_stream(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let Some(stream) = self.streams.iter_mut().find(|s| s.panel() == Some(id)) else {
            return;
        };
        stream.stashed = false;
        let place = PanelCommand::Place(screen_placed(cx));
        let fit = PanelCommand::FitHeight(SIZE_M.y);
        let show = [PanelCommand::Hide(false), PanelCommand::FocusSource];
        commands(id, [place, fit].into_iter().chain(show), cx);
        make_room(id, cx);
    }

    /// ミラーリング `id` がダッシュボードのミラーリングで、未ドッキングならドッキングする（独立状態のものは移動しない）。
    /// コンパクトでは、しまっていれば出す。
    pub(crate) fn show_stream(&mut self, id: PanelId, cx: &mut Context<Self>) {
        if compact(cx) {
            if !self.stream_shown(id, cx) {
                self.reveal_stream(id, cx);
                ui::notify(self.panel, cx);
            }
            return;
        }
        if ui::docked(cx) != Some(id) && self.streams.iter().any(|s| s.panel() == Some(id)) {
            self.toggle_stream(id, cx);
        }
    }

    /// ミラーリング `id` のウィンドウが閉じた。再び開くのを待つ間（[`super::mirror`]）、ボタンだけ先にバーから外す。
    pub(crate) fn hold_stream(&mut self, id: PanelId, cx: &mut Context<Self>) {
        if let Some(at) = self.streams.iter().position(|s| s.panel() == Some(id)) {
            self.held.push((at, self.streams.remove(at)));
            ui::notify(self.panel, cx);
        }
    }

    /// 待っていたミラーリング `id` のウィンドウが再び開いた。外していたボタンをもとの位置に戻す。
    pub(crate) fn release_stream(&mut self, id: PanelId, cx: &mut Context<Self>) {
        if let Some(held) = self.held.iter().position(|(_, s)| s.panel() == Some(id)) {
            let (at, stream) = self.held.remove(held);
            self.streams.insert(at.min(self.streams.len()), stream);
            ui::notify(self.panel, cx);
        }
    }

    /// クローズ済みミラーリングのボタンを除去する。独立状態のものは残す（ボタンで復帰可能）。
    fn prune_streams(&mut self, cx: &App) {
        let ctl = cx.global::<PanelControl>();
        self.held.retain(|(_, s)| {
            !s.panel()
                .is_some_and(|id| ctl.panels.get(&id).is_some_and(|p| p.status.closed))
        });
        self.streams.retain(|s| {
            !s.panel()
                .is_some_and(|id| ctl.panels.get(&id).is_some_and(|p| p.status.closed))
        });
    }

    /// 現在ドッキング中の画面（表示用。隠している間も選択中として扱う）。
    pub fn current(&self, cx: &App) -> Option<Page> {
        let docked = ui::docked_panel(cx)?;
        self.pages
            .iter()
            .find(|&&(_, id)| id == docked)
            .map(|(page, _)| page.clone())
    }

    /// `page` の未クローズ画面（ドッキング中でも、取り外して独立させた状態でも）。
    pub(crate) fn page_panel(&self, page: Page, cx: &App) -> Option<PanelId> {
        let closed = |id: &PanelId| {
            cx.try_global::<PanelControl>()
                .and_then(|c| c.panels.get(id))
                .is_some_and(|p| p.status.closed)
        };
        self.pages
            .iter()
            .find(|(p, id)| *p == page && !closed(id))
            .map(|&(_, id)| id)
    }

    /// コンパクトで、`page` の画面を出す。出ていれば再描画するだけにし、無ければ開く。呼び出しの終わりで隠れていれば、
    /// 閉じて開き直す（呼び出しで隠れたパネルは、次の呼び出しまで出せない）。
    pub(crate) fn reveal_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let hidden = |id: PanelId, cx: &App| {
            (cx.global::<PanelControl>().panels.get(&id)).is_some_and(|p| p.status.hidden)
        };
        match self.page_panel(page.clone(), cx) {
            Some(id) if !hidden(id, cx) => ui::redraw(id, cx),
            Some(_) => {
                self.toggle(page.clone(), cx);
                self.toggle(page, cx);
            }
            None => self.toggle(page, cx),
        }
    }

    /// `page` の画面をドッキングする（ドッキング中の画面はクローズする）。既にドッキング済みならクローズする。
    /// 取り外して独立させた画面が存在すれば、新規に開かずそれを再ドッキングする。
    ///
    /// コンパクトでは、はめずに、画面が立つ所（[`screen_placed`]）に独立して開く。同じ所に別の画面があれば、奥へ
    /// 押す（[`make_room`]）。開いていれば閉じる。
    pub fn toggle(&mut self, page: Page, cx: &mut Context<Self>) {
        if compact(cx)
            && let Some(id) = self.page_panel(page.clone(), cx)
        {
            close(id, cx);
            self.pages.retain(|&(_, p)| p != id);
            ui::notify(self.panel, cx);
            return;
        }
        if self.current(cx).as_ref() == Some(&page) {
            if let Some(id) = ui::docked(cx) {
                close(id, cx);
                self.pages.retain(|&(_, p)| p != id);
            }
        } else if let Some(id) = self.page_panel(page.clone(), cx) {
            self.stash_docked(cx);
            ui::dock(id, cx);
            make_room(id, cx);
        } else {
            // プラグインのページは、プラグインが動いていてページがあるときだけ開く。
            let plugin = match &page {
                Page::Plugin { key, dir } => {
                    let found = (plugins::list(cx).into_iter())
                        .find(|p| p.key == key.as_ref() && p.dir == *dir && !p.disabled);
                    let Some(title) = found.and_then(|p| p.page) else {
                        return;
                    };
                    Some((key.to_string(), dir.clone(), title))
                }
                _ => None,
            };
            let dashboard = cx.weak_entity();
            let tracked = page.clone();
            let opened = Box::new(move |id, cx: &mut App| {
                dock_opened(&dashboard, id, cx);
                let _ = dashboard.update(cx, |d, cx| d.track(tracked, id, cx));
            });
            let spec = match page {
                Page::QuickSettings | Page::Launcher | Page::NowPlaying => {
                    screen_spec(self.panel, page, cx.weak_entity(), opened)
                }
                Page::Debug => (self.debug)(self.panel, opened),
                Page::Settings => (self.settings)(self.panel, opened),
                Page::Plugin { .. } => {
                    let (key, dir, title) = plugin.expect("checked above");
                    plugins::page_spec(self.panel, key, dir, title, opened).sized(SIZE_M, RES_PX)
                }
            };
            // ドッキングする画面は、起動元（バー）の手前ではなく、ドッキング位置に合わせて正面に配置する。コンパクトでは
            // はめないので、設定の距離・高さで画面が立つ所に置く。
            let at = if compact(cx) {
                screen_placed(cx)
            } else {
                SCREEN_POSE
            };
            cx.default_global::<PanelControl>()
                .spawns
                .push(spec.fit_height(SIZE_M.y).in_view(at).dockable());
        }
        ui::notify(self.panel, cx);
    }

    /// アップデートボタン: 設定のアップデート画面を表示する（設定が未ドッキングならドッキングする）。
    pub(crate) fn open_update(&mut self, cx: &mut Context<Self>) {
        updater::reveal(cx);
        // コンパクトでは開いている設定を閉じずに使う（押し直すと閉じるのは、設定のボタンだけ）。
        if compact(cx) {
            self.reveal_page(Page::Settings, cx);
            return;
        }
        match ui::docked(cx).filter(|_| self.current(cx) == Some(Page::Settings)) {
            Some(settings) => ui::redraw(settings, cx),
            None => self.toggle(Page::Settings, cx),
        }
    }

    /// 表示中にどのパネルにもヒットしない空領域を押下した場合に非表示にする。
    /// フレームループが状態を書き戻すたびに呼ばれるため、変化がなければ何もしない（書き込むと自身が再度呼ばれる）。
    fn close_on_outside_press(&mut self, cx: &mut Context<Self>) {
        let Some(status) = cx
            .global::<PanelControl>()
            .panels
            .get(&self.panel)
            .map(|p| &p.status)
        else {
            return;
        };
        let (count, hidden) = (status.outside_press, status.hidden);
        // 前回の確認時も表示中だった場合のみ反応。非表示中（再表示と同一フレームを含む）の押下は無視し、
        // 表示直後に非表示化されるのを防ぐ（開始音だけ再生されて表示されない状態を回避）。
        let seen = self.outside.replace((count, hidden));
        // 開閉を許さない案内の最中は、押しても隠さない。
        if seen.is_some_and(|(seen, was_hidden)| seen != count && !was_hidden)
            && !hidden
            && ui::tour::may_toggle(cx)
        {
            hide(self.panel, cx);
        }
    }

    /// スタイルがコンパクトに替わったら、はめている画面をその場で外す（コンパクトにははめる所が無い）。バーを隠すのは
    /// 開閉を受け持つ側（app_shell）。
    fn follow_style(&mut self, cx: &mut Context<Self>) {
        let now = preferences::get(cx).dashboard_style;
        if self.style.replace(now).is_some_and(|seen| seen != now)
            && now == preferences::DashboardStyle::Compact
            && let Some(id) = ui::docked_panel(cx)
        {
            ui::undock(id, cx);
            ui::notify(self.panel, cx);
        }
    }

    /// ダッシュボードの距離・高さ設定が変更されたら、表示中であれば現在の正面に再配置する（非表示中なら次回の [`show`] で反映される）。
    /// フレームループが状態を書き戻すたびに呼ばれるため、変化がなければ何もしない。
    fn follow_placement(&mut self, cx: &mut Context<Self>) {
        let s = preferences::get(cx);
        let now = (s.dashboard_distance, s.dashboard_height);
        let hidden = cx
            .global::<PanelControl>()
            .panels
            .get(&self.panel)
            .is_none_or(|p| p.status.hidden);
        if self.placement.replace(now).is_some_and(|seen| seen != now) && !hidden {
            commands(self.panel, [PanelCommand::Place(placed(cx))], cx);
        }
    }

    /// 新しいウィンドウ `opened` を、新しいパネルで開く（[`windows_opened`] が、待っているパネルに渡さなかったもの）。
    /// 開き方は、ウィンドウを開いたのが映しているアプリかで分ける。
    /// - 同じアプリの新しいウィンドウ（ブラウザーの新しいウィンドウなど）: はめずに独立したパネルとして、同じアプリの
    ///   見えているパネル（無ければ、はめている画面）の手前に浮かべる。デスクトップで新しいウィンドウが今のウィンドウの
    ///   手前に開くのと同じにする。
    /// - 別のアプリのウィンドウ（ALCOM から Unity を開くなど）: アプリを起動したときと同じく、ダッシュボードが出ていれば
    ///   ドッキングする（ドッキングしていたミラーリングはしまう）。
    ///
    /// 本体に付属するウィンドウ（Unity の切り離したウィンドウ）は、本体のパネルに付ける（[`attached_spec`]）。
    ///
    /// どれも見えていなければ正面に浮かべる。ロックダウン中は開かない。
    pub(crate) fn open_windows(&mut self, opened: Vec<Source>, cx: &mut Context<Self>) {
        for source in opened {
            if mirror_of(&source, cx).is_some() {
                continue;
            }
            if cx.global::<PanelControl>().settings.lockdown {
                continue;
            }
            let icon = source.icon.as_ref().and_then(render_image);
            if source.floating
                && let Some((main, n)) = main_mirror_of(&source, cx)
            {
                let spec = attached_spec(source, icon, main, n);
                cx.default_global::<PanelControl>().spawns.push(spec);
                continue;
            }
            let same_app = mirror_of_app(&source, cx);
            let docked = same_app.is_none() && !self.hidden(cx);
            let shown = |id: &PanelId| {
                cx.global::<PanelControl>()
                    .panels
                    .get(id)
                    .is_some_and(|p| !p.status.hidden && !p.status.closed)
            };
            let anchor = if docked {
                None
            } else {
                same_app
                    .filter(shown)
                    .or_else(|| ui::docked(cx).filter(|_| !self.hidden(cx)))
            };
            let spec = mirror_spec(
                source,
                icon,
                Some(cx.weak_entity()),
                anchor.unwrap_or(self.panel),
                false,
                docked,
            );
            let spec = if docked || anchor.is_some() {
                spec
            } else {
                spec.in_view(SCREEN_POSE)
            };
            cx.default_global::<PanelControl>().spawns.push(spec);
        }
        ui::notify(self.panel, cx);
    }

    /// アプリ `id` のウィンドウ（`sources` のうち本体のもの）を、終了ダイアログの右側に独立したパネルで開く。映している
    /// パネルがあれば、そのパネルをドックやバーから出して同じ所に置く。
    pub(crate) fn open_app_apart(
        &mut self,
        id: &str,
        sources: Vec<Source>,
        cx: &mut Context<Self>,
    ) {
        let windows = sources
            .into_iter()
            .filter(|s| s.belongs_to(id) && !s.floating);
        for (n, source) in windows.enumerate() {
            let pose = apart(n);
            if let Some((panel, _)) = mirror_of(&source, cx) {
                if let Some(stream) = self.streams.iter_mut().find(|s| s.panel() == Some(panel)) {
                    stream.stashed = false;
                }
                ui::undock(panel, cx);
                commands(
                    panel,
                    [
                        PanelCommand::Parent(None),
                        PanelCommand::Place(pose),
                        PanelCommand::Hide(false),
                        PanelCommand::FocusSource,
                    ],
                    cx,
                );
                continue;
            }
            let icon = source.icon.as_ref().and_then(render_image);
            let spec = mirror_spec(
                source,
                icon,
                Some(cx.weak_entity()),
                self.panel,
                false,
                false,
            )
            .in_view(pose);
            cx.default_global::<PanelControl>().spawns.push(spec);
        }
        ui::notify(self.panel, cx);
    }

    /// `panel` に `page` をドッキングした記録を保持する。
    fn track(&mut self, page: Page, panel: PanelId, cx: &mut Context<Self>) {
        self.pages.retain(|(p, _)| *p != page);
        self.pages.push((page, panel));
        ui::notify(self.panel, cx);
    }
}

/// nyaw の中のコンポジターに新しいウィンドウ `opened` が出た。待っているパネル（起動したアプリの最初のウィンドウ、
/// ウィンドウを再生成したアプリ）があればそこで映し、無ければ新しいパネルで開く（[`Dashboard::open_windows`]）。
/// 待っているパネルはダッシュボードを更新するので、ダッシュボードを更新する前に渡す。ダイアログは親のミラーリングに重ねて
/// 映るので、ここには来ない。
pub(crate) fn windows_opened(opened: Vec<Source>, dashboard: &WeakEntity<Dashboard>, cx: &mut App) {
    let opened: Vec<Source> = opened
        .into_iter()
        .filter(|s| mirror_of(s, cx).is_none() && !hand_to_expecting(s, cx))
        .collect();
    if !opened.is_empty() {
        let _ = dashboard.update(cx, |d, cx| d.open_windows(opened, cx));
    }
}

/// 終了ダイアログ（視界の中央の1m 先）の右側の、`n` 枚目（0が最初）の位置。
fn apart(n: usize) -> Pose {
    let n = n as f32;
    Pose::new(
        Vec3::new(0.85 + 0.15 * n, -0.1 * n, -1.0 + 0.03 * n),
        Quat::IDENTITY,
    )
}

/// [`Dashboard::open_app_apart`] を、再取得したウィンドウの一覧で呼ぶ。
fn show_app(id: String, dashboard: WeakEntity<Dashboard>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let Ok(pending) = Sources::refresh() else {
            return;
        };
        let sources = loop {
            if let Some(result) = pending.poll() {
                break result;
            }
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        };
        match sources {
            Ok(sources) => {
                let _ = dashboard.update(cx, |d, cx| d.open_app_apart(&id, sources, cx));
            }
            Err(e) => logger::warn!("cannot list windows to show", error = e),
        }
    })
    .detach();
}

/// nyaw の中のコンポジターのウィンドウの出入りを監視し、新しく出たウィンドウを [`windows_opened`] に渡す。
/// 一覧は変わったときだけ（[`kernel::desktop::embedded_windows_changed`]）、別スレッドで再取得する（アイコンを読む
/// ことがある）。
fn watch_windows(cx: &mut Context<Dashboard>) {
    const POLL: Duration = Duration::from_millis(200);
    cx.spawn(async move |this, cx| {
        let background = cx.background_executor().clone();
        let mut seen = 0;
        let mut known: Vec<Source> = Vec::new();
        loop {
            background.timer(POLL).await;
            let changed = kernel::desktop::embedded_windows_changed();
            if changed == seen {
                continue;
            }
            seen = changed;
            let now = background
                .spawn(async { kernel::desktop::embedded_windows() })
                .await;
            let opened: Vec<Source> = now
                .iter()
                .filter(|s| !known.iter().any(|k| k.same_target(s)))
                .cloned()
                .collect();
            // 閉じたウィンドウ。パネルを作る前のボタン（パネルを譲った取得元）を外す。
            let closed: Vec<Source> = known
                .iter()
                .filter(|k| !now.iter().any(|s| s.same_target(k)))
                .cloned()
                .collect();
            known = now;
            if this.upgrade().is_none() {
                return;
            }
            if !closed.is_empty() {
                let _ = this.update(cx, |d, cx| d.forget_sources(&closed, cx));
            }
            if !opened.is_empty() {
                cx.update(|cx| windows_opened(opened, &this, cx));
            }
        }
    })
    .detach();
}

/// バーに並べるミラーリングボタンの最大数（あふれる場合は最後の1つを、残りを一覧表示するボタンに充てる）。
const MAX_STREAM_BUTTONS: usize = 10;

/// ミラーリングが `n` 個あるとき、バーにボタンとして並べる個数。
fn shown_streams(n: usize) -> usize {
    if n > MAX_STREAM_BUTTONS {
        MAX_STREAM_BUTTONS - 1
    } else {
        n
    }
}

/// 開いているポップオーバー（外側押下でクローズ済みなら `None`）。
pub(crate) fn open_popover(id: Option<PanelId>, cx: &App) -> Option<PanelId> {
    id.filter(|id| {
        !cx.global::<PanelControl>()
            .panels
            .get(id)
            .is_some_and(|p| p.status.closed)
    })
}

pub(crate) fn stream_key(panel: PanelId) -> SharedString {
    format!("dashboard-stream-{panel}").into()
}

/// バーの最大幅（px）。ウィンドウ幅（[`BAR_PX`]）からシャドウ余白を差し引いた値。ミラーリング等が蓄積してこの幅を超える場合、横スクロールする。
pub(crate) const MAX_BAR_PX: f32 = BAR_PX.0 as f32 - 2.0 * components::PANEL_MARGIN;

/// 区切り線の自然な幅（線と両脇の余白）。
const SEPARATOR_W: f32 = 1.0 + 2.0 * spacing::XS;

/// バーのウィンドウの幅（px）: 丸いボタン `buttons` 個と、幅 `quick` のクイック設定、区切り線（`separator`）が出きったときの
/// カプセルに、シャドウ用の余白を足したもの。何も描かない両脇にレーザーが当たらないよう、カプセルの幅に合わせる。
/// カプセルの中心がピクセルの境目からずれないよう偶数にする。
fn bar_window_width(quick: f32, buttons: usize, separator: bool) -> u32 {
    let items = buttons as f32 * (components::BUTTON_HEIGHT + spacing::SM)
        + quick
        + spacing::SM
        + if separator {
            SEPARATOR_W + spacing::SM
        } else {
            0.0
        };
    let width = spacing::SM + items + 2.0 * components::PANEL_MARGIN;
    ((width / 2.0).ceil() as u32 * 2).min(BAR_PX.0)
}

/// クイック設定ボタンの自然幅（px）: 左右の余白＋時刻、通知があれば件数表示（ベルアイコン＋数字幅 `count`＋間隔）を加算。
fn quick_settings_width(time_width: f32, count: Option<f32>) -> f32 {
    2.0 * spacing::XL
        + time_width
        + count.map_or(0.0, |w| spacing::SM + font_size::LG + spacing::XS + w)
}

/// プラグイン `key` のバーのボタンの id（[`Entering`] のキーも同じ）。
pub(crate) fn plugin_button_id(key: &str) -> SharedString {
    format!("dashboard-plugin-{key}").into()
}

pub(crate) fn update_action(cx: &App) -> (&'static design::Icon, SharedString) {
    if updater::ready(cx) {
        (&icons::CHECK_CIRCLE, i18n::t(cx, "update.complete"))
    } else {
        (&icons::ARROW_CIRCLE_UP, i18n::t(cx, "dashboard.update"))
    }
}

pub(crate) fn update_button(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> components::Button {
    let (icon, label) = update_action(cx);
    let progress = cx
        .try_global::<updater::Updater>()
        .and_then(|u| match &u.step {
            updater::Step::Downloading(bytes) => Some(components::Progress::Fraction(
                bytes.load(std::sync::atomic::Ordering::Relaxed) as f32
                    / updater::latest(cx)?.installer.size.max(1) as f32,
            )),
            updater::Step::Applying => Some(components::Progress::Spinner),
            _ => None,
        });
    let button = components::icon_button(
        theme,
        "dashboard-update",
        icon,
        label,
        if progress.is_some() {
            Variant::Default
        } else {
            Variant::Primary
        },
    );
    if let Some(p) = progress {
        components::keep_drawing(window, cx);
        button.child(
            div()
                .debug_selector(|| "update-edge".into())
                .absolute()
                .inset_0()
                .child(components::button_progress(theme, 3.0, p)),
        )
    } else {
        button
    }
}

/// ダッシュボードで開いたミラーリング。
#[derive(Clone)]
pub(crate) struct Stream {
    /// ボタンの識別子。パネルを作る前と後で変わらないので、ボタンが出入りしない。
    pub(crate) key: SharedString,
    pub(crate) target: Target,
    pub(crate) kind: SourceKind,
    pub(crate) name: SharedString,
    /// ウィンドウのアプリアイコン（取得できなければウィンドウアイコンで代替）。
    pub(crate) icon: Option<Arc<RenderImage>>,
    /// 他のミラーリングを選択したため非表示にして取り外した状態。
    pub(crate) stashed: bool,
}

impl Stream {
    /// ミラーリングパネル。まだパネルを作っていない取得元は `None`。
    pub(crate) fn panel(&self) -> Option<PanelId> {
        match self.target {
            Target::Panel(id) => Some(id),
            Target::Source(_) => None,
        }
    }
}

/// ミラーリングボタンが指すもの。
#[derive(Clone)]
pub(crate) enum Target {
    Panel(PanelId),
    /// まだミラーリングパネルを作っていない取得元。起動時に並べたモニターと、タイトルの一覧でミラーリングを切り替えたときに
    /// パネルを譲った元の取得元（[`Dashboard::switch_in`]）。
    Source(Source),
}

/// バーの区切り線の高さ（px）。
const SEPARATOR_PX: f32 = 32.0;

fn separator(theme: &Theme) -> Div {
    // 丸いボタン同士は縁が離れるため広く見える。直線の両側のマージンを広めに取り、視覚的な間隔を統一する。
    div()
        .flex_none()
        .mx(px(spacing::XS))
        .w(px(1.0))
        .h(px(SEPARATOR_PX))
        .bg(rgba(theme.neutral_border_subtle))
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // フレームループより先に描画される場合があるため、受け渡し口がなければ生成する。
        cx.default_global::<PanelControl>();
        self.prune_streams(cx);
        let time_width = clock_width(window, font_size::MD);
        let (mut enter, now_at) = (std::mem::take(&mut self.enter), design::drive::now());
        let hidden = cx
            .global::<PanelControl>()
            .panels
            .get(&self.panel)
            .is_some_and(|p| p.status.hidden);
        enter.begin(hidden, now_at);
        // ボタンの左からの配置順: メニュー0・クイック設定1・再生中・プラグイン・ランチャー・QR コードリーダー・
        // アップデート・区切り線＋ミラーリング。
        let streams_now = with_leaving(
            self.streams.clone(),
            &self.prev_streams,
            |s| s.key.clone(),
            &mut enter,
            now_at,
        );
        self.prev_streams = streams_now.iter().map(|(s, _)| s.clone()).collect();
        // 再生中のボタンは、システム内で音声や動画が再生されている間だけ、クイック設定の右に出す。
        let has_media = cx.global::<PanelControl>().media.is_some();
        let media_key = SharedString::from("dashboard-now-playing");
        let media_exit = !has_media && self.prev_media && enter.start_exit(&media_key, now_at);
        self.prev_media = has_media || media_exit;
        let media = usize::from(self.prev_media);
        let sep_key = SharedString::from("dashboard-separator");
        let sep_now = streams_now.iter().any(|(_, leaving)| !leaving);
        let sep_exit = !sep_now && self.prev_sep && enter.start_exit(&sep_key, now_at);
        self.prev_sep = sep_now || sep_exit;
        let has_update = updater::available(cx);
        let update_key = SharedString::from("dashboard-update");
        let update_exit = !has_update && self.prev_update && enter.start_exit(&update_key, now_at);
        self.prev_update = has_update || update_exit;
        let update = usize::from(self.prev_update);
        // QR コードリーダーのボタンは、枠の中を写し取れるランタイムでだけ、ランチャーの右に常に置く。
        let qr = usize::from(cx.global::<PanelControl>().capture_available);
        // プラグインのボタンは、再生中のボタンの後に並ぶ（以降の子の番号がその数だけずれる）。
        let pinned = with_leaving(
            plugins::bar(cx),
            &self.prev_pins,
            |p| plugin_button_id(&p.key),
            &mut enter,
            now_at,
        );
        self.prev_pins = pinned.iter().map(|(p, _)| p.clone()).collect();
        let pins = pinned.len();
        let stream_slot = 3 + media + pins + qr + update;
        let theme = Theme::current(cx).for_bar();
        let current = self.current(cx);
        // 選択中の表示は隠している間も変えない（[`ui::docked_panel`]）。
        let docked = ui::docked_panel(cx);
        // 並べきれないミラーリングは末尾のボタンの一覧ポップオーバーにまとめる（消えていく最中のものは、滑り出るため並べたままにする）。
        let (mut live, shown) = (0, shown_streams(self.streams.len()));
        let (visible, _): (Vec<_>, Vec<_>) = streams_now.iter().partition(|(_, leaving)| {
            *leaving || {
                live += 1;
                live <= shown
            }
        });
        let mut monitor_tracked = false;
        let streams: Vec<_> = visible
            .into_iter()
            .enumerate()
            .map(|(i, (s, leaving))| {
                let variant = if docked.is_some() && docked == s.panel() {
                    Variant::Primary
                } else {
                    Variant::Default
                };
                let glyph = match (s.kind, &s.icon) {
                    (SourceKind::Window, Some(icon)) => {
                        img(icon.clone()).size(px(font_size::LG)).into_any_element()
                    }
                    (SourceKind::Window, None) => design::icon(&icons::APP_WINDOW)
                        .weight(design::Weight::Bold)
                        .size(px(font_size::LG))
                        .into_any_element(),
                    (SourceKind::Screen, _) => design::icon(&icons::MONITOR)
                        .weight(design::Weight::Bold)
                        .size(px(font_size::LG))
                        .into_any_element(),
                };
                let key = s.key.clone();
                let pressed = s.key.clone();
                let t = if *leaving {
                    enter.progress_out(&key, now_at)
                } else {
                    enter.progress(&key, stream_slot + 1 + i, now_at)
                };
                let track = if !*leaving && s.kind == SourceKind::Screen && !monitor_tracked {
                    monitor_tracked = true;
                    Some("monitor")
                } else {
                    None
                };
                slide_in(
                    &theme,
                    t,
                    components::BUTTON_HEIGHT,
                    track_bar_button(
                        self.panel,
                        track,
                        components::round_button(&theme, key, s.name.clone(), variant)
                            .flex_none()
                            .child(glyph)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.activate(&pressed, cx)),
                            ),
                    ),
                )
            })
            .collect();
        #[cfg(any(test, feature = "test-support"))]
        {
            LAST_BAR_PANEL.store(self.panel, std::sync::atomic::Ordering::Relaxed);
            let mut map = BAR_BUTTON_U.lock().unwrap();
            let entry = map.entry(self.panel).or_default();
            if !self.prev_media {
                entry.remove("now-playing");
            }
            if !monitor_tracked {
                entry.remove("monitor");
            }
        }
        let overflow_docked =
            docked.is_some() && self.overflow().iter().any(|s| docked == s.panel());
        let overflow_button = (!self.overflow().is_empty()).then(|| {
            let key = SharedString::from("dashboard-stream-overflow");
            let t = enter.progress(&key, stream_slot + 1 + shown, now_at);
            slide_in(
                &theme,
                t,
                components::BUTTON_HEIGHT,
                components::icon_button(
                    &theme,
                    key,
                    &icons::DOTS_THREE,
                    i18n::t(cx, "dashboard.streams"),
                    if overflow_docked || open_popover(self.overflow_menu, cx).is_some() {
                        Variant::Primary
                    } else {
                        Variant::Default
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_overflow(cx))),
            )
        });
        let variant = |page: Page| {
            if current == Some(page) {
                Variant::Primary
            } else {
                Variant::Default
            }
        };
        // 時刻の横に未読通知の件数を表示する（一覧はクイック設定。開くと既読になる）。0件なら非表示。
        let count = ui::notification::notes(cx)
            .iter()
            .filter(|n| !ui::notification::is_read(n.id, cx))
            .count();
        let count_width = (count > 0).then(|| {
            f32::from(design::font::width(
                count.to_string(),
                font_size::MD,
                FontWeight::BOLD,
                window,
            ))
        });
        // `live` でなければ（消えていくもの）、押しても何もしない。
        let page_button =
            |id: SharedString, glyph, tooltip: SharedString, page: Page, live: bool| {
                let button =
                    components::icon_button(&theme, id, glyph, tooltip, variant(page.clone()));
                let press = cx.listener(move |this, _, _, cx| this.toggle(page.clone(), cx));
                button.when(live, |b| b.on_click(press))
            };
        // プラグインの区画: バーに固定したプラグインと、出すと決めたプラグインのページ（`plugins::bar` の順）。
        let plugin_buttons: Vec<AnyElement> = pinned
            .into_iter()
            .enumerate()
            .map(|(i, (p, leaving))| {
                let page = Page::Plugin {
                    key: p.key.clone().into(),
                    dir: p.dir,
                };
                let glyph = (p.icon.as_deref())
                    .and_then(plugins::icon)
                    .unwrap_or(&icons::PUZZLE_PIECE);
                let tooltip = p.page.unwrap_or(p.name);
                let id = plugin_button_id(&p.key);
                let t = if leaving {
                    enter.progress_out(&id, now_at)
                } else {
                    enter.progress(&id, 2 + media + i, now_at)
                };
                let button = page_button(id, glyph, tooltip.into(), page, !leaving);
                slide_in(
                    &theme,
                    t,
                    components::BUTTON_HEIGHT,
                    track_bar_button(self.panel, None, button),
                )
                .into_any_element()
            })
            .collect();
        // 再生中の画面（nyaw の機能。プラグインではない）。消えていく間は押せない。
        let now_playing = page_button(
            media_key.clone(),
            &icons::PLAYLIST,
            i18n::t(cx, "dashboard.now_playing"),
            Page::NowPlaying,
            has_media,
        );
        let t = if has_media {
            enter.progress(&media_key, 2, now_at)
        } else if media_exit {
            enter.progress_out(&media_key, now_at)
        } else {
            Slide::SHOWN
        };
        let now_playing = slide_in(
            &theme,
            t,
            components::BUTTON_HEIGHT,
            track_bar_button(self.panel, Some("now-playing"), now_playing),
        );
        let mirror = page_button(
            "dashboard-launcher".into(),
            &icons::DOTS_NINE,
            i18n::t(cx, "dashboard.launcher"),
            Page::Launcher,
            true,
        );
        let t = enter.progress(&"dashboard-launcher".into(), 2 + media + pins, now_at);
        let mirror = slide_in(
            &theme,
            t,
            components::BUTTON_HEIGHT,
            track_bar_button(self.panel, Some("launcher"), mirror),
        );
        let qr_button = (qr == 1).then(|| {
            let key = SharedString::from("dashboard-qr");
            let t = enter.progress(&key, 3 + media + pins, now_at);
            let button = components::icon_button(
                &theme,
                key,
                &icons::QR_CODE,
                i18n::t(cx, "dashboard.qr"),
                Variant::Default,
            )
            .on_click(cx.listener(|this, _, _, cx| this.start_qr(cx)));
            slide_in(
                &theme,
                t,
                components::BUTTON_HEIGHT,
                track_bar_button(self.panel, Some("qr"), button),
            )
        });
        // 新規リリースがある場合のみ、ランチャー（と QR コードリーダー）の右に強調色のボタンを表示。押下で設定の
        // アップデート画面を開く。
        let t = if has_update {
            enter.progress(&update_key, 3 + media + pins + qr, now_at)
        } else if update_exit {
            enter.progress_out(&update_key, now_at)
        } else {
            Slide::SHOWN
        };
        let update_button = slide_in(
            &theme,
            t,
            components::BUTTON_HEIGHT,
            update_button(&theme, window, cx).on_click(
                cx.listener(|this, _, window, cx| this.act(Act::Update, this.panel, window, cx)),
            ),
        );
        let menu_t = enter.progress(&"dashboard-menu".into(), 0, now_at);
        let quick_t = enter.progress(&"dashboard-quick-settings".into(), 1, now_at);
        let quick_w = quick_settings_width(f32::from(time_width), count_width);
        // 区切り線はスライドインせず、透明度と幅のみ変化する。
        let separator_t = if sep_now {
            enter.progress(&sep_key, stream_slot, now_at)
        } else if sep_exit {
            enter.progress_out(&sep_key, now_at)
        } else {
            Slide::SHOWN
        };
        // ボタンのアニメーション中は継続的に再描画する。
        self.enter = enter;
        let scrolling = self.enter.follow_scroll(&self.scroll, now_at);
        if self.enter.finish() || scrolling {
            components::keep_drawing(window, cx);
        }
        let menu = components::icon_button(
            &theme,
            "dashboard-menu",
            &icons::LIST,
            i18n::t(cx, "dashboard.menu"),
            if self.open_menu(cx).is_some() {
                Variant::Primary
            } else {
                Variant::Default
            },
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx)));
        let menu = slide_in(
            &theme,
            menu_t,
            components::BUTTON_HEIGHT,
            track_bar_button(self.panel, Some("menu"), menu),
        );
        let quick = slide_in(
            &theme,
            quick_t,
            quick_w,
            track_bar_button(
                self.panel,
                Some("clock"),
                components::content_button(
                    &theme,
                    "dashboard-quick-settings",
                    variant(Page::QuickSettings),
                )
                .px(px(spacing::XL))
                // 数字による幅変動を防ぐため、時刻表示の幅を固定する。
                .child(fixed_clock(time_width))
                .tooltip(i18n::t(cx, "dashboard.quick_settings"))
                .children(count_width.map(|_| {
                    div()
                        .debug_selector(|| "dashboard-notification-count".into())
                        .flex()
                        .items_center()
                        .gap(px(spacing::XS))
                        .child(design::icon(&icons::BELL).size(px(font_size::LG)))
                        .child(div().font_weight(FontWeight::BOLD).child(count.to_string()))
                }))
                .on_click(cx.listener(|this, _, _, cx| this.toggle(Page::QuickSettings, cx))),
            ),
        );
        // 左から: メニュー・クイック設定・再生中（メディア再生時のみ）・プラグイン・ランチャー・QR コードリーダー
        // （写し取れるときだけ）・アップデート（新規リリース時のみ）・区切り線＋開いたミラーリング。
        let mut items: Vec<AnyElement> = vec![menu.into_any_element(), quick.into_any_element()];
        if self.prev_media {
            items.push(now_playing.into_any_element());
        }
        items.extend(plugin_buttons);
        items.push(mirror.into_any_element());
        items.extend(qr_button.map(IntoElement::into_any_element));
        if self.prev_update {
            items.push(update_button.into_any_element());
        }
        if self.prev_sep {
            items.push(fade_in(separator_t, SEPARATOR_W, separator(&theme)).into_any_element());
        }
        items.extend(streams.into_iter().map(IntoElement::into_any_element));
        items.extend(overflow_button.map(IntoElement::into_any_element));
        // 出入りの途中のボタンも出きった幅で数えるので、ウィンドウの大きさを変えるのは、増える前と消えた後の1回ずつになる。
        let buttons = items.len() - 1 - usize::from(self.prev_sep);
        let width = bar_window_width(quick_w, buttons, self.prev_sep);
        if self.width != width {
            self.width = width;
            commands(self.panel, [PanelCommand::Resize(width, BAR_PX.1)], cx);
        }
        // バーは内容幅に収めて中央配置する（[`MAX_BAR_PX`] を超える場合は上限固定で横スクロール）。
        div()
            .absolute()
            .inset(px(components::PANEL_MARGIN))
            .flex()
            .justify_center()
            .child(
                fit_bar(
                    &theme,
                    "dashboard-bar",
                    &self.scroll,
                    self.enter.peak(),
                    Some(MAX_BAR_PX),
                    items,
                )
                .debug_selector(|| "dashboard-bar".into())
                // チュートリアルがバー全体を指すときの印（`design::spot`）。
                .children(design::spot::mark(
                    "dashboard-bar",
                    px(design::radius::FULL),
                    cx,
                )),
            )
    }
}

#[cfg(test)]
mod tests;
