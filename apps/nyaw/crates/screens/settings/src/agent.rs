//! GNOME 拡張（一般から開く詳細画面。GNOME の Wayland のセッションだけに出す）: 拡張の導入の状態と、導入の操作。
//! 拡張は nyaw に埋め込んであり、ユーザーの拡張のディレクトリーへ置く。GNOME Shell は、後から置いた拡張を再ログインまで
//! 読み込まないので、置いた後は再ログインを案内する。状態の確認と導入は別スレッドで行い、結果は `ui::agent` が持つ
//! （ゲームへ運ぶ指先の案内も同じ状態を見る）。

use design::components::{self, Variant};
use design::{Theme, font_size, spacing};
use gpui::{App, Div, SharedString, Window, div, prelude::*, px, rgba};
use ui::agent::{Outcome, Snapshot, State};

use crate::Settings;

/// 一般のページに、この画面への遷移行を出すか。確認が終わるまでは出さない。
pub(crate) fn applicable(cx: &mut App) -> bool {
    ui::agent::snapshot(cx)
        .state
        .is_some_and(|state| state != State::NotApplicable)
}

/// 状態の表示の i18n キー。
fn status_key(state: Option<State>) -> &'static str {
    match state {
        None => "agent.checking",
        Some(State::NotApplicable | State::NotInstalled) => "agent.not_installed",
        Some(State::Outdated { .. }) => "agent.outdated",
        Some(State::NotEnabled) => "agent.not_enabled",
        Some(State::Installed) => "agent.installed",
        Some(State::Running) => "agent.running",
    }
}

/// 操作のボタンの i18n キー。要らない状態では `None`。
fn action_key(state: Option<State>) -> Option<&'static str> {
    match state? {
        State::NotInstalled => Some("agent.install"),
        State::Outdated { .. } => Some("agent.update"),
        State::NotEnabled => Some("agent.enable"),
        // 有効になっている。動くには再ログインが要る。
        State::NotApplicable | State::Installed | State::Running => None,
    }
}

fn outcome_key(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Done => "agent.done",
        Outcome::UserExtensionsDisabled => "agent.user_extensions_disabled",
        Outcome::Unavailable => "agent.unavailable",
        Outcome::Failed(_) => "agent.failed",
    }
}

pub(crate) fn page(_s: &Settings, theme: &Theme, window: &mut Window, cx: &mut App) -> Vec<Div> {
    let snapshot = ui::agent::snapshot(cx);
    if snapshot.busy || snapshot.state.is_none() {
        components::keep_drawing(window, cx);
    }
    cards(snapshot, theme, cx)
}

