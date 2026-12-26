//! フォーカスモード: ショートカットを2秒間長押しすると切り替わり、オンの間は手首の時計だけを表示して、どのパネルも
//! 操作できなくする（ゲームの最中にオーバーレイの機能を受けないため）。保存せず、起動するとオフで始まる。
//! 長押しの途中と切り替えた後は、QR コードのガイドと同じ所（頭にゆるく付いてくる HUD）に鍵と進み具合の円を出す。

use std::time::{Duration, Instant};

use design::animation::{Motion, Transition};
use design::{Theme, components, drive, font_size, icons, spacing};
use gpui::{App, Context, IntoElement, SharedString, Window, div, prelude::*, px};
use kernel::vr::Vec2;
use kernel::{PanelCommand, PanelId};
use ui::PanelSpec;

/// 押し始めてから進み具合を出すまでと、切り替えるまでの再生時間。
const SHOW_AFTER: Duration = Duration::from_millis(500);
const HOLD: Duration = Duration::from_secs(2);
/// 切り替えた・ダッシュボードを開こうとしたときのメッセージを出しておく時間。
const MESSAGE: Duration = Duration::from_secs(3);
/// 最後にダッシュボードを開こうとしてから、案内を最初のメッセージに戻すまでの時間。
const ATTEMPT_RESET: Duration = Duration::from_secs(10);

/// パネルの大きさ（px。影の余白を含む）と密度（px/m）。密度は QR コードのガイドと同じにする。
const PANEL_PX: (u32, u32) = (
    900,
    (components::NAV_BAR_HEIGHT + 2.0 * components::PANEL_MARGIN) as u32,
);
const PX_PER_M: f32 = 1200.0;
/// 鍵のアイコンを囲む円の大きさ・太さ（px）。
const RING_PX: f32 = components::HUD_MARK;
const RING_STROKE: f32 = 4.0;
/// メッセージの欄の幅の上限（px）。コンテンツがこれより短ければ、そこで止まる。
const TEXT_MAX: f32 =
    PANEL_PX.0 as f32 - 2.0 * components::PANEL_MARGIN - RING_PX - 2.0 * spacing::SM;

/// HUD に出すメッセージ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Message {
    /// オンにした。
    On,
    /// オフにした。
    Off,
    /// オンの間にダッシュボードを開こうとした（1回目）。
    Active,
    /// 続けて開こうとした（2回目以降）。オフにする方法を出す。
    HowToLeave,
}

impl Message {
    fn text(self, cx: &App) -> SharedString {
        i18n::t(
            cx,
            match self {
                Message::On => "focus.on",
                Message::Off => "focus.off",
                Message::Active => "focus.active",
                Message::HowToLeave => "focus.how_to_leave",
            },
        )
    }

    /// 開いた鍵か（オフにしたときだけ）。
    fn unlocked(self) -> bool {
        self == Message::Off
    }
}

/// HUD に出すもの。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hud {
    Hidden,
    /// 長押しの途中。`to_on` はオンにする長押しか、`since` は押し始めた時刻。
    Holding {
        to_on: bool,
        since: Instant,
    },
    Message(Message),
}

/// フォーカスモードの状態。時刻を受け取って決める（テストで時刻を差し替えられるように）。
#[derive(Debug, Default)]
pub(crate) struct Focus {
    pub on: bool,
    /// 見ている長押しの開始時刻（[`kernel::PanelStatus::shortcut_since`]）と、その長押しで切り替え終えたか。
    since: Option<Instant>,
    toggled: bool,
    /// 出している文言と、出し始めた時刻。
    message: Option<(Message, Instant)>,
    /// 続けてダッシュボードを開こうとした回数と、最後の時刻。
    attempts: u32,
    attempted: Option<Instant>,
}

impl Focus {
    /// ショートカットを押し始めた時刻を受け取る（押していなければ `None`）。押し直したら、新しい長押しとして数える。
    pub fn press(&mut self, since: Option<Instant>) {
        if since != self.since {
            self.since = since;
            self.toggled = false;
        }
    }

