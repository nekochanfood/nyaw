//! 情報（一般カテゴリーの `settings-about` から開く詳細画面）: バージョン表示、ライセンス一覧（`setting-licenses`）、
//! リポジトリリンク（`setting-source`、ブラウザーで開く）。ライセンス一覧は情報画面の上にスタックする。

use design::components;
use design::{Theme, font_size, spacing};
use gpui::{App, Context, Div, Window, div, prelude::*, px, rgba};
use ui::PanelControl;

use crate::keyboards::{list_row, long_list};
use crate::{Page, Settings, city, update};

// 依存ライセンステーブル `LICENSES`: `(名前, バージョン, ライセンス, URL)`。build.rs がビルド時に生成する。
include!(concat!(env!("OUT_DIR"), "/licenses.rs"));

/// 情報画面のロゴの高さ（px）。
const ABOUT_LOGO_PX: f32 = 144.0;

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let mut rows = vec![
        // 先頭にフルサイズのロゴを配置。上下に均等な余白を確保する。
        div()
            .flex()
            .justify_center()
            .py(px(spacing::XL))
            .debug_selector(|| "about-logo".into())
            // イントロを再生し、再生し終えたら文字や耳やしっぽを押すと反応する
            .child(design::intro_logo("about-intro-logo").height(px(ABOUT_LOGO_PX))),
    ];
    rows.extend(update::summary(theme, window, cx));
    rows.push(components::list(
        theme,
        [components::menu_item(
            theme,
            "setting-version",
            &design::icons::INFO,
            i18n::t(cx, "update.current"),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(rgba(theme.neutral_text_low))
                .child(updater::VERSION),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if this.version_taps.tap() {
                let spec = city::spec(this.panel);
                cx.default_global::<PanelControl>().spawns.push(spec);
            }
        }))],
    ));
    if updater::supported(cx) {
        rows.push(update::preferences(s, theme, cx));
    }
    rows.push(components::group(
        theme,
        i18n::t(cx, "settings.about.related"),
        components::list(
            theme,
            [
                s.page_row(theme, Page::Licenses, cx),
                components::menu_item(
                    theme,
                    "setting-source",
                    &design::icons::CODE,
                    i18n::t(cx, "settings.about.source_code"),
                )
                .child(external_icon(theme))
                .on_click(|_, window, cx| {
                    design::link::open(env!("CARGO_PKG_REPOSITORY"), window, cx)
                }),
            ],
        ),
    ));
    rows
}

/// ライセンス一覧: 依存ごとに1行を表示し、クリックでリポジトリをブラウザーで開く。数百行に及ぶため
/// `uniform_list` による仮想化で可視行のみを生成する（行の高さは均一。先頭行の区切り線のみ透明にして高さを維持）。
pub(crate) fn licenses(s: &Settings, theme: &Theme) -> Vec<Div> {
    let rows = |range: std::ops::Range<usize>, _: &mut Window, cx: &mut App| {
        let theme = Theme::current(cx);
        range
            .map(|i| {
                let (name, version, license, url) = LICENSES[i];
                let row = components::menu_item(
                    &theme,
                    format!("license-{name}-{version}"),
                    &design::icons::PACKAGE,
                    name,
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(font_size::SM))
                        .text_color(rgba(theme.neutral_text_low))
                        .child(format!("{version} · {license}")),
                )
                .child(external_icon(&theme))
                .on_click(move |_, window, cx| design::link::open(url, window, cx));
                list_row(&theme, i, LICENSES.len(), row)
            })
            .collect()
    };
    let hero = s.hero(Some(crate::Page::Licenses));
    vec![long_list(
        theme,
        &s.licenses_scroll,
        &hero,
        LICENSES.len(),
        rows,
    )]
}

/// 外部リンク（ブラウザーで開く）行の右端に表示するアイコン。
fn external_icon(theme: &Theme) -> impl IntoElement {
    design::icon(&design::icons::ARROW_SQUARE_OUT)
        .size(px(font_size::MD))
        .color(rgba(theme.neutral_text_low))
}
