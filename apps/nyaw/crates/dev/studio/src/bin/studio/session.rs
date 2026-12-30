//! シナリオ手順の実行: 写し取ったパネルの姿勢から指す位置を決めてエミュレーターを操作し、設定を変え、書き出す。
//! 手順を足すときは、`studio::script::Step` に足して、[`Session::step`] に実行を書く。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kernel::vr::Vec3;
use kernel::vr::novr::Button;
use kernel::{PanelCommand, ResizeLimits, Vec2};
use preferences::Preference;
use serde::de::DeserializeOwned;
use studio::film::Composer;
use studio::roles::Roles;
use studio::script::{Look, PanelShot, Picture, SceneShot, Script, Settings, Step, Strip, Target};
use studio::{Image, Panel, Panels, media, scene};

use crate::stage::{Emu, Shared, TIMEOUT};

/// パネルの並びを書き出すピクセル倍率。論理サイズは変えずにピクセルだけを増やす。
const DENSITY: u32 = 2;
/// セットアップの「次へ」（どのページも右下。余白24 + 内側の余白24、幅は135px 以上）と、novr で「完了」の前にあるページ数。
const WIZARD_NEXT: [f32; 2] = [1040.0 / 1152.0, (864.0 - 75.0) / 864.0];
const SETUP_PAGES: usize = 5;
/// チュートリアルの案内の「次へ」（右下。余白24 + 内側の余白24、幅は135px 以上、高さ54px）。
const COACH_NEXT: [f32; 2] = [(640.0 - 98.0) / 640.0, (640.0 - 75.0) / 640.0];

pub struct Session<'a> {
    emu: Emu,
    remote: &'a Sender<ui::Remote>,
    panels: Shared,
    script: &'a Script,
    shot: usize,
    roles: Roles,
    /// この回で書き出す見た目。2つ以上なら、書き出すたびに切り替える
    looks: Vec<Look>,
    film: Option<Recording<'a>>,
    /// `open_plugin` で直前に開いたプラグインのパネル（次に別のページを開く前に閉じる）
    open_plugin_panel: Option<kernel::PanelId>,
}

impl<'a> Session<'a> {
    pub fn new(
        emu: Emu,
        remote: &'a Sender<ui::Remote>,
        panels: Shared,
        script: &'a Script,
        shot: usize,
        looks: Vec<Look>,
    ) -> Self {
        Self {
            emu,
            remote,
            panels,
            script,
            shot,
            roles: script.roles(),
            looks,
            film: None,
            open_plugin_panel: None,
        }
    }

    pub fn play(mut self) {
        if let Some(sample) = self.script.shots[self.shot].update.clone() {
            self.setup_update(sample);
        }
        let shot = &self.script.shots[self.shot];
        for step in &shot.steps {
            self.step(step);
        }
        assert!(self.film.is_none(), "{}: record without stop", shot.name);
    }

    /// バージョン情報とアップデート詳細に表示するサンプルのリリースを差し込む。
    fn setup_update(&self, sample: studio::script::SampleUpdate) {
        let release = updater::Release {
            build: u32::MAX,
            version: sample.version.clone(),
            title: sample.title.unwrap_or(sample.version),
            notes: sample.notes,
            prerelease: false,
            published_at: None,
            page: "https://github.com/nekochanfood/nyaw/releases".into(),
            installer: updater::Installer {
                name: "nyaw-setup.exe".into(),
                url: "http://127.0.0.1:1/nyaw-setup.exe".into(),
                sha256: String::new(),
                size: 100,
            },
        };
        let step = if sample.ready {
            updater::Step::Ready(PathBuf::new())
        } else {
            updater::Step::Idle
        };
        let (tx, rx) = channel();
        let _ = self.remote.send(Box::new(move |cx| {
            cx.set_global(updater::Updater {
                feed: Some(update::fake::feed("http://127.0.0.1:1")),
                found: vec![release],
                step,
                checked: true,
                ..Default::default()
            });
            cx.refresh_windows();
            let _ = tx.send(());
        }));
        rx.recv_timeout(TIMEOUT).expect("nyaw is not responding");
    }