    /// `now` までに長押しが [`HOLD`] に届いていれば切り替え、切り替えたら `true` を返す。押し続けても一度だけ切り替える。
    pub fn step(&mut self, now: Instant) -> bool {
        let Some(since) = self.since.filter(|_| !self.toggled) else {
            return false;
        };
        if now.saturating_duration_since(since) < HOLD {
            return false;
        }
        self.on = !self.on;
        self.toggled = true;
        self.attempts = 0;
        let message = if self.on { Message::On } else { Message::Off };
        self.message = Some((message, now));
        true
    }

    /// オンの間にダッシュボードを開こうとした。1回目は有効であることを、2回目以降はオフにする方法を出す。
    /// 最後に開こうとしてから [`ATTEMPT_RESET`] たっていれば、1回目として数え直す。
    pub fn attempt(&mut self, now: Instant) {
        if self
            .attempted
            .is_none_or(|t| now.saturating_duration_since(t) >= ATTEMPT_RESET)
        {
            self.attempts = 0;
        }
        self.attempts += 1;
        self.attempted = Some(now);
        let message = if self.attempts == 1 {
            Message::Active
        } else {
            Message::HowToLeave
        };
        self.message = Some((message, now));
    }

    /// 切り替えずにオフへ戻す（ロックダウンに入ったとき）。文言は出さない。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// `now` に HUD に出すもの。長押しの途中を、文言より優先する。
    pub fn hud(&self, now: Instant) -> Hud {
        if let Some(since) = self.since.filter(|_| !self.toggled)
            && now.saturating_duration_since(since) >= SHOW_AFTER
        {
            return Hud::Holding {
                to_on: !self.on,
                since,
            };
        }
        match self.message {
            Some((message, at)) if now.saturating_duration_since(at) < MESSAGE => {
                Hud::Message(message)
            }
            _ => Hud::Hidden,
        }
    }

    /// 次に HUD か状態が変わる時刻（進み具合を出す、切り替える、文言を消す）。無ければ `None`。
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let hold = self
            .since
            .filter(|_| !self.toggled)
            .into_iter()
            .flat_map(|s| [s + SHOW_AFTER, s + HOLD]);
        let message = self.message.map(|(_, at)| at + MESSAGE);
        hold.chain(message).filter(|&t| t > now).min()
    }
}

/// HUD のパネル（常駐。何も出さない間は隠す）。開いたら `opened` に通知する。
pub(crate) fn hud_spec(
    opened: impl FnOnce(PanelId, gpui::WeakEntity<FocusHud>, &mut App) + 'static,
) -> PanelSpec {
    let (at, follow) = dashboard::hud_spot();
    PanelSpec::root(at, move |panel, _, cx: &mut Context<FocusHud>| {
        // 出し入れは不透明度だけで行い、コンテンツのアニメーションはパネル自身が描画する。表示専用なので、レーザーを素通りさせる。
        ui::commands(
            panel,
            [
                PanelCommand::Hide(true),
                PanelCommand::FadeOnly(true),
                PanelCommand::PassThrough(true),
            ],
            cx,
        );
        opened(panel, cx.weak_entity(), cx);
        FocusHud::new(panel)
    })
    .in_view(at)
    .sized(
        Vec2::new(PANEL_PX.0 as f32, PANEL_PX.1 as f32) / PX_PER_M,
        PANEL_PX,
    )
    .locked()
    .without_nav_bar()
    .without_resize()
    .lazy_follow(follow)
}

/// HUD のコンテンツ。最後に出したものを、隠れていく間も描画し続ける。
pub(crate) struct FocusHud {
    panel: PanelId,
    hud: Hud,
    /// 現れ具合（0から1。少し行き過ぎてから収まる）。
    appear: Transition,
    /// 円の進み具合。長押しの間は押し始めからの時間で決め、途中で離したらここから0へ戻す。
    drain: Option<(f32, Transition)>,
    /// メッセージ欄の広がり具合（0から1）と、切り替えた瞬間の鍵の弾み（0から1）。
    grow: Transition,
    pop: Transition,
    /// 長押しから切り替わったメッセージか（満ちた円を、メッセージが広がるのに合わせて消す）。
    filled: bool,
    /// 表示中か（`false` の間は、パネルのフェードで隠れていく最後の内容を描画する）。
    visible: bool,
}

