//! UI を経由する操作シナリオ群。ファイルごとに個別バイナリを生成するとリンクコストが本数分発生するため、1 バイナリにモジュールとしてまとめている。
//! 単一ファイルのみ実行: `cargo test -p testkit --test scenarios -- dialog::`
//!
//! 実時間に依存する判定（長押し・効果音の終了待ち）を含むテスト（`tests/audio.rs`・`tests/pointer_mode.rs`）はここに含めない。
//! 同一バイナリに含めると全コアで並列実行されて CPU 競合が発生し、タイムアウトで判定が不安定になる。

mod aod;
mod attach;
mod compact;
mod corner_resize;
mod dashboard;
mod dashboard_menu;
mod desktop_stream;
mod dialog;
mod embedded_apps;
mod emoji;
mod guide;
mod hold_in_hand;
mod keyboard;
mod layers;
mod lying;
mod multi_panel;
mod nav_bar;
mod nav_title_menu;
mod navigation;
mod novr_emulator;
mod panel_texture;
mod pin_block;
mod plugin_bar;
mod plugin_theme;
mod plugins;
mod pointer_settings;
mod prefs;
mod setup;
mod setup_lockdown;
mod skeleton;
mod test_panels;
mod testing;
mod testing_transparent;
mod tooltip;
mod tutorial;
mod update;
mod vr_controls;
mod wizard;

/// 文字盤を選ぶ画面のシナリオで、組み込みのデザインの後ろに並べるプラグインの文字盤。
fn plugin_faces() -> [preferences::WristChoice; 2] {
    ["com.example.faces/a", "com.example.faces/b"]
        .map(|name| preferences::WristChoice::plugin(name).unwrap())
}

/// [`plugin_faces`] を選べるようにする（プラグインは読み込まず、一覧とプレビューだけを差し込む）。
fn install_plugin_faces(cx: &mut gpui::App) -> [preferences::WristChoice; 2] {
    use gpui::Styled;
    cx.set_global(ui::prefs::FacePreview {
        draw: |_, d, _| gpui::div().size(gpui::px(d)),
        plugins: |_| plugin_faces().map(|c| (c, c.key().into())).to_vec(),
    });
    plugin_faces()
}
