//! 撮影: ウェブサイトなどに載せる UI の絵と動画を、アプリを実際に動かして撮る。台本（`apps/web/shots/*.toml`）に、
//! 設定（テーマ、言語、時計の時刻、文字盤など）と操作（セットアップ、ダッシュボードを開く、ボタンを押すなど）と書き出し
//! （パネルの並び、1 枚のパネル、録画）を順に書く。書き方は `apps/web/shots/README.md`。
//!
//! テストのバイナリの中だけにあり、アプリには入らない（時計を止めるのも `i18n` の test-support だけ）。
//! `cargo test -p ui --test gpu -- --ignored shoot` ですべての台本を撮る（`NYAW_SHOOT=features/hero` のように、
//! `<台本の名前>/<撮影の名前>` の頭で絞れる）。撮影ごと（見た目ごとに撮り直す撮影は、見た目ごと）にアプリを起動し直す。
//! 描画の倍率を変えられる Windows の GPUI でだけ動く。動画と画像の読み書きに ffmpeg を使う。

mod film;
mod script;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kernel::vr::{Device, Frame, OverlayId};
use kernel::{Config, Kernel, LodQuality, Pose, Runtime, VrBackend, VrError};
use preferences::Preference;
use serde::de::DeserializeOwned;

use crate::common::{self, Driven, Emu};
use film::Image;
use script::{Film, Look, PanelShot, SceneShot, Script, Settings, Step};

/// 撮る 1 回（台本のファイル、撮影の番号、見た目の番号か `all`）を子プロセスに渡す環境変数。
const RUN: &str = "NYAW_SHOOT_RUN";
/// 撮る撮影を `<台本の名前>/<撮影の名前>` の頭で絞る環境変数。
const FILTER: &str = "NYAW_SHOOT";
const SCREEN: (u32, u32) = (1280, 720);
/// パネルの並びを書き出す画素の倍率。論理サイズは変えずに画素だけを増やす。
const DENSITY: f32 = 2.0;
/// ダッシュボードのバーの、描かれた範囲の左端からボタンの中心までの距離（px）。
const BAR_BUTTONS: [(&str, u32); 2] = [("clock", 143), ("monitor", 310)];
/// 指すと出る絵（beam クレート）の画素の大きさ: レーザー、カーソル、ドラッグ、ツールチップ、ドックの影。どれも書き出さない
const POINTER_PX: [(u32, u32); 5] = [(1024, 64), (240, 240), (400, 400), (640, 256), (400, 372)];

/// オーバーレイの最新の状態。
#[derive(Clone, Default)]
pub struct Quad {
    key: String,
    width_m: f32,
    height_m: Option<f32>,
    pose: Pose,
    visible: bool,
    alpha: f32,
    sort: u32,
    texture: Option<Arc<Image>>,
}

impl Quad {
    fn shown(&self) -> bool {
        self.visible && self.alpha > 0.0
    }
}

type Quads = Arc<Mutex<BTreeMap<u64, Quad>>>;

/// パネルの役割。チュートリアルの案内、暗転の幕、指したときの絵（レーザー、カーソルなど）は `None`。
fn role(quad: &Quad) -> Option<&'static str> {
    let texture = quad.texture.as_ref()?;
    let (w, h) = (texture.width, texture.height);
    let veil = format!("{}.veil", kernel::subsystems::os::app().id);
    let pointer = quad.key.contains("cursor")
        || quad.height_m.is_some_and(|h| h < 0.01)
        || POINTER_PX.contains(&(w, h));
    if quad.key == veil || pointer || (w, h) == dashboard::COACH_PX {
        return None;
    }
    // 横長の帯は 2 つ。ダッシュボードのバーは、はめた画面と同じ幅（1.024m）。はめた画面のナビゲーションバーは
    // それより狭い（広げても 528×118 ほど）。
    Some(if quad.width_m < 0.2 {
        "wrist"
    } else if w > h * 3 && quad.width_m < 1.0 {
        "nav-bar"
    } else if w > h * 3 {
        "dashboard"
    } else {
        "screen"
    })
}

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
        let image = Arc::new(Image {
            width,
            height,
            rgba: rgba.to_vec(),
        });
        self.with(id, |q| q.texture = Some(image));
        self.inner.submit_overlay_pixels(id, width, height, rgba)
    }
}

pub fn main() -> ExitCode {
    if !common::should_run("shoot") {
        return ExitCode::SUCCESS;
    }
    // 描画の倍率を変えられるのは Windows の GPUI だけ（`rescale`）。Linux では 2 倍の画素のフレームが得られない。
    if cfg!(not(windows)) {
        println!("shoot: skipped (the render scale can be changed only on Windows)");
        return ExitCode::SUCCESS;
    }
    match std::env::var(RUN) {
        Ok(run) => run_one(&run),
        Err(_) => run_all(),
    }
}