impl FocusHud {
    fn new(panel: PanelId) -> Self {
        Self {
            panel,
            hud: Hud::Hidden,
            appear: Transition::rest(0.0),
            drain: None,
            grow: Transition::rest(0.0),
            pop: Transition::rest(1.0),
            filled: false,
            visible: false,
        }
    }

    /// 出すものを `hud` に変える。
    pub(crate) fn set(&mut self, hud: Hud, cx: &mut Context<Self>) {
        let (now, animated) = (drive::now(), drive::animated(cx));
        if hud == Hud::Hidden {
            if !self.visible {
                return;
            }
            self.visible = false;
            // 途中で離した長押しは、円を戻しながら消す。内容は残し、パネルのフェードで隠す。
            if let Hud::Holding { since, .. } = self.hud {
                let mut back = Transition::rest(1.0);
                back.go(0.0, Motion::Exit, now, animated);
                self.drain = Some((progress(since, now), back));
            }
            ui::command(self.panel, PanelCommand::Hide(true), cx);
            ui::notify(self.panel, cx);
            return;
        }
        if self.visible && hud == self.hud {
            return;
        }
        let was = if self.visible { self.hud } else { Hud::Hidden };
        self.hud = hud;
        self.visible = true;
        self.drain = None;
        match (was, hud) {
            (Hud::Hidden, _) | (Hud::Message(_), Hud::Holding { .. }) => {
                self.appear = Transition::rest(0.0);
                self.appear.go(1.0, Motion::SlideIn, now, animated);
                self.pop = Transition::rest(1.0);
                self.filled = false;
            }
            // 長押しから切り替わったときは、満ちた円を消しながら、鍵を一度弾ませる。
            (Hud::Holding { .. }, Hud::Message(_)) => {
                self.filled = true;
                self.pop = Transition::rest(0.0);
                self.pop.go(1.0, Motion::Pop, now, animated);
            }
            _ => {}
        }
        // 文言は、出すたびに欄を広げ直す。
        self.grow = Transition::rest(0.0);
        if let Hud::Message(_) = hud {
            self.grow.go(1.0, Motion::Grow, now, animated);
        }
        ui::command(self.panel, PanelCommand::Hide(false), cx);
        ui::notify(self.panel, cx);
    }
}

/// 押し始めから `now` までの、長押しの進み具合（0から1）。
fn progress(since: Instant, now: Instant) -> f32 {
    (now.saturating_duration_since(since).as_secs_f32() / HOLD.as_secs_f32()).clamp(0.0, 1.0)
}

