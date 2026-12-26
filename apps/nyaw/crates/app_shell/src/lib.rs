//! nyaw の常駐画面を組み立て、ダッシュボードと通知のライフサイクルを調停する。フォーカスモード（[`focus`]）も切り替える。
use std::time::Instant;

use gpui::{Context, Entity, WeakEntity, Window, div, prelude::*};
use kernel::{PanelCommand, PanelId, Settings};
use preferences::Preferences;
use ui::{PanelControl, PanelSpec};

mod focus;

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
    focus: focus::Focus,
    /// コンポーズモードか（コンパクトのスタイルで、二回押しで切り替える）と、文字盤の周りのボタンのパネル（初めて
    /// 入ったときに開き、以後は出す・隠すだけ）。
    composing: bool,
    compose: Option<PanelId>,
    /// 最後に見たスタイルがコンパクトだったか（替わったときだけ、出ているバーを隠す）。
    compact: bool,
    /// スタイルをイマーシブに替えてバーを出し、出たと状態に届くのを待っている（その間も呼び出しを続ける）。
    showing: bool,
    /// 最後に見た、コンポーズモードを終える要求の通し番号（`dashboard::ComposeEnds`）。
    compose_ends: u64,
    /// フォーカスモードの HUD パネルとコンテンツ（開いたら入る）。
    hud: Option<(PanelId, WeakEntity<focus::FocusHud>)>,
    /// 仕掛けたタイマーの時刻と世代（次に状態が変わる時刻に見直す。新しく仕掛けたら、古いタイマーは何もしない）。
    wake_at: Option<Instant>,
    wake: u64,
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
        dashboard::register_wrist_screen(cx);
        cx.observe_global::<PanelControl>(Self::sync_dashboard)
            .detach();
        open_dashboard(settings, debug, true, cx);
        let shell = cx.entity();
        let toast = toast::spec(panel, move |id, cx| {
            shell.update(cx, |s, _| s.toast = Some(id));
        });
        cx.default_global::<PanelControl>().spawns.push(toast);
        let shell = cx.entity();
        let hud = focus::hud_spec(move |id, view, cx| {
            shell.update(cx, |s, _| s.hud = Some((id, view)));
        });
        cx.default_global::<PanelControl>().spawns.push(hud);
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
            focus: focus::Focus::default(),
            composing: false,
            compose: None,
            compact: false,
            showing: false,
            compose_ends: 0,
            hud: None,
            wake_at: None,
            wake: 0,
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
        // ロックダウン（セットアップ）を隠さないよう、フォーカスモードは何も出さずにオフへ戻す。
        if entered && self.focus.on {
            self.focus.reset();
            self.apply_focus(cx);
        }
        self.sync_focus(open.as_ref().map(|(id, s)| (*id, s.clone())), cx);
        let compact = dashboard::compact(cx);
        // ロックダウン、フォーカスモード、ダッシュボードからの要求（QR コードを読み始めたなど）では、コンポーズモードを
        // 終える。
        let ends = cx.try_global::<dashboard::ComposeEnds>().map_or(0, |e| e.0);
        let asked = std::mem::replace(&mut self.compose_ends, ends) != ends;
        if self.composing && (locked || self.focus.on || asked) {
            self.set_composing(false, cx);
        }
        let mut shown = open
            .as_ref()
            .is_some_and(|(_, s)| s.as_ref().is_some_and(|s| !s.hidden));
        // スタイルを替えたとき、バーかコンポーズモードが出ていれば、替えた先のもう一方に入れ替える。呼び出しは続けるので、
        // 開いているパネルはその場に残る（はめていた画面は、ダッシュボードがその場で外す）。
        // 最後に見たスタイルは毎回保持する（イマーシブに戻したことも保持しないと、次にコンパクトへ替えたのを見逃す）。
        let was_compact = std::mem::replace(&mut self.compact, compact);
        if compact
            && !was_compact
            && (shown || self.showing)
            && let Some((id, _)) = &open
        {
            // 音はコンポーズモードの開く音だけにする。
            ui::command(*id, PanelCommand::Hide(true), cx);
            if !locked && !self.focus.on {
                self.set_composing(true, cx);
            }
        } else if !compact && self.composing {
            // ボタンは、コンポーズモードのパネルが戻してから自分で隠れる。音はバーの開く音だけにする。
            self.composing = false;
            self.showing = true;
            match &open {
                Some((id, _)) => dashboard::show(*id, cx),
                None => open_dashboard(self.settings, self.debug, false, cx),
            }
        }
        self.showing &= !shown && !compact && !locked && !self.focus.on;
        shown |= self.showing;
        // 呼び出し中（イマーシブはダッシュボードが出ている間、コンパクトはコンポーズモードの間）だけ掴める。掴んだまま
        // 終えたら、ロックがその掴みを取り消して元の位置へ戻す。ピン留めしていない独立したパネルは呼び出しに従う。
        let movable = if compact { self.composing } else { shown };
        ui::summon(self.panel, movable, cx);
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
        // フォーカスモードの間は開かず、HUD で通知する。
        if self.focus.on {
            self.focus.attempt(Instant::now());
            self.show_focus(cx);
            return;
        }
        if compact {
            self.set_composing(!self.composing, cx);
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

impl AppShell {
    /// コンポーズモードに入る・終える（文字盤の周りのボタンを出す・隠す）。初めて入るときにボタンのパネルを開く。
    /// 呼び出しの切り替え（[`ui::summon`]）は [`Self::sync_dashboard`] が行う。
    fn set_composing(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.composing == on {
            return;
        }
        self.composing = on;
        let sound = if on {
            dashboard::OPEN_SOUND
        } else {
            dashboard::CLOSE_SOUND
        };
        let play = PanelCommand::Play(kernel::audio::Sound::Wav(sound), false);
        match self.compose {
            // 閉じるときは、コンポーズモードのパネルがボタンを順に戻してから自分で隠れる。
            Some(id) if on => ui::commands(id, [PanelCommand::Hide(false), play], cx),
            Some(id) => ui::commands(id, [play], cx),
            None if on => {
                let shell = cx.entity();
                let opened = move |id, cx: &mut gpui::App| {
                    ui::commands(id, [play], cx);
                    cx.set_global(ui::ComposeRing(id));
                    shell.update(cx, |s, _| s.compose = Some(id));
                };
                if let Some(spec) = dashboard::compose_spec(self.panel, opened, cx) {
                    cx.default_global::<PanelControl>().spawns.push(spec);
                }
            }
            None => {}
        }
        cx.notify();
    }

    /// ショートカットの長押しを見て、フォーカスモードを切り替える。ロックダウン中と案内の最中は長押しを数えない。
    /// `open` は開いているダッシュボードとその状態（オンにしたとき、出ていれば隠す）。
    fn sync_focus(
        &mut self,
        open: Option<(PanelId, Option<kernel::PanelStatus>)>,
        cx: &mut Context<Self>,
    ) {
        let ctl = cx.global::<PanelControl>();
        let since = ctl
            .panels
            .get(&self.panel)
            .and_then(|p| p.status.shortcut_since)
            .filter(|_| !ctl.settings.lockdown && !ui::tour::running(cx));
        self.focus.press(since);
        if self.focus.step(Instant::now()) {
            if self.focus.on
                && let Some((id, status)) = open
                && !status.is_some_and(|s| s.hidden)
            {
                dashboard::hide(id, cx);
            }
            self.apply_focus(cx);
        }
        self.show_focus(cx);
    }

    /// フォーカスモードの状態を、ほかの画面とカーネルへ伝える（手首と HUD 以外を隠し、操作を止める）。
    fn apply_focus(&mut self, cx: &mut Context<Self>) {
        let on = self.focus.on;
        cx.set_global(ui::FocusMode(on));
        let keep = on.then(|| self.hud.iter().map(|(id, _)| *id).collect());
        ui::command(self.panel, PanelCommand::Isolate(keep), cx);
    }

    /// HUD に今の状態を出し、次に変わる時刻に見直すタイマーを仕掛ける。
    fn show_focus(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some((_, view)) = &self.hud {
            let hud = self.focus.hud(now);
            let _ = view.update(cx, |v, cx| v.set(hud, cx));
        }
        let next = self.focus.next_change(now);
        if next == self.wake_at {
            return;
        }
        self.wake_at = next;
        let Some(at) = next else {
            return;
        };
        self.wake += 1;
        let wake = self.wake;
        let wait = at.saturating_duration_since(now);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |s, cx| {
                if s.wake == wake {
                    s.wake_at = None;
                    s.sync_dashboard(cx);
                }
            });
        })
        .detach();
    }
}

/// ダッシュボードを開く（`hidden` なら隠したまま）。開いたら [`AppShell::dashboard`] に保持する。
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
