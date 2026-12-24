//! 表示（`settings-display`）: ダッシュボードのスタイルと配置・背景の暗さ・通知アンカー位置・距離 LOD 品質・ミラーリング方式・上限 FPS。
//! いずれも 1〜2 行の設定のため詳細画面には分離せず、見出し付きグループで並べる。

use design::Theme;
use design::components;
use gpui::{Context, Div, SharedString, Window};
use kernel::config::VEIL_OPACITY_RANGE;
use kernel::{
    LodQuality, Setting,
    desktop::{self, MonitorCapture},
};
use preferences::{
    DASHBOARD_DISTANCE_RANGE, DASHBOARD_HEIGHT_RANGE, DashboardStyle, NotificationAnchor,
    Preference,
};
use ui::prefs::{StepRow, percent};

use crate::Settings;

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
    // ダッシュボード: 距離と高さ（頭部基準の相対値）、背景の暗さ。距離と高さは変更するとこの画面自体が移動するため、リリース時に確定する。
    let (distance, _) = StepRow {
        id: "setting-dashboard-distance",
        glyph: &design::icons::PERSPECTIVE,
        label: i18n::t(cx, "settings.dashboard.distance"),
        range: DASHBOARD_DISTANCE_RANGE,
        now: saved.dashboard_distance,
        show: |d| format!("{d:.2} m").into(),
    }
    .on_release(theme, window, cx, Preference::DashboardDistance);
    let (height, _) = StepRow {
        id: "setting-dashboard-height",
        glyph: &design::icons::ARROWS_VERTICAL,
        label: i18n::t(cx, "settings.dashboard.height"),
        range: DASHBOARD_HEIGHT_RANGE,
        now: saved.dashboard_height,
        show: |h| format!("{h:+.2} m").into(),
    }
    .on_release(theme, window, cx, Preference::DashboardHeight);
    // 暗さは変えてもこの画面が動かないので、実際の暗さを見ながら選べるよう、動かしている間も反映する。
    let dim = StepRow {
        id: "setting-dashboard-dim",
        glyph: &design::icons::SUN_DIM,
        label: i18n::t(cx, "settings.dashboard.dim"),
        range: VEIL_OPACITY_RANGE,
        now: now.veil_opacity,
        show: percent,
    }
    .live(theme, Setting::VeilOpacity);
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
        group(
            "settings.category.dashboard",
            vec![style, distance, height, dim],
        ),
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