impl Render for FocusHud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let now = drive::now();
        let (appear, a) = self.appear.at(now);
        let (grow, g) = self.grow.at(now);
        let (pop, p) = self.pop.at(now);
        let (ring, unlocked, message) = match self.hud {
            Hud::Holding { to_on, since } => {
                let ring = match &self.drain {
                    Some((from, back)) => from * back.at(now).0,
                    None => progress(since, now),
                };
                (Some(ring), !to_on, None)
            }
            Hud::Message(message) => (
                self.filled.then_some(1.0),
                message.unlocked(),
                Some(message),
            ),
            Hud::Hidden => (None, false, None),
        };
        let holding = self.visible && matches!(self.hud, Hud::Holding { .. });
        let draining = self.drain.as_ref().is_some_and(|(_, t)| t.at(now).1);
        if a || g || p || holding || draining {
            drive::keep_drawing(window, cx);
        }
        // 現れるときは、小さい所から行き過ぎて大きさに収まる。
        let scale = 0.6 + 0.4 * appear;
        // 切り替えた瞬間は、鍵を一度縮めてから弾ませる。
        let icon_scale = 0.7 + 0.3 * pop;
        let icon = if unlocked {
            &icons::LOCK_OPEN
        } else {
            &icons::LOCK
        };
        let mark = div()
            .relative()
            .flex_none()
            .size(px(RING_PX * scale))
            .flex()
            .items_center()
            .justify_center()
            .children(ring.map(|r| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity((1.0 - grow).max(0.0))
                    .child(components::progress_ring(
                        &theme,
                        RING_PX * scale,
                        RING_STROKE,
                        r,
                    ))
            }))
            .child(design::icon(icon).size(px(components::HUD_ICON * scale * icon_scale)));
        let mut capsule = components::card_panel_fit(&theme)
            .rounded(px(design::radius::FULL))
            .flex_none()
            .flex()
            .items_center()
            .h(px(components::NAV_BAR_HEIGHT * scale))
            .px(px(spacing::SM))
            .overflow_hidden()
            .opacity(appear.clamp(0.0, 1.0))
            .child(mark);
        if let Some(message) = message {
            capsule = capsule.child(
                div()
                    .debug_selector(|| "focus-message".into())
                    .flex_none()
                    .max_w(px(TEXT_MAX * grow.max(0.0)))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .opacity(grow.clamp(0.0, 1.0))
                    .child(
                        div()
                            .pr(px(components::HUD_GAP))
                            .text_size(px(font_size::MD))
                            .child(message.text(cx)),
                    ),
            );
        }
        div()
            .debug_selector(|| "focus-hud".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(capsule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(t: Instant, n: u64) -> Instant {
        t + Duration::from_millis(n)
    }

    /// 0.5秒で進み具合を出し、2秒で一度だけ切り替える。途中で離せば切り替えない。
    #[test]
    fn holding_shows_progress_then_toggles_once() {
        let t = Instant::now();
        let mut f = Focus::default();
        f.press(Some(t));
        assert_eq!(f.hud(ms(t, 400)), Hud::Hidden);
        assert_eq!(
            f.hud(ms(t, 600)),
            Hud::Holding {
                to_on: true,
                since: t
            }
        );
        assert_eq!(f.next_change(ms(t, 600)), Some(ms(t, 2000)));
        assert!(!f.step(ms(t, 1900)));
        f.press(None);
        assert!(!f.step(ms(t, 2100)), "離したので切り替えない");
        f.press(Some(ms(t, 3000)));
        assert!(f.step(ms(t, 5000)) && f.on);
        assert!(!f.step(ms(t, 9000)), "押し続けても一度だけ");
        assert_eq!(f.hud(ms(t, 5100)), Hud::Message(Message::On));
        assert_eq!(f.hud(ms(t, 8100)), Hud::Hidden, "文言は 3 秒で消す");
        f.press(None);
        f.press(Some(ms(t, 9000)));
        assert_eq!(
            f.hud(ms(t, 9600)),
            Hud::Holding {
                to_on: false,
                since: ms(t, 9000)
            }
        );
        assert!(f.step(ms(t, 11000)) && !f.on);
        assert_eq!(f.hud(ms(t, 11000)), Hud::Message(Message::Off));
    }

    /// 開こうとした1回目は有効であること、2回目以降はオフにする方法を出す。10秒あくと1回目に戻る。
    #[test]
    fn attempts_escalate_and_reset_after_a_while() {
        let t = Instant::now();
        let mut f = Focus {
            on: true,
            ..Default::default()
        };
        f.attempt(t);
        assert_eq!(f.hud(t), Hud::Message(Message::Active));
        f.attempt(ms(t, 1000));
        assert_eq!(f.hud(ms(t, 1000)), Hud::Message(Message::HowToLeave));
        f.attempt(ms(t, 8000));
        assert_eq!(f.hud(ms(t, 8000)), Hud::Message(Message::HowToLeave));
        f.attempt(ms(t, 18_000));
        assert_eq!(f.hud(ms(t, 18_000)), Hud::Message(Message::Active));
    }

    /// HUD だけのウィンドウを開く。`driven` なら、動きを付ける。
    fn hud(
        driven: bool,
        cx: &mut gpui::TestAppContext,
    ) -> (gpui::Entity<FocusHud>, &mut gpui::VisualTestContext) {
        cx.update(|cx| {
            ui::install(cx);
            if driven {
                cx.set_global(drive::Motion::driven());
            }
        });
        cx.add_window_view(|_, _| FocusHud::new(PANEL))
    }

    const PANEL: PanelId = 4;

    /// HUD に `to` を出させ、パネルへの指示を返す。
    fn show(
        hud: &gpui::Entity<FocusHud>,
        to: Hud,
        cx: &mut gpui::VisualTestContext,
    ) -> Vec<PanelCommand> {
        hud.update(cx, |hud, cx| hud.set(to, cx));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let control = cx.default_global::<ui::PanelControl>();
            std::mem::take(&mut control.panels.entry(PANEL).or_default().commands)
        })
    }

    /// アニメーションを終わらせて再描画する。
    fn settle(hud: &gpui::Entity<FocusHud>, cx: &mut gpui::VisualTestContext) {
        drive::advance(Duration::from_secs(2));
        hud.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }

    /// 長押しの間は文言を出さず、切り替わると文言の欄を広げる。隠すときは、フェードの間も最後の文言を残す。
    #[gpui::test]
    fn the_hud_opens_its_message_and_keeps_it_while_fading_out(cx: &mut gpui::TestAppContext) {
        let (view, cx) = hud(true, cx);
        assert!(show(&view, Hud::Hidden, cx).is_empty(), "already hidden");
        let holding = Hud::Holding {
            to_on: true,
            since: drive::now(),
        };
        assert_eq!(show(&view, holding, cx), [PanelCommand::Hide(false)]);
        assert!(cx.debug_bounds("focus-message").is_none());
        show(&view, Hud::Message(Message::On), cx);
        let opening = cx.debug_bounds("focus-message").unwrap().size.width;
        settle(&view, cx);
        let open = cx.debug_bounds("focus-message").unwrap().size.width;
        assert!(opening < open, "{opening:?} {open:?}");
        assert!(
            show(&view, Hud::Message(Message::On), cx).is_empty(),
            "unchanged"
        );
        assert_eq!(show(&view, Hud::Hidden, cx), [PanelCommand::Hide(true)]);
        assert!(cx.debug_bounds("focus-message").is_some());
    }

    /// 途中で離すと、円はそこまでの進み具合から0に戻る。次に出すときは、押し始めから数え直す。
    #[gpui::test]
    fn releasing_early_drains_the_ring(cx: &mut gpui::TestAppContext) {
        let (view, cx) = hud(true, cx);
        let since = drive::now();
        let holding = |since| Hud::Holding { to_on: true, since };
        show(&view, holding(since), cx);
        drive::advance(HOLD / 2);
        show(&view, Hud::Hidden, cx);
        let ring = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |hud, _| {
                let (from, back) = hud.drain.as_ref().expect("draining");
                from * back.at(drive::now()).0
            })
        };
        let start = ring(cx);
        assert!(start > 0.2 && start < 0.8, "{start}");
        settle(&view, cx);
        assert_eq!(ring(cx), 0.0);
        show(&view, holding(drive::now()), cx);
        assert!(view.read_with(cx, |hud, _| hud.drain.is_none()));
    }

    /// 動きを付けないときは、文言をはじめから開いて出す。文言はどれも別の文になる。
    #[gpui::test]
    fn without_motion_every_message_is_open_at_once(cx: &mut gpui::TestAppContext) {
        let (view, cx) = hud(false, cx);
        let mut texts = std::collections::HashSet::new();
        for message in [
            Message::On,
            Message::Off,
            Message::Active,
            Message::HowToLeave,
        ] {
            show(&view, Hud::Message(message), cx);
            let bounds = cx.debug_bounds("focus-message").unwrap();
            assert!(bounds.size.width > px(0.0), "{message:?}");
            assert!(texts.insert(cx.update(|_, cx| message.text(cx))));
        }
    }
}
