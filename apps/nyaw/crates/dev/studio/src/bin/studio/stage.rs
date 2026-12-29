//! 舞台: novr のエミュレーター（ウィンドウなし）で nyaw を本番と同じパネルで起動し、オーバーレイの状態を写し取りながら、
//! シナリオの手順を別のスレッドで実行する。

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::vr::novr::{Button, Emulator};
use kernel::vr::{Device, Frame, OverlayId, Vec3};
use kernel::{Config, Hand, Kernel, LodQuality, Pose, Runtime, Vec2, VrBackend, VrError};
use studio::script::{self, Look};
use studio::{Image, Panel, Panels};

use crate::session::Session;

/// エミュレーターの画面の大きさ（px）。
const SCREEN: (u32, u32) = (1280, 720);
/// 待つ操作の上限。
pub const TIMEOUT: Duration = Duration::from_secs(15);

pub type Job = Box<dyn FnOnce(&mut Emulator) + Send>;
/// 舞台とシナリオのスレッドで共有する状態。
#[derive(Default)]
pub struct Board {
    /// オーバーレイの ID ごとの最新の状態
    pub panels: Panels,
    /// 録画中なら、アプリのフレームごとに写し取った状態（そのフレームが始まった時刻と）
    pub tape: Option<Vec<(Instant, Panels)>>,
}

pub type Shared = Arc<Mutex<Board>>;

/// エミュレーターを持つ VR バックエンド。シナリオのスレッドからの操作は、メインスレッドのポーリングで実行する。
/// nyaw の操作をエミュレーターへそのまま渡しつつ、オーバーレイの状態を [`Shared`] に写す。
struct Stage {
    emu: Emulator,
    jobs: Receiver<Job>,
    /// 次のフレームの始まり（ウィンドウのあるエミュレーターと同じく、ここまで待つ）
    next: Option<Instant>,
    board: Shared,
}

impl Stage {
    fn with(&self, id: OverlayId, f: impl FnOnce(&mut Panel)) {
        f(self.board.lock().unwrap().panels.entry(id.0).or_default());
    }
}

impl VrBackend for Stage {
    fn runtime(&self) -> Runtime {
        self.emu.runtime()
    }
    fn poll(&mut self) -> Frame {
        // 前のフレームでアプリが送った状態を、録画中なら写し取る。
        let mut board = self.board.lock().unwrap();
        if board.tape.is_some() {
            let panels = board.panels.clone();
            board.tape.as_mut().unwrap().push((Instant::now(), panels));
        }
        drop(board);
        // ウィンドウのあるエミュレーターと同じ周期（約90Hz）。遅れたフレームは取り戻さない。
        let frame = Duration::from_nanos(1_000_000_000 / 90);
        let now = Instant::now();
        let next = self.next.unwrap_or(now);
        if next > now {
            std::thread::sleep(next - now);
        }
        self.next = Some(next.max(Instant::now() - frame) + frame);
        while let Ok(job) = self.jobs.try_recv() {
            job(&mut self.emu);
        }
        let frame = self.emu.poll();
        self.emu.composite();
        frame
    }
    fn compositor_time(&self) -> Duration {
        self.emu.compositor_time()
    }
    fn frame_interval(&self) -> Option<Duration> {
        self.emu.frame_interval()
    }
    fn overlay_seen(&self, id: OverlayId) -> Option<bool> {
        self.emu.overlay_seen(id)
    }
    fn create_overlay(&mut self, key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        let id = self.emu.create_overlay(key, width_m)?;
        self.with(id, |p| {
            *p = Panel {
                key: key.into(),
                width_m,
                ..Panel::default()
            }
        });
        Ok(id)
    }
    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        self.with(id, |p| {
            (p.position, p.orientation) = (pose.position, pose.orientation)
        });
        self.emu.set_overlay_pose(id, pose)
    }
    fn set_overlay_pose_relative(&mut self, _: OverlayId, _: &Device, _: Pose) -> bool {
        false
    }
    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        self.with(id, |p| p.width_m = width_m);
        self.emu.set_overlay_width(id, width_m)
    }
    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        self.with(id, |p| p.height_m = Some(height_m));
        self.emu.set_overlay_height(id, height_m)
    }
    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) -> bool {
        self.with(id, |p| p.visible = visible);
        self.emu.set_overlay_visible(id, visible)
    }
    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        self.with(id, |p| p.alpha = alpha);
        self.emu.set_overlay_alpha(id, alpha)
    }
    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        self.with(id, |p| p.sort = order);
        self.emu.set_overlay_sort(id, order)
    }
    fn destroy_overlay(&mut self, id: OverlayId) {
        self.with(id, |p| p.visible = false);
        self.emu.destroy_overlay(id)
    }
    fn submit_overlay_pixels(
        &mut self,
        id: OverlayId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> bool {
        let image = Arc::new(Image {
            width,
            height,
            rgba: rgba.to_vec(),
        });
        self.with(id, |p| p.texture = Some(image));
        self.emu.submit_overlay_pixels(id, width, height, rgba)
    }
}

