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
    groups.extend(plugin_looks(s, theme, window, cx));
    groups.push(s.page_rows(theme, [Page::Watch], cx));
    groups
}

/// プラグインのテーマの選択行（`setting-plugin-theme`）と、プラグインの書体の選択行（`setting-plugin-font`）。どちらも
/// 出すプラグインが無く、標準を使っていれば出さない。
fn plugin_looks(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Option<Div> {
    let themes = (plugins::themes(cx).into_iter())
        .map(|t| (t.name, format!("{} — {}", t.title, t.plugin)))
        .collect();
    let fonts = (plugins::fonts(cx).into_iter())
        .map(|f| (f.name, format!("{} — {}", f.family, f.plugin)))
        .collect();
    let now = preferences::get(cx);
    let rows: Vec<_> = [
        plugin_choice(
            s,
            theme,
            window,
            cx,
            Choice {
                id: "setting-plugin-theme",
                glyph: &design::icons::PALETTE,
                label: "settings.appearance.plugin_theme",
                now: now.plugin_theme,
                items: themes,
                set: Preference::PluginTheme,
            },
        ),
        plugin_choice(
            s,
            theme,
            window,
            cx,
            Choice {
                id: "setting-plugin-font",
                glyph: &design::icons::TEXT_AA,
                label: "settings.appearance.plugin_font",
                now: now.plugin_font,
                items: fonts,
                set: Preference::PluginFont,
            },
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!rows.is_empty()).then(|| components::list(theme, rows))
}

/// プラグインが出すものから選ぶ行（[`plugin_looks`]）の中身。
struct Choice {
    id: &'static str,
    glyph: &'static design::Icon,
    /// 行の名前の文言のキー。
    label: &'static str,
    now: ThemeChoice,
    /// 設定に書く名前と、選択肢に出す名前。
    items: Vec<(String, String)>,
    set: fn(ThemeChoice) -> Preference,
}

/// 標準と、プラグインが出したもの（`items`）から選ぶ行。選択肢は「名前 — プラグインの名前」と出し、同じ名前が並ぶときは
/// 設定に書く名前（どれも違う）を添える。出すものが無く、標準を使っていれば出さない。選んだもののプラグインが無ければ、
/// その名前を選択肢に残す（組み込みのもので描いている）。
fn plugin_choice(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
    choice: Choice,
) -> Option<components::Button> {
    let Choice {
        id,
        glyph,
        label,
        now,
        items,
        set,
    } = choice;
    let mut options = vec![(
        format!("{id}-standard"),
        i18n::t(cx, "settings.appearance.plugin_standard"),
        ThemeChoice::Standard,
    )];
    for (name, title) in items {
        if let Some(c) = ThemeChoice::plugin(&name) {
            options.push((format!("{id}-{name}"), title.into(), c));
        }
    }
    let labels: Vec<SharedString> = options.iter().map(|(_, l, _)| l.clone()).collect();
    for (_, shown, c) in &mut options {
        if let ThemeChoice::Plugin(name) = c
            && labels.iter().filter(|l| *l == shown).count() > 1
        {
            *shown = format!("{shown} ({name})").into();
        }
    }
    if options.len() == 1 && now == ThemeChoice::Standard {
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
        glyph,
        i18n::t(cx, label),
        now,
        options,
        set,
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
    vec![
        ui::prefs::watch_faces(s.watch, set, window, cx),
        components::group(
            &theme,
            i18n::t(cx, "settings.watch.aod"),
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
        i18n::t(cx, "settings.watch.gaze_angle"),
        format!("{now:.0}°"),
        slider.length(ROW_SLIDER_PX),
    )
}
