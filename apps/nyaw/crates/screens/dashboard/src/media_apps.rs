//! 再生中の画面（同梱のプラグイン `net.chanfoo.nyaw.now-playing`）から、再生中のアプリのウィンドウを探して開く
//! （[`plugins::MediaApps`]）。ウィンドウの配信はダッシュボードが持つので、ここで行う。

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// ウィンドウの一覧を取り直す間隔（プラグインは 1 秒ごとに描き直すので、毎回は取り直さない）。
const REFRESH: Duration = Duration::from_secs(5);

/// 再生中のアプリのウィンドウを探して開く。一覧は別のスレッドで取り直し、届くまでは前の一覧で探す。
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
}

impl MediaWindows {
    pub(crate) fn new(dashboard: WeakEntity<Dashboard>, panel: PanelId) -> Self {
        Self {
            dashboard,
            panel,
            windows: Rc::default(),
        }
    }

    /// テスト用: 取り直さずに、ウィンドウの一覧を `sources` にする。
    #[cfg(test)]
    pub(crate) fn with_sources(self, sources: Vec<Source>) -> Self {
        *self.windows.borrow_mut() = Windows {
            sources: sources.into_iter().map(|s| (s, None)).collect(),
            fetched: Some(Instant::now() + Duration::from_secs(3600)),
            pending: false,
        };
        self
    }

    /// 一覧が古ければ、取り直しを始める（届いたらウィンドウを描き直す）。
    fn refresh(&self, cx: &mut App) {
        {
            let mut w = self.windows.borrow_mut();
            if w.pending || w.fetched.is_some_and(|t| t.elapsed() < REFRESH) {
                return;
            }
            // 取り直せなくても、次の取り直しまでは待つ（描くたびに頼まない）。
            w.fetched = Some(Instant::now());
        }
        let pending = match Sources::refresh() {
            Ok(pending) => pending,
            Err(e) => {
                logger::warn!("cannot list windows for now playing", error = e);
                return;
            }
        };
        self.windows.borrow_mut().pending = true;
        let windows = self.windows.clone();
        cx.spawn(async move |cx| {
            let result = loop {
                if let Some(result) = pending.poll() {
                    break result;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            };
            let mut w = windows.borrow_mut();
            w.pending = false;
            match result {
                Ok(sources) => {
                    w.sources = (sources.into_iter())
                        .filter(|s| s.kind == SourceKind::Window)
                        .map(|s| {
                            let icon = s.icon.as_ref().and_then(render_image);
                            (s, icon)
                        })
                        .collect();
                    drop(w);
                    cx.update(|cx| cx.refresh_windows());
                }
                Err(e) => logger::warn!("cannot list windows for now playing", error = e),
            }
        })
        .detach();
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
}

impl plugins::MediaApps for MediaWindows {
    fn window(&self, app: &media::App, cx: &mut App) -> Option<plugins::AppWindow> {
        self.refresh(cx);
        self.find(app).map(|(_, icon)| plugins::AppWindow { icon })
    }

    /// ウィンドウを配信する。配信中なら新しく開かず、ダッシュボードで隠している配信なら出す。ウィンドウが無ければ、
    /// プレイヤーに前面化を頼む（頼めるときだけ）。
    fn open(&self, from: Option<PanelId>, cx: &mut App) {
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
            None if m.controls.raise => ui::request(Request::Media(media::Command::Raise), cx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests;
