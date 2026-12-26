//! 本番のフレームループが、描画した画像をリードバックせずにランタイムの GPU へ渡し、その画像がリードバックした画像と1ピクセルも違わない。
//! 受け取りを断られたら、その画像からリードバックして送信する。
//! 別のデバイスが描画した画像を Vulkan で取り込める GPU が要る（Windows は D3D11 の共有テクスチャー、Linux は `OPAQUE_FD`）。
//! `cargo test -p scenarios --test gpu -- --ignored shared_frames`
use crate::common::{self, SharedMock};

use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex,
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};

use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px, rgb, rgba};
use kernel::vr::mock::{GpuSink, MockBackend};
use kernel::{Kernel, Pose, Vec2, VrBackend, vr::Quat};
use ui::{PanelControl, PanelRoot, PanelSpec};

pub const PX: (u32, u32) = (500, 300);

pub struct Card(pub u8);
impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(20.)).child(
            div()
                .size_full()
                .p(px(12.))
                .rounded(px(24.))
                .shadow_lg()
                // 透ける背景。色は回ごとに変える。
                .bg(rgba(0x2040_6080 + ((self.0 as u32 * 30) << 24)))
                .text_color(rgb(0xffffff))
                .child(design::emoji_text(format!("設定 Settings {} 😀", self.0)))
                .child(div().size(px(60.)).rounded_full().bg(rgb(0xff8000))),
        )
    }
}

pub fn main() -> ExitCode {
    if !common::should_run("shared_frames") {
        return ExitCode::SUCCESS;
    }
    let gpu = GpuSink::new().expect("cannot use the GPU");
    if gpu.formats().and_then(|f| f.gpu).is_none() {
        assert!(
            std::env::var_os("PANTHER_REQUIRE_GPU_IMPORT").is_none(),
            "this GPU cannot import pictures drawn by another device"
        );
        println!(
            "shared_frames: skipped (this GPU cannot import pictures drawn by another device)"
        );
        return ExitCode::SUCCESS;
    }
    let mock = SharedMock(Arc::new(Mutex::new(MockBackend {
        gpu: Some(gpu),
        ..Default::default()
    })));
    let observer = mock.0.clone();
    let kernel = Kernel::with_backend(Box::new(mock) as Box<dyn VrBackend>, Default::default());
    let panel = PanelSpec::root(Pose::new(common::PANEL_POS, Quat::IDENTITY), |_, _, _| {
        Card(0)
    })
    .sized(Vec2::new(0.5, 0.3), PX)
    .without_nav_bar();
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scenario(&remote, &observer)
        }))
        .is_ok();
        println!("shared_frames: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, vec![panel], None, hooks);
    common::exit_code("shared_frames", &result)
}

/// 画像を `n` 番目にしてから（`None` ならそのまま）、パネルのウィンドウをリードバックする。
pub fn card(remote: &Sender<ui::Remote>, n: Option<u8>) -> ui::Frame {
    let (tx, rx) = channel();
    remote
        .send(Box::new(move |cx| {
            let (window, view) = cx
                .windows()
                .into_iter()
                .filter_map(|w| w.downcast::<PanelRoot>())
                .find_map(|w| Some((w, w.read(cx).ok()?.view().downcast::<Card>().ok()?)))
                .expect("the card");
            if let Some(n) = n {
                view.update(cx, |card, cx| {
                    card.0 = n;
                    cx.notify();
                });
            }
            let frame = cx
                .update_window(window.into(), |_, window, cx| ui::capture(window, cx))
                .expect("window is open")
                .expect("cannot capture");
            if n.is_some() {
                // 上のリードバックで描画し終えているため、フレームループにも描画させる。
                view.update(cx, |_, cx| cx.notify());
            }
            let _ = tx.send(frame);
        }))
        .expect("frame loop");
    rx.recv_timeout(common::TIMEOUT)
        .expect("frame loop answers")
}

/// 描画を開始した画像の数、届いた画像の番号（[`panels::PanelState`]）と、リードバックした画像をランタイムへ転送したか。
fn progress(remote: &Sender<ui::Remote>, observer: &Arc<Mutex<MockBackend>>) -> (u64, u64, bool) {
    let (tx, rx) = channel();
    let observer = observer.clone();
    remote
        .send(Box::new(move |cx| {
            let state = &cx.default_global::<PanelControl>().panels[&0];
            let mock = observer.lock().unwrap();
            let read_back = mock.overlays.iter().any(|o| o.pixel_submissions > 0);
            let _ = tx.send((state.drawn, state.received, read_back));
        }))
        .expect("frame loop");
    rx.recv_timeout(common::TIMEOUT)
        .expect("frame loop answers")
}

fn scenario(remote: &Sender<ui::Remote>, observer: &Arc<Mutex<MockBackend>>) {
    // 絵文字の SVG は、描いたあとに別のスレッドで読み込まれる。
    std::thread::sleep(Duration::from_secs(3));
    let mut previous = Vec::new();
    for n in 0..6 {
        card(remote, Some(n));
        std::thread::sleep(Duration::from_millis(500));
        let read = card(remote, None);
        let mut mock = observer.lock().unwrap();
        let got = mock.gpu.as_mut().unwrap().read().expect("read the GPU");
        let overlay = mock
            .overlays
            .iter()
            .find(|o| (o.width_m - 0.5).abs() < 1e-3)
            .expect("the card's overlay");
        assert_eq!(overlay.pixel_submissions, 0, "nothing was read back");
        let shared = overlay.texture.as_ref().expect("a picture");
        println!(
            "shared_frames: {n}: {}x{}, {} pictures handed over",
            shared.width, shared.height, overlay.external_submissions
        );
        assert_eq!((shared.width, shared.height), PX);
        assert!(got == read.rgba, "picture {n} is the one read back");
        assert!(got != previous, "picture {n} is a new one");
        previous = got;
    }

    observer.lock().unwrap().reject_external = true;
    let (before, ..) = progress(remote, observer);
    card(remote, Some(6));
    // 断られた画像は届いたとカウントしない（キーボードは、届いた画像を確認して押下を受け付ける）。
    let start = Instant::now();
    loop {
        let (_, received, read_back) = progress(remote, observer);
        assert!(
            received <= before || read_back,
            "a refused picture does not arrive"
        );
        if received > before {
            break;
        }
        assert!(start.elapsed() < common::TIMEOUT, "a picture arrives");
    }
    std::thread::sleep(Duration::from_secs(1));
    let read = card(remote, None);
    let mut mock = observer.lock().unwrap();
    let got = mock.gpu.as_mut().unwrap().read().expect("read the GPU");
    assert!(
        got != previous && got == read.rgba,
        "read back once refused"
    );
    assert!(mock.overlays.iter().any(|o| o.pixel_submissions > 0));
}
