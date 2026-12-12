//! プラグイン（一般から開く詳細画面）: インストールしたプラグインと開発中のプラグインの一覧。インストールしたものは、
//! 有効と無効の切り替え、読み直し、削除ができる。有効にするときと削除するときは、ダイアログで確かめる。
//! インストールは、プラグインのフォルダーをインストール先に置くこと（「フォルダーを開く」で開く）。

use std::rc::Rc;

use design::components::{self, Variant};
use design::{Theme, font_size, spacing};
use gpui::{App, Context, Div, Render, SharedString, Window, div, prelude::*, px, rgba};
use kernel::{PanelCommand, PanelId, Vec2};
use plugins::{Source, Summary, Target};
use ui::{PanelControl, PanelSpec};

use crate::Settings;

pub(crate) fn page(s: &Settings, theme: &Theme, cx: &mut App) -> Vec<Div> {
    let low = rgba(theme.neutral_text_low);
    let intro = components::card(theme)
        .p(px(spacing::LG))
        .flex()
        .flex_col()
        .gap(px(spacing::MD))
        .child(div().text_color(low).child(i18n::t(cx, "plugins.intro")))
        .child(
            div().child(
                components::button(
                    theme,
                    "plugins-open-folder",
                    i18n::t(cx, "plugins.open_folder"),
                    Variant::Default,
                )
                .on_click(|_, _, _| plugins::open_installed_dir()),
            ),
        );
    // 操作（許可の保存、削除）の失敗のうち、まだ解けていないものを出す。
    let notices = plugins::notices(cx);
    let notice = (!notices.is_empty()).then(|| {
        components::card(theme)
            .p(px(spacing::LG))
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .text_color(rgba(theme.danger_text))
            .debug_selector(|| "plugins-notice".into())
            .children(
                notices
                    .into_iter()
                    .map(|n| div().child(i18n::tf(cx, n.key, &[("error", &n.error)]))),
            )
    });
    let intro = std::iter::once(intro).chain(notice);
    let list = plugins::list(cx);
    if list.is_empty() {
        let empty = components::card(theme)
            .p(px(spacing::LG))
            .text_color(low)
            .debug_selector(|| "plugins-empty".into())
            .child(i18n::t(cx, "plugins.empty"));
        return intro.chain([empty]).collect();
    }
    let last = list.len() - 1;
    let rows = list.into_iter().enumerate().flat_map(|(i, p)| {
        let line = (i < last).then(|| div().h(px(1.0)).bg(rgba(theme.neutral_border_subtle)));
        std::iter::once(row(s.panel, theme, p, cx)).chain(line)
    });
    let rows: Vec<Div> = rows.collect();
    intro
        .chain([components::card(theme).flex().flex_col().children(rows)])
        .collect()
}

/// プラグイン 1 つの行: 名前、版と ID、状態（止まった理由など）、操作。
fn row(panel: PanelId, theme: &Theme, p: Summary, cx: &mut App) -> Div {
    let low = rgba(theme.neutral_text_low);
    let detail = match &p.version {
        Some(v) => format!("{v} · {}", p.key),
        None => p.key.clone(),
    };
    let (state, danger): (SharedString, bool) = match (&p.error, p.source, p.disabled) {
        (Some(e), ..) => (e.clone().into(), true),
        (None, Source::Bundled, _) => (i18n::t(cx, "plugins.bundled"), false),
        (None, Source::Dev, _) => (i18n::t(cx, "plugins.dev"), false),
        (None, _, true) => (i18n::t(cx, "plugins.disabled"), false),
        (None, _, false) => (i18n::t(cx, "plugins.running"), false),
    };
    let id = |what: &str| format!("plugin-{what}-{}", p.key);
    let key = p.key.clone();
    let reload = components::icon_button(
        theme,
        id("reload"),
        &design::icons::ARROWS_CLOCKWISE,
        i18n::t(cx, "plugins.reload"),
        Variant::Default,
    )
    .on_click(move |_, _, cx| plugins::reload(&key, cx));
    // ページのある動いているプラグインは、ダッシュボードのバーに固定できる。同梱のプラグイン（再生中の画面）は、
    // バーに専用のボタンがあるので固定しない。同梱のプラグインは nyaw の一部なので、読み直しだけを出す（止まったときに
    // 起動し直さずに戻せるように）。
    let running = p.error.is_none() && !p.disabled;
    let pin = (running && p.page.is_some() && p.source != Source::Bundled).then(|| {
        let (key, pinned) = (p.key.clone(), p.pinned);
        components::icon_button(
            theme,
            id("pin"),
            &design::icons::PUSH_PIN,
            i18n::t(
                cx,
                if pinned {
                    "plugins.unpin"
                } else {
                    "plugins.pin"
                },
            ),
            if pinned {
                Variant::Primary
            } else {
                Variant::Default
            },
        )
        .on_click(move |_, _, cx| plugins::pin(&key, !pinned, cx))
    });
    let installed = p.source == Source::Installed;
    let remove = installed.then(|| {
        let p = p.clone();
        components::icon_button(
            theme,
            id("remove"),
            &design::icons::TRASH,
            i18n::t(cx, "plugins.remove"),
            Variant::Default,
        )
        .on_click(move |_, window, cx| confirm_remove(panel, &p, window, cx))
    });
    // 宣言を読めなかったものは、何を許可するのか分からないので有効にできない。
    let toggle = (installed && p.version.is_some()).then(|| {
        let p = p.clone();
        let on = !p.disabled;
        components::switch(theme, id("switch"), on).on_click(move |_, window, cx| {
            if on {
                let target = Target {
                    key: &p.key,
                    dir: &p.dir,
                };
                plugins::disable(target, cx);
            } else {
                confirm_enable(panel, &p, window, cx);
            }
        })
    });
    div()
        .flex()
        .items_center()
        .gap(px(spacing::MD))
        .px(px(spacing::LG))
        .py(px(spacing::MD))
        .child(design::icon(&design::icons::PUZZLE_PIECE).size(px(font_size::LG)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().child(p.name.clone()))
                .child(
                    div()
                        .truncate()
                        .text_size(px(font_size::SM))
                        .text_color(low)
                        .child(detail),
                )
                .child(
                    div()
                        .text_size(px(font_size::SM))
                        .debug_selector({
                            let id = id("state");
                            move || id.clone()
                        })
                        .text_color(if danger { rgba(theme.danger_text) } else { low })
                        .child(state),
                ),
        )
        .children(pin)
        .child(reload)
        .children(remove)
        .children(toggle)
}