/// 台本のすべての撮影を、1 回ずつ子プロセスで撮る。
fn run_all() -> ExitCode {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/shots");
    let filter = std::env::var(FILTER).unwrap_or_default();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    let exe = std::env::current_exe().expect("cannot find the test binary");
    let mut failed = Vec::new();
    for path in paths {
        let script = script::load(&path);
        let stem = path.file_stem().unwrap().to_string_lossy();
        for (i, shot) in script.shots.iter().enumerate() {
            let id = format!("{stem}/{}", shot.name);
            if !id.starts_with(&filter) {
                continue;
            }
            let looks = shot.looks(&script);
            let runs: Vec<Option<usize>> = if shot.each_look() {
                (0..looks.len()).map(Some).collect()
            } else {
                vec![None]
            };
            for look in runs {
                let name = look.map_or(String::new(), |l| format!(" ({})", looks[l].name()));
                println!("shoot: {id}{name}");
                let which = look.map_or("all".to_string(), |l| l.to_string());
                let status = Command::new(&exe)
                    .args(std::env::args_os().skip(1))
                    .env(crate::CASE, "shoot")
                    .env(RUN, format!("{}|{i}|{which}", path.display()))
                    .status()
                    .expect("cannot start the shot");
                if !status.success() {
                    failed.push(format!("{id}{name}"));
                }
            }
        }
    }
    if failed.is_empty() {
        println!("shoot: ok");
        ExitCode::SUCCESS
    } else {
        println!("shoot: FAILED {failed:?}");
        ExitCode::FAILURE
    }
}

/// 1 回の撮影: アプリを起動し、台本の手順を順に実行する。
fn run_one(run: &str) -> ExitCode {
    let parts: Vec<&str> = run.split('|').collect();
    let [path, shot, look] = parts[..] else {
        panic!("bad {RUN}: {run}");
    };
    let script = script::load(Path::new(path));
    let index: usize = shot.parse().unwrap();
    let all = script.shots[index].looks(&script);
    let looks = match look {
        "all" => all.to_vec(),
        l => vec![all[l.parse::<usize>().unwrap()].clone()],
    };

    let (inner, emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let quads = Quads::default();
    let backend = Recorder {
        inner,
        quads: quads.clone(),
    };
    // 遠いパネルの解像度を下げない。
    let mut config = Config::default();
    config.kernel.lod_quality = LodQuality::Off;
    config.app = script.shots[index].config.clone();
    // 見た目ごとに起動し直すときは、その見た目で始める。
    if let [look] = &looks[..] {
        put(&mut config.app, "design", "theme", &look.theme);
        put(&mut config.app, "i18n", "language", &look.lang);
    }
    if let Some(clock) = &script.clock {
        i18n::set_now(Some(script::clock(clock)));
    }
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, config);
    let saved = preferences::Preferences::load(kernel.app_config());
    // 本番（src/main.rs）と同じパネル: wrist（ダッシュボードと通知を含む）、指す絵、初回だけセットアップ。
    let mut panels = vec![wrist::spec(
        &kernel.settings(),
        &saved,
        |from, opened| testing::spec(from, opened),
        |from, opened| settings::spec(from, opened),
    )];
    panels.extend(beam::specs());
    if !saved.setup_done {
        panels.push(setup::spec());
    }
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let shot = &script.shots[index];
            let mut shooting = Shooting {
                emu: &emu,
                remote: &remote,
                quads: &quads,
                script: &script,
                looks,
                tutorial: 0,
                film: None,
            };
            for step in &shot.steps {
                shooting.step(step);
            }
            assert!(
                shooting.film.is_none(),
                "{}: record without stop",
                shot.name
            );
        }))
        .is_ok();
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("shoot", &result)
}

/// 設定の表 `table` の `[section]` に `key = value` を書く。
fn put(table: &mut toml::Table, section: &str, key: &str, value: &str) {
    let section = table
        .entry(section)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let section = section.as_table_mut().expect("not a table");
    section.insert(key.into(), value.into());
}

/// 台本の名前（`dark` など）を、設定の値にする。
fn parse<T: DeserializeOwned>(name: &str) -> T {
    toml::Value::String(name.into())
        .try_into()
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// 撮影の途中の状態。
struct Shooting<'a> {
    emu: &'a Emu,
    remote: &'a Sender<ui::Remote>,
    quads: &'a Quads,
    script: &'a Script,
    /// この回で書き出す見た目。2 つ以上なら、書き出すたびに切り替える
    looks: Vec<Look>,
    /// 進めたチュートリアルの手順の数
    tutorial: usize,
    film: Option<Recording<'a>>,
}