/// シナリオのスレッドからエミュレーターを操作する手段。
pub struct Emu(Sender<Job>);

impl Emu {
    /// 次のポーリングで `f` を実行し、結果を待つ。
    pub fn run<R: Send + 'static>(&self, f: impl FnOnce(&mut Emulator) -> R + Send + 'static) -> R {
        let (tx, rx) = channel();
        self.0
            .send(Box::new(move |e| {
                let _ = tx.send(f(e));
            }))
            .expect("nyaw has stopped");
        rx.recv_timeout(TIMEOUT).expect("nyaw is not responding")
    }

    pub fn point(&self, at: Option<Vec2>) {
        self.run(move |e| e.point(at));
    }

    pub fn button(&self, button: Button, down: bool) {
        self.run(move |e| e.set_button(button, down));
    }

    pub fn stick(&self, value: Vec2) {
        self.run(move |e| e.set_stick(Hand::Right, value));
    }

    /// 目から見た点の、画面の位置
    pub fn project(&self, world: Vec3) -> Vec2 {
        self.run(move |e| e.project(world))
            .expect("the point is in front of the eye")
    }
}

/// 撮る1回: nyaw を起動し、シナリオの手順を順に実行する。`run` は `<シナリオファイル>|<撮影の番号>|<見た目の番号か all>`。
pub fn run(run: &str) -> ExitCode {
    let level = std::env::var("NYAW_LOG")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(logger::Level::Warn);
    let _ = logger::init(logger::Logger::new(level).sink(logger::StderrSink));
    let parts: Vec<&str> = run.split('|').collect();
    let [path, shot, look] = parts[..] else {
        panic!("bad run: {run}");
    };
    let script = script::load(Path::new(path)).unwrap_or_else(|e| panic!("{e}"));
    let index: usize = shot.parse().expect("a shot number");
    let all = script.shots[index].looks(&script);
    let looks: Vec<Look> = match look {
        "all" => all.to_vec(),
        l => vec![all[l.parse::<usize>().expect("a look number")].clone()],
    };

    let (tx, jobs) = channel();
    let panels = Shared::default();
    let stage = Stage {
        emu: Emulator::headless(SCREEN.0, SCREEN.1),
        jobs,
        next: None,
        board: panels.clone(),
    };
    desktop::show_one_screen();
    dashboard::hide_debug_menu();
    let shot = &script.shots[index];
    if let Some(apps) = &shot.apps {
        let sample = apps
            .iter()
            .enumerate()
            .map(|(i, app)| desktop::InstalledApp {
                name: app.name.clone(),
                id: format!("sample-app-{i}"),
                exe: app.exe.clone(),
                icon: None,
            })
            .collect();
        desktop::set_sample_apps(Some(sample));
    }
    if let Some(windows) = &shot.windows {
        let sample = windows
            .iter()
            .enumerate()
            .map(|(i, win)| {
                let mut source = desktop::mock::with_target(
                    desktop::mock::source(&win.title, desktop::SourceKind::Window),
                    (i + 1) as isize,
                );
                source.app = win.app.clone();
                source
            })
            .collect();
        desktop::set_sample_windows(Some(sample));
    }
    // 遠いパネルの解像度を下げない。
    let mut config = Config::default();
    config.kernel.lod_quality = LodQuality::Off;
    config.app = shot.config.clone();
    // 見た目ごとに再起動するときは、その見た目で始める。
    if let [look] = &looks[..] {
        put(
            &mut config.app,
            "design",
            "theme",
            &crate::session::theme_id(&look.theme),
        );
        put(&mut config.app, "i18n", "language", &look.lang);
    }
    if let Some(clock) = &script.clock {
        i18n::set_now(Some(script::clock(clock).expect("checked when loaded")));
    }
    let mut kernel = Kernel::with_backend(Box::new(stage) as Box<dyn VrBackend>, config);
    // 学習内容は撮影ごとに分けた LOCALAPPDATA に置く。
    if shot
        .config
        .get("keyboard")
        .and_then(|k| k.get("list"))
        .is_some()
    {
        kernel.set_ime(kernel::subsystems::ime::Ime::start());
    }
    if !shot.notifications.is_empty() {
        use kernel::subsystems::notifications::{App as NoteApp, Notification, Notifications};
        let now = std::time::SystemTime::from(i18n::now());
        let list = shot
            .notifications
            .iter()
            .enumerate()
            .map(|(i, note)| Notification {
                id: (i + 1) as u32,
                app: NoteApp {
                    id: format!("sample-note-app-{i}"),
                    name: note.app.clone(),
                    icon: None,
                },
                title: note.title.clone(),
                body: note.body.clone(),
                arrived: now
                    .checked_sub(Duration::from_secs(note.minutes_ago * 60))
                    .unwrap_or(now),
                url: None,
                actions: Vec::new(),
            })
            .collect();
        let (notifications, _rx) = Notifications::fixed(list);
        kernel.set_notifications(notifications);
    }
    if let Some(sample) = &shot.media {
        use kernel::subsystems::media::{App as MediaApp, Controls, Media, NowPlaying};
        let (art, backdrop, light) = match &sample.art {
            Some(rel) => {
                let path = script.dir.join(rel);
                let decoded = studio::media::decode(&path)
                    .unwrap_or_else(|e| panic!("failed to load sample media art: {e}"));
                let (art, backdrop, light) = kernel::subsystems::media::artwork_from_rgba(
                    decoded.width,
                    decoded.height,
                    decoded.rgba,
                )
                .expect("valid sample media art");
                (Some(art), Some(backdrop), Some(light))
            }
            None => (None, None, None),
        };
        let now = NowPlaying {
            title: sample.title.clone(),
            artist: sample.artist.clone(),
            album: sample.album.clone(),
            playing: sample.playing,
            position: Duration::from_secs(sample.position_secs),
            duration: sample.duration_secs.map(Duration::from_secs),
            at: Instant::now(),
            app: MediaApp {
                id: "sample-media-app".into(),
                name: sample.app.clone(),
                icon: None,
                exe: None,
            },
            art,
            backdrop,
            light,
            controls: Controls {
                play_pause: true,
                next: true,
                previous: true,
                seek: sample.duration_secs.is_some(),
                raise: true,
            },
            session: Default::default(),
            sessions: sample.sessions.max(1),
        };
        let (media, _rx) = Media::fixed(Some(now));
        kernel.set_media(media);
    }
    let saved = preferences::Preferences::load(kernel.app_config());
    setup_plugins(&script.dir, &shot.plugins);
    // 本番（nyaw の `src/main.rs`）と同じパネル: `wrist`（ダッシュボードと通知を含む）、指す画像、初回だけセットアップ。
    let mut specs = vec![app_shell::spec(
        &kernel.settings(),
        &saved,
        |from, opened| testing::spec(from, opened),
        |from, opened| settings::spec(from, opened),
    )];
    specs.extend(beam::specs());
    if !saved.setup_done {
        specs.push(setup::spec());
    }
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Session::new(Emu(tx), &remote, panels, &script, index, looks).play();
        }))
        .is_ok();
        *done.lock().unwrap() = Some(ok);
        quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, specs, None, hooks);
    logger::global().flush();
    match *result.lock().unwrap() {
        Some(true) => ExitCode::SUCCESS,
        Some(false) => ExitCode::FAILURE,
        None => {
            println!("studio: nyaw exited before the shot finished");
            ExitCode::FAILURE
        }
    }
}

