//! バージョン情報の更新設定と、新しいリリースの詳細画面。

use std::sync::atomic::Ordering;

use design::components::{self, Variant};
use design::{Theme, font_size, spacing};
use gpui::{App, Context, Div, FontWeight, Window, div, prelude::*, px, rgba};
use kernel::PanelId;
use preferences::{Preference, UpdateChannel};

use updater::Step;

use crate::{Page, Settings};

pub(crate) fn preferences(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Div {
    let channel = s.select(
        theme,
        "setting-update-channel",
        &design::icons::GIT_BRANCH,
        i18n::t(cx, "update.channel"),
        preferences::get(cx).update_channel,
        vec![
            (
                "setting-channel-stable",
                i18n::t(cx, "update.stable"),
                UpdateChannel::Stable,
            ),
            (
                "setting-channel-nightly",
                i18n::t(cx, "update.nightly"),
                UpdateChannel::Nightly,
            ),
        ],
        Preference::UpdateChannel,
    );
    let on = preferences::get(cx).auto_download;
    let auto = (!updater::notify_only(cx)).then(|| {
        components::switch_item(
            theme,
            "setting-auto-download",
            &design::icons::ARROW_CIRCLE_UP,
            i18n::t(cx, "update.auto_download"),
            on,
        )
        .on_click(crate::change(Preference::AutoDownload(!on)))
    });
    components::group(
        theme,
        i18n::t(cx, "update.settings"),
        components::list(theme, std::iter::once(channel).chain(auto)),
    )
}

pub(crate) fn check(theme: &Theme, cx: &mut App) -> components::Button {
    let button = components::content_button(theme, "update-check", Variant::Ghost)
        .child(design::icon(&design::icons::ARROWS_CLOCKWISE).size(px(font_size::MD)));
    let simulation = updater::simulating(cx);
    match updater::state(cx).step {
        Step::Checking => button.disabled().child(
            div()
                .debug_selector(|| "update-checking".into())
                .child(i18n::t(cx, "update.checking")),
        ),
        Step::Idle if !simulation => button
            .child(i18n::t(cx, "update.check"))
            .on_click(|_, _, cx| updater::check_now(cx)),
        _ => button.disabled().child(i18n::t(cx, "update.check")),
    }
}

pub(crate) fn summary(
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Option<Div> {
    let latest = updater::latest(cx);
    let u = updater::state(cx);
    let (step, error) = (u.step.clone(), u.error.clone());
    if matches!(step, Step::Checking | Step::Downloading(_) | Step::Applying) {
        components::keep_drawing(window, cx);
    }
    let Some(release) = latest else {
        return error.map(|e| {
            div()
                .px(px(spacing::LG))
                .text_color(rgba(theme.danger_text))
                .debug_selector(|| "update-status".into())
                .child(i18n::tf(cx, "update.failed", &[("error", &e)]))
        });
    };
    let label = if matches!(step, Step::Ready(_)) {
        "update.ready"
    } else {
        "update.available"
    };
    let (id, glyph, _) = Page::Update.row();
    let accent = Theme {
        card: theme.accent_bg,
        control_hover: theme.accent_bg_hover,
        control_active: theme.accent_bg_active,
        ..*theme
    };
    let row = components::menu_item_with(
        &accent,
        id,
        design::icon(glyph)
            .size(px(font_size::LG))
            .color(rgba(theme.accent_text)),
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(i18n::t(cx, label)),
            )
            .child(
                div()
                    .text_size(px(font_size::SM))
                    .text_color(rgba(theme.neutral_text_low))
                    .child(release.version),
            ),
    )
    .h(px(components::BUTTON_HEIGHT + font_size::MD))
    .child(design::icon(&design::icons::CARET_RIGHT).size(px(font_size::MD)))
    .on_click(cx.listener(|this, _, _, cx| {
        if updater::available(cx) {
            this.enter(Page::Update, cx);
            cx.notify();
        }
    }));
    Some(components::list(&accent, [row]))
}

pub(crate) fn action(
    theme: &Theme,
    panel: PanelId,
    window: &Window,
    cx: &mut App,
) -> Option<components::Button> {
    let release = updater::latest(cx)?;
    let restart = || components::content_button(theme, "update-restart", Variant::Primary);
    match updater::state(cx).step.clone() {
        Step::Downloading(done) => {
            let p = (done.load(Ordering::Relaxed) as f32 / release.installer.size.max(1) as f32)
                .min(1.0);
            // 桁数が変わってもボタンが動かないよう、表示言語とフォントに合わせて幅を確保する。
            let label = |percent: u32| i18n::tf(cx, "update.downloading", &[("percent", &percent)]);
            let width = design::font::width(label(100), font_size::MD, FontWeight::BOLD, window);
            let ring = Theme {
                accent_solid: theme.on_accent,
                ..*theme
            };
            Some(
                restart()
                    .disabled()
                    .child(components::progress_ring(&ring, 24.0, 3.0, p))
                    .child(
                        div()
                            .debug_selector(|| "update-progress".into())
                            .w(width.ceil())
                            .whitespace_nowrap()
                            .child(label((p * 100.0).round() as u32)),
                    ),
            )
        }
        Step::Applying => Some(
            restart().disabled().child(
                div()
                    .debug_selector(|| "update-applying".into())
                    .child(i18n::t(cx, "update.installing")),
            ),
        ),
        Step::Restarting => Some(restart().disabled().child(i18n::t(cx, "update.restarting"))),
        Step::Checking => Some(restart().disabled().child(i18n::t(cx, "update.checking"))),
        Step::Ready(_) => Some(
            restart()
                .child(i18n::t(cx, "update.restart_apply"))
                .on_click(move |_, window, cx| updater::request_restart(panel, window, cx)),
        ),
        Step::Idle if updater::notify_only(cx) => Some(
            components::button(
                theme,
                "update-open-page",
                i18n::t(cx, "update.release_page"),
                Variant::Primary,
            )
            .on_click(move |_, window, cx| design::link::open(release.page.clone(), window, cx)),
        ),
        Step::Idle if !updater::downloaded(cx) => Some(
            components::button(
                theme,
                "update-download",
                i18n::t(cx, "update.download"),
                Variant::Primary,
            )
            .on_click(|_, _, cx| updater::download(cx)),
        ),
        Step::Idle => Some(
            components::button(
                theme,
                "update-install",
                i18n::t(cx, "update.install"),
                Variant::Primary,
            )
            .on_click(|_, _, cx| updater::install(cx)),
        ),
    }
}

pub(crate) fn page(theme: &Theme, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Div> {
    let Some(release) = updater::latest(cx) else {
        return Vec::new();
    };
    let u = updater::state(cx);
    let error = u.error.clone();
    let mut rows = Vec::new();
    if !matches!(u.step, Step::Idle | Step::Ready(_)) {
        components::keep_drawing(window, cx);
    }
    if let Some(e) = error {
        rows.push(
            div()
                .text_color(rgba(theme.danger_text))
                .debug_selector(|| "update-error".into())
                .child(i18n::tf(cx, "update.install_failed", &[("error", &e)])),
        );
    }
    if updater::notify_only(cx) {
        rows.push(
            div()
                .debug_selector(|| "update-manual".into())
                .child(i18n::t(cx, "update.manual")),
        );
    }
    rows.push(
        div()
            .debug_selector(|| "update-notes".into())
            .child(components::markdown(
                theme,
                "update-notes",
                &release.notes,
                window,
                cx,
            )),
    );
    let page = release.page;
    if !updater::simulating(cx) {
        rows.push(components::list(
            theme,
            [components::menu_item(
                theme,
                "update-page",
                &design::icons::ARROW_SQUARE_OUT,
                i18n::t(cx, "update.release_page"),
            )
            .on_click(move |_, window, cx| design::link::open(page.clone(), window, cx))],
        ));
    }
    rows
}
