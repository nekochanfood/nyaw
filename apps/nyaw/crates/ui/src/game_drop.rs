//! 配信で運んだ中身をゲームへ送ったときの案内。GNOME で拡張（[`crate::agent`]）が動いていないと、ゲームのウィンドウを
//! 特定できず、送れない。離すまでは何も言わず、離した後に、拡張が要る旨のダイアログを出す。

use design::{Theme, components, components::Variant, icons};
use gpui::{App, Context, Render, Window, prelude::*};
use kernel::{PanelCommand, PanelId, Vec2};

use crate::agent::{self, Missing};
use crate::{PanelControl, PanelSpec};

fn body_key(missing: Missing) -> &'static str {
    match missing {
        Missing::NotInstalled => "forward.needs_agent",
        Missing::NotEnabled => "forward.needs_enable",
        Missing::NeedsLogin => "forward.needs_login",
    }
}

/// `source`（運び始めた配信のパネル）の子として、案内のダイアログを開く。拡張が足りていなければ（[`agent::missing`]）出し、
/// 足りていれば何もしない。
pub(crate) fn dropped(source: PanelId, window: &Window, cx: &mut App) {
    let Some(missing) = agent::missing(cx) else {
        return;
    };
    let (title, body) = (
        i18n::t(cx, "forward.needs_title"),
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
            (None, false),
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
}
