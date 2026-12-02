//! ウェブサイトの機能のページの絵: チュートリアルと同じ手順で画面を進め、パネルの画素をテーマと言語ごとに
//! `apps/web/public/features/<テーマ>-<言語>/<名前>.png` へ書き出す（背景は透明）。
//! `cargo test -p ui --test gpu -- --ignored site` で実行する。

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use common::Driven;
use kernel::subsystems::notifications::{App as NotificationApp, Notification, Notifications};
use kernel::vr::{Device, Frame, OverlayId};
use kernel::{Config, Kernel, LodQuality, Pose, Runtime, VrBackend, VrError};
use preferences::{Language, Preference, ThemeMode, WristDesign};

const SCREEN: (u32, u32) = (1280, 720);
/// 書き出す画素の倍率。論理サイズは変えずに画素だけを増やす。
const DENSITY: f32 = 2.0;
/// 書き出す文字盤。種類（スタンダード、デジタル、アナログ）ごとに 1 つ。
const WRIST_DESIGNS: [WristDesign; 3] = [WristDesign::Dots, WristDesign::Flip, WristDesign::Dress];

#[derive(Clone, Default)]
struct Quad {
    key: String,
    width_m: f32,
    pose: Pose,
    visible: bool,
    alpha: f32,
    texture: Option<(u32, u32, Vec<u8>)>,
}

type Quads = Arc<Mutex<BTreeMap<u64, Quad>>>;

/// エミュレーターへの操作をそのまま渡しつつ、オーバーレイの最新の状態を記録する。
struct Recorder {
    inner: Driven,
    quads: Quads,
}

impl Recorder {
    fn with(&self, id: OverlayId, f: impl FnOnce(&mut Quad)) {
        f(self.quads.lock().unwrap().entry(id.0).or_default());
    }
}

impl VrBackend for Recorder {
    fn runtime(&self) -> Runtime {
        self.inner.runtime()
    }
    fn poll(&mut self) -> Frame {
        self.inner.poll()
    }
    fn compositor_time(&self) -> Duration {
        self.inner.compositor_time()
    }
    fn frame_interval(&self) -> Option<Duration> {
        self.inner.frame_interval()
    }
    fn overlay_seen(&self, id: OverlayId) -> Option<bool> {
        self.inner.overlay_seen(id)
    }
    fn create_overlay(&mut self, key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        let id = self.inner.create_overlay(key, width_m)?;
        self.with(id, |q| {
            *q = Quad {
                key: key.into(),
                width_m,
                visible: true,
                alpha: 1.0,
                ..Quad::default()
            }
        });
        Ok(id)
    }
    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        self.with(id, |q| q.pose = pose);
        self.inner.set_overlay_pose(id, pose)
    }
    fn set_overlay_pose_relative(&mut self, _: OverlayId, _: &Device, _: Pose) -> bool {
        false
    }
    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        self.with(id, |q| q.width_m = width_m);
        self.inner.set_overlay_width(id, width_m)
    }
    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        self.inner.set_overlay_height(id, height_m)
    }
    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) {
        self.with(id, |q| q.visible = visible);
        self.inner.set_overlay_visible(id, visible)
    }
    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        self.with(id, |q| q.alpha = alpha);
        self.inner.set_overlay_alpha(id, alpha)
    }
    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        self.inner.set_overlay_sort(id, order)
    }
    fn destroy_overlay(&mut self, id: OverlayId) {
        self.with(id, |q| q.visible = false);
        self.inner.destroy_overlay(id)
    }
    fn submit_overlay_pixels(&mut self, id: OverlayId, width: u32, height: u32, rgba: &[u8]) {
        self.with(id, |q| q.texture = Some((width, height, rgba.to_vec())));
        self.inner.submit_overlay_pixels(id, width, height, rgba)
    }
}

pub fn en() -> ExitCode {
    main(Language::EN)
}

pub fn ja() -> ExitCode {
    main(Language::JA)
}

/// GPUI のアプリは 1 プロセスで 1 回しか起動できず、見本の通知は起動の前に渡すので、言語ごとに別のケースにする。
fn main(language: Language) -> ExitCode {
    if !common::should_run("site") {
        return ExitCode::SUCCESS;
    }
    let (inner, emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let quads = Quads::default();
    let backend = Recorder {
        inner,
        quads: quads.clone(),
    };
    // 遠いパネルの解像度を下げない。
    let mut config = Config::default();
    config.kernel.lod_quality = LodQuality::Off;
    let mut kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, config);
    kernel.set_notifications(Notifications::fixed(samples(language)).0);
    let mut panels = vec![wrist::spec(
        &kernel.settings(),
        &preferences::Preferences::load(kernel.app_config()),
        |from, opened| testing::spec(from, opened),
        |from, opened| settings::spec(from, opened),
    )];
    panels.extend(beam::specs());
    panels.push(setup::spec());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            scenario(&emu, &remote, &quads, language)
        }))
        .is_ok();
        println!("site: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("site", &result)
}