/// 権限の名前を、利用者に分かる言葉にする（知らない名前はそのまま）。つなぐ先（`connect:<オリジン>`）と OSC の送り先
/// （`oscquery:<サービス名>`）は、どこへつなぐかをそのまま見せる。
fn permission(name: &str, cx: &App) -> String {
    if let Some(origin) = name.strip_prefix("connect:") {
        return i18n::tf(cx, "plugins.permission_connect", &[("origin", &origin)]).to_string();
    }
    if let Some(service) = name.strip_prefix("oscquery:") {
        return i18n::tf(cx, "plugins.permission_osc_send", &[("service", &service)]).to_string();
    }
    match name {
        "media" => i18n::t(cx, "plugins.permission_media").to_string(),
        "oscquery" => i18n::t(cx, "plugins.permission_oscquery").to_string(),
        "capture" => i18n::t(cx, "plugins.permission_capture").to_string(),
        other => other.to_string(),
    }
}

/// 有効にする前に、何が動くのかと、使う権限を示して確かめる。
fn confirm_enable(panel: PanelId, p: &Summary, window: &mut Window, cx: &mut App) {
    let permissions = if p.permissions.is_empty() {
        i18n::t(cx, "plugins.no_permissions")
    } else {
        let names: Vec<String> = (p.permissions.iter())
            .map(|name| permission(name, cx))
            .collect();
        i18n::tf(cx, "plugins.permissions", &[("list", &names.join(", "))])
    };
    let body = format!("{}\n\n{permissions}", i18n::t(cx, "plugins.enable_body"));
    // 見せたフォルダーと権限で有効にする（開いている間に替わっていたら、有効にしない）。
    let (key, dir, shown) = (p.key.clone(), p.dir.clone(), p.permissions.clone());
    let confirm = Confirm {
        panel: PanelId::default(),
        title: i18n::tf(cx, "plugins.enable_title", &[("name", &p.name)]),
        body: body.into(),
        ok: i18n::t(cx, "plugins.enable"),
        variant: Variant::Primary,
        action: Rc::new(move |cx| {
            plugins::enable(
                Target {
                    key: &key,
                    dir: &dir,
                },
                &shown,
                cx,
            )
        }),
    };
    open(panel, confirm, window, cx);
}

/// 削除する前に確かめる（元に戻せない）。
fn confirm_remove(panel: PanelId, p: &Summary, window: &mut Window, cx: &mut App) {
    // 見せたフォルダーを消す（開いている間に替わっていたら、消さない）。
    let (key, dir) = (p.key.clone(), p.dir.clone());
    let confirm = Confirm {
        panel: PanelId::default(),
        title: i18n::tf(cx, "plugins.remove_title", &[("name", &p.name)]),
        body: i18n::t(cx, "plugins.remove_body"),
        ok: i18n::t(cx, "plugins.remove"),
        variant: Variant::Danger,
        action: Rc::new(move |cx| {
            plugins::remove(
                Target {
                    key: &key,
                    dir: &dir,
                },
                cx,
            )
        }),
    };
    open(panel, confirm, window, cx);
}

/// 設定画面の子のダイアログとして開く（大きさは文言に合わせる）。
fn open(panel: PanelId, confirm: Confirm, window: &mut Window, cx: &mut App) {
    let w = components::DIALOG_WIDTH;
    let h = components::dialog_height(window, &confirm.title, &confirm.body);
    let spec = PanelSpec::child(panel, true, move |id, _, _| Confirm {
        panel: id,
        ..confirm
    })
    .without_nav_bar()
    .sized(Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0), (w, h));
    cx.default_global::<PanelControl>().spawns.push(spec);
}

/// 確かめてから実行するダイアログ。主操作で `action` を実行し、どちらのボタンでも閉じる。
struct Confirm {
    panel: PanelId,
    title: SharedString,
    body: SharedString,
    ok: SharedString,
    variant: Variant,
    action: Rc<dyn Fn(&mut App)>,
}

impl Render for Confirm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let cancel = components::button(
            &theme,
            "plugins-cancel",
            i18n::t(cx, "common.cancel"),
            Variant::Default,
        )
        .on_click(move |_, _, cx| ui::command(panel, PanelCommand::Close, cx));
        let action = self.action.clone();
        let ok = components::button(&theme, "plugins-ok", self.ok.clone(), self.variant).on_click(
            move |_, _, cx| {
                action(cx);
                ui::command(panel, PanelCommand::Close, cx);
            },
        );
        components::dialog(
            &theme,
            "plugins-confirm",
            &design::icons::PUZZLE_PIECE,
            self.title.clone(),
            self.body.clone(),
            [cancel, ok],
        )
    }
}
