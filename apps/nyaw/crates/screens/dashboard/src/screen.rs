//! ダッシュボード内部画面（[`Screen`]）: クイック設定・ランチャー・再生中。各画面の実装は
//! `quick_settings.rs` / `launcher.rs` / `now_playing.rs` の `impl Screen` にある。本モジュールは生成とソース一覧の監視のみ。

use super::*;

/// クイック設定・ランチャー・再生中の起動仕様（`page` でいずれかを指定）。開くと `opened` でダッシュボードにドッキングする。
/// クローズはナビゲーションバーまたはバーの同じボタンで行う。
pub(crate) fn screen_spec(
    from: PanelId,
    page: Page,
    dashboard: WeakEntity<Dashboard>,
    opened: Opened,
) -> PanelSpec {
    let title = match page {
        Page::Launcher => "dashboard.launcher",
        Page::NowPlaying => "dashboard.now_playing",
        _ => "dashboard.quick_settings",
    };
    PanelSpec::spawn(from, move |id, _, cx: &mut Context<Screen>| {
        opened(id, cx);
        Screen::new(id, page, dashboard, cx)
    })
    .sized(SIZE_M, RES_PX)
    .titled(title)
}

impl Screen {
    /// 現在の表示のうち、時間だけで変わるもの。前回と同じなら再描画しても同じ画像になる（毎秒の再描画の判定）。
    /// 時計は分、通知は経過時間の文字列、再生中は再生位置の秒（一時停止中も、外部のシークで変わる）、ランチャーはソース
    /// 到着待ちの間だけ毎秒。
    fn time_key(&self, cx: &App) -> (i64, u64, Option<u64>, Option<i64>) {
        use std::hash::{Hash, Hasher};
        let now = i18n::now();
        let mut stamps = std::collections::hash_map::DefaultHasher::new();
        let control = cx.global::<PanelControl>();
        if !matches!(self.page, Page::Launcher | Page::NowPlaying) {
            for n in ui::notification::notes(cx)
                .iter()
                .filter(|n| !self.dismissed.contains(&n.id))
            {
                quick_settings::stamp(cx, n.arrived, now).hash(&mut stamps);
            }
        }
        let position = match self.page {
            Page::NowPlaying => (control.media.as_ref()).map(|m| m.position_now().as_secs()),
            _ => None,
        };
        let waiting =
            (self.page == Page::Launcher && self.pending.is_some()).then(|| now.timestamp());
        (now.timestamp() / 60, stamps.finish(), position, waiting)
    }

    pub(crate) fn new(
        panel: PanelId,
        page: Page,
        dashboard: WeakEntity<Dashboard>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<ui::notification::UpdateNotice>(|this, cx| ui::notify(this.panel, cx))
            .detach();
        // 1秒ごとに、時間で変わる表示（時計・通知の経過時間・再生位置・ソース到着待ち）が前回と違うときだけ再描画する。
        cx.spawn(async move |this, cx| {
            // 最初の待機の前に現在の表示を保持する（最初の1秒で分が変わっても再描画する）。
            let Ok(mut last) = this.update(cx, |s, cx| Some(s.time_key(cx))) else {
                return;
            };
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let tick = |s: &mut Self, cx: &mut Context<Self>| {
                    let key = s.time_key(cx);
                    if last.replace(key).is_some_and(|k| k != key) {
                        ui::notify(panel, cx);
                    }
                };
                if this.update(cx, tick).is_err() {
                    return;
                }
            }
        })
        .detach();
        // 再生中のアプリのウィンドウの一覧は、ダッシュボードのもの（プラグインと同じ）を使う。
        let media_windows = (dashboard.upgrade())
            .map(|d| d.read(cx).media_windows.clone())
            .unwrap_or_else(|| MediaWindows::new(dashboard.clone(), panel));
        let mut this = Self {
            panel,
            page: page.clone(),
            dashboard,
            sources: Vec::new(),
            pending: None,
            error: None,
            list: ListState::new(0, ListAlignment::Top, px(2.0 * TILE_PX)),
            launcher: Launcher::default(),
            apps: cx
                .try_global::<AppCatalog>()
                .map(|c| c.0.clone())
                .unwrap_or_default(),
            apps_pending: false,
            outside: HashSet::new(),
            query: String::new(),
            search: cx.focus_handle(),
            notification_hover: None,
            notification_focus: None,
            notification_icons: Default::default(),
            dismissed: HashSet::new(),
            swipes: Default::default(),
            expanding: Default::default(),
            open_after: None,
            media_images: None,
            media_windows,
        };
        if page == Page::QuickSettings {
            this.answer_center(panel, cx);
        }
        if page == Page::Launcher {
            this.refresh();
            this.check_outside(cx);
            this.apps_pending = true;
            let fetch = fetch_apps(cx);
            cx.spawn(async move |this, cx| {
                let fetched = fetch.await;
                let _ = this.update(cx, |s, cx| {
                    match fetched {
                        Ok(apps) => {
                            cx.set_global(AppCatalog(apps.clone()));
                            s.apps = apps;
                            s.check_outside(cx);
                        }
                        Err(e) => s.error = Some(e),
                    }
                    s.apps_pending = false;
                    ui::notify(s.panel, cx);
                });
            })
            .detach();
        }
        this
    }

    /// ソース一覧を再取得する（取得は別スレッドで実行。完了まで1秒間隔の再描画でポーリングする）。
    pub(crate) fn refresh(&mut self) {
        match Sources::refresh() {
            Ok(pending) => (self.pending, self.error) = (Some(pending), None),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// ソース一覧の取得が完了していれば結果を受け取る。
    pub(crate) fn poll_sources(&mut self) {
        let Some(result) = self.pending.as_ref().and_then(Sources::poll) else {
            return;
        };
        self.pending = None;
        match result {
            Ok(mut sources) => {
                sources.sort_by(|a, b| a.name.cmp(&b.name));
                self.sources = sources
                    .into_iter()
                    .map(|s| {
                        let image = s.icon.as_ref().and_then(render_image);
                        (s, image)
                    })
                    .collect();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

impl Render for Screen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.default_global::<PanelControl>();
        let theme = Theme::current(cx);
        match self.page {
            Page::Launcher => self.apps_page(&theme, cx),
            Page::NowPlaying => self.now_playing(cx),
            // デバッグ・設定は `main` が渡す別画面であり、`Screen` にはならない。
            _ => {
                let width = clock_width(window, QUICK_TIME_PX);
                self.quick_settings(&theme, width, window, cx)
            }
        }
    }
}
