//! 元に戻せない操作などの前に確認するダイアログ。

use std::rc::Rc;

use design::Theme;
use design::components::{self, Variant};
use gpui::{App, Context, Render, SharedString, Window, prelude::*};
use kernel::{PanelCommand, PanelId, Vec2};
use ui::{PanelControl, PanelSpec};

/// 主操作のボタンで実行する処理。
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// 確認してから実行するダイアログ。主操作で `action` を実行し、どちらのボタンでも閉じる。
pub(crate) struct Confirm {
    pub(crate) icon: &'static design::Icon,
    pub(crate) title: SharedString,
    pub(crate) body: SharedString,
    /// 主操作のボタンの文言と色。
    pub(crate) ok: SharedString,
    pub(crate) variant: Variant,
    pub(crate) action: Action,
}

impl Confirm {
    /// 設定画面 `panel` の子のダイアログとして開く（大きさは文言に合わせる）。
    pub(crate) fn open(self, panel: PanelId, window: &mut Window, cx: &mut App) {
        let w = components::DIALOG_WIDTH;
        let h = components::dialog_height(window, &self.title, &self.body);
        let spec = PanelSpec::child(panel, true, move |panel, _, _| Dialog {
            panel,
            confirm: self,
        })
        .without_nav_bar()
        .sized(Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0), (w, h));
        cx.default_global::<PanelControl>().spawns.push(spec);
    }
}

struct Dialog {
    panel: PanelId,
    confirm: Confirm,
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (panel, confirm) = (self.panel, &self.confirm);
        let cancel = components::button(
            &theme,
            "confirm-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .secondary(&theme)
        .on_click(move |_, _, cx| ui::command(panel, PanelCommand::Close, cx));
        let action = confirm.action.clone();
        let ok = components::button(&theme, "confirm-ok", confirm.ok.clone(), confirm.variant)
            .on_click(move |_, window, cx| {
                action(window, cx);
                ui::command(panel, PanelCommand::Close, cx);
            });
        components::dialog(
            &theme,
            "confirm-dialog",
            confirm.icon,
            confirm.title.clone(),
            confirm.body.clone(),
            [cancel, ok],
        )
    }
}