/// nyaw を終わらせる。終わらなければ、しばらくしてプロセスごと終える。
fn quit(remote: &Sender<ui::Remote>, ok: bool) {
    let _ = remote.send(Box::new(|cx| {
        cx.default_global::<ui::PanelControl>().quit = true;
    }));
    std::thread::spawn(move || {
        std::thread::sleep(TIMEOUT);
        println!("studio: nyaw did not quit when asked, so ending the process");
        logger::global().flush();
        std::process::exit(if ok { 0 } else { 1 });
    });
}

/// 設定の表 `table` の `[section]` に `key = value` を書く。
fn put(table: &mut toml::Table, section: &str, key: &str, value: &str) {
    let section = table
        .entry(section)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let section = section.as_table_mut().expect("not a table");
    section.insert(key.into(), value.into());
}

/// 撮影に使うサンプルのプラグインを、隔離したインストール先や開発用ディレクトリーへ配置し、許可とバー固定を書く。
fn setup_plugins(script_dir: &Path, list: &[script::SamplePlugin]) {
    if list.is_empty() {
        return;
    }
    let installed = plugins::installed_dir().expect("installed plugin folder");
    let config = kernel::subsystems::os::config_dir().expect("config folder");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let dev_root = installed.parent().unwrap().join("studio-dev-plugins");
    let mut has_dev = false;
    let mut enabled: BTreeMap<String, toml::Table> = BTreeMap::new();
    let mut pinned: Vec<String> = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let src = script_dir.join(&item.path);
        let text = std::fs::read_to_string(src.join("plugin.toml"))
            .unwrap_or_else(|e| panic!("{}: {e}", src.display()));
        let manifest = plugins::Manifest::parse(&text, false)
            .unwrap_or_else(|e| panic!("{}: {e}", src.display()));
        let base = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "plugin".into());
        // 異なるパスの同名フォルダー（a/widget と b/widget など）が重ならないよう連番を付ける。
        let folder = format!("{i}-{base}");
        let dst = if item.dev {
            has_dev = true;
            dev_root.join(&folder)
        } else {
            installed.join(&folder)
        };
        copy_tree(&src, &dst);
        if !item.dev && item.enabled {
            let mut grant = toml::Table::new();
            grant.insert("dir".into(), dst.to_string_lossy().into_owned().into());
            // 許可は内容の指紋と結び付くため、コピーした内容の指紋を記録する（無いと読み込まれない）。
            let fingerprint = plugins::content_fingerprint(&dst)
                .unwrap_or_else(|e| panic!("{}: {e}", dst.display()));
            grant.insert("fingerprint".into(), fingerprint.into());
            let perms: Vec<toml::Value> = manifest
                .permissions
                .iter()
                .map(|p| toml::Value::String(p.clone()))
                .collect();
            grant.insert("permissions".into(), toml::Value::Array(perms));
            enabled.insert(manifest.id.clone(), grant);
        }
        if item.pinned {
            pinned.push(manifest.id);
        }
    }
    if has_dev {
        plugins::set_dev_dirs(vec![dev_root]);
    }
    if !enabled.is_empty() {
        let mut root = toml::Table::new();
        let mut table = toml::Table::new();
        for (id, grant) in enabled {
            table.insert(id, toml::Value::Table(grant));
        }
        root.insert("enabled".into(), toml::Value::Table(table));
        std::fs::write(
            config.join(plugins::APPROVALS_FILE),
            toml::to_string(&root).unwrap(),
        )
        .unwrap();
    }
    if !pinned.is_empty() {
        let mut root = toml::Table::new();
        let ids: Vec<toml::Value> = pinned.into_iter().map(toml::Value::String).collect();
        root.insert("pinned".into(), toml::Value::Array(ids));
        std::fs::write(
            config.join("plugin-pins.toml"),
            toml::to_string(&root).unwrap(),
        )
        .unwrap();
    }
}

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}