impl<'a> Shooting<'a> {
    fn step(&mut self, step: &'a Step) {
        match step {
            Step::Setup => crate::tutorial::pass_setup(self.emu),
            Step::Dashboard => crate::tutorial::open_dashboard(self.emu),
            Step::Tutorial(to) => {
                while self.tutorial < *to {
                    let spot = crate::tutorial::STEPS[self.tutorial].1;
                    let next = crate::tutorial::forward(self.emu, spot);
                    crate::tutorial::click(self.emu, next);
                    self.tutorial += 1;
                }
            }
            Step::Press(name) => {
                let (_, from_left) = BAR_BUTTONS
                    .iter()
                    .find(|(n, _)| n == name)
                    .unwrap_or_else(|| panic!("no button {name} on the bar"));
                self.press_bar(*from_left);
            }
            Step::Point(what) => self.point(what),
            Step::Release => self.emu.point(None),
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
            Step::Set(settings) => self.set(settings),
            Step::Text(texts) => {
                for (key, text) in texts {
                    i18n::set_override(key, Box::leak(text.clone().into_boxed_str()));
                }
                self.refresh(Duration::from_millis(300));
            }
            Step::Scene(scene) => self.scene(scene),
            Step::Panel(panel) => self.panel(panel),
            Step::Record(film) => {
                assert!(self.film.is_none(), "already recording");
                self.film = Some(Recording::start(film, self.quads.clone()));
            }
            Step::Stop => {
                let recording = self.film.take().expect("stop without record");
                let [look] = &self.looks[..] else {
                    unreachable!("a shot with a recording runs once per look");
                };
                recording.finish(self.script, look);
            }
        }
    }

    /// すべてのパネルを描き直させ、`wait` だけ待つ。
    fn refresh(&self, wait: Duration) {
        let _ = self.remote.send(Box::new(|cx| cx.refresh_windows()));
        std::thread::sleep(wait);
    }

    fn set(&self, s: &Settings) {
        if let Some(clock) = &s.clock {
            i18n::set_now(Some(script::clock(clock)));
        }
        let mut changes = Vec::new();
        changes.extend(s.theme.as_deref().map(|t| Preference::Theme(parse(t))));
        changes.extend(s.lang.as_deref().map(|l| Preference::Language(parse(l))));
        changes.extend(
            s.wrist_design
                .as_deref()
                .map(|d| Preference::WristDesign(parse(d))),
        );
        changes.extend(s.color.as_deref().map(|name| {
            let (_, accent) = design::Accent::PRESETS
                .iter()
                .find(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("no color {name}"));
            Preference::PersonalColor(preferences::PersonalColor {
                lightness: accent.lightness,
                chroma: accent.chroma,
                hue: accent.hue,
            })
        }));
        let _ = self.remote.send(Box::new(move |cx| {
            for change in changes {
                preferences::set(change, cx);
            }
        }));
        // テーマの切り替えはフェードするので、終わるまで待つ。
        let fades = s.theme.is_some() || s.lang.is_some();
        self.refresh(Duration::from_millis(if fades { 1500 } else { 500 }));
    }

    /// 見た目を `look` にする（2 つ以上の見た目を 1 回で撮るとき）。
    fn apply(&self, look: &Look) {
        self.set(&Settings {
            theme: Some(look.theme.clone()),
            lang: Some(look.lang.clone()),
            ..Settings::default()
        });
    }

    /// 書き出す見た目ごとに `f` を呼ぶ。2 つ以上なら、その見た目にしてから呼ぶ。
    fn each_look(&self, mut f: impl FnMut(&Look)) {
        if self.looks.len() > 1 {
            // 最初の見た目と必ず違う状態にしてから切り替え、すべてのパネルを描き直させる。
            let first = &self.looks[0];
            let other = if first.theme == "dark" {
                "light"
            } else {
                "dark"
            };
            self.apply(&Look {
                theme: other.into(),
                lang: first.lang.clone(),
            });
        }
        for look in &self.looks {
            if self.looks.len() > 1 {
                self.apply(look);
            }
            f(look);
        }
    }

    fn out(&self, path: &str) -> PathBuf {
        self.script.dir.join(&self.script.out_dir).join(path)
    }

