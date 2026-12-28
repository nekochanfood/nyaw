//! ミラーリングで運んだ内容をゲームへ送ったときの案内。GNOME で拡張（[`crate::agent`]）が動いていないと、ゲームのウィンドウを
//! 特定できず、送れない。離すまでは何も言わず、離した後に、拡張が要る旨のダイアログを出す。

use design::{Theme, components, components::Variant, icons};
use gpui::{App, Context, Render, Window, prelude::*};
use kernel::{PanelCommand, PanelId, Vec2};

use crate::agent::{self, Missing};
use crate::{PanelControl, PanelSpec};

fn body_key(missing: Missing) -> &'static str {
    match missing {
        Missing::NotInstalled => "mirroring.forward.needs_agent",
        Missing::NotEnabled => "mirroring.forward.needs_enable",
        Missing::NeedsLogin => "mirroring.forward.needs_login",
    }
}

/// 拡張の最初の確認が終わるのを待つ間隔と、その回数の上限。
const CHECK_POLL: std::time::Duration = std::time::Duration::from_millis(100);
const CHECK_POLLS: usize = 200;

/// `source`（運び始めたミラーリングパネル）の子として、案内のダイアログを開く。拡張が足りていなければ（[`agent::missing`]）出し、
/// 足りていれば何もしない。拡張の最初の確認が終わっていなければ、終わってから決める。
pub(crate) fn dropped(source: PanelId, window: &Window, cx: &mut App) {
    if !agent::checking(cx) {
        open(source, window, cx);
        return;
    }
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        for _ in 0..CHECK_POLLS {
            cx.background_executor().timer(CHECK_POLL).await;
            if !cx.update(agent::checking) {
                break;
            }
        }
        cx.update(|cx| {
            let _ = handle.update(cx, |_, window, cx| open(source, window, cx));
        });
    })
    .detach();
}

fn open(source: PanelId, window: &Window, cx: &mut App) {
    let Some(missing) = agent::missing(cx) else {
        return;
    };
    let (title, body) = (
        i18n::t(cx, "mirroring.forward.needs_title"),
        i18n::t(cx, body_key(missing)),
    );
    let (width, height) = (
        components::DIALOG_WIDTH,
        components::dialog_height(window, &title, &body),
    );
    let spec = PanelSpec::child(source, true, move |panel, _, _| GameDropDialog {
        panel,
        title,
        body,
    })
    .sized(
        Vec2::new(width as f32 / 1000.0, height as f32 / 1000.0),
        (width, height),
    )
    // 応答後に閉じるダイアログ。ナビゲーションバーは不要。
    .without_nav_bar();
    cx.default_global::<PanelControl>().spawns.push(spec);
}

/// ゲームへ送れなかった理由（拡張が足りないこと）と、直し方を伝える。`forward-hint-close` で閉じる。
struct GameDropDialog {
    panel: PanelId,
    title: gpui::SharedString,
    body: gpui::SharedString,
}

impl Render for GameDropDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        components::dialog(
            &theme,
            "forward-hint",
            &icons::PLUGS,
            self.title.clone(),
            self.body.clone(),
            [components::button(
                &theme,
                "forward-hint-close",
                i18n::t(cx, "common.close"),
                Variant::Primary,
            )
            .on_click(move |_, _, cx| crate::command(panel, PanelCommand::Close, cx))],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use kernel::wm::agent::State;

    /// 拡張が足りないときだけ、運び始めたパネルの子としてダイアログを開く。
    #[gpui::test]
    fn the_dialog_opens_only_when_the_extension_is_missing(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        let cases = [
            (Some(State::NotApplicable), false),
            (Some(State::Running), false),
            (Some(State::Outdated { running: true }), false),
            (Some(State::NotInstalled), true),
            (Some(State::Outdated { running: false }), true),
            (Some(State::NotEnabled), true),
            (Some(State::Installed), true),
        ];
        for (state, opens) in cases {
            let specs = cx.update(|window, cx| {
                agent::set_state_for_test(state, cx);
                dropped(5, window, cx);
                std::mem::take(&mut cx.default_global::<PanelControl>().spawns)
            });
            assert_eq!(specs.len(), usize::from(opens), "{state:?}");
            if opens {
                assert_eq!(specs[0].parent().map(|p| p.panel), Some(5));
            }
        }
    }

    /// 最初の確認が終わる前の通知は、確認が終わってから、足りないときだけ出す。
    #[gpui::test]
    fn a_drop_before_the_first_check_is_decided_when_it_ends(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        let take = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| std::mem::take(&mut cx.default_global::<PanelControl>().spawns))
        };
        for (after, opens) in [(State::Running, false), (State::NotInstalled, true)] {
            cx.update(|window, cx| {
                agent::set_state_for_test(None, cx);
                dropped(5, window, cx);
            });
            assert!(take(cx).is_empty());
            cx.update(|_, cx| agent::set_state_for_test(Some(after), cx));
            cx.executor().advance_clock(CHECK_POLL * 2);
            cx.run_until_parked();
            assert_eq!(take(cx).len(), usize::from(opens), "{after:?}");
        }
    }

    /// ダイアログの「閉じる」は、そのダイアログのパネルを閉じる。
    #[gpui::test]
    fn the_button_closes_the_dialog(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|window, cx| {
            agent::set_state_for_test(Some(State::NotInstalled), cx);
            dropped(5, window, cx);
            let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
            crate::PanelRoot::new(spec.build(7, window, cx))
        });
        cx.run_until_parked();
        let close = cx.debug_bounds("forward-hint-close").unwrap();
        cx.simulate_click(close.center(), gpui::Modifiers::none());
        let commands = cx.update(|_, cx| {
            let panels = &mut cx.default_global::<PanelControl>().panels;
            std::mem::take(&mut panels.entry(7).or_default().commands)
        });
        assert_eq!(commands, [PanelCommand::Close]);
    }
}
