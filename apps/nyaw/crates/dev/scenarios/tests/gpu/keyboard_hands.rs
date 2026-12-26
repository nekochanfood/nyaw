//! 両手でキーボードを指しているときの描画の重さ（ベンチマーク）。名前をそのまま指定したときだけ実行する:
//! `cargo test -p scenarios --test gpu -- --ignored keyboard_hands`。
//!
//! 本番の描画ループでキーボードを開き、片手・両手（止めたまま／キーの中で小さく揺らす／キーの段を行き来する）でキーを
//! 指す区間ごとに、
//! プロファイラーの段階ごとの時間とフレーム落ちを集計する（集計は `stress` と同じ）。GPUI のマウスはウィンドウに1つなので、
//! 両手で指すと手ごとにマウスが飛ぶ。そのたびにキーボード全体を再描画していないかを確認する。
use crate::{
    common,
    keyboard::{on_app, wait},
    keyboard_shots::keys_drawn,
    stress::{Shared, rows, stat},
};

use common::SharedMock;
use kernel::vr::{Quat, RawController, Vec3};
use kernel::{Hand, Kernel, Pose, VrBackend};
use profiler::Profiler;
use std::{
    fmt::Write as _,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use ui::{PanelControl, PanelSpec};

/// キーボードの画像の大きさ（既定のテンキーレス）と、指すキー（「a」と「l」）の中心。
const SIZE: (f32, f32) = (1264., 464.);
const KEYS: [(f32, f32); 2] = [(184., 264.), (696., 264.)];

pub fn main() -> ExitCode {
    if !common::should_run("keyboard_hands") {
        return ExitCode::SUCCESS;
    }
    let mock = SharedMock::default();
    let observer = mock.0.clone();
    let mut config = kernel::Config::default();
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    config.overlay.pointer_smoothing = Some(0.);
    let kernel = Kernel::with_backend(Box::new(mock.clone()) as Box<dyn VrBackend>, config);
    let panels = vec![
        PanelSpec::root(
            Pose::new(common::PANEL_POS, Default::default()),
            |id, _, _| testing::Testing::new(id),
        )
        .sized(testing::TESTING_SIZE, testing::TESTING_PX)
        .without_nav_bar(),
    ];
    let csv = Shared::default();
    let profiler = Profiler::new(Some(Box::new(csv.clone()))).expect("can write to memory");
    let t0 = Instant::now();
    let (remote, rx) = std::sync::mpsc::channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let out = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::thread::sleep(Duration::from_secs(1));
            on_app(&remote, |cx| {
                cx.default_global::<PanelControl>()
                    .spawns
                    .push(testing::KeyboardTest::spec(0).without_nav_bar());
            });
            wait("keyboard panel", || {
                observer.lock().unwrap().overlays.len() > 1
            });
            on_app(&remote, |cx| {
                ui::keyboard::show_keyboard(1, ui::keyboard::KeyboardMode::Persistent, cx)
            });
            wait("keyboard keys drawn", || {
                observer
                    .lock()
                    .unwrap()
                    .overlays
                    .get(2)
                    .and_then(|p| p.texture.as_ref())
                    .is_some_and(keys_drawn)
            });
            std::thread::sleep(Duration::from_secs(1));
            let (pose, width_m) = {
                let m = observer.lock().unwrap();
                (m.overlays[2].pose, m.overlays[2].width_m)
            };
            let origins = [Vec3::new(-0.2, -0.3, 0.), Vec3::new(0.2, -0.3, 0.)];
            // 手（0: 左・1: 右）が、キーの中心から (dx, dy) ピクセルずれた位置を指すコントローラー。
            let aim = |hand: usize, (dx, dy): (f32, f32)| {
                let (x, y) = KEYS[hand];
                let target = pose.transform_point(Vec3::new(
                    ((x + dx) / SIZE.0 - 0.5) * width_m,
                    (0.5 - (y + dy) / SIZE.1) * SIZE.1 / SIZE.0 * width_m,
                    0.,
                ));
                let position = origins[hand];
                RawController {
                    hand: [Hand::Left, Hand::Right][hand],
                    profile: common::PROFILE.into(),
                    model: String::new(),
                    aim: Pose::new(
                        position,
                        Quat::from_rotation_arc(Vec3::NEG_Z, (target - position).normalize()),
                    ),
                    inputs: Vec::new(),
                }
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
            // 手ブレの代わりに、キーの中で数ピクセルずつ揺らす。
            let shake = |frame: u32, hand: usize| {
                let t = (frame + hand as u32 * 7) as f32 * 0.37;
                (6. * t.sin(), 4. * (1.3 * t).cos())
            };
            phase("idle", &|_| Vec::new());
            phase("one-still", &|_| vec![aim(1, (0., 0.))]);
            phase("one-shake", &|f| vec![aim(1, shake(f, 1))]);
            phase("two-still", &|_| vec![aim(0, (0., 0.)), aim(1, (0., 0.))]);
            phase("two-shake", &|f| {
                vec![aim(0, shake(f, 0)), aim(1, shake(f, 1))]
            });
            // キーの段を横に行き来し、指すキーが次々と変わる（再描画が必要）。
            phase("two-sweep", &|f| {
                let t = f as f32 * 0.05;
                vec![
                    aim(0, (160. * t.sin(), 0.)),
                    aim(1, (160. * (t + 1.).sin(), 0.)),
                ]
            });
            set(Vec::new());
            let report = report("keyboard_hands", &csv, &phases);
            println!("{report}");
            let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
            let _ = std::fs::write(dir.join("keyboard_hands.txt"), &report);
        }))
        .is_ok();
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
    common::exit_code("keyboard_hands", &result)
}