/// 説明のカードと、状態、操作のボタン、最後の操作の結果のカード。
fn cards(snapshot: Snapshot, theme: &Theme, cx: &App) -> Vec<Div> {
    let Snapshot {
        state,
        busy,
        result,
    } = snapshot;
    let low = rgba(theme.neutral_text_low);
    let row = || {
        div()
            .flex()
            .items_center()
            .gap(px(spacing::MD))
            .px(px(spacing::LG))
            .py(px(spacing::MD))
    };
    let intro = components::card(theme).p(px(spacing::LG)).child(
        div()
            .text_color(low)
            .debug_selector(|| "agent-intro".into())
            .child(i18n::t(cx, "agent.intro")),
    );
    let action = if busy {
        Some(div().child(i18n::t(cx, "agent.installing")))
    } else {
        action_key(state).map(|key| {
            div().child(
                components::button(theme, "agent-install", i18n::t(cx, key), Variant::Primary)
                    .on_click(|_, _, cx| ui::agent::install(cx)),
            )
        })
    };
    let mut status = components::card(theme).flex().flex_col().child(
        row()
            .child(design::icon(&design::icons::PLUGS).size(px(font_size::LG)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "agent-status".into())
                    .child(i18n::t(cx, status_key(state))),
            )
            .children(action),
    );
    if let Some(outcome) = result {
        let text: SharedString = match &outcome {
            Outcome::Failed(error) => i18n::tf(cx, outcome_key(&outcome), &[("error", error)]),
            _ => i18n::t(cx, outcome_key(&outcome)),
        };
        let ok = outcome == Outcome::Done;
        status = status
            .child(div().h(px(1.0)).bg(rgba(theme.neutral_border_subtle)))
            .child(
                row().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "agent-result".into())
                        .when(!ok, |d| d.text_color(rgba(theme.danger_text)))
                        .child(text),
                ),
            );
    }
    vec![intro, status]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_fits_each_state() {
        assert_eq!(action_key(None), None);
        assert_eq!(action_key(Some(State::NotInstalled)), Some("agent.install"));
        for running in [false, true] {
            assert_eq!(
                action_key(Some(State::Outdated { running })),
                Some("agent.update")
            );
        }
        assert_eq!(action_key(Some(State::NotEnabled)), Some("agent.enable"));
        assert_eq!(action_key(Some(State::Installed)), None);
        assert_eq!(action_key(Some(State::Running)), None);
        assert_eq!(action_key(Some(State::NotApplicable)), None);
    }

    #[test]
    fn every_state_has_a_status_text() {
        assert_eq!(status_key(None), "agent.checking");
        assert_eq!(status_key(Some(State::Installed)), "agent.installed");
        assert_eq!(status_key(Some(State::Running)), "agent.running");
        assert_eq!(
            status_key(Some(State::Outdated { running: false })),
            "agent.outdated"
        );
        assert_eq!(status_key(Some(State::NotEnabled)), "agent.not_enabled");
        assert_eq!(status_key(Some(State::NotInstalled)), "agent.not_installed");
    }

    struct Cards(Snapshot);

    impl gpui::Render for Cards {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let theme = Theme::current(cx);
            div()
                .w(px(600.0))
                .children(cards(self.0.clone(), &theme, cx))
        }
    }

    /// 操作のボタンは、操作が要る状態でだけ出し、実行中は隠す。結果は、操作を終えた後にだけ出す。
    #[gpui::test]
    fn the_page_offers_the_operation_and_reports_its_result(cx: &mut gpui::TestAppContext) {
        cx.update(ui::install);
        let missing = Some(State::NotInstalled);
        for (state, busy, result, button) in [
            (None, false, None, false),
            (missing, false, None, true),
            (missing, true, None, false),
            (Some(State::Installed), false, Some(Outcome::Done), false),
            (
                missing,
                false,
                Some(Outcome::Failed("disk full".into())),
                true,
            ),
        ] {
            let snapshot = Snapshot {
                state,
                busy,
                result,
            };
            let (_, cx) = cx.add_window_view(|_, _| Cards(snapshot.clone()));
            cx.run_until_parked();
            assert!(cx.debug_bounds("agent-intro").is_some());
            assert!(cx.debug_bounds("agent-status").is_some());
            let shown = (
                cx.debug_bounds("agent-install").is_some(),
                cx.debug_bounds("agent-result").is_some(),
            );
            assert_eq!(shown, (button, snapshot.result.is_some()), "{snapshot:?}");
        }
    }

    /// 結果ごとに別の文を出し、失敗の理由を文に入れる。
    #[gpui::test]
    fn every_outcome_has_its_own_text(cx: &mut gpui::TestAppContext) {
        let failed = Outcome::Failed("disk full".into());
        let mut texts = std::collections::HashSet::new();
        for outcome in [
            Outcome::Done,
            Outcome::UserExtensionsDisabled,
            Outcome::Unavailable,
            failed.clone(),
        ] {
            let key = outcome_key(&outcome);
            let text = cx.update(|cx| i18n::t(cx, key));
            assert_ne!(text, key, "missing translation");
            assert!(texts.insert(text));
        }
        let text = cx.update(|cx| i18n::tf(cx, outcome_key(&failed), &[("error", &"disk full")]));
        assert!(text.contains("disk full"), "{text}");
    }
}
