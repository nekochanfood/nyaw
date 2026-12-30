//! 実プラットフォーム + GPU で動作するテスト。GUI はメインスレッドで実行し、GPUI のアプリは1プロセスで1回しか起動できないため、
//! 各ケースは独自の `main` を持つ。ファイルごとに別バイナリにするとリンクが本数分必要になるため1本にまとめ、
//! このバイナリが自分自身をケースごとに子プロセスとして起動する（`NYAW_GPU_CASE` でケースを指定する）。
//!
//! 1ケースだけ流す: `cargo test -p scenarios --test gpu -- --ignored stress`（名前の一部で絞る）

mod a11y;
mod anim_cost;
mod common;
mod dashboard_fade;
mod dashboard_plugin;
mod dashboard_real;
mod dock_magnet;
mod draw_budget;
mod emoji;
mod font_weights;
mod gpu_capture;
mod group_opacity;
mod guide;
mod intro_logo;
mod keyboard;
mod keyboard_hands;
mod keyboard_shots;
mod look;
mod look_aod;
mod look_compose;
mod look_compose_motion;
mod look_keyboards;
mod look_nav_title;
mod look_preedit;
mod look_settings_search;
mod look_toast;
mod look_wrist;
mod moving_layer;
mod nav_swipe;
mod novr_cursor;
mod novr_keys;
mod panel_lod;
mod redraw_idle;
mod rotation;
mod round_clip;
mod settings_hover;
mod setup_intro;
mod shared_frames;
mod shared_steamvr;
mod stress;
mod stroke_caps;
mod superellipse;
mod test_panels;
mod tutorial;