    /// 見えているパネルのうち、役割が `role` のもの。
    fn find(&self, role_name: &str) -> Option<Quad> {
        let quads = self.quads.lock().unwrap();
        let found = quads
            .values()
            .find(|q| q.shown() && role(q) == Some(role_name));
        if found.is_none() {
            // 見つからなければ、見えているパネルを並べて台本を直す手がかりにする。
            for q in quads.values().filter(|q| q.shown()) {
                let size = q.texture.as_ref().map(|t| (t.width, t.height));
                println!(
                    "shoot: shown {} {:?} {}m {size:?}",
                    q.key,
                    role(q),
                    q.width_m
                );
            }
        }
        found.cloned()
    }

    /// 指す: `screen` は、はめた画面の中央。指したものが動き終わるまで待つ。
    fn point(&self, what: &str) {
        let quad = self
            .find(what)
            .unwrap_or_else(|| panic!("no {what} to point at"));
        let texture = quad.texture.unwrap();
        let size = (texture.width as f32, texture.height as f32);
        let point = crate::tutorial::on_panel(
            self.emu,
            quad.pose,
            size,
            quad.width_m,
            (size.0 / 2.0, size.1 / 2.0),
        );
        self.emu.point(Some(point));
        std::thread::sleep(Duration::from_millis(800));
    }

    /// ダッシュボードのバーの、描かれた範囲の左端から `from_left`（px）の所を押す。
    fn press_bar(&self, from_left: u32) {
        let bar = self.find("dashboard").expect("the dashboard is shown");
        let texture = bar.texture.unwrap();
        let (w, h) = (texture.width, texture.height);
        let left = (0..w)
            .find(|&x| (0..h).any(|y| texture.rgba[((y * w + x) * 4 + 3) as usize] > 0))
            .expect("the bar is drawn");
        let at = ((left + from_left) as f32, h as f32 / 2.0);
        let point =
            crate::tutorial::on_panel(self.emu, bar.pose, (w as f32, h as f32), bar.width_m, at);
        crate::tutorial::click(self.emu, point);
        self.emu.point(None);
    }

    fn scene(&self, scene: &SceneShot) {
        // 指す前から見えているもの。指すと出るレーザーとカーソルは書き出さない（外してから消えるまで待つ）。
        self.emu.point(None);
        std::thread::sleep(Duration::from_millis(500));
        let mut shown: Vec<u64> = {
            let quads = self.quads.lock().unwrap();
            quads
                .iter()
                .filter(|(_, q)| q.shown())
                .map(|(id, _)| *id)
                .collect()
        };
        if let Some(what) = &scene.hover {
            self.point(what);
            // 映したばかりの画面のナビゲーションバーは、指して初めて出る。指す前になければ、指して出たものを書き出す。
            let quads = self.quads.lock().unwrap();
            let is_nav = |q: &Quad| q.shown() && role(q) == Some("nav-bar");
            if !shown.iter().any(|id| quads.get(id).is_some_and(is_nav)) {
                let nav = quads.iter().find(|(_, q)| is_nav(q));
                shown.extend(nav.map(|(id, _)| *id));
            }
        }
        self.each_look(|look| {
            let mut recorded = self.quads.lock().unwrap().clone();
            recorded.retain(|id, _| shown.contains(id));
            let frames = if scene.png.is_empty() {
                Vec::new()
            } else {
                sharp(self.remote)
            };
            let name = look.fill(&scene.out);
            write_scene(&recorded, &frames, scene, &self.out(&name));
            println!("shoot: {name} written");
        });
        self.emu.point(None);
    }

    fn panel(&self, panel: &PanelShot) {
        self.each_look(|look| {
            let quad = self
                .find(&panel.role)
                .unwrap_or_else(|| panic!("no {} is shown", panel.role));
            let image = quad.texture.unwrap();
            let image = match panel.size {
                Some(side) => {
                    let (w, h) = (image.width as f32, image.height as f32);
                    let scale = side as f32 / w.max(h);
                    let size = ((w * scale).round() as u32, (h * scale).round() as u32);
                    film::shrink(&image, size.0, size.1)
                }
                None => (*image).clone(),
            };
            film::png(&image, &self.out(&look.fill(&panel.out)));
        });
    }
}

/// 録画の途中: 別のスレッドが、コマの間隔でオーバーレイの状態を写し取る。
struct Recording<'a> {
    film: &'a Film,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Vec<BTreeMap<u64, Quad>>>,
}

