//! 表示（`settings-display`）: ダッシュボードのスタイルと配置・背景の暗さ・通知アンカー位置・距離 LOD 品質・ミラーリング方式・上限 FPS。
//! いずれも 1〜2 行の設定のため詳細画面には分離せず、見出し付きグループで並べる。

use design::Theme;
use design::components;
use gpui::{App, Context, Div, SharedString, Window};
use kernel::{
    LodQuality, Setting,
    desktop::{self, MonitorCapture},
};
use preferences::{DashboardStyle, NotificationAnchor, Preference};

use crate::{ROW_SLIDER_PX, Settings};

/// ミラーリングの FPS の選択肢。
const MIRROR_FRAME_RATES: [(&str, u32); 5] = [
    ("setting-fps-30", 30),
    ("setting-fps-60", 60),
    ("setting-fps-90", 90),
    ("setting-fps-120", 120),
    ("setting-fps-144", 144),
];

pub(crate) fn page(
    s: &Settings,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Div> {
    let now = ui::settings(cx);
    let saved = preferences::get(cx);
    // ダッシュボード: 距離と高さ（頭部基準の相対値）、背景の暗さ。距離と高さは変更するとこの画面自体が移動するため、リリース時に確定する。
    let (distance, height) = (
        i18n::t(cx, "settings.dashboard.distance"),
        i18n::t(cx, "settings.dashboard.height"),
    );
    // スタイル: 正面にバーを出す（イマーシブ）か、手首の周りにボタンを出す（コンパクト）か。
    let style = s.select(
        theme,
        window,
        cx,
        "setting-dashboard-style",
        &design::icons::LAYOUT,
        i18n::t(cx, "settings.dashboard.style"),
        saved.dashboard_style,
        DashboardStyle::ALL
            .map(|style| {
                let (id, key) = match style {
                    DashboardStyle::Immersive => ("setting-style-immersive", "immersive"),
                    DashboardStyle::Compact => ("setting-style-compact", "compact"),
                };
                (
                    id,
                    i18n::t(cx, &format!("settings.dashboard.styles.{key}")),
                    style,
                )
            })
            .to_vec(),
        Preference::DashboardStyle,
    );
    let dashboard = [
        style,
        placement_slider(
            theme,
            window,
            cx,
            (
                "setting-dashboard-distance",
                "setting-dashboard-distance-slider",
            ),
            &design::icons::PERSPECTIVE,
            distance,
            saved.dashboard_distance,
            (
                preferences::DASHBOARD_DISTANCE_MIN,
                preferences::DASHBOARD_DISTANCE_MAX,
            ),
            |d| format!("{d:.2} m"),
            Preference::DashboardDistance,
        ),
        placement_slider(
            theme,
            window,
            cx,
            (
                "setting-dashboard-height",
                "setting-dashboard-height-slider",
            ),
            &design::icons::ARROWS_VERTICAL,
            height,
            saved.dashboard_height,
            (
                preferences::DASHBOARD_HEIGHT_MIN,
                preferences::DASHBOARD_HEIGHT_MAX,
            ),
            |h| format!("{h:+.2} m"),
            Preference::DashboardHeight,
        ),
        dim_slider(theme, cx, now.veil_opacity),
    ];
    // 通知アンカー: HUD 通知の表示位置（上下左右の端および四隅）。
    let anchor = s.select(
        theme,
        window,
        cx,
        "setting-notification-anchor",
        &design::icons::BELL,
        i18n::t(cx, "settings.notifications.position"),
        saved.notification_anchor,
        NotificationAnchor::ALL
            .map(|a| {
                let key = anchor_key(a);
                let id = format!("setting-anchor-{}", key.replace('_', "-"));
                (
                    id,
                    i18n::t(cx, &format!("settings.notifications.anchor.{key}")),
                    a,
                )
            })
            .to_vec(),
        Preference::NotificationAnchor,
    );
    // グラフィックス: 距離 LOD の品質設定。
    let lod = s.select(
        theme,
        window,
        cx,
        "setting-lod-quality",
        &design::icons::IMAGE,
        i18n::t(cx, "settings.graphics.lod_quality"),
        now.lod_quality,
        [
            (
                "setting-lod-off",
                "settings.graphics.lod.off",
                LodQuality::Off,
            ),
            (
                "setting-lod-low",
                "settings.graphics.lod.low",
                LodQuality::Low,
            ),
            (
                "setting-lod-mid",
                "settings.graphics.lod.mid",
                LodQuality::Mid,
            ),
            (
                "setting-lod-high",
                "settings.graphics.lod.high",
                LodQuality::High,
            ),
        ]
        .map(|(id, key, q)| (id, i18n::t(cx, key), q))
        .to_vec(),
        Setting::LodQuality,
    );
    // ミラーリング: キャプチャ上限 FPS。
    let mirror = s.select(
        theme,
        window,
        cx,
        "setting-mirror-fps",
        &design::icons::GAUGE,
        i18n::t(cx, "settings.mirroring.frame_rate"),
        now.mirror_frame_rate,
        MIRROR_FRAME_RATES
            .map(|(id, n)| (id, SharedString::from(format!("{n} FPS")), n))
            .to_vec(),
        Setting::MirrorFrameRate,
    );
    let mut mirroring = vec![mirror];
    if desktop::capabilities().monitor_capture {
        mirroring.push(s.select(
            theme,
            window,
            cx,
            "setting-monitor-capture",
            &design::icons::MONITOR,
            i18n::t(cx, "settings.mirroring.monitor_capture"),
            now.monitor_capture,
            vec![
                ("setting-monitor-wgc", "WGC".into(), MonitorCapture::Wgc),
                ("setting-monitor-dxgi", "DXGI".into(), MonitorCapture::Dxgi),
            ],
            Setting::MonitorCapture,
        ));
    }
    let group = |key: &str, rows: Vec<components::Button>| {
        components::group(theme, i18n::t(cx, key), components::list(theme, rows))
    };
    vec![
        group("settings.category.dashboard", dashboard.into()),
        group("settings.category.notifications", vec![anchor]),
        group("settings.category.graphics", vec![lod]),
        group("settings.category.mirroring", mirroring),
    ]
}

/// 通知アンカーの設定値文字列（`top_left` 等）。i18n の `settings.notifications.anchor.*` キーとしても使用する。
fn anchor_key(a: NotificationAnchor) -> String {
    kernel::config::value(a)
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// 背景の暗さのスライダー行。距離や高さと違い、変更してもこの画面は移動しない。そのためドラッグ中も刻みの境界を
/// 越えるたびに確定し、実際の暗さを見ながら値を選べるようにする（キー押下音の音量と同じ方式）。
fn dim_slider(theme: &Theme, cx: &mut App, now: f32) -> components::Button {
    let step = kernel::SCALE_STEP;
    let slider = components::slider(
        theme,
        "setting-dashboard-dim-slider",
        now,
        move |at, _, cx| {
            let to = (at / step).round() * step;
            if (to - now).abs() > step / 2.0 {
                ui::set(Setting::VeilOpacity(to), cx)
            }
        },
    );
    components::slider_item(
        theme,
        "setting-dashboard-dim",
        &design::icons::SUN_DIM,
        i18n::t(cx, "settings.dashboard.dim"),
        format!("{:.0}%", now * 100.0),
        slider.length(ROW_SLIDER_PX),
    )
}

/// 配置用距離（m）スライダー行（`ids` は行とスライダーの ID）。ドラッグ中はプレビュー値のみ表示し、
/// リリース時に `set` で確定する（`ui::prefs` の UI スケールと同一方式）。`min..=max` を `preferences::DASHBOARD_STEP` にスナップさせる。
#[allow(clippy::too_many_arguments)]
fn placement_slider(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    (id, slider_id): (&'static str, &'static str),
    glyph: &'static design::Icon,
    label: SharedString,
    now: f32,
    (min, max): (f32, f32),
    show: fn(f32) -> String,
    set: fn(f32) -> Preference,
) -> components::Button {
    let step = preferences::DASHBOARD_STEP;
    // ドラッグ中の仮値とリリース済みフラグ。リリース後は設定が反映されるまで仮値を維持する。
    let key = SharedString::from(format!("{id}-draft"));
    let draft = window.use_keyed_state(key, cx, |_, _| None::<(f32, bool)>);
    let pending = (*draft.read(cx)).filter(|&(to, done)| !(done && (to - now).abs() < step / 2.0));
    if pending.is_none() && draft.read(cx).is_some() {
        draft.update(cx, |d, _| *d = None);
    }
    let value = pending.map_or(now, |(to, _)| to);
    let (moving, done) = (draft.clone(), draft);
    let slider = components::slider(
        theme,
        slider_id,
        (value - min) / (max - min),
        move |at, _, cx| {
            let to = kernel::config::snap(min + at * (max - min), min, max, step, now);
            moving.update(cx, |d, cx| {
                if *d != Some((to, false)) {
                    *d = Some((to, false));
                    cx.notify();
                }
            })
        },
    )
    .on_release(move |_, cx| {
        let to = done.update(cx, |d, cx| {
            cx.notify();
            d.as_mut().map(|(to, released)| {
                *released = true;
                *to
            })
        });
        if let Some(to) = to {
            preferences::set(set(to), cx)
        }
    })
    .length(ROW_SLIDER_PX);
    components::slider_item(theme, id, glyph, label, show(value), slider)
}
