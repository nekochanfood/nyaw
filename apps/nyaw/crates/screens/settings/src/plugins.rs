//! プラグイン（一般から開く詳細画面）: 同梱のもの、インストールしたもの、開発中のもののプラグインの一覧。同梱のものと
//! インストールしたものは、スイッチで有効と無効を切り替えられる。リロード、バーへの固定、削除（インストールしたものだけ）は、
//! スイッチの右の「…」のメニューにまとめる。インストールしたものを有効にするときと削除するときは、ダイアログで確認する。
//! インストールは、プラグインのフォルダーをインストール先に置くこと（「フォルダーを開く」で開く）。

use std::rc::Rc;

use design::components::{self, Variant};
use design::{Theme, font_size, spacing};
use gpui::{App, ClickEvent, Context, Div, SharedString, Window, div, prelude::*, px, rgba};
use kernel::PanelId;
use plugins::{Source, Summary, Target};
use ui::{PopoverAlign, PopoverItem, popover_button};

use crate::{Settings, confirm::Confirm};

pub(crate) fn page(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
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
            .child(i18n::t(
                cx,
                if plugins::frozen() {
                    "plugins.frozen"
                } else {
                    "plugins.empty"
                },
            ));
        return intro.chain([empty]).collect();
    }
    let last = list.len() - 1;
    let mut rows = Vec::new();
    for (i, p) in list.into_iter().enumerate() {
        rows.push(row(s, theme, p, cx));
        if i < last {
            rows.push(div().h(px(1.0)).bg(rgba(theme.neutral_border_subtle)));
        }
    }
    intro
        .chain([components::card(theme).flex().flex_col().children(rows)])
        .collect()
}

/// プラグイン1つの行: 名前、バージョンと ID、止まった理由（エラーのときだけ）、有効と無効のスイッチ、操作のメニュー（「…」）。
fn row(s: &Settings, theme: &Theme, p: Summary, cx: &mut Context<Settings>) -> Div {
    let panel = s.panel;
    let low = rgba(theme.neutral_text_low);
    let detail = match &p.version {
        Some(v) => format!("{v} · {}", p.key),
        None => p.key.clone(),
    };
    let id = |what: &str| format!("plugin-{what}-{}", p.key);
    let error = p.error.clone().map(|e| {
        div()
            .text_size(px(font_size::SM))
            .debug_selector({
                let id = id("state");
                move || id.clone()
            })
            .text_color(rgba(theme.danger_text))
            .child(SharedString::from(e))
    });
    // 操作は「…」のメニューにまとめる。
    let key = p.key.clone();
    let reload = PopoverItem::action(
        id("reload"),
        &design::icons::ARROWS_CLOCKWISE,
        i18n::t(cx, "plugins.reload"),
        cx.listener(move |_, _: &ClickEvent, _, cx| {
            plugins::reload(&key, cx);
            cx.notify();
        }),
    );
    // ページのある動いているプラグインは、ダッシュボードのバーに固定できる。
    let running = p.error.is_none() && !p.disabled;
    let pin = (running && p.page.is_some()).then(|| {
        let (key, pinned) = (p.key.clone(), p.pinned);
        let label = if pinned {
            "plugins.unpin"
        } else {
            "plugins.pin"
        };
        PopoverItem::action(
            id("pin"),
            &design::icons::PUSH_PIN,
            i18n::t(cx, label),
            cx.listener(move |_, _: &ClickEvent, _, cx| {
                plugins::pin(&key, !pinned, cx);
                cx.notify();
            }),
        )
    });
    // 削除できるのはインストールしたものだけ（同梱のものと開発中のものは消さない）。
    let remove = (p.source == Source::Installed).then(|| {
        let p = p.clone();
        PopoverItem::action(
            id("remove"),
            &design::icons::TRASH,
            i18n::t(cx, "plugins.remove"),
            move |_, window, cx| confirm_remove(panel, &p, window, cx),
        )
    });
    let items = pin.into_iter().chain([reload]).chain(remove).collect();
    let menu = components::icon_button(
        theme,
        id("menu"),
        &design::icons::DOTS_THREE,
        i18n::t(cx, "plugins.more"),
        // 隣のスイッチより目立たないよう、背景を出さない（押せる範囲はほかのアイコンボタンと同じ）。
        Variant::Ghost,
    );
    let menu = popover_button(menu, panel, PopoverAlign::End, items);
    // 同梱のものは、確認せずにすぐ切り替える（nyaw の一部で、権限を見せるまでもないため）。インストールしたものは、
    // 宣言を読めなかったら何を許可するのか分からないので有効にできない。開発中のものは、いつも動かす。
    let toggle = match p.source {
        Source::Bundled => {
            let (key, on) = (p.key.clone(), !p.disabled);
            Some(
                components::switch(theme, id("switch"), on)
                    .on_click(move |_, _, cx| plugins::set_bundled(&key, !on, cx)),
            )
        }
        Source::Installed if p.version.is_some() => {
            let p = p.clone();
            let on = !p.disabled;
            Some(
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
                }),
            )
        }
        _ => None,
    };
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
                .children(error),
        )
        .children(toggle)
        .child(menu)
}