impl<'a> Recording<'a> {
    fn start(film: &'a Film, quads: Quads) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let interval = Duration::from_secs_f64(1.0 / f64::from(film.fps));
        let thread = std::thread::spawn(move || {
            let mut frames = Vec::new();
            let mut next = Instant::now();
            while !stopped.load(Ordering::Relaxed) {
                frames.push(quads.lock().unwrap().clone());
                next += interval;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            frames
        });
        Self { film, stop, thread }
    }

    /// 写し取ったコマを描いて、動画（と最後のコマの画像）に書き出す。
    fn finish(self, script: &Script, look: &Look) {
        self.stop.store(true, Ordering::Relaxed);
        let frames = self.thread.join().unwrap();
        let film = self.film;
        let screen = film
            .screen
            .as_ref()
            .map(|p| film::decode(&script.dir.join(p)));
        let camera = film::Camera::new(&film.view, film.size);
        let background = film.background.get(&look.theme);
        let background =
            film::color(background.unwrap_or_else(|| panic!("no background for {}", look.theme)));
        let draw = |quads: &BTreeMap<u64, Quad>| {
            let mut layers: Vec<film::Layer> = quads
                .values()
                .filter(|q| q.shown())
                .filter_map(|q| {
                    let name = role(q)?;
                    film.panels.iter().any(|p| p == name).then_some(())?;
                    Some(match (&screen, name) {
                        (Some(image), "screen") => film::Layer {
                            quad: q,
                            image,
                            framed: true,
                        },
                        _ => film::Layer {
                            quad: q,
                            image: q.texture.as_ref()?,
                            framed: false,
                        },
                    })
                })
                .collect();
            film::draw(&camera, &mut layers, background)
        };
        let size = (film.size[0], film.size[1]);
        let out = script.dir.join(&script.out_dir);
        film::mp4(
            size,
            film.fps,
            frames.iter().map(draw),
            &out.join(look.fill(&film.out)),
        );
        if let Some(poster) = &film.poster {
            let last = frames.last().expect("nothing was recorded");
            film::webp(size, draw(last), &out.join(look.fill(poster)));
        }
        println!("shoot: {} frames", frames.len());
    }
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

/// `frames` のうち、等倍の絵 `texture` と同じ絵を [`DENSITY`] 倍で描いたもの。
fn sharp_of<'a>(frames: &'a [ui::Frame], texture: &Image) -> Option<&'a ui::Frame> {
    let k = DENSITY as u32;
    let (w, h) = (texture.width, texture.height);
    let sized = frames
        .iter()
        .filter(|f| (f.width, f.height) == (w * k, h * k));
    sized.min_by_key(|f| {
        let mut diff = 0u64;
        for y in (0..h).step_by(4) {
            for x in (0..w).step_by(4) {
                let i = ((y * w + x) * 4) as usize;
                let j = ((y * k * f.width + x * k) * 4) as usize;
                for c in 0..4 {
                    diff += u64::from(texture.rgba[i + c].abs_diff(f.rgba[j + c]));
                }
            }
        }
        diff
    })
}

/// 見えているパネルを `dir` に書き出す: 並び（`scene.json`。長さはメートル）と、`scene.png` の役割の絵（PNG）。
fn write_scene(quads: &BTreeMap<u64, Quad>, frames: &[ui::Frame], scene: &SceneShot, dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut json = String::from("[\n");
    let mut roles = Vec::new();
    for quad in quads.values().filter(|q| q.shown()) {
        let (Some(role), Some(texture)) = (role(quad), &quad.texture) else {
            continue;
        };
        assert!(
            !roles.contains(&role),
            "{}: two panels are {role}",
            dir.display()
        );
        roles.push(role);
        if scene.png.iter().any(|p| p == role) {
            let frame = sharp_of(frames, texture).unwrap_or_else(|| panic!("{role}: no window"));
            let image = Image {
                width: frame.width,
                height: frame.height,
                rgba: frame.rgba.clone(),
            };
            film::png(&image, &dir.join(format!("{role}.png")));
        }
        let (p, o) = (quad.pose.position, quad.pose.orientation);
        let height = quad
            .height_m
            .unwrap_or(quad.width_m * texture.height as f32 / texture.width as f32);
        let _ = writeln!(
            json,
            "  {{\"role\": \"{role}\", \"width\": {}, \"height\": {height}, \"position\": [{}, {}, {}], \
             \"orientation\": [{}, {}, {}, {}], \"sort\": {}}},",
            quad.width_m, p.x, p.y, p.z, o.x, o.y, o.z, o.w, quad.sort
        );
    }
    for wanted in &scene.png {
        assert!(
            roles.contains(&wanted.as_str()),
            "{}: no {wanted} is shown",
            dir.display()
        );
    }
    let json = json.trim_end_matches(",\n").to_string() + "\n]\n";
    std::fs::write(dir.join("scene.json"), json).unwrap();
}
