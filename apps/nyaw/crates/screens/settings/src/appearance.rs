//! 外観（`settings-appearance`）: テーマプレビュー、テーマの一覧への行、パーソナルカラー、プラグインの書体。
//! テーマの一覧（`settings-theme`）と時計の文字盤（`settings-watch`）は詳細画面に分離。文字盤の下に、見ていない間の
//! 表示（AOD）から点灯する角度を置く。

use design::{Theme, components, spacing};
use gpui::{App, Context, Div, SharedString, Window, div, prelude::*, px};
use kernel::Setting;
use kernel::overlay::{GAZE_ANGLE_DEG_MAX, GAZE_ANGLE_DEG_MIN, GAZE_ANGLE_DEG_STEP};
use preferences::{FontChoice, Preference, ThemeChoice};
use ui::prefs::ThemeItem;

use crate::{Page, ROW_SLIDER_PX, Settings};

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let chosen = preferences::get(cx).theme;
    let mut items = (ui::prefs::built_in_themes(cx).into_iter())
        .chain(plugin_themes(cx).into_iter().map(|(_, item)| item));
    let name = items.find(|t| t.choice == chosen).map(|t| t.name);
    let (id, glyph, key) = Page::Theme.row();
    let row = components::list_item_with_value(
        theme,
        id,
        glyph,
        i18n::t(cx, key),
        // 選んだテーマのプラグインが動いていなければ、名前が分からないので、設定の値を出す。
        name.unwrap_or_else(|| chosen.key().into()),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.push(Page::Theme);
        cx.notify();
    }));
    let preview = div()
        .flex()
        .justify_center()
        .child(components::theme_preview(theme));
    let style = i18n::t(cx, "settings.appearance.style");
    let mut groups = vec![
        preview,
        components::group(theme, style, components::list(theme, [row])),
    ];
    groups.extend(ui::prefs::personal_colors(s.panel, cx));
    groups.extend(plugin_font(s, theme, window, cx).map(|row| components::list(theme, [row])));
    groups.push(s.page_rows(theme, [Page::Watch], cx));
    groups
}

/// 選べるプラグインのテーマと、一覧に並べる形。
fn plugin_themes(cx: &App) -> Vec<(plugins::ThemeInfo, ThemeItem)> {
    (plugins::themes(cx).into_iter())
        .filter_map(|t| {
            let item = ThemeItem {
                choice: ThemeChoice::plugin(&t.name)?,
                name: t.title.clone().into(),
                scheme: t.scheme,
            };
            Some((t, item))
        })
        .collect()
}

/// `items` を `key` ごとに分ける（初めて出た順。中の並びは変えない）。
fn grouped<T, K: PartialEq>(items: Vec<T>, key: impl Fn(&T) -> K) -> Vec<(K, Vec<T>)> {
    let mut groups: Vec<(K, Vec<T>)> = Vec::new();
    for item in items {
        let k = key(&item);
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, list)) => list.push(item),
            None => groups.push((k, vec![item])),
        }
    }
    groups
}

/// テーマの一覧。組み込みのテーマの後に、プラグインごとの区分を並べる。プラグインの中では、テーマの種類（`group`）ごとに
/// 小見出しを付ける。どの区分も見出しを押すと折りたためる（`theme-section-<プラグインの ID>`、
/// `theme-section-<プラグインの ID>/<種類>`）。
///
/// 見出しとタイルの並びは、区分ごとの箱に入れず 1 つの列に平らに並べる。箱を入れ子にすると、レイアウトの計算が段ごとに
/// 中のタイルを測り直し、数十個のテーマでは 1 フレームに収まらなくなる。
pub(crate) fn themes(s: &Settings, theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let built_in = ui::prefs::themes(ui::prefs::built_in_themes(cx), cx);
    let title = i18n::t(cx, "settings.appearance.default");
    let (header, open) = section_header(s, theme, "default".into(), title, true, cx);
    let mut rows = vec![div().child(header)];
    rows.extend(open.then_some(built_in));
    for (key, list) in grouped(plugin_themes(cx), |(t, _)| t.key.clone()) {
        let title = list[0].0.plugin.clone();
        let (header, open) = section_header(s, theme, key.clone(), title.into(), true, cx);
        // 区分の間は、区分の中の間隔より広く空ける。
        rows.push(div().mt(px(spacing::XL - spacing::SM)).child(header));
        if !open {
            continue;
        }
        for (group, list) in grouped(list, |(t, _)| t.group.clone()) {
            if let Some(name) = group {
                let id = format!("{key}/{name}");
                let (header, open) = section_header(s, theme, id, name.into(), false, cx);
                rows.push(div().child(header));
                if !open {
                    continue;
                }
            }
            rows.push(ui::prefs::themes(
                list.into_iter().map(|(_, item)| item),
                cx,
            ));
        }
    }
    vec![
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .children(rows),
    ]
}