/// 区間ごとのフレーム時間と段階ごとの時間（平均 / p95）。`drawn` は区間のうち再描画したフレームの数。
pub(crate) fn report(title: &str, csv: &Shared, phases: &[(&str, Duration, Duration)]) -> String {
    let rows = rows(csv);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{title} (times in ms, mean / p95)\n{:<10} {:>6} {:>6} {:>6} {:>13} {:>13} {:>13} {:>13} {:>13} {:>13} {:>13} {:>6} {:>13}",
        "phase",
        "frames",
        "fps",
        "drop%",
        "frame",
        "wait",
        "input",
        "ui:draw",
        "ui:render",
        "upload",
        "overlay",
        "drawn",
        "draw/drawn"
    );
    for (name, start, end) in phases {
        let (a, b) = (start.as_secs_f64() * 1e3, end.as_secs_f64() * 1e3);
        let r: Vec<_> = rows.iter().filter(|r| r.t >= a && r.t < b).collect();
        let col = |f: fn(&crate::stress::Row) -> f64| stat(r.iter().map(|x| f(x)).collect());
        let pair = |(avg, p95, _): (f64, f64, f64)| format!("{avg:6.2}/{p95:6.2}");
        let frame = col(|r| r.interval);
        let n = r.len().max(1) as f64;
        let drop = r.iter().filter(|r| r.dropped).count() as f64 / n * 100.0;
        // 再描画したフレームだけの組み立ての時間（1回の再描画の重さ）。
        let drawn: Vec<f64> = r.iter().map(|x| x.draw).filter(|&d| d > 0.0).collect();
        let fps = if frame.0 > 0.0 { 1000.0 / frame.0 } else { 0.0 };
        let _ = writeln!(
            out,
            "{:<10} {:>6} {:>6.1} {:>6.1} {:>13} {:>13} {:>13} {:>13} {:>13} {:>13} {:>13} {:>6} {:>13}",
            name,
            r.len(),
            fps,
            drop,
            pair(frame),
            pair(col(|r| r.wait)),
            pair(col(|r| r.input)),
            pair(col(|r| r.draw)),
            pair(col(|r| r.render)),
            pair(col(|r| r.upload)),
            pair(col(|r| r.overlay)),
            drawn.len(),
            pair(stat(drawn)),
        );
    }
    out
}
