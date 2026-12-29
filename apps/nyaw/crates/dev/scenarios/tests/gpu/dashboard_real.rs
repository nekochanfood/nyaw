//! E2E: 本番のフレームループ（`ui::run_with`）で実物のダッシュボードを描画し、次をキャプチャーして確認する。
//! - 隠すフェードアウトの間も、選択中（クイック設定）のボタンが選択色のままか。
//! - 開き直しのスライドインの途中で、前景（文字・アイコン）が背景の下に透けていないか。
//!
//! 画像を `target/tmp/dashboard-real-*.bmp` に書き出す。`--ignored` のときのみ実行する。

use crate::common;

use gpui::AppContext as _;

use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::Driven;
use dashboard::{Dashboard, Page};
use kernel::PanelId;
use kernel::{Kernel, VrBackend};
use preferences::{Language, Preference};

const SCREEN: (u32, u32) = (1280, 720);
/// 開き直し後に撮るフレーム数（25ms 間隔）。
const FRAMES: usize = 40;
/// 透けているかを判定するフレームの、前景のピクセル数の下限。
///
/// 滑り込みの途中では、文字の一部だけが見える。正しく描画していても、1フレームに25個以下のピクセルが
/// 透けた色として数えられる（CI の23回の実測）。前景のピクセルが少ないと、この誤差で判定が逆転する。
const MIN_FOREGROUND: usize = 100;

pub fn main() -> ExitCode {
    if !common::should_run("dashboard_real") {
        return ExitCode::SUCCESS;
    }
    let (backend, emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let _ = &emu;
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, Default::default());
    let summon: dashboard::Summon = |from, opened| {
        ui::PanelSpec::spawn(from, |id, _, cx| {
            opened(id, cx);
            testing::Testing::new(id)
        })
    };
    let opened_id: Arc<Mutex<Option<PanelId>>> = Arc::new(Mutex::new(None));
    let slot = opened_id.clone();
    let mut panels = vec![dashboard::spec(
        move |id, _| *slot.lock().unwrap() = Some(id),
        summon,
        summon,
        false,
    )];
    panels.extend(beam::specs());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scenario(&remote, &opened_id)
        }))
        .is_ok();
        println!("dashboard_real: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: false,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("dashboard_real", &result)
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

/// ダッシュボードのウィンドウ（見つからなければ `None`）。
fn find_bar(cx: &mut gpui::App) -> Option<gpui::AnyWindowHandle> {
    cx.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ui::PanelRoot>())
        .find(|w| {
            w.read(cx)
                .is_ok_and(|r| r.view().downcast::<Dashboard>().is_ok())
        })
        .map(Into::into)
}

pub(crate) fn save(frame: &ui::Frame, path: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/tmp")
        .join(path);
    let mut bmp = vec![0u8; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54 + frame.rgba.len() as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&frame.width.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-(frame.height as i32)).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
    for p in frame.rgba.as_chunks::<4>().0 {
        bmp.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bmp).unwrap();
}

/// フレームループのタスクで一定間隔キャプチャーする（`Remote` の中ではパネルを更新中のため描画できない）。
fn spawn_captures(
    remote: &Sender<ui::Remote>,
    frames: Arc<Mutex<Vec<ui::Frame>>>,
    count: usize,
    interval_ms: u64,
) {
    on_app(remote, move |cx| {
        cx.spawn(async move |cx| {
            for _ in 0..count {
                cx.background_executor()
                    .timer(Duration::from_millis(interval_ms))
                    .await;
                let handle = cx.update(find_bar);
                if let Some(h) = handle
                    && let Ok(Ok(f)) = cx.update_window(h, |_, window, cx| ui::capture(window, cx))
                {
                    frames.lock().unwrap().push(f);
                }
            }
        })
        .detach();
    });
}

/// `count` 枚たまるか上限（10秒）まで待つ。
fn wait_frames(frames: &Mutex<Vec<ui::Frame>>, count: usize) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while frames.lock().unwrap().len() < count && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn scenario(remote: &Sender<ui::Remote>, opened_id: &Mutex<Option<PanelId>>) {
    std::thread::sleep(Duration::from_secs(2));
    // クイック設定を開いてドッキングし、時刻ボタンを選択中（Primary）にする。
    on_app(remote, |cx| {
        preferences::set(Preference::Language(Language::JA), cx);
        let bar = cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<ui::PanelRoot>())
            .find_map(|w| {
                w.read(cx)
                    .ok()
                    .and_then(|r| r.view().downcast::<Dashboard>().ok())
            })
            .expect("the dashboard");
        bar.update(cx, |d, cx| d.toggle(Page::QuickSettings, cx));
    });
    std::thread::sleep(Duration::from_millis(1200));
    let id = opened_id.lock().unwrap().expect("dashboard opened");
    // テーマの色（解析用）。
    let colors = on_app(remote, |cx| {
        let t = design::Theme::current(cx);
        (t.card, t.accent_solid, t.on_accent, t.background)
    });
    // 隠してフェードアウトの間を撮る（選択色が保たれるか）。
    on_app(remote, move |cx| dashboard::hide(id, cx));
    let fade_frames = Arc::new(Mutex::new(Vec::new()));
    spawn_captures(remote, fade_frames.clone(), 16, 25);
    wait_frames(&fade_frames, 16);
    let fade_frames = fade_frames.lock().unwrap().clone();
    for (i, f) in fade_frames.iter().enumerate() {
        save(f, &format!("dashboard-real-fade-{i:02}.bmp"));
    }
    // 出し直しの再生が起きる間（3秒超）置いてから開き直す。
    std::thread::sleep(Duration::from_millis(3200));
    on_app(remote, move |cx| dashboard::show(id, cx));
    let frames = Arc::new(Mutex::new(Vec::new()));
    spawn_captures(remote, frames.clone(), FRAMES, 25);
    wait_frames(&frames, FRAMES);
    let frames = frames.lock().unwrap().clone();
    assert!(!frames.is_empty(), "captured at least one frame");
    for (i, f) in frames.iter().enumerate() {
        save(f, &format!("dashboard-real-{i:02}.bmp"));
    }
    analyze(&frames, &fade_frames, colors);
}

