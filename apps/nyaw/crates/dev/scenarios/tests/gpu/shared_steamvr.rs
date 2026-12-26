//! `shared_frames` の SteamVR 版。GPU の中で転送した画像を SteamVR からリードバックし、ウィンドウの画像と比較する。
//! SteamVR を null ドライバーで起動し、終わったら止める。導入していないか、すでに動いていれば飛ばす。
//! `cargo test -p scenarios --test gpu -- --ignored shared_steamvr`
use crate::{
    common,
    shared_frames::{Card, PX, card},
};

use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};

use kernel::vr::{ExternalImage, Frame, ImportFormats, OverlayId, Quat, openvr_overlay_image};
use kernel::{Kernel, PanelCommand, Pose, Runtime, Vec2, VrBackend, VrError};
use testkit::runtimes::{self, Kind, LaunchError};
use ui::{PanelControl, PanelSpec};

/// カードのオーバーレイと、GPU の画像とピクセルを受け取った回数。
#[derive(Default)]
struct Seen {
    card: AtomicU64,
    external: AtomicU64,
    pixels: AtomicU64,
}

struct Counted(Box<dyn VrBackend>, Arc<Seen>);

impl VrBackend for Counted {
    fn runtime(&self) -> Runtime {
        self.0.runtime()
    }
    fn poll(&mut self) -> Frame {
        self.0.poll()
    }
    fn create_overlay(&mut self, key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        let id = self.0.create_overlay(key, width_m)?;
        if (width_m - 0.5).abs() < 1e-3 {
            self.1.card.store(id.0, Relaxed);
        }
        Ok(id)
    }
    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        self.0.set_overlay_pose(id, pose)
    }
    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        self.0.set_overlay_width(id, width_m)
    }
    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        self.0.set_overlay_height(id, height_m)
    }
    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) -> bool {
        self.0.set_overlay_visible(id, visible)
    }
    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        self.0.set_overlay_alpha(id, alpha)
    }
    fn set_overlay_tint(&mut self, id: OverlayId, brightness: f32) -> bool {
        self.0.set_overlay_tint(id, brightness)
    }
    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        self.0.set_overlay_sort(id, order)
    }
    fn submit_overlay_pixels(&mut self, id: OverlayId, w: u32, h: u32, rgba: &[u8]) -> bool {
        if id.0 == self.1.card.load(Relaxed) {
            self.1.pixels.fetch_add(1, Relaxed);
        }
        self.0.submit_overlay_pixels(id, w, h, rgba)
    }
    fn import_formats(&self) -> Option<ImportFormats> {
        self.0.import_formats()
    }
    fn submit_overlay_external(
        &mut self,
        id: OverlayId,
        image: &Arc<ExternalImage>,
    ) -> Result<(), VrError> {
        self.0.submit_overlay_external(id, image)?;
        if id.0 == self.1.card.load(Relaxed) {
            self.1.external.fetch_add(1, Relaxed);
        }
        Ok(())
    }
    fn destroy_overlay(&mut self, id: OverlayId) {
        self.0.destroy_overlay(id)
    }
}

pub fn main() -> ExitCode {
    if !common::should_run("shared_steamvr") {
        return ExitCode::SUCCESS;
    }
    // SAFETY: フレームループもテストのスレッドも、まだ動いていない。
    let mut runtime = match unsafe { runtimes::launch(Kind::SteamVr) } {
        Ok(runtime) => runtime,
        Err(e @ (LaunchError::NotInstalled(_) | LaunchError::AlreadyRunning(_))) => {
            println!("shared_steamvr: skipped ({e})");
            return ExitCode::SUCCESS;
        }
        Err(e) => panic!("cannot launch SteamVR: {e}"),
    };
    let backend = runtime.connect().expect("connect to SteamVR");
    if backend.import_formats().and_then(|f| f.gpu).is_none() {
        println!(
            "shared_steamvr: skipped (this GPU cannot import pictures drawn by another device)"
        );
        return ExitCode::SUCCESS;
    }
    let seen = Arc::new(Seen::default());
    let backend = Counted(backend, seen.clone());
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, Default::default());
    let panel = PanelSpec::root(Pose::new(common::PANEL_POS, Quat::IDENTITY), |_, _, _| {
        Card(0)
    })
    .sized(Vec2::new(0.5, 0.3), PX)
    .without_nav_bar();
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&remote, &seen)))
                .is_ok();
        println!("shared_steamvr: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        // `common::quit` は終わらないとプロセスを止める。止めると SteamVR が残るので、使わない。
        let _ = remote.send(Box::new(|cx| {
            cx.default_global::<PanelControl>().quit = true
        }));
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, vec![panel], None, hooks);
    drop(runtime);
    common::exit_code("shared_steamvr", &result)
}

/// SteamVR が、ウィンドウをリードバックした画像 `read` を持つまで待つ（コンポジター側は少し遅れて受け取る）。
fn arrives(seen: &Seen, read: &ui::Frame, what: &str) {
    let id = OverlayId(seen.card.load(Relaxed));
    // Windows の SteamVR は、共有テクスチャーの画像を元の並び（B・G・R・A）のまま返す。Linux では、R・G・B・A の
    // オーバーレイのイメージへ書き写してから渡すので、並びは変わらない。
    let mut expected = read.rgba.clone();
    if cfg!(windows) {
        for p in expected.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
    }
    let start = Instant::now();
    loop {
        let got = openvr_overlay_image(id);
        if let Ok((w, h, rgba)) = &got
            && (*w, *h) == (read.width, read.height)
            && *rgba == expected
        {
            return;
        }
        if start.elapsed() > Duration::from_secs(5) {
            let got = got.map(|(w, h, rgba)| {
                let differ = rgba.iter().zip(&expected).filter(|(a, b)| a != b).count();
                (w, h, differ)
            });
            panic!(
                "{what}: SteamVR has another picture than {}x{}: (width, height, bytes that differ) {got:?}",
                read.width, read.height
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn scenario(remote: &Sender<ui::Remote>, seen: &Seen) {
    // 絵文字の SVG は、描いたあとに別のスレッドで読み込まれる。
    std::thread::sleep(Duration::from_secs(3));
    for n in 0..6 {
        card(remote, Some(n));
        std::thread::sleep(Duration::from_millis(300));
        arrives(seen, &card(remote, None), &format!("picture {n}"));
    }
    println!(
        "shared_steamvr: 6 pictures match, {} handed over",
        seen.external.load(Relaxed)
    );

    // 大きさを変えるたびに、共有テクスチャーも再生成される。
    for n in 0..60u32 {
        let size = (PX.0 + 40 * (n % 5), PX.1 + 40 * (n % 3));
        remote
            .send(Box::new(move |cx| {
                let control = cx.default_global::<PanelControl>();
                let panel = control.panels.get_mut(&0).expect("the card");
                panel.commands.push(PanelCommand::Resize(size.0, size.1));
            }))
            .expect("frame loop");
        std::thread::sleep(Duration::from_millis(150));
        if n % 15 == 14 {
            let read = card(remote, None);
            assert_eq!((read.width, read.height), size);
            arrives(seen, &read, &format!("size {n}"));
            println!("shared_steamvr: resized {} times", n + 1);
        }
    }
    let (external, pixels) = (seen.external.load(Relaxed), seen.pixels.load(Relaxed));
    println!("shared_steamvr: {external} handed over, {pixels} read back");
    assert!(external >= 60, "every size is handed over");
    assert_eq!(pixels, 0, "nothing was read back");
}
