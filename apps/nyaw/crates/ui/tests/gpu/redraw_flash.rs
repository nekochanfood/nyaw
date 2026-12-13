//! E2E: 再描画テスト（デバッグ画面の「再描画テスト」）を本番のフレームループ（`ui::run_with`、novr エミュレーター）で
//! 確かめる。左に再描画テストの画面、右に設定画面を並べ、レーザーで切り替えを押して設定画面を指す。
//! - 要素の点滅を入れると、描き直した要素の範囲がピンクで点滅する（エミュレーターの画面に出る）。
//! - テクスチャの点滅を入れると、テクスチャが変わったパネル全体が緑で点滅する。
//! - 両方切ると、点滅が消えて元の絵に戻る。
//!
//! `NYAW_REDRAW_VIDEO=<ファイル>` を付けると、シナリオの間のエミュレーターの画面を RGBA の連番（生データ）で書き出す
//! （`ffmpeg -f rawvideo -pixel_format rgba -video_size 1280x720 -framerate <表示の値> -i <ファイル> out.mp4` で動画にする）。
//! 実際の描画先を使うため、`--ignored` のときのみ実行する。

use crate::common;

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::Emu;
use kernel::vr::novr::Button;
use kernel::vr::{Quat, Vec3};
use kernel::{Kernel, Pose, Vec2, VrBackend};
use testing::RedrawTest;
use ui::PanelSpec;

const SCREEN: (u32, u32) = (1280, 720);
/// 再描画テストの画面（左）と設定画面（右）の中心の位置と、再描画テストの画面の大きさ（px。1000 px = 1 m）。
const SWITCHES: Vec3 = Vec3::new(-0.53, 0.1, -0.8);
const SWITCHES_PX: (u32, u32) = (560, 420);
const SETTINGS: Vec3 = Vec3::new(0.3, 0.0, -0.8);
/// 再描画テストの画面の切り替えの行（パネルの px）。
const ELEMENTS_AT: (f32, f32) = (280.0, 56.0);
const TEXTURES_AT: (f32, f32) = (280.0, 124.0);
/// 設定画面で指していく場所（パネルの px）: サイドバーの行を上から、続けて本体の行を上から。
const ROWS: [(f32, f32); 8] = [
    (130.0, 110.0),
    (130.0, 170.0),
    (130.0, 230.0),
    (130.0, 290.0),
    (130.0, 350.0),
    (620.0, 186.0),
    (620.0, 243.0),
    (620.0, 300.0),
];

pub fn main() -> ExitCode {
    if !common::should_run("redraw_flash") {
        return ExitCode::SUCCESS;
    }
    let (backend, emu) = common::Driven::headless(SCREEN.0, SCREEN.1);
    let mut config = kernel::Config::default();
    // 押すだけで押下になる（タッチの長押しを待たない）。
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, config);
    let size = |(w, h): (u32, u32)| Vec2::new(w as f32 / 1000.0, h as f32 / 1000.0);
    let mut panels = vec![
        PanelSpec::root(Pose::new(SWITCHES, Quat::IDENTITY), |id, _, _| {
            RedrawTest::new(id)
        })
        .sized(size(SWITCHES_PX), SWITCHES_PX)
        .without_nav_bar(),
        PanelSpec::root(Pose::new(SETTINGS, Quat::IDENTITY), |id, _, _| {
            settings::Settings::new(id)
        })
        .sized(settings::SIZE, settings::PX)
        .without_nav_bar(),
    ];
    panels.extend(beam::specs());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&emu, &remote)))
            .is_ok();
        println!("redraw_flash: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: false,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("redraw_flash", &result)
}

/// フレームループで `f` を実行して結果を返す。
fn on_app<R: Send + 'static>(
    remote: &Sender<ui::Remote>,
    f: impl FnOnce(&mut gpui::App) -> R + Send + 'static,
) -> R {
    let (tx, rx) = channel();
    remote
        .send(Box::new(move |cx| {
            let _ = tx.send(f(cx));
        }))
        .expect("frame loop");
    rx.recv_timeout(common::TIMEOUT)
        .expect("frame loop answers")
}

/// 位置 `center`、`px` の大きさ（1000 px = 1 m）のパネルのピクセル `(x, y)` の、画面上の位置。
fn on_panel(emu: &Emu, center: Vec3, px: (u32, u32), (x, y): (f32, f32)) -> Vec2 {
    let world = center
        + Vec3::new(
            (x - px.0 as f32 / 2.0) / 1000.0,
            (px.1 as f32 / 2.0 - y) / 1000.0,
            0.0,
        );
    emu.run(move |e| e.project(world))
        .expect("the panel is in front of the eye")
}

/// 画面の塗りの色の画素数（ピンク = 要素、緑 = テクスチャ）。
#[derive(Debug, Default, Clone, Copy)]
struct Tint {
    pink: usize,
    green: usize,
}

fn tint(rgba: &[u8]) -> Tint {
    let mut t = Tint::default();
    for p in rgba.as_chunks::<4>().0 {
        let [r, g, b] = [p[0] as i32, p[1] as i32, p[2] as i32];
        if r > g + 70 && b > g + 30 {
            t.pink += 1;
        }
        if g > r + 60 && g > b + 40 {
            t.green += 1;
        }
    }
    t
}

