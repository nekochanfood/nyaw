//! nyaw の常駐画面を組み立て、ダッシュボードと通知のライフサイクルを調停する。
use gpui::{Context, Entity, Window, div, prelude::*};
use kernel::{PanelCommand, PanelId, Settings};
use preferences::Preferences;
use ui::{PanelControl, PanelSpec};

/// 時計を載せるパネルとアプリ全体の操作を結ぶ。
pub fn spec(
    settings_now: &Settings,
    saved: &Preferences,
    debug: dashboard::Summon,
    settings: dashboard::Summon,
) -> PanelSpec {
    wrist::spec_with(settings_now, saved, move |panel, _, cx| {
        AppShell::new(panel, debug, settings, cx)
    })
}

pub struct AppShell {
    debug: dashboard::Summon,
    settings: dashboard::Summon,
    pub dashboard: Option<PanelId>,
    pub toast: Option<PanelId>,
    panel: PanelId,
    toggles: u32,
    locked: bool,
    movable: bool,
    wrist: Entity<wrist::Wrist>,
}

impl AppShell {
    pub fn new(
        panel: PanelId,
        debug: dashboard::Summon,
        settings: dashboard::Summon,
        cx: &mut Context<Self>,
    ) -> Self {
        let wrist = cx.new(|cx| wrist::Wrist::new(panel, cx));
        plugins::start(cx);
        cx.observe_global::<PanelControl>(Self::sync_dashboard)
            .detach();
        open_dashboard(settings, debug, true, cx);
        let shell = cx.entity();
        let toast = toast::spec(panel, move |id, cx| {
            shell.update(cx, |s, _| s.toast = Some(id));
        });
        cx.default_global::<PanelControl>().spawns.push(toast);
        Self {
            debug,
            settings,
            dashboard: None,
            toast: None,
            panel,
            toggles: 0,
            locked: false,
            movable: false,
            wrist,
        }
    }

    /// X ボタンを二回押すたびにダッシュボードを出す・隠す（閉じられていれば開き直す。音はダッシュボード自身が鳴らす）。
    /// フレームループが状態を書き戻すたびに呼ばれるので、変わっていなければ何もしない（書き込むと自分がまた呼ばれる）。
    fn sync_dashboard(&mut self, cx: &mut Context<Self>) {
        let ctl = cx.global::<PanelControl>();
        let toggles = ctl
            .panels
            .get(&self.panel)
            .map_or(0, |p| p.status.double_press);
        let locked = ctl.settings.lockdown;
        let open = self
            .dashboard
            .map(|id| (id, ctl.panels.get(&id).map(|p| p.status.clone())))
            .filter(|(_, s)| !s.as_ref().is_some_and(|s| s.closed));
        // ロックダウンに入った瞬間、出ているダッシュボードを隠す（解けても出し直さない）。
        let entered = locked && !self.locked;
        // ロックダウンの出入りに合わせて、手首自身も隠す・出す。
        let changed = locked != self.locked;
        self.locked = locked;
        if changed {
            cx.default_global::<PanelControl>()
                .panels
                .entry(self.panel)
                .or_default()
                .commands
                .push(kernel::PanelCommand::Hide(locked));
        }
        if entered
            && let Some((id, status)) = &open
            && !status.as_ref().is_some_and(|s| s.hidden)
        {
            dashboard::hide(*id, cx);
        }
        // ダッシュボードが出ている間だけ掴める。掴んだまま消えたら、ロックがその掴みを取り消して元の位置へ戻す。
        let movable = open
            .as_ref()
            .is_some_and(|(_, s)| s.as_ref().is_some_and(|s| !s.hidden));
        if movable != self.movable {
            self.movable = movable;
            ui::command(self.panel, PanelCommand::Lock(!movable), cx);
        }
        if toggles == self.toggles {
            return;
        }
        self.toggles = toggles;
        // ロックダウン中と、開閉を許さない案内の最中はダッシュボードを開閉しない（押したことだけ受け取って捨てる）。
        if locked || !ui::tour::may_toggle(cx) {
            return;
        }
        match open {
            Some((id, status)) if status.as_ref().is_some_and(|s| s.hidden) => {
                dashboard::show(id, cx)
            }
            Some((id, _)) => dashboard::hide(id, cx),
            None => open_dashboard(self.settings, self.debug, false, cx),
        }
    }
}

/// ダッシュボードを開く（`hidden` なら隠したまま）。開いたら [`AppShell::dashboard`] に覚える。
fn open_dashboard(
    settings: dashboard::Summon,
    debug: dashboard::Summon,
    hidden: bool,
    cx: &mut Context<AppShell>,
) {
    let wrist = cx.entity();
    let spec = dashboard::spec(
        move |id, cx| {
            wrist.update(cx, |w, _| w.dashboard = Some(id));
        },
        settings,
        debug,
        hidden,
    );
    cx.default_global::<PanelControl>().spawns.push(spec);
}

impl Render for AppShell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.wrist.clone())
    }
}

#[cfg(test)]
mod tests;