    fn step(&mut self, step: &'a Step) {
        match step {
            Step::Setup => {
                // 最初のページは、ロゴのあと（読み込みから約4秒）まで「次へ」を隠す。
                std::thread::sleep(Duration::from_secs(6));
                for _ in 0..SETUP_PAGES {
                    self.click(&Target::At {
                        on: "wizard".into(),
                        at: WIZARD_NEXT,
                    });
                }
            }
            Step::Dashboard => {
                let open = self.find("dashboard").is_none();
                self.emu.point(None);
                for down in [true, false, true, false] {
                    self.emu.button(Button::X, down);
                    std::thread::sleep(Duration::from_millis(40));
                }
                // 開くなら、バーが出て動き終わるまで。閉じるなら、消えるまで待つ。
                if open {
                    self.settled("dashboard");
                } else {
                    let deadline = Instant::now() + TIMEOUT;
                    while self.find("dashboard").is_some() {
                        assert!(Instant::now() < deadline, "the dashboard did not close");
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
            Step::Tutorial(steps) => {
                for _ in 0..*steps {
                    self.click(&Target::At {
                        on: "coach".into(),
                        at: COACH_NEXT,
                    });
                }
            }
            Step::Press(name) => self.press_bar(name),
            Step::OpenPlugin(key) => self.open_plugin(key),
            Step::Point(target) => {
                let at = self.locate(target);
                self.emu.point(Some(at));
                std::thread::sleep(Duration::from_millis(800));
            }
            Step::Click(target) => self.click(target),
            Step::Type { on, at, ms } => {
                let panel = self.settled(on);
                let interval = Duration::from_millis(u64::from(*ms)) / at.len() as u32;
                let mut next = Instant::now();
                for &key in at {
                    self.emu.point(Some(self.on(&panel, key)));
                    std::thread::sleep(
                        (next + interval / 3).saturating_duration_since(Instant::now()),
                    );
                    self.emu.button(Button::Trigger, true);
                    // 文字キーのリピート（500ms 後）が始まる前に離す。
                    std::thread::sleep((interval / 3).min(Duration::from_millis(300)));
                    self.emu.button(Button::Trigger, false);
                    next += interval;
                    std::thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            }
            Step::Release => self.emu.point(None),
            Step::Tap(button) => {
                let button = button_of(button);
                self.emu.button(button, true);
                std::thread::sleep(Duration::from_millis(80));
                self.emu.button(button, false);
                std::thread::sleep(Duration::from_millis(500));
            }
            Step::Hold(hold) => self.emu.button(button_of(hold.button()), hold.down()),
            Step::Stick([x, y]) => self.emu.stick(Vec2::new(*x, *y)),
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
            Step::Until(role) => {
                let deadline = Instant::now() + TIMEOUT;
                while self.find(role).is_none() {
                    assert!(Instant::now() < deadline, "{role} was not shown");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            Step::Hide(role) => {
                self.command(role, true, PanelCommand::Hide(true));
                let deadline = Instant::now() + TIMEOUT;
                while self.find(role).is_some() {
                    assert!(Instant::now() < deadline, "{role} was not hidden");
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Step::Show(role) => {
                self.command(role, false, PanelCommand::Hide(false));
                self.settled(role);
            }
            Step::Resizable(role) => {
                let limits = ResizeLimits {
                    min: (320, 240),
                    max: (3840, 2160),
                    keep_aspect: false,
                };
                self.command(role, true, PanelCommand::CornerResize(Some(limits)));
            }
            Step::Set(settings) => self.set(settings),
            Step::Text(texts) => {
                for (key, text) in texts {
                    i18n::set_override(key, Box::leak(text.clone().into_boxed_str()));
                }
                self.refresh(Duration::from_millis(300));
            }
            Step::Panels => print!("{}", scene::describe(&self.snapshot(), &self.roles)),
            Step::Run(_) => unreachable!("sequences are inlined when the script is loaded"),
            Step::Scene(scene) => self.scene(scene),
            Step::Panel(panel) => self.panel(panel),
            Step::Still(picture) => self.each_look(|s, look| {
                let composer = s.composer(picture, look);
                let frame = composer.draw(&s.snapshot());
                media::still(composer.size(), frame, &s.out(look, &picture.out)).unwrap();
            }),
            Step::Record(picture) => self.start(Film::Picture(picture)),
            Step::Strip(strip) => {
                let capture = Capture::start(self, &strip.role);
                self.start(Film::Strip(strip, capture));
            }
            Step::Stop => {
                let recording = self.film.take().expect("stop without record");
                let [look] = &self.looks[..] else {
                    unreachable!("a shot with a recording runs once per look");
                };
                recording.finish(self, look);
            }
        }
    }

    /// 役割が `role` のパネルに命令 `command` を送る。見えている（`visible` でないなら最後に隠れた）パネルと重なり順
    /// （[`Panel::sort`]）が同じで、閉じておらず、今は隠れていない（`visible` でないなら隠れている）パネルを、アプリのパネルの
    /// 一覧（[`ui::PanelControl`]）から探す。
    fn command(&self, role: &str, visible: bool, command: PanelCommand) {
        let sort = (self.panels.lock().unwrap().panels.values())
            .rfind(|p| self.roles.of(p) == Some(role) && p.shown() == visible)
            .map(|p| p.sort);
        let sort = sort
            .unwrap_or_else(|| panic!("no {} {role}", if visible { "visible" } else { "hidden" }));
        let (tx, rx) = channel();
        let _ = self.remote.send(Box::new(move |cx| {
            let ctl = cx.default_global::<ui::PanelControl>();
            let ids: Vec<_> = ctl
                .panels
                .iter()
                .filter(|(_, s)| {
                    s.layer.order == sort && !s.status.closed && s.status.hidden != visible
                })
                .map(|(&id, _)| id)
                .collect();
            if let [id] = ids[..] {
                ui::command(id, command, cx);
            }
            let _ = tx.send(ids.len());
        }));
        let found = rx.recv_timeout(TIMEOUT).expect("nyaw is not responding");
        assert_eq!(found, 1, "{role}: {found} panels are drawn in order {sort}");
    }

    fn start(&mut self, film: Film<'a>) {
        assert!(self.film.is_none(), "already recording");
        self.film = Some(Recording::start(film, self.panels.clone()));
    }

    fn snapshot(&self) -> Panels {
        self.panels.lock().unwrap().panels.clone()
    }

    fn out(&self, look: &Look, pattern: &str) -> PathBuf {
        self.script.out(&look.fill(pattern))
    }

    fn composer(&self, picture: &Picture, look: &Look) -> Composer {
        Composer::new(self.script, picture, &look.theme, media::decode)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// すべてのパネルを再描画させ、`wait` だけ待つ。
    fn refresh(&self, wait: Duration) {
        let _ = self.remote.send(Box::new(|cx| cx.refresh_windows()));
        std::thread::sleep(wait);
    }

    fn set(&self, s: &Settings) {
        if let Some(clock) = &s.clock {
            i18n::set_now(Some(studio::script::clock(clock).unwrap()));
        }
        let mut changes = Vec::new();
        changes.extend((s.theme.as_deref()).map(|t| Preference::Theme(parse(&theme_id(t)))));
        changes.extend(s.lang.as_deref().map(|l| Preference::Language(parse(l))));
        changes.extend(s.wrist_design.as_deref().map(|name| {
            // 読めない名前は既定の文字盤になるので、書き間違いに気付けるよう検査する。
            let face: preferences::WristChoice = parse(name);
            assert_eq!(face.key(), name, "no watch face {name}");
            Preference::WristDesign(face)
        }));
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
                if let Preference::WristDesign(preferences::WristChoice::Plugin(face)) = &change {
                    let found = plugins::faces(cx).iter().any(|f| f.name == *face);
                    assert!(
                        found,
                        "{face} is not loaded (bundle it with --bundle-plugins)"
                    );
                }
                preferences::set(change, cx);
            }
        }));
        // テーマと言語の切り替えはフェードするので、終わるまで待つ。
        let fades = s.theme.is_some() || s.lang.is_some();
        self.refresh(Duration::from_millis(if fades { 1500 } else { 500 }));
    }

    /// 書き出す見た目ごとに `f` を呼ぶ。2つ以上なら、その見た目にしてから呼ぶ。
    fn each_look(&self, mut f: impl FnMut(&Self, &Look)) {
        let switch = |look: &Look| {
            self.set(&Settings {
                theme: Some(look.theme.clone()),
                lang: Some(look.lang.clone()),
                ..Settings::default()
            })
        };
        if let [first, _, ..] = &self.looks[..] {
            // 最初の見た目と必ず違う状態にしてから切り替え、すべてのパネルを再描画させる。
            let other = if first.theme == "dark" {
                "light"
            } else {
                "dark"
            };
            switch(&Look {
                theme: other.into(),
                lang: first.lang.clone(),
            });
        }
        for look in &self.looks {
            if self.looks.len() > 1 {
                switch(look);
            }
            f(self, look);
        }
    }

    /// 見えているパネルのうち、役割が `role` のもの。
    fn find(&self, role: &str) -> Option<Panel> {
        let board = self.panels.lock().unwrap();
        let found = board
            .panels
            .values()
            .find(|p| p.shown() && self.roles.of(p) == Some(role));
        found.cloned()
    }

    /// 役割が `role` のパネルを、動き終わる（姿勢、幅、不透明度が変わらなくなる）のを待って返す。見つからなければ、見えているパネルを並べて止める。
    fn settled(&self, role: &str) -> Panel {
        // アプリのフレームは遅いと 50ms ほど空くため、その2つ分変わらなければ動き終わったとみなす
        const STILL: Duration = Duration::from_millis(100);
        let deadline = Instant::now() + TIMEOUT;
        let mut last: Option<(Panel, Instant)> = None;
        loop {
            let now = self.find(role);
            match (&last, &now) {
                (Some((a, since)), Some(b))
                    if a.position == b.position
                        && a.orientation == b.orientation
                        && a.width_m == b.width_m
                        && a.alpha == b.alpha =>
                {
                    if since.elapsed() >= STILL {
                        return b.clone();
                    }
                }
                _ => last = now.map(|p| (p, Instant::now())),
            }
            if Instant::now() > deadline {
                let shown = scene::describe(&self.snapshot(), &self.roles);
                panic!(
                    "no {role} stays still. shown:
{shown}"
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// 指す所の、エミュレーターの画面の位置。
    fn locate(&self, target: &Target) -> Vec2 {
        self.on(&self.settled(target.role()), target.at())
    }

    /// パネルの左上を0、右下を1とした位置 `[u, v]` の、エミュレーターの画面の位置。
    fn on(&self, panel: &Panel, [u, v]: [f32; 2]) -> Vec2 {
        let height = panel.height().expect("the panel has a picture");
        let local = Vec3::new((u - 0.5) * panel.width_m, (0.5 - v) * height, 0.0);
        self.emu.project(panel.position + panel.orientation * local)
    }

    /// トリガーで押し、画面が変わり終わるのを待つ。
    fn click(&self, target: &Target) {
        self.pull(target);
        std::thread::sleep(Duration::from_millis(900));
    }

    /// 指してトリガーを引き、離す。
    fn pull(&self, target: &Target) {
        let at = self.locate(target);
        self.emu.point(Some(at));
        std::thread::sleep(Duration::from_millis(150));
        self.emu.button(Button::Trigger, true);
        std::thread::sleep(Duration::from_millis(80));
        self.emu.button(Button::Trigger, false);
    }

    /// ダッシュボードのバーのボタン `name` を、実際の描画位置（[`dashboard::bar_button_u`]）で押す。押した後は待たない
    /// （次の指す手順がパネルの動き終わりを待つ。録画では、待った分だけ、はめた画面を指してナビゲーションバーを開くのが遅れる）。
    fn press_bar(&self, name: &str) {
        // 出たり消えたりするボタン（`now-playing` やプラグインのボタン）は、描かれるまで待つ。
        let deadline = Instant::now() + TIMEOUT;
        while dashboard::bar_button_u(name).is_none() {
            assert!(
                Instant::now() < deadline,
                "dashboard button {name} was not laid out"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.settled("dashboard");
        let u = dashboard::bar_button_u(name)
            .unwrap_or_else(|| panic!("dashboard button {name} was not laid out"));
        self.pull(&Target::At {
            on: "dashboard".into(),
            at: [u, 0.5],
        });
        self.emu.point(None);
    }

    /// 読み込んだプラグイン `key` のページを開く（同じ画面サイズ 1024x768）。開いていた前の画面があれば閉じる。
    fn open_plugin(&mut self, key: &str) {
        if let Some(prev) = self.open_plugin_panel.take() {
            let _ = self.remote.send(Box::new(move |cx| {
                ui::command(prev, PanelCommand::Close, cx);
            }));
            let deadline = Instant::now() + TIMEOUT;
            while self.find("screen").is_some() {
                assert!(
                    Instant::now() < deadline,
                    "previous plugin page did not close"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let deadline = Instant::now() + TIMEOUT;
        let (opened_tx, opened_rx) = channel();
        loop {
            let wanted = key.to_string();
            let opened = opened_tx.clone();
            let (tx, rx) = channel();
            let _ = self.remote.send(Box::new(move |cx| {
                let found = plugins::list(cx).into_iter().find(|p| p.key == wanted);
                let Some(p) = found else {
                    let _ = tx.send(false);
                    return;
                };
                let ctl = cx.default_global::<ui::PanelControl>();
                let from = ctl
                    .panels
                    .keys()
                    .copied()
                    .next()
                    .unwrap_or(kernel::PanelId::default());
                let title = p.page.unwrap_or(p.name);
                let spec = plugins::page_spec(from, p.key, p.dir, title, move |id, _| {
                    let _ = opened.send(id);
                })
                .sized(Vec2::new(1.024, 0.768), (1024, 768));
                ctl.spawns.push(spec);
                let _ = tx.send(true);
            }));
            if rx.recv_timeout(TIMEOUT).expect("nyaw is not responding") {
                break;
            }
            assert!(Instant::now() < deadline, "plugin {key} was not loaded");
            std::thread::sleep(Duration::from_millis(100));
        }
        let id = opened_rx
            .recv_timeout(TIMEOUT)
            .unwrap_or_else(|_| panic!("plugin {key} page did not open"));
        self.open_plugin_panel = Some(id);
        let _ = self.settled("screen");
    }

    fn scene(&self, scene: &SceneShot) {
        // 指す前から見えているもの。指すと出るレーザーとカーソルは書き出さない（外してから消えるまで待つ）。
        self.emu.point(None);
        std::thread::sleep(Duration::from_millis(500));
        let before: Vec<u64> = self
            .snapshot()
            .iter()
            .filter(|(_, p)| p.shown())
            .map(|(id, _)| *id)
            .collect();
        let shown = match &scene.hover {
            Some(role) => {
                let at = self.locate(&Target::Center(role.clone()));
                self.emu.point(Some(at));
                std::thread::sleep(Duration::from_millis(800));
                scene::with_hovered(&before, &self.snapshot(), &self.roles)
            }
            None => before,
        };
        self.each_look(|s, look| {
            let mut panels = s.snapshot();
            panels.retain(|id, _| shown.contains(id));
            let frames = if scene.images.is_empty() {
                Vec::new()
            } else {
                sharp(s.remote)
            };
            let dir = s.out(look, &scene.out);
            scene::write(&dir, &panels, &s.roles, &scene.images, &frames, DENSITY)
                .unwrap_or_else(|e| panic!("{e}"));
            println!("studio: {} written", look.fill(&scene.out));
        });
        self.emu.point(None);
    }

    fn panel(&self, shot: &PanelShot) {
        self.each_look(|s, look| {
            let panel = s.settled(&shot.role);
            let image = panel.texture.unwrap();
            let image = match shot.size {
                Some(side) => image.fit(side),
                None => (*image).clone(),
            };
            media::lossless(&image, &s.out(look, &shot.out)).unwrap();
        });
    }
}

fn button_of(name: &str) -> Button {
    match name {
        "trigger" => Button::Trigger,
        "grab" => Button::Grab,
        "x" => Button::X,
        _ => unreachable!("checked when loaded: {name}"),
    }
}

/// シナリオに書くテーマの名前（`dark`、`light`）の、設定ファイルでの値。
pub fn theme_id(name: &str) -> String {
    format!("net.chanfoo.nyaw.theme/{name}")
}

/// シナリオの名前（`ja` など）を、設定の値にする。
fn parse<T: DeserializeOwned>(name: &str) -> T {
    toml::Value::String(name.into())
        .try_into()
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// 録画で書き出すもの: 目から見た動画（`record`）か、1枚のパネルの画像の遷移（`strip`）。
enum Film<'a> {
    Picture(&'a Picture),
    Strip(&'a Strip, Capture),
}

/// 録画の途中。`record` は、舞台がアプリのフレームごとにオーバーレイの状態を写し取る（[`crate::stage::Board::tape`]）。
/// `strip` は、別のスレッドがパネルのウィンドウをリードバックし続ける（[`Capture`]）。
struct Recording<'a> {
    film: Film<'a>,
    board: Shared,
}

/// パネルの画像: 見えているかと、ウィンドウを [`DENSITY`] 倍でリードバックした画像。
type Frames = Vec<(Instant, Option<Arc<Image>>)>;

/// `strip` のリードバック。オーバーレイの画像は、案内が暗くしたものなので使わず、ウィンドウを直接 [`DENSITY`] 倍で描画して
/// リードバックする。パネルが見えていない間は描画しない（隠れている間に描画すると、出し直したことにならず、表示アニメーションが無くなる）。
struct Capture {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Frames>,
}

impl Capture {
    /// 役割が `role` のパネルのウィンドウ（画像と同じ大きさのもの）のリードバックを開始する。
    fn start(session: &Session, role: &str) -> Self {
        let size = (session.panels.lock().unwrap().panels.values())
            .rfind(|p| session.roles.of(p) == Some(role))
            .and_then(|p| p.texture.as_ref().map(|t| (t.width, t.height)));
        let (width, height) = size.unwrap_or_else(|| panic!("no {role} was ever drawn"));
        rescale(session.remote, DENSITY as f32);
        let stop = Arc::new(AtomicBool::new(false));
        let (remote, board, roles) = (
            session.remote.clone(),
            session.panels.clone(),
            session.roles.clone(),
        );
        let role = role.to_string();
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut frames = Frames::new();
            while !flag.load(Ordering::Relaxed) {
                let shown = (board.lock().unwrap().panels.values())
                    .any(|p| p.shown() && roles.of(p) == Some(role.as_str()));
                if !shown {
                    frames.push((Instant::now(), None));
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                let (tx, rx) = channel();
                let _ = remote.send(Box::new(move |cx| {
                    use gpui::AppContext as _;
                    for handle in cx.windows() {
                        let frame = cx.update_window(handle, |_, window, cx| {
                            let size = window.viewport_size();
                            if (f32::from(size.width), f32::from(size.height))
                                != (width as f32, height as f32)
                            {
                                return None;
                            }
                            // リードバックは1回遅れのため、2回描画して現在の画像を受け取る。
                            let _ = ui::capture(window, cx);
                            ui::capture(window, cx).ok()
                        });
                        if let Ok(Some(f)) = frame {
                            let image = Image {
                                width: f.width,
                                height: f.height,
                                rgba: f.rgba,
                            };
                            let _ = tx.send(Some((Instant::now(), image)));
                            return;
                        }
                    }
                    let _ = tx.send(None);
                }));
                match rx.recv_timeout(TIMEOUT).expect("nyaw is not responding") {
                    Some((at, image)) => frames.push((at, Some(Arc::new(image)))),
                    None => panic!("no window is {width}x{height}"),
                }
            }
            frames
        });
        Self { stop, thread }
    }

    fn finish(self, remote: &Sender<ui::Remote>) -> Frames {
        self.stop.store(true, Ordering::Relaxed);
        let frames = self.thread.join().expect("the capture failed");
        rescale(remote, 1.0);
        frames
    }
}

impl<'a> Recording<'a> {
    fn start(film: Film<'a>, board: Shared) -> Self {
        if let Film::Picture(_) = film {
            board.lock().unwrap().tape = Some(Vec::new());
        }
        Self { film, board }
    }

    /// `record`: 写し取った状態を1秒あたり `fps` フレームに並べ直して描画し、動画（と最終フレームの画像）に書き出す。
    /// `strip`: リードバックした画像の、変化している区間を縦に並べて書き出す。
    fn finish(self, session: &Session, look: &Look) {
        let picture = match self.film {
            Film::Picture(picture) => picture,
            Film::Strip(strip, capture) => {
                let frames = capture.finish(session.remote);
                let start = frames.first().expect("nothing was captured").0;
                let captured = frames.iter().filter(|f| f.1.is_some()).count();
                let frames: Vec<_> = frames
                    .into_iter()
                    .map(|(at, image)| ((at - start).as_secs_f64(), image))
                    .collect();
                let image = studio::film::strip(&frames, strip.fps())
                    .unwrap_or_else(|e| panic!("{}: {e}", strip.role));
                let height = frames.iter().find_map(|f| f.1.as_ref()).unwrap().height;
                let out = session.out(look, &strip.out);
                media::still((image.width, image.height), image.rgba, &out).unwrap();
                println!(
                    "studio: {} ({} frames from {captured} captures)",
                    look.fill(&strip.out),
                    image.height / height
                );
                return;
            }
        };
        let tape = self.board.lock().unwrap().tape.take().expect("recording");
        let start = tape.first().expect("nothing was recorded").0;
        let longest = tape
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .max()
            .unwrap_or_default();
        let samples: Vec<(f64, Panels)> = tape
            .into_iter()
            .map(|(at, panels)| ((at - start).as_secs_f64(), panels))
            .collect();
        let app_frames = samples.len();
        let frames = studio::film::resample(&samples, picture.fps());
        drop(samples);
        let composer = session.composer(picture, look);
        let size = composer.size();
        let out = session.out(look, &picture.out);
        // 切り抜きやエンコードに失敗しても、公開中の動画とポスターは残す。
        let staging = out
            .parent()
            .unwrap()
            .join(format!(".studio-{}", std::process::id()));
        let video = staging.join(out.file_name().unwrap());
        media::webm(
            size,
            picture.fps(),
            frames.iter().map(|f| composer.draw(f)),
            &video,
        )
        .unwrap();
        if let Some(poster) = &picture.poster {
            let last = frames.last().expect("nothing was recorded");
            let path = session.out(look, poster);
            let tmp = staging.join(path.file_name().unwrap());
            let frame = composer.draw(last);
            if !picture.flat.is_empty() && path.extension().is_some_and(|ext| ext == "webp") {
                media::lossless(
                    &Image {
                        width: size.0,
                        height: size.1,
                        rgba: frame,
                    },
                    &tmp,
                )
                .unwrap();
            } else {
                media::still(size, frame, &tmp).unwrap();
            }
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::rename(tmp, path).unwrap();
        }
        std::fs::rename(video, out).unwrap();
        std::fs::remove_dir(staging).unwrap();
        println!(
            "studio: {} ({} frames from {app_frames} app frames, the longest app frame {longest:?})",
            look.fill(&picture.out),
            frames.len()
        );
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
                gpui_platform_windows::with_render_scale(scale, || window.resize(size));
                #[cfg(not(windows))]
                let _ = (scale, size);
            });
        }
    }));
    std::thread::sleep(Duration::from_millis(500));
}

/// すべてのパネルのウィンドウを [`DENSITY`] 倍のピクセルで描画してリードバックする。フレームループは寸法の違う画像を捨てるため、
/// ここで直接リードバックし、完了後に等倍に戻す。
fn sharp(remote: &Sender<ui::Remote>) -> Vec<Image> {
    rescale(remote, DENSITY as f32);
    let (tx, rx) = channel();
    let _ = remote.send(Box::new(move |cx| {
        use gpui::AppContext as _;
        let frames = cx.windows().into_iter().filter_map(|handle| {
            cx.update_window(handle, |_, window, cx| {
                // リードバックは1回遅れのため、2回描画して現在の画像を受け取る。
                let _ = ui::capture(window, cx);
                ui::capture(window, cx).ok()
            })
            .ok()
            .flatten()
        });
        let frames = frames.map(|f| Image {
            width: f.width,
            height: f.height,
            rgba: f.rgba,
        });
        let _ = tx.send(frames.collect::<Vec<_>>());
    }));
    let frames = rx.recv_timeout(TIMEOUT).expect("no frames");
    rescale(remote, 1.0);
    frames
}
