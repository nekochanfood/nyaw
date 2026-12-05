//! ウェブサイト用のキャプチャ: チュートリアルと同じ手順で画面を進め、各オーバーレイの姿勢・大きさ・画素をテーマと言語ごとに
//! `apps/web/public/scene/<テーマ>-<言語>/<場面>/` へ PNG と `scene.json` で書き出す（ウェブサイトが three.js で組み立てる）。
//! `cargo test -p ui --test gpu -- --ignored site` で実行する。

use crate::common;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::Driven;
use dashboard::CoachSpot;
use kernel::vr::{Device, Frame, OverlayId};
use kernel::{Config, Kernel, LodQuality, Pose, Runtime, VrBackend, VrError};
use preferences::{Language, Preference, ThemeMode};

const SCREEN: (u32, u32) = (1280, 720);
/// 書き出す画素の倍率。論理サイズは変えずに画素だけを増やす。
const DENSITY: f32 = 2.0;
/// 書き出す場面と、そこまでに押す「次へ」の回数（チュートリアルの手順の番号）と、その場面でのコーチの位置。
/// `desktop` はチュートリアルを終えて（最後の「完了」まで押して）から、バーのモニターのボタンで画面を映した所。
const MOMENTS: [(&str, usize); 3] = [("quick-settings", 4), ("mirroring", 10), ("desktop", 14)];
const COACH_SPOTS: [CoachSpot; 14] = [
    CoachSpot::Docked,
    CoachSpot::Bar,
    CoachSpot::Bar,
    CoachSpot::Bar,
    CoachSpot::Bar,
    CoachSpot::Beside,
    CoachSpot::Beside,
    CoachSpot::Below,
    CoachSpot::Bar,
    CoachSpot::Beside,
    CoachSpot::Beside,
    CoachSpot::Below,
    CoachSpot::Bar,
    CoachSpot::Bar,
];
const LOOKS: [(&str, ThemeMode, Language); 4] = [
    ("dark-en", ThemeMode::Dark, Language::EN),
    ("dark-ja", ThemeMode::Dark, Language::JA),
    ("light-ja", ThemeMode::Light, Language::JA),
    ("light-en", ThemeMode::Light, Language::EN),
];

#[derive(Clone, Default)]
struct Quad {
    key: String,
    width_m: f32,
    height_m: Option<f32>,
    pose: Pose,
    visible: bool,
    alpha: f32,
    sort: u32,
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
        self.with(id, |q| q.height_m = Some(height_m));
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
        self.with(id, |q| q.sort = order);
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

pub fn main() -> ExitCode {
    if !common::should_run("site") {
        return ExitCode::SUCCESS;
    }
    // 描画の倍率を変えられるのは Windows の GPUI だけ（`rescale`）。Linux では 2 倍の画素のフレームが得られない。
    if cfg!(not(windows)) {
        println!("site: skipped (the render scale can be changed only on Windows)");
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
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, config);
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
            scenario(&emu, &remote, &quads)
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

fn scenario(emu: &common::Emu, remote: &Sender<ui::Remote>, quads: &Quads) {
    crate::tutorial::pass_setup(emu);
    crate::tutorial::open_dashboard(emu);
    let mut step = 0;
    for (moment, at) in MOMENTS {
        while step < at {
            crate::tutorial::click(emu, crate::tutorial::forward(emu, COACH_SPOTS[step]));
            step += 1;
        }
        emu.point(None);
        if moment == "quick-settings" {
            press_clock(emu, quads);
        }
        if moment == "desktop" {
            press_monitor(emu, quads);
        }
        // 指す前から見えているもの。指すと出るレーザーとカーソルは書き出さない（外してから消えるまで待つ）。
        std::thread::sleep(Duration::from_millis(500));
        let mut shown: Vec<u64> = quads
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, q)| q.visible && q.alpha > 0.0)
            .map(|(id, _)| *id)
            .collect();
        if moment == "mirroring" {
            // サイトでは、はめた画面を nyaw そのものとして見せる（ナビゲーションバーのタイトル）。
            i18n::set_override("tutorial.practice_title", "nyaw");
        }
        if moment != "quick-settings" {
            point_mirroring(emu, quads);
            // 映したばかりの画面のナビゲーションバーは、指して初めて出る。指す前になければ、指して出たものを書き出す。
            let quads = quads.lock().unwrap();
            let is_nav =
                |q: &Quad| q.visible && q.alpha > 0.0 && role(q, moment) == Some("nav-bar");
            if !shown.iter().any(|id| quads.get(id).is_some_and(is_nav)) {
                let nav = quads.iter().find(|(_, q)| is_nav(q));
                shown.extend(nav.map(|(id, _)| *id));
            }
        }
        // 次の見た目と必ず違う状態にしてから切り替え、すべてのパネルを描き直させる。
        apply(remote, ThemeMode::Light, Language::EN);
        for (look, theme, language) in LOOKS {
            apply(remote, theme, language);
            let mut recorded = quads.lock().unwrap().clone();
            recorded.retain(|id, _| shown.contains(id));
            write(&recorded, &sharp(remote), look, moment);
        }
        if moment == "quick-settings" {
            press_clock(emu, quads);
        }
        emu.point(None);
    }
}

