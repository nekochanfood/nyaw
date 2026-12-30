//! 再生中のアプリのウィンドウを探して開く。プラグインの `nyaw.media` が使う（[`plugins::MediaApps`]）。ウィンドウのミラーリングはダッシュボードが持つので、ここで行う。

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// ウィンドウの一覧を再取得する間隔（再生中の画面は1秒ごとに再描画するため、毎回は再取得しない）。
const REFRESH: Duration = Duration::from_secs(5);

/// 再生中のアプリのウィンドウを探して開く。一覧は別スレッドで再取得し、到着までは前回の一覧で探す（ボタンの表示のみ。
/// 開くときは再取得した一覧で決める）。
pub(crate) struct MediaWindows {
    dashboard: WeakEntity<Dashboard>,
    /// ダッシュボードのパネル（開いたページのパネルが分からないときに、その手前に開く）。
    panel: PanelId,
    windows: Rc<RefCell<Windows>>,
}

#[derive(Default)]
struct Windows {
    sources: Vec<(Source, Option<Arc<RenderImage>>)>,
    fetched: Option<Instant>,
    pending: bool,
    /// 一覧が到着したら開く（押したページのパネル）。待機中に押されても、開くのは1回だけにする。
    open: Option<Option<PanelId>>,
    /// 再取得の途中で押された。現在の再取得は押す前に開始したため、完了後にもう一度再取得し、その一覧で開く。
    again: bool,
    /// テスト用: 再取得しない。
    #[cfg(test)]
    fixed: bool,
}

impl MediaWindows {
    pub(crate) fn new(dashboard: WeakEntity<Dashboard>, panel: PanelId) -> Self {
        Self {
            dashboard,
            panel,
            windows: Rc::default(),
        }
    }

    /// テスト用: 再取得せずに、ウィンドウの一覧を `sources` にする。
    #[cfg(test)]
    pub(crate) fn with_sources(self, sources: Vec<Source>) -> Self {
        *self.windows.borrow_mut() = Windows {
            sources: sources.into_iter().map(|s| (s, None)).collect(),
            fetched: Some(Instant::now()),
            fixed: true,
            ..Windows::default()
        };
        self
    }

    /// 一覧を再取得する（`force` でなければ、古いときだけ）。到着したらウィンドウを再描画し、待機中の「開く」を実行する。
    fn refresh(&self, force: bool, cx: &mut App) {
        {
            let mut w = self.windows.borrow_mut();
            #[cfg(test)]
            if w.fixed {
                drop(w);
                self.opened(cx);
                return;
            }
            if w.pending {
                w.again |= force;
                return;
            }
            if !force && w.fetched.is_some_and(|t| t.elapsed() < REFRESH) {
                return;
            }
            // 再取得できなくても、次の再取得までは待機する（描画のたびに要求しない）。
            w.fetched = Some(Instant::now());
        }
        let pending = match Sources::refresh() {
            Ok(pending) => pending,
            Err(e) => {
                logger::warn!("cannot list windows for now playing", error = e);
                self.windows.borrow_mut().sources.clear();
                self.opened(cx);
                return;
            }
        };
        self.windows.borrow_mut().pending = true;
        let this = self.clone();
        cx.spawn(async move |cx| {
            let result = loop {
                if let Some(result) = pending.poll() {
                    break result;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            };
            cx.update(|cx| this.received(result, cx));
        })
        .detach();
    }

    /// 再取得の結果が届いた。待つ間に押されていたら、もう一度再取得し、その一覧で開く。
    fn received(&self, result: Result<Vec<Source>, kernel::desktop::Error>, cx: &mut App) {
        let again = {
            let mut w = self.windows.borrow_mut();
            w.pending = false;
            // 再取得できなければ、古い一覧では開かない（既に再生中のアプリのものではない可能性がある）。
            w.sources = match result {
                Ok(sources) => (sources.into_iter())
                    .filter(|s| s.kind == SourceKind::Window)
                    .map(|s| {
                        let icon = s.icon.as_ref().and_then(render_image);
                        (s, icon)
                    })
                    .collect(),
                Err(e) => {
                    logger::warn!("cannot list windows for now playing", error = e);
                    Vec::new()
                }
            };
            std::mem::take(&mut w.again)
        };
        if again {
            self.refresh(true, cx);
        } else {
            self.opened(cx);
        }
        cx.refresh_windows();
    }

    /// `app` のウィンドウ（実行ファイル名か、ウィンドウの名前で探す）。
    fn find(&self, app: &media::App) -> Option<(Source, Option<Arc<RenderImage>>)> {
        let (id, name) = (app_key(&app.id), app.name.to_lowercase());
        let exe = app.exe.as_deref().map(app_key);
        (self.windows.borrow().sources.iter())
            .find(|(s, _)| {
                s.kind == SourceKind::Window
                    && (s.app.as_deref().is_some_and(|a| {
                        let a = app_key(a);
                        a == id || a == name || exe.as_ref() == Some(&a)
                    }) || (!name.is_empty() && s.name.to_lowercase().contains(&name)))
            })
            .cloned()
    }

    /// 一覧が到着した。待機中の「開く」があれば、到着した一覧で実行する。ミラーリング中なら新規に開かず、ダッシュボードで
    /// 非表示のミラーリングなら表示する。ウィンドウが無ければ、プレイヤーに前面化を要求する（要求できるときだけ）。
    /// 待機中に押したページが閉じていたら何もしない（その後に開いた別の画面をミラーリングで置き換えないように）。
    fn opened(&self, cx: &mut App) {
        let Some(from) = self.windows.borrow_mut().open.take() else {
            return;
        };
        let panels = cx.try_global::<PanelControl>().map(|c| &c.panels);
        let closed = |id| panels.is_some_and(|p| p.get(&id).is_some_and(|p| p.status.closed));
        if from.is_some_and(closed) {
            return;
        }
        let Some(m) = cx
            .try_global::<PanelControl>()
            .and_then(|c| c.media.clone())
        else {
            return;
        };
        match self.find(&m.app) {
            Some((source, icon)) => match mirror_of(&source, cx) {
                Some((id, _)) => {
                    let _ = self.dashboard.update(cx, |d, cx| d.show_stream(id, cx));
                }
                None => {
                    let from = from.unwrap_or(self.panel);
                    let docked = ui::docked(cx) == Some(from);
                    let spec = mirror_spec(
                        source,
                        icon,
                        Some(self.dashboard.clone()),
                        from,
                        false,
                        docked,
                    );
                    cx.default_global::<PanelControl>().spawns.push(spec);
                }
            },
            None if m.controls.raise => {
                let raise = Request::Media(m.session.clone(), media::Command::Raise);
                ui::request(raise, cx)
            }
            None => {}
        }
    }
}

impl Clone for MediaWindows {
    fn clone(&self) -> Self {
        Self {
            dashboard: self.dashboard.clone(),
            panel: self.panel,
            windows: self.windows.clone(),
        }
    }
}

impl plugins::MediaApps for MediaWindows {
    fn window(&self, app: &media::App, refresh: bool, cx: &mut App) -> Option<plugins::AppWindow> {
        if refresh {
            self.refresh(false, cx);
        }
        self.find(app).map(|(_, icon)| plugins::AppWindow { icon })
    }

    /// 押したときの一覧で決めるため、再取得してから開く（[`MediaWindows::opened`]）。
    fn open(&self, from: Option<PanelId>, cx: &mut App) {
        {
            let mut w = self.windows.borrow_mut();
            if w.open.is_some() {
                return;
            }
            w.open = Some(from);
        }
        self.refresh(true, cx);
    }
}

#[cfg(test)]
mod tests;
