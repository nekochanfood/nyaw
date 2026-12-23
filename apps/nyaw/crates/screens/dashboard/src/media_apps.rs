//! 再生中のアプリのウィンドウを探して開く。ダッシュボードの再生中の画面と、プラグインの `nyaw.media`
//! （[`plugins::MediaApps`]）が使う。ウィンドウの配信はダッシュボードが持つので、ここで行う。

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// ウィンドウの一覧を取り直す間隔（再生中の画面は 1 秒ごとに描き直すので、毎回は取り直さない）。
const REFRESH: Duration = Duration::from_secs(5);

/// 再生中のアプリのウィンドウを探して開く。一覧は別のスレッドで取り直し、届くまでは前の一覧で探す（ボタンの表示だけ。
/// 開くときは取り直した一覧で決める）。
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
    /// 一覧が届いたら開く（押したページのパネル）。待っている間に押されても、開くのは 1 回だけにする。
    open: Option<Option<PanelId>>,
    /// 取り直しの途中で押された。今の取り直しは押す前に始めたので、終わったらもう一度取り直し、その一覧で開く。
    again: bool,
    /// テスト用: 取り直さない。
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

    /// テスト用: 取り直さずに、ウィンドウの一覧を `sources` にする。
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

    /// 一覧を取り直す（`force` でなければ、古いときだけ）。届いたらウィンドウを描き直し、待っている「開く」を行う。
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
            // 取り直せなくても、次の取り直しまでは待つ（描くたびに頼まない）。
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
            let again = {
                let mut w = this.windows.borrow_mut();
                w.pending = false;
                // 取り直せなければ、古い一覧では開かない（もう再生中のアプリのものではないかもしれない）。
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
            cx.update(|cx| {
                if again {
                    this.refresh(true, cx);
                } else {
                    this.opened(cx);
                }
                cx.refresh_windows();
            });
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

    /// 一覧が届いた。待っている「開く」があれば、届いた一覧で行う。配信中なら新しく開かず、ダッシュボードで隠している
    /// 配信なら出す。ウィンドウが無ければ、プレイヤーに前面化を頼む（頼めるときだけ）。待つ間に押したページが閉じて
    /// いたら、何もしない（その後に開いた別の画面を、配信で置き換えないように）。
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
    fn window(&self, app: &media::App, cx: &mut App) -> Option<plugins::AppWindow> {
        self.refresh(false, cx);
        self.find(app).map(|(_, icon)| plugins::AppWindow { icon })
    }

    /// 押したときの一覧で決めるため、取り直してから開く（[`MediaWindows::opened`]）。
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