/// はめた画面の中央を指して、そのナビゲーションバーを線から帯に広げる（指していない間は線に畳まれる）。
fn point_mirroring(emu: &common::Emu, quads: &Quads) {
    let (pose, width_m, (w, h)) = {
        let quads = quads.lock().unwrap();
        let screen = quads
            .values()
            .find(|q| q.visible && q.alpha > 0.0 && role(q, "mirroring") == Some("mirroring"))
            .expect("a screen is docked");
        let (w, h, _) = screen.texture.as_ref().unwrap();
        (screen.pose, screen.width_m, (*w as f32, *h as f32))
    };
    let point = crate::tutorial::on_panel(emu, pose, (w, h), width_m, (w / 2.0, h / 2.0));
    emu.point(Some(point));
    // 帯に広がる動きを待つ。
    std::thread::sleep(Duration::from_millis(800));
}

/// ダッシュボードのバーの時計（左から 2 つ目のボタン）を押して、クイック設定を開閉する。
fn press_clock(emu: &common::Emu, quads: &Quads) {
    // バーは横幅の中央に寄せて描かれる。描かれた範囲の左端から、時計の中心までの距離（px）。
    const CLOCK_FROM_LEFT: u32 = 143;
    press_bar(emu, quads, CLOCK_FROM_LEFT);
}

/// ダッシュボードのバーの、区切りの右の最初のボタン（モニター）を押して、画面を映す。映した画面がはまるのを待つ。
fn press_monitor(emu: &common::Emu, quads: &Quads) {
    const MONITOR_FROM_LEFT: u32 = 310;
    press_bar(emu, quads, MONITOR_FROM_LEFT);
    std::thread::sleep(Duration::from_millis(1500));
}

/// ダッシュボードのバーの、描かれた範囲の左端から `from_left`（px）の所を押す。
fn press_bar(emu: &common::Emu, quads: &Quads, from_left: u32) {
    let (pose, width_m, (w, h, rgba)) = {
        let quads = quads.lock().unwrap();
        let bar = quads
            .values()
            .find(|q| q.visible && role(q, "") == Some("dashboard"))
            .expect("the dashboard is shown");
        (bar.pose, bar.width_m, bar.texture.clone().unwrap())
    };
    let left = (0..w)
        .find(|&x| (0..h).any(|y| rgba[((y * w + x) * 4 + 3) as usize] > 0))
        .expect("the bar is drawn");
    let at = ((left + from_left) as f32, h as f32 / 2.0);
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

/// ウェブサイトでの呼び名。チュートリアルの案内、暗転の幕、指したときのレーザー（厚さ数 mm の帯）は書き出さない。
fn role(quad: &Quad, moment: &str) -> Option<&'static str> {
    let (w, h, _) = quad.texture.as_ref()?;
    let veil = format!("{}.veil", kernel::subsystems::os::app().id);
    let laser = quad.height_m.is_some_and(|h| h < 0.01);
    if quad.key == veil || laser || (*w, *h) == dashboard::COACH_PX {
        return None;
    }
    // 横長の帯は 2 つ。ダッシュボードのバーは、はめた画面と同じ幅（1.024m）。はめた画面のナビゲーションバーは
    // それより狭い（広げても 528×118 ほど）。
    Some(if quad.width_m < 0.2 {
        "wrist"
    } else if *w > *h * 3 && quad.width_m < 1.0 {
        "nav-bar"
    } else if *w > *h * 3 {
        "dashboard"
    } else if moment == "quick-settings" {
        "quick-settings"
    } else {
        "mirroring"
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

/// 等倍の画素 `texture` と同じ絵を [`DENSITY`] 倍で描いたものを、PNG で `path` に書き出す。
fn write_png(frames: &[ui::Frame], texture: &(u32, u32, Vec<u8>), path: &Path, role: &str) {
    let frame = sharp_of(frames, texture).unwrap_or_else(|| panic!("{role}: no window"));
    let out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut png = png::Encoder::new(out, frame.width, frame.height);
    png.set_color(png::ColorType::Rgba);
    png.set_compression(png::Compression::High);
    png.write_header()
        .unwrap()
        .write_image_data(&frame.rgba)
        .unwrap();
}

/// 見えているパネルを `<look>/<moment>/` に書き出す。
fn write(quads: &BTreeMap<u64, Quad>, frames: &[ui::Frame], look: &str, moment: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web/public/scene")
        .join(look)
        .join(moment);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut json = String::from("[\n");
    let mut roles = Vec::new();
    for quad in quads.values().filter(|q| q.visible && q.alpha > 0.0) {
        let (Some(role), Some(texture)) = (role(quad, moment), &quad.texture) else {
            continue;
        };
        assert!(
            !roles.contains(&role),
            "{look}/{moment}: two panels are {role}"
        );
        roles.push(role);
        // 映した画面は、この PC のデスクトップそのものなので書き出さない（サイトは姿勢だけを使い、絵は自前で映す）。
        if !(moment == "desktop" && role == "mirroring") {
            write_png(frames, texture, &dir.join(format!("{role}.png")), role);
        }
        let (p, o) = (quad.pose.position, quad.pose.orientation);
        let height = quad
            .height_m
            .unwrap_or(quad.width_m * texture.1 as f32 / texture.0 as f32);
        let _ = writeln!(
            json,
            "  {{\"role\": \"{role}\", \"width\": {}, \"height\": {height}, \"position\": [{}, {}, {}], \
             \"orientation\": [{}, {}, {}, {}], \"sort\": {}}},",
            quad.width_m, p.x, p.y, p.z, o.x, o.y, o.z, o.w, quad.sort
        );
    }
    let json = json.trim_end_matches(",\n").to_string() + "\n]\n";
    std::fs::write(dir.join("scene.json"), json).unwrap();
    println!("site: {look}/{moment} written ({})", roles.join(", "));
}
