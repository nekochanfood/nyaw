//! 外観（`settings-appearance`）: テーマプレビュー・テーマ選択・パーソナルカラー（セットアップウィザードと共通の部品）。
//! 時計の文字盤は詳細画面（`settings-watch`）に分離。文字盤の下に、見ていない間の表示（AOD）から点灯する角度を置く。

use design::{Theme, components};
use gpui::{App, Context, Div, SharedString, Window};
use kernel::Setting;
use kernel::overlay::{GAZE_ANGLE_DEG_MAX, GAZE_ANGLE_DEG_MIN, GAZE_ANGLE_DEG_STEP};
use preferences::{Preference, ThemeChoice};

use crate::{Page, ROW_SLIDER_PX, Settings};

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let this = cx.entity();
    let set = move |state, _: &mut Window, cx: &mut App| {
        this.update(cx, |v, cx| {
            v.appearance = state;
            cx.notify();
        })
    };
    let mut groups = vec![ui::prefs::appearance(
        s.panel,
        s.appearance,
        set,
        window,
        cx,
    )];
    groups.extend(plugin_theme(s, theme, window, cx));
    groups.push(s.page_rows(theme, [Page::Watch], cx));
    groups
}

/// プラグインのテーマの選択行（`setting-plugin-theme`）。標準と、読み込めたプラグインのテーマから選ぶ。プラグインのテーマは
/// 「テーマの名前 — プラグインの名前」と出す（組み込みと同じ名前のテーマでも、どこから来たかが分かるように）。プラグインのテーマが
/// 無く、標準を使っていれば出さない。選んだテーマのプラグインが無ければ、その名前を選択肢に残す（組み込みの色で描いている）。
fn plugin_theme(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Option<Div> {
    let now = preferences::get(cx).plugin_theme;
    let mut options = vec![(
        "setting-plugin-theme-standard".to_string(),
        i18n::t(cx, "settings.plugin_theme_standard"),
        ThemeChoice::Standard,
    )];
    for t in plugins::themes(cx) {
        if let Some(choice) = ThemeChoice::plugin(&t.name) {
            options.push((
                format!("setting-plugin-theme-{}", t.name),
                format!("{} — {}", t.title, t.plugin).into(),
                choice,
            ));
        }
    }
    // 同じ名前のテーマが並ぶときは、プラグインの ID を添えて見分けられるようにする。
    let labels: Vec<SharedString> = options.iter().map(|(_, l, _)| l.clone()).collect();
    for (_, label, choice) in &mut options {
        if let ThemeChoice::Plugin(name) = choice
            && labels.iter().filter(|l| *l == label).count() > 1
        {
            let id = name.rsplit_once('/').map_or(*name, |(id, _)| id);
            *label = format!("{label} ({id})").into();
        }
    }
    if options.len() == 1 && now == ThemeChoice::Standard {
        return None;
    }
    if !options.iter().any(|(_, _, c)| *c == now) {
        let label = SharedString::from(now.key());
        options.push((format!("setting-plugin-theme-{}", now.key()), label, now));
    }
    let row = s.select(
        theme,
        window,
        cx,
        "setting-plugin-theme",
        &design::icons::PALETTE,
        i18n::t(cx, "settings.plugin_theme"),
        now,
        options,
        Preference::PluginTheme,
    );
    Some(components::list(theme, vec![row]))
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
    vec![
        ui::prefs::watch_faces(s.watch, set, window, cx),
        components::group(
            &theme,
            i18n::t(cx, "settings.aod"),
            components::list(&theme, vec![angle]),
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
        i18n::t(cx, "settings.gaze_angle"),
        format!("{now:.0}°"),
        slider.length(ROW_SLIDER_PX),
    )
}