/// 通知センターに並べる見本の通知（届いた順）。アプリのアイコンはない。
fn samples(language: Language) -> Vec<Notification> {
    let ja = language == Language::JA;
    let list = if ja {
        [
            ("カレンダー", "定例ミーティング", "15:00〜15:30", 12),
            ("メッセージ", "みけ", "今夜のワールド、21 時からでどう？", 4),
            (
                "ダウンロード",
                "ダウンロードが完了しました",
                "nyaw-setup.exe",
                1,
            ),
        ]
    } else {
        [
            ("Calendar", "Weekly sync", "3:00 – 3:30 PM", 12),
            ("Messages", "Mike", "World hopping at 9 tonight?", 4),
            ("Downloads", "Download complete", "nyaw-setup.exe", 1),
        ]
    };
    let now = SystemTime::now();
    (1..)
        .zip(list)
        .map(|(id, (app, title, body, minutes))| Notification {
            id,
            app: NotificationApp {
                id: app.into(),
                name: app.into(),
                icon: None,
            },
            title: title.into(),
            body: body.into(),
            arrived: now - Duration::from_secs(minutes * 60),
            url: None,
            actions: Vec::new(),
        })
        .collect()
}

fn scenario(emu: &common::Emu, remote: &Sender<ui::Remote>, quads: &Quads, language: Language) {
    let looks = [ThemeMode::Dark, ThemeMode::Light].map(|theme| {
        let name = format!(
            "{}-{}",
            if theme == ThemeMode::Dark {
                "dark"
            } else {
                "light"
            },
            if language == Language::JA { "ja" } else { "en" }
        );
        (name, theme)
    });
    // 次の見た目と必ず違う状態にしてから切り替え、すべてのパネルを描き直させる。
    let shoot = |moment: &str, files: &[(&str, &str)]| {
        let other = if language == Language::JA {
            Language::EN
        } else {
            Language::JA
        };
        apply(remote, ThemeMode::Light, other);
        for (look, theme) in &looks {
            apply(remote, *theme, language);
            let recorded = quads.lock().unwrap().clone();
            write(&recorded, &sharp(remote), look, moment, files);
        }
    };
    crate::tutorial::pass_setup(emu);
    crate::tutorial::open_dashboard(emu);
    let mut step = 0;
    let mut advance = |to: usize| {
        while step < to {
            let spot = crate::tutorial::STEPS[step].1;
            crate::tutorial::click(emu, crate::tutorial::forward(emu, spot));
            step += 1;
        }
        emu.point(None);
    };
    // 練習用のウィンドウがバーに付いている。
    advance(10);
    shoot(
        "mirroring",
        &[("dashboard", "mirroring-bar"), ("mirroring", "mirroring")],
    );
    for design in WRIST_DESIGNS {
        let _ = remote.send(Box::new(move |cx| {
            preferences::set(Preference::WristDesign(design), cx);
        }));
        shoot("wrist", &[("wrist", &format!("wrist-{}", design.key()))]);
    }
    // 案内の間はバーの時計が囲まれるので、案内を終えてから開く。
    advance(crate::tutorial::STEPS.len());
    press_clock(emu, quads);
    shoot(
        "quick-settings",
        &[
            ("dashboard", "notifications-bar"),
            ("quick-settings", "notifications"),
        ],
    );
}

/// ダッシュボードのバーの時計（左から 2 つ目のボタン）を押して、クイック設定を開閉する。
fn press_clock(emu: &common::Emu, quads: &Quads) {
    let (pose, width_m, (w, h, rgba)) = {
        let quads = quads.lock().unwrap();
        let bar = quads
            .values()
            .find(|q| q.visible && role(q, "") == Some("dashboard"))
            .expect("the dashboard is shown");
        (bar.pose, bar.width_m, bar.texture.clone().unwrap())
    };
    // バーは横幅の中央に寄せて描かれる。描かれた範囲の左端から、時計の中心までの距離（px）。
    const CLOCK_FROM_LEFT: u32 = 143;
    let left = (0..w)
        .find(|&x| (0..h).any(|y| rgba[((y * w + x) * 4 + 3) as usize] > 0))
        .expect("the bar is drawn");
    let at = ((left + CLOCK_FROM_LEFT) as f32, h as f32 / 2.0);
    let point = crate::tutorial::on_panel(emu, pose, (w as f32, h as f32), width_m, at);
    crate::tutorial::click(emu, point);
    emu.point(None);
}