/// 区分（[`themes`]）の見出しと、その区分を開いているか。押すと折りたたむか開く。
fn section_header(
    s: &Settings,
    theme: &Theme,
    id: String,
    title: SharedString,
    large: bool,
    cx: &mut Context<Settings>,
) -> (components::Button, bool) {
    let open = !s.closed_themes.contains(&id);
    let header = components::disclosure(theme, format!("theme-section-{id}"), title, open, large)
        .on_click(cx.listener(move |this, _, _, cx| {
            // 閉じていれば開き、開いていれば閉じる。
            if !this.closed_themes.remove(&id) {
                this.closed_themes.insert(id.clone());
            }
            cx.notify();
        }));
    (header, open)
}

/// 本文の書体の選択行（`setting-plugin-font`）: 標準と、プラグインの書体から選ぶ。選択肢は「名前 — プラグインの名前」と
/// 出し、同じ名前が並ぶときは設定に書く名前（どれも違う）を添える。出すものが無く、標準を使っていれば出さない。選んだものの
/// プラグインが無ければ、その名前を選択肢に残す（組み込みのもので描いている）。
fn plugin_font(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Option<components::Button> {
    let id = "setting-plugin-font";
    let now = preferences::get(cx).plugin_font;
    let mut options = vec![(
        format!("{id}-standard"),
        i18n::t(cx, "settings.appearance.plugin_standard"),
        FontChoice::Standard,
    )];
    for f in plugins::fonts(cx) {
        if let Some(c) = FontChoice::plugin(&f.name) {
            let title = format!("{} — {}", f.family, f.plugin);
            options.push((format!("{id}-{}", f.name), title.into(), c));
        }
    }
    let labels: Vec<SharedString> = options.iter().map(|(_, l, _)| l.clone()).collect();
    for (_, shown, c) in &mut options {
        if let FontChoice::Plugin(name) = c
            && labels.iter().filter(|l| *l == shown).count() > 1
        {
            *shown = format!("{shown} ({name})").into();
        }
    }
    if options.len() == 1 && now == FontChoice::Standard {
        return None;
    }
    if !options.iter().any(|(_, _, c)| *c == now) {
        let shown = SharedString::from(now.key());
        options.push((format!("{id}-{}", now.key()), shown, now));
    }
    Some(s.select(
        theme,
        window,
        cx,
        id,
        &design::icons::TEXT_AA,
        i18n::t(cx, "settings.appearance.plugin_font"),
        now,
        options,
        Preference::PluginFont,
    ))
}

/// 時計の文字盤選択。選択肢は `kernel` のテーブルから生成される（文字盤追加時もここの変更は不要）。
pub(crate) fn watch(s: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Div> {
    let this = cx.entity();
    let set = move |state, _: &mut Window, cx: &mut App| {
        this.update(cx, |v, cx| {
            v.watch = state;
            cx.notify();
        })
    };
    let theme = Theme::current(cx);
    let now = ui::settings(cx).gaze_angle_deg;
    let angle = gaze_angle_slider(&theme, cx, now);
    let hours = s.select(
        &theme,
        window,
        cx,
        "setting-hour-format",
        &design::icons::CLOCK,
        i18n::t(cx, "settings.watch.hour_format"),
        preferences::get(cx).wrist_hour12,
        vec![
            (
                "setting-hour-format-12",
                i18n::t(cx, "settings.watch.hour_12"),
                true,
            ),
            (
                "setting-hour-format-24",
                i18n::t(cx, "settings.watch.hour_24"),
                false,
            ),
        ],
        Preference::WristHour12,
    );
    vec![
        ui::prefs::watch_faces(s.watch, set, window, cx),
        components::group(
            &theme,
            i18n::t(cx, "settings.watch.display"),
            components::list(&theme, vec![angle, hours]),
        ),
    ]
}

/// 点灯する角度のスライダー行。頭の正面から時計までの角度がこれより小さいと、時計は AOD から通常の表示に戻る。
/// 変えても画面は動かないので、背景の暗さと同じく、ドラッグ中も刻みの境界を越えるたびに確定する。
fn gaze_angle_slider(theme: &Theme, cx: &mut App, now: f32) -> components::Button {
    let (min, span) = (GAZE_ANGLE_DEG_MIN, GAZE_ANGLE_DEG_MAX - GAZE_ANGLE_DEG_MIN);
    let slider = components::slider(
        theme,
        "setting-gaze-angle-slider",
        (now - min) / span,
        move |at, _, cx| {
            let to = min + (at * span / GAZE_ANGLE_DEG_STEP).round() * GAZE_ANGLE_DEG_STEP;
            if (to - now).abs() > GAZE_ANGLE_DEG_STEP / 2.0 {
                ui::set(Setting::GazeAngle(to), cx)
            }
        },
    );
    components::slider_item(
        theme,
        "setting-gaze-angle",
        &design::icons::EYE,
        i18n::t(cx, "settings.watch.gaze_angle"),
        format!("{now:.0}°"),
        slider.length(ROW_SLIDER_PX),
    )
}