/// 権限の名前を、ユーザーに分かる言葉にする（知らない名前はそのまま）。つなぐ先（`connect:<オリジン>`）と OSC の送信先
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
        "capture" => i18n::t(cx, "plugins.permission_capture").to_string(),
        "oscquery" => i18n::t(cx, "plugins.permission_oscquery").to_string(),
        other => other.to_string(),
    }
}

/// 有効にする前に、何が動くのかと、使う権限を示して確認する。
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
    // 見せたフォルダーと権限と内容で有効にする（開いている間に替わっていたら、有効にしない）。
    let (key, dir, shown) = (p.key.clone(), p.dir.clone(), p.permissions.clone());
    let fingerprint = p.fingerprint.clone();
    let confirm = Confirm {
        icon: &design::icons::PUZZLE_PIECE,
        title: i18n::tf(cx, "plugins.enable_title", &[("name", &p.name)]),
        body: body.into(),
        ok: i18n::t(cx, "plugins.enable"),
        variant: Variant::Primary,
        action: Rc::new(move |_, cx| {
            plugins::enable(
                Target {
                    key: &key,
                    dir: &dir,
                },
                &shown,
                &fingerprint,
                cx,
            )
        }),
    };
    confirm.open(panel, window, cx);
}

/// 削除する前に確認する（元に戻せない）。
fn confirm_remove(panel: PanelId, p: &Summary, window: &mut Window, cx: &mut App) {
    // 見せたフォルダーを消す（開いている間に替わっていたら、消さない）。
    let (key, dir) = (p.key.clone(), p.dir.clone());
    let confirm = Confirm {
        icon: &design::icons::PUZZLE_PIECE,
        title: i18n::tf(cx, "plugins.remove_title", &[("name", &p.name)]),
        body: i18n::t(cx, "plugins.remove_body"),
        ok: i18n::t(cx, "plugins.remove"),
        variant: Variant::Danger,
        action: Rc::new(move |_, cx| {
            plugins::remove(
                Target {
                    key: &key,
                    dir: &dir,
                },
                cx,
            )
        }),
    };
    confirm.open(panel, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 有効にする前に見せる権限は、つなぐ先と送信先をそのまま含む文にする。知らない権限は、隠さずに名前のまま出す。
    #[gpui::test]
    fn permissions_say_where_they_connect(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            for (name, shown) in [
                ("connect:https://example.com", "https://example.com"),
                ("oscquery:VRChat-Client", "VRChat-Client"),
            ] {
                let text = permission(name, cx);
                assert!(text.contains(shown) && text != name, "{text}");
                assert!(!text.starts_with("plugins."), "missing translation: {text}");
            }
            for name in ["media", "oscquery"] {
                let text = permission(name, cx);
                assert!(text != name && !text.starts_with("plugins."), "{text}");
            }
            assert_eq!(permission("camera", cx), "camera");
        });
    }
}