fn apply(remote: &Sender<ui::Remote>, theme: ThemeMode, language: Language) {
    let _ = remote.send(Box::new(move |cx| {
        preferences::set(Preference::Theme(theme), cx);
        preferences::set(Preference::Language(language), cx);
    }));
    // テーマの切り替えのフェードと、描画の読み戻しを待つ。
    std::thread::sleep(Duration::from_millis(1500));
}

/// すべてのパネルのウィンドウの描画の倍率を変える。論理サイズは変えない。
fn rescale(remote: &Sender<ui::Remote>, scale: f32) {
    let _ = remote.send(Box::new(move |cx| {
        use gpui::AppContext as _;
        for handle in cx.windows() {
            let _ = cx.update_window(handle, |_, window, _| {
                let size = window.viewport_size();
                #[cfg(windows)]
                gpui_windows::with_render_scale(scale, || window.resize(size));
                #[cfg(not(windows))]
                let _ = (scale, size);
            });
        }
    }));
    std::thread::sleep(Duration::from_millis(500));
}

/// すべてのパネルのウィンドウを [`DENSITY`] 倍の画素で描いて読み戻す。フレームループは寸法の違う絵を捨てるので、
/// ここで直接読み戻し、終えたら等倍に戻す。
fn sharp(remote: &Sender<ui::Remote>) -> Vec<ui::Frame> {
    rescale(remote, DENSITY);
    let (tx, rx) = channel();
    let _ = remote.send(Box::new(move |cx| {
        use gpui::AppContext as _;
        let frames = cx.windows().into_iter().filter_map(|handle| {
            cx.update_window(handle, |_, window, cx| {
                // 読み戻しは 1 回遅れのため、2 回描いて今の絵を受け取る。
                let _ = ui::capture(window, cx);
                ui::capture(window, cx).ok()
            })
            .ok()
            .flatten()
        });
        let _ = tx.send(frames.collect::<Vec<_>>());
    }));
    let frames = rx.recv_timeout(common::TIMEOUT).expect("no frames");
    rescale(remote, 1.0);
    frames
}

/// ウェブサイトでの呼び名。チュートリアルの案内と暗転の幕は書き出さない。
fn role(quad: &Quad, moment: &str) -> Option<&'static str> {
    let (w, h, _) = quad.texture.as_ref()?;
    let veil = format!("{}.veil", kernel::subsystems::os::app().id);
    if quad.key == veil || (*w, *h) == dashboard::COACH_PX {
        return None;
    }
    Some(if quad.width_m < 0.2 {
        "wrist"
    } else if *w > *h * 5 {
        "dashboard"
    } else if moment == "mirroring" {
        "mirroring"
    } else {
        "quick-settings"
    })
}

/// `frames` のうち、等倍の画素 `texture` と同じ絵を [`DENSITY`] 倍で描いたもの。
fn sharp_of<'a>(
    frames: &'a [ui::Frame],
    (w, h, rgba): &(u32, u32, Vec<u8>),
) -> Option<&'a ui::Frame> {
    let k = DENSITY as u32;
    let sized = frames
        .iter()
        .filter(|f| (f.width, f.height) == (w * k, h * k));
    sized.min_by_key(|f| {
        let mut diff = 0u64;
        for y in (0..*h).step_by(4) {
            for x in (0..*w).step_by(4) {
                let i = ((y * w + x) * 4) as usize;
                let j = ((y * k * f.width + x * k) * 4) as usize;
                for c in 0..4 {
                    diff += u64::from(rgba[i + c].abs_diff(f.rgba[j + c]));
                }
            }
        }
        diff
    })
}

/// 見えているパネルのうち `files`（呼び名と書き出す名前）に挙げたものを `features/<look>/<名前>.png` に書き出す。
fn write(
    quads: &BTreeMap<u64, Quad>,
    frames: &[ui::Frame],
    look: &str,
    moment: &str,
    files: &[(&str, &str)],
) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public/features")
        .join(look);
    std::fs::create_dir_all(&dir).unwrap();
    for (want, name) in files {
        let mut found = quads
            .values()
            .filter(|q| q.visible && q.alpha > 0.0 && role(q, moment) == Some(*want));
        let quad = found
            .next()
            .unwrap_or_else(|| panic!("{look}/{moment}: no {want}"));
        assert!(
            found.next().is_none(),
            "{look}/{moment}: two panels are {want}"
        );
        let texture = quad.texture.as_ref().unwrap();
        let frame = sharp_of(frames, texture).unwrap_or_else(|| panic!("{want}: no window"));
        let out = std::io::BufWriter::new(
            std::fs::File::create(dir.join(format!("{name}.png"))).unwrap(),
        );
        let mut png = png::Encoder::new(out, frame.width, frame.height);
        png.set_color(png::ColorType::Rgba);
        png.set_compression(png::Compression::High);
        png.write_header()
            .unwrap()
            .write_image_data(&frame.rgba)
            .unwrap();
        println!("site: {look}/{name} written");
    }
}