type Rgb = [f32; 3];

fn rgb(c: u32) -> Rgb {
    [
        ((c >> 24) & 0xff) as f32,
        ((c >> 16) & 0xff) as f32,
        ((c >> 8) & 0xff) as f32,
    ]
}

fn analyze(frames: &[ui::Frame], fade_frames: &[ui::Frame], colors: (u32, u32, u32, u32)) {
    let (card, accent, on, _bg) = (rgb(colors.0), rgb(colors.1), rgb(colors.2), rgb(colors.3));
    println!(
        "dashboard_real: card={card:?} accent={accent:?} on={on:?} frames={}",
        frames.len()
    );
    let blend = |parts: &[(Rgb, f32)]| -> [i32; 3] {
        let mut out = [0f32; 3];
        for (c, w) in parts {
            for i in 0..3 {
                out[i] += c[i] * w;
            }
        }
        out.map(|v| v.round() as i32)
    };
    let near = |p: &[u8; 4], w: &[i32; 3]| (0..3).all(|i| (p[i] as i32 - w[i]).abs() <= 3);
    let mut failures = Vec::new();
    // フェードアウト中も選択中ボタン（クイック設定）の地が選択色（アクセント）のままか。
    let accent_px = blend(&[(accent, 1.0)]);
    assert_eq!(fade_frames.len(), 16, "fade-out frames were captured");
    for (i, f) in fade_frames.iter().enumerate() {
        let n = f
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .filter(|p| near(p, &accent_px))
            .count();
        println!("dashboard_real: fade {i:02} accent={n}");
        if n < 400 {
            failures.push(format!(
                "fade {i:02}: selected button lost its accent ({n} px)"
            ));
        }
    }
    let opacities: Vec<f32> = (3..=18).map(|i| i as f32 * 0.05).collect();
    // 5% 刻みでは RGB の差が許容誤差を超え、途中の地色を見落とすことがある。
    let ground: Vec<[i32; 3]> = (15..=90)
        .map(|i| i as f32 / 100.0)
        .map(|o| blend(&[(accent, o), (card, 1.0 - o)]))
        .collect();
    let group: Vec<[i32; 3]> = opacities
        .iter()
        .map(|&o| blend(&[(on, o), (card, 1.0 - o)]))
        .collect();
    let through: Vec<[i32; 3]> = opacities
        .iter()
        .map(|&o| {
            blend(&[
                (on, o),
                (accent, o * (1.0 - o)),
                (card, (1.0 - o) * (1.0 - o)),
            ])
        })
        .collect();
    let mut checked = 0;
    for (i, f) in frames.iter().enumerate() {
        let px = f.rgba.as_chunks::<4>().0;
        let n_ground = px
            .iter()
            .copied()
            .filter(|p| ground.iter().any(|w| near(p, w)))
            .count();
        let n_group = px
            .iter()
            .copied()
            .filter(|p| group.iter().any(|w| near(p, w)))
            .count();
        let n_through_only = px
            .iter()
            .copied()
            .filter(|p| through.iter().any(|w| near(p, w)) && !group.iter().any(|w| near(p, w)))
            .count();
        println!(
            "dashboard_real: frame {i:02} {}x{} ground={n_ground} group={n_group} through_only={n_through_only}",
            f.width, f.height
        );
        // 滑り込みの始めは、ボタンの上の端が見えていても、文字の大部分はまだ枠の下にある。
        // 前景が十分に見えないフレームは、透けているかを判断できないので数えない。
        if n_ground < 800 || n_group + n_through_only < MIN_FOREGROUND {
            continue;
        }
        checked += 1;
        if n_through_only > n_group {
            failures.push(format!(
                "frame {i:02}: group={n_group} through_only={n_through_only}"
            ));
        }
    }
    assert!(checked > 0, "no intermediate frames were checked");
    assert!(failures.is_empty(), "failures: {failures:?}");
}