use std::{
    io::Write as _,
    process::{Command, ExitCode, Termination},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

const CASE: &str = "NYAW_GPU_CASE";

/// ケースの main（`()` または `ExitCode` を返す）を終了コードに変換する。
fn report<T: Termination>(main: fn() -> T) -> ExitCode {
    main().report()
}

type Case = (&'static str, fn() -> ExitCode);

/// 名前をそのまま指定したときだけ実行するケース（レビュー用の記録など、検証ではないもの）。`keyboard` のような
/// 部分一致の絞り込みや、絞り込みなしでは選ばない
const EXACT: &[&str] = &[
    "look_compose_motion",
    "keyboard_hands",
    "keyboard_shots",
    "settings_hover",
    "redraw_idle",
    // SteamVR を起動する
    "shared_steamvr",
    "look_material",
];

const CASES: &[Case] = &[
    ("a11y", || report(a11y::main)),
    ("anim_cost", || report(anim_cost::main)),
    ("dashboard_fade", || report(dashboard_fade::main)),
    ("dashboard_plugin", || report(dashboard_plugin::main)),
    ("dashboard_real", || report(dashboard_real::main)),
    ("dock_magnet", || report(dock_magnet::main)),
    ("draw_budget", || report(draw_budget::main)),
    ("emoji", || report(emoji::main)),
    ("font_weights", || report(font_weights::main)),
    ("gpu_capture", || report(gpu_capture::main)),
    ("group_opacity", || report(group_opacity::main)),
    ("guide", || report(guide::main)),
    ("intro_logo", || report(intro_logo::main)),
    ("keyboard", || report(keyboard::main)),
    ("keyboard_hands", || report(keyboard_hands::main)),
    ("keyboard_shots", || report(keyboard_shots::main)),
    ("look_material", || report(look::material)),
    ("look", || report(look::main)),
    ("look_aod", || report(look_aod::main)),
    ("look_compose", || report(look_compose::main)),
    ("look_compose_motion", || report(look_compose_motion::main)),
    ("look_keyboards", || report(look_keyboards::main)),
    ("look_preedit", || report(look_preedit::main)),
    ("look_nav_title", || report(look_nav_title::main)),
    ("look_settings_search", || {
        report(look_settings_search::main)
    }),
    ("look_toast", || report(look_toast::main)),
    ("look_wrist", || report(look_wrist::main)),
    ("moving_layer", || report(moving_layer::main)),
    ("nav_swipe", || report(nav_swipe::main)),
    ("novr_cursor", || report(novr_cursor::main)),
    ("novr_keys", || report(novr_keys::main)),
    ("panel_lod", || report(panel_lod::main)),
    ("redraw_idle", || report(redraw_idle::main)),
    ("rotation", || report(rotation::main)),
    ("round_clip", || report(round_clip::main)),
    ("settings_hover", || report(settings_hover::main)),
    ("setup_intro", || report(setup_intro::main)),
    ("shared_frames", || report(shared_frames::main)),
    ("shared_steamvr", || report(shared_steamvr::main)),
    ("stress", || report(stress::main)),
    ("stroke_caps", || report(stroke_caps::main)),
    ("superellipse", || report(superellipse::main)),
    ("test_panels", || report(test_panels::main)),
    ("tutorial", || report(tutorial::main)),
];

/// 描画した画像を調べるだけのケース。他のケースと同時に実行できる。ここにないケースは、決まった時間を待って
/// 結果を確認するなど、負荷で失敗し得るため、1つずつ実行する。
const PARALLEL: &[&str] = &[
    "a11y",
    "emoji",
    "font_weights",
    "gpu_capture",
    "look",
    "look_aod",
    "look_keyboards",
    "look_preedit",
    "moving_layer",
    "rotation",
    "round_clip",
    "stroke_caps",
    "superellipse",
];

fn main() -> ExitCode {
    if let Ok(name) = std::env::var(CASE) {
        let (_, run) = CASES
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("unknown case {name}"));
        return run();
    }

    // ponytail: `-` で始まらない引数はすべて名前の絞り込みとみなす。`--test-threads 1` のように値を分けて渡すと値も絞り込みになるので `=` で渡す
    let filters: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .collect();
    let exe = std::env::current_exe().expect("cannot find the test binary");
    let cases: Vec<&str> = CASES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| {
            if EXACT.contains(name) {
                filters.iter().any(|f| f == name)
            } else {
                filters.is_empty() || filters.iter().any(|f| name.contains(f.as_str()))
            }
        })
        .collect();
    // [`PARALLEL`] のケースを同時に実行する数。既定は1（直列で、出力はそのまま流す）。2以上では、出力をケースごとにまとめて終了時に出す
    let jobs = std::env::var("NYAW_GPU_JOBS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
        .max(1);
    let failed = Mutex::new(Vec::new());
    let run = |cases: &[&str], jobs: usize| {
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..jobs {
                scope.spawn(|| {
                    while let Some(name) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let mut command = Command::new(&exe);
                        command.args(std::env::args_os().skip(1)).env(CASE, name);
                        let start = Instant::now();
                        let (status, output) = if jobs == 1 {
                            (command.status().expect("cannot start the test case"), None)
                        } else {
                            let output = command.output().expect("cannot start the test case");
                            (output.status, Some(output))
                        };
                        // 出力が他のケースと混ざらないように、標準出力のロックを取ったまま書き出す
                        let mut stdout = std::io::stdout().lock();
                        if let Some(output) = output {
                            let _ = stdout.write_all(&output.stdout);
                            let _ = stdout.write_all(&output.stderr);
                        }
                        let seconds = start.elapsed().as_secs_f32();
                        let _ = writeln!(stdout, "gpu: {name} {status} in {seconds:.1}s");
                        if !status.success() {
                            failed.lock().expect("not poisoned").push(name.to_string());
                        }
                    }
                });
            }
        });
    };
    let (parallel, serial): (Vec<&str>, Vec<&str>) =
        cases.into_iter().partition(|name| PARALLEL.contains(name));
    run(&parallel, jobs);
    run(&serial, 1);
    let failed = failed.into_inner().expect("not poisoned");
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        println!("gpu: FAILED {failed:?}");
        ExitCode::FAILURE
    }
}