/// シナリオの間、エミュレーターの画面を撮り続ける。各コマの塗りの画素数を残し、指定があれば画面を書き出す。
struct Recorder {
    tints: Arc<Mutex<Vec<(Instant, Tint)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    fn start(emu: Emu) -> Self {
        let tints: Arc<Mutex<Vec<(Instant, Tint)>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (out, stopped) = (tints.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let mut file = std::env::var_os("NYAW_REDRAW_VIDEO")
                .map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
            let start = Instant::now();
            let mut frames = 0u32;
            while !stopped.load(Ordering::Relaxed) {
                let t = Instant::now();
                let (_, _, rgba) = emu.run(|e| e.screenshot());
                out.lock().unwrap().push((t, tint(&rgba)));
                if let Some(f) = &mut file {
                    f.write_all(&rgba).unwrap();
                    frames += 1;
                }
                // 約 30 コマ / 秒。
                std::thread::sleep(Duration::from_millis(33).saturating_sub(t.elapsed()));
            }
            if let Some(mut f) = file {
                f.flush().unwrap();
                let fps = frames as f64 / start.elapsed().as_secs_f64();
                println!(
                    "redraw_flash: recorded {frames} frames of {}x{} at {fps:.2} fps",
                    SCREEN.0, SCREEN.1
                );
            }
        });
        Self {
            tints,
            stop,
            thread: Some(thread),
        }
    }

    /// `since` 以降のコマで最も多かった塗りの画素数。
    fn most(&self, since: Instant) -> Tint {
        self.tints
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| *t >= since)
            .fold(Tint::default(), |a, (_, t)| Tint {
                pink: a.pink.max(t.pink),
                green: a.green.max(t.green),
            })
    }

    fn finish(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

fn click(emu: &Emu, at: Vec2) {
    emu.point(Some(at));
    std::thread::sleep(Duration::from_millis(250));
    emu.button(Button::Trigger, true);
    std::thread::sleep(Duration::from_millis(80));
    emu.button(Button::Trigger, false);
    std::thread::sleep(Duration::from_millis(400));
}

/// 設定画面の行を順に指していく（ホバーの色が変わり、描き直す）。
fn hover_settings(emu: &Emu) {
    for at in ROWS {
        emu.point(Some(on_panel(emu, SETTINGS, settings::PX, at)));
        std::thread::sleep(Duration::from_millis(350));
    }
}

fn scenario(emu: &Emu, remote: &Sender<ui::Remote>) {
    // 起動と最初の描画を待つ。
    std::thread::sleep(Duration::from_secs(3));
    let elements = on_panel(emu, SWITCHES, SWITCHES_PX, ELEMENTS_AT);
    let textures = on_panel(emu, SWITCHES, SWITCHES_PX, TEXTURES_AT);
    on_app(remote, |cx| {
        preferences::set(
            preferences::Preference::Language(preferences::Language::JA),
            cx,
        )
    });
    std::thread::sleep(Duration::from_millis(500));
    let recorder = Recorder::start(Emu(emu.0.clone()));
    let flags = || {
        on_app(remote, |cx| {
            let c = cx.default_global::<ui::PanelControl>();
            (c.flash_elements, c.flash_textures)
        })
    };

    // 切っている間は塗らない。
    let t = Instant::now();
    hover_settings(emu);
    let off = recorder.most(t);

    // 要素の点滅だけを入れて、設定画面を指す。
    click(emu, elements);
    assert_eq!(flags(), (true, false), "the elements switch turns it on");
    let t = Instant::now();
    hover_settings(emu);
    let only_elements = recorder.most(t);

    // テクスチャの点滅も入れる。
    click(emu, textures);
    assert_eq!(flags(), (true, true), "the textures switch turns it on");
    let t = Instant::now();
    hover_settings(emu);
    let both = recorder.most(t);

    // 要素の点滅を切り、テクスチャの点滅だけにする。
    click(emu, elements);
    assert_eq!(flags(), (false, true), "the elements switch turns it off");
    // 切り替えた画面の要素の塗りが消えるのを待つ。
    std::thread::sleep(Duration::from_millis(500));
    let t = Instant::now();
    hover_settings(emu);
    let only_textures = recorder.most(t);

    // 両方切ると、点滅が消える。
    click(emu, textures);
    assert_eq!(flags(), (false, false), "both switches turn it off");
    emu.point(None);
    std::thread::sleep(Duration::from_millis(800));
    let t = Instant::now();
    std::thread::sleep(Duration::from_millis(500));
    let after = recorder.most(t);
    recorder.finish();

    println!(
        "redraw_flash: off {off:?} / elements {only_elements:?} / both {both:?} / textures {only_textures:?} / after {after:?}"
    );
    assert!(
        only_elements.pink > off.pink + 2000 && only_elements.green <= off.green + 200,
        "only redrawn elements flash, in pink ({off:?} -> {only_elements:?})"
    );
    assert!(
        both.pink > off.pink + 2000 && both.green > off.green + 20000,
        "both flash ({off:?} -> {both:?})"
    );
    assert!(
        only_textures.green > off.green + 20000 && only_textures.pink <= off.pink + 200,
        "only updated textures flash, in green ({off:?} -> {only_textures:?})"
    );
    assert!(
        after.pink <= off.pink + 200 && after.green <= off.green + 200,
        "the flashes go away when switched off ({off:?} -> {after:?})"
    );
}
