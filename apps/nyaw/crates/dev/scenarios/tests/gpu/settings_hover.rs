//! 設定画面をホバーしているときの描画の重さ（ベンチマーク）。名前をそのまま指定したときだけ実行する:
//! `cargo test -p scenarios --test gpu -- --ignored settings_hover`。
//!
//! 本番の描画ループで、内容の軽いカテゴリー（一般）、重いカテゴリー（外観）、テーマの一覧の設定画面を並べ、それぞれのサイドバーと本体を
//! 行き来して指す区間ごとに、プロファイラーの段階ごとの時間を集計する（集計は `keyboard_hands` と同じ）。ホバーの色の
//! 遷移で1回再描画する重さ（`draw/drawn`）が、指している要素ではなく画面全体の複雑さで決まっていないかを確認する。
use crate::{common, keyboard::wait, keyboard_hands::report, stress::Shared};

use common::SharedMock;
use kernel::vr::{Quat, RawController, Vec3};
use kernel::{Hand, Kernel, Pose, VrBackend};
use profiler::Profiler;
use settings::{Category, Page, Settings};
use std::{
    process::ExitCode,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use ui::PanelSpec;

/// 並べる画面のカテゴリー（左から）、その上に開く詳細画面、パネルの中心の横位置（m）。
const PAGES: [(Category, Option<Page>, f32); 3] = [
    (Category::General, None, -1.1),
    (Category::Appearance, None, 0.),
    (Category::Appearance, Some(Page::Theme), 1.1),
];

pub fn main() -> ExitCode {
    if !common::should_run("settings_hover") {
        return ExitCode::SUCCESS;
    }
    let mock = SharedMock::default();
    let observer = mock.0.clone();
    let mut config = kernel::Config::default();
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    config.overlay.pointer_smoothing = Some(0.);
    let kernel = Kernel::with_backend(Box::new(mock.clone()) as Box<dyn VrBackend>, config);
    let panels = PAGES
        .into_iter()
        .map(|(category, page, x)| {
            PanelSpec::root(
                Pose::new(common::PANEL_POS + Vec3::new(x, 0., 0.), Quat::IDENTITY),
                move |id, _, cx| {
                    // テーマの一覧に、同梱のテーマも並べる。
                    if page == Some(Page::Theme) {
                        plugins::load_bundled(cx);
                    }
                    let mut settings = Settings::new(id);
                    settings.category = category;
                    settings.pages.extend(page);
                    settings
                },
            )
            .sized(settings::SIZE, settings::PX)
            .without_nav_bar()
        })
        .collect();
    let csv = Shared::default();
    let profiler = Profiler::new(Some(Box::new(csv.clone()))).expect("can write to memory");
    let t0 = Instant::now();
    let (remote, rx) = std::sync::mpsc::channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let out = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // 設定画面の大きさのオーバーレイ（左から）。
            let screens = || {
                let m = observer.lock().unwrap();
                let mut s: Vec<_> = m
                    .overlays
                    .iter()
                    .filter(|o| (o.width_m - settings::SIZE.x).abs() < 1e-3)
                    .filter(|o| o.texture.is_some())
                    .map(|o| (o.pose, o.width_m))
                    .collect();
                s.sort_by(|a, b| a.0.position.x.total_cmp(&b.0.position.x));
                s
            };
            wait("settings drawn", || screens().len() == PAGES.len());
            std::thread::sleep(Duration::from_secs(2));
            let screens = screens();
            let (w, h) = (settings::PX.0 as f32, settings::PX.1 as f32);
            // 右手で画面 `screen` の (x, y) ピクセルを指すコントローラー。
            let aim = |screen: usize, (x, y): (f32, f32)| {
                let (pose, width_m) = screens[screen];
                let target = pose.transform_point(Vec3::new(
                    (x / w - 0.5) * width_m,
                    (0.5 - y / h) * h / w * width_m,
                    0.,
                ));
                let position = Vec3::new(0., -0.3, 0.);
                vec![RawController {
                    hand: Hand::Right,
                    profile: common::PROFILE.into(),
                    model: String::new(),
                    aim: Pose::new(
                        position,
                        Quat::from_rotation_arc(Vec3::NEG_Z, (target - position).normalize()),
                    ),
                    inputs: Vec::new(),
                }]
            };
            let set = |controllers: Vec<RawController>| {
                observer.lock().unwrap().frame.controllers = controllers;
            };
            let mut phases = Vec::new();
            let mut phase = |name: &'static str, step: &dyn Fn(u32) -> Vec<RawController>| {
                let start = t0.elapsed();
                let mut frame = 0;
                while t0.elapsed() - start < Duration::from_secs(4) {
                    set(step(frame));
                    frame += 1;
                    std::thread::sleep(Duration::from_millis(11));
                }
                phases.push((name, start, t0.elapsed()));
            };
            // サイドバーの行を縦に、本体の行を縦に行き来する（指す行が次々と変わり、ホバーの色が遷移し続ける）。
            let sidebar = |f: u32| (110., 200. + 140. * (f as f32 * 0.05).sin());
            let body = |f: u32| (620., 400. + 300. * (f as f32 * 0.03).sin());
            phase("idle", &|_| Vec::new());
            phase("gen-still", &|_| aim(0, sidebar(0)));
            phase("gen-side", &|f| aim(0, sidebar(f)));
            phase("gen-body", &|f| aim(0, body(f)));
            phase("app-still", &|_| aim(1, sidebar(0)));
            phase("app-side", &|f| aim(1, sidebar(f)));
            phase("app-body", &|f| aim(1, body(f)));
            phase("theme-still", &|_| aim(2, sidebar(0)));
            phase("theme-side", &|f| aim(2, sidebar(f)));
            phase("theme-body", &|f| aim(2, body(f)));
            set(Vec::new());
            let report = report("settings_hover", &csv, &phases);
            println!("{report}");
            let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
            let path = dir.join("settings_hover.txt");
            if let Err(error) = std::fs::write(&path, &report) {
                eprintln!("failed to write {}: {error}", path.display());
                return false;
            }
            true
        }))
        .unwrap_or(false);
        *out.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    ui::run_with(
        kernel,
        panels,
        Some(profiler),
        ui::Hooks {
            remote: Some(rx),
            hide_profiler: true,
        },
    );
    common::exit_code("settings_hover", &result)
}
