//! 台本の手順の実行: 写し取ったパネルの姿勢から指す位置を決めてエミュレーターを操作し、設定を変え、書き出す。
//! 手順を足すときは、`studio::script::Step` に足して、[`Session::step`] に実行を書く。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kernel::Vec2;
use kernel::vr::Vec3;
use kernel::vr::novr::Button;
use preferences::Preference;
use serde::de::DeserializeOwned;
use studio::film::Composer;
use studio::roles::Roles;
use studio::script::{
    BAR_BUTTONS, Look, PanelShot, Picture, SceneShot, Script, Settings, Step, Target,
};
use studio::{Image, Panel, Panels, media, scene};

use crate::stage::{Emu, Shared, TIMEOUT};

/// パネルの並びを書き出す画素の倍率。論理サイズは変えずに画素だけを増やす。
const DENSITY: u32 = 2;
/// セットアップの「次へ」（どのページも右下。余白 24 + 内側の余白 24、幅は 135px 以上）と、novr で「完了」の前にあるページ数。
const WIZARD_NEXT: [f32; 2] = [1040.0 / 1152.0, (864.0 - 75.0) / 864.0];
const SETUP_PAGES: usize = 5;
/// チュートリアルの案内の「次へ」（右下。余白 24 + 内側の余白 24、幅は 135px 以上、高さ 54px）。
const COACH_NEXT: [f32; 2] = [(640.0 - 98.0) / 640.0, (640.0 - 75.0) / 640.0];

pub struct Session<'a> {
    emu: Emu,
    remote: &'a Sender<ui::Remote>,
    panels: Shared,
    script: &'a Script,
    shot: usize,
    roles: Roles,
    /// この回で書き出す見た目。2 つ以上なら、書き出すたびに切り替える
    looks: Vec<Look>,
    film: Option<Recording<'a>>,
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
        }
    }

    pub fn play(mut self) {
        let shot = &self.script.shots[self.shot];
        for step in &shot.steps {
            self.step(step);
        }
        assert!(self.film.is_none(), "{}: record without stop", shot.name);
    }

    fn step(&mut self, step: &'a Step) {
        match step {
            Step::Setup => {
                // 最初のページは、ロゴのあと（読み込みから約 4 秒）まで「次へ」を隠す。
                std::thread::sleep(Duration::from_secs(6));
                for _ in 0..SETUP_PAGES {
                    self.click(&Target::At {
                        on: "wizard".into(),
                        at: WIZARD_NEXT,
                    });
                }
            }
            Step::Dashboard => {
                self.emu.point(None);
                for down in [true, false, true, false] {
                    self.emu.button(Button::X, down);
                    std::thread::sleep(Duration::from_millis(40));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            Step::Tutorial(steps) => {
                for _ in 0..*steps {
                    self.click(&Target::At {
                        on: "coach".into(),
                        at: COACH_NEXT,
                    });
                }
            }
            Step::Press(name) => {
                let (_, from_left) = BAR_BUTTONS.iter().find(|(n, _)| n == name).unwrap();
                self.press_bar(*from_left);
            }
            Step::Point(target) => {
                let at = self.locate(target);
                self.emu.point(Some(at));
                std::thread::sleep(Duration::from_millis(800));
            }
            Step::Click(target) => self.click(target),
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
            Step::Record(picture) => {
                assert!(self.film.is_none(), "already recording");
                self.film = Some(Recording::start(picture, self.panels.clone()));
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

    fn snapshot(&self) -> Panels {
        self.panels.lock().unwrap().clone()
    }

    fn out(&self, look: &Look, pattern: &str) -> PathBuf {
        self.script.out(&look.fill(pattern))
    }

    fn composer(&self, picture: &Picture, look: &Look) -> Composer {
        Composer::new(self.script, picture, &look.theme, media::decode)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// すべてのパネルを描き直させ、`wait` だけ待つ。
    fn refresh(&self, wait: Duration) {
        let _ = self.remote.send(Box::new(|cx| cx.refresh_windows()));
        std::thread::sleep(wait);
    }

    fn set(&self, s: &Settings) {
        if let Some(clock) = &s.clock {
            i18n::set_now(Some(studio::script::clock(clock).unwrap()));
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
        // テーマと言語の切り替えはフェードするので、終わるまで待つ。
        let fades = s.theme.is_some() || s.lang.is_some();
        self.refresh(Duration::from_millis(if fades { 1500 } else { 500 }));
    }

    /// 書き出す見た目ごとに `f` を呼ぶ。2 つ以上なら、その見た目にしてから呼ぶ。
    fn each_look(&self, mut f: impl FnMut(&Self, &Look)) {
        let switch = |look: &Look| {
            self.set(&Settings {
                theme: Some(look.theme.clone()),
                lang: Some(look.lang.clone()),
                ..Settings::default()
            })
        };
        if let [first, _, ..] = &self.looks[..] {
            // 最初の見た目と必ず違う状態にしてから切り替え、すべてのパネルを描き直させる。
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
        let panels = self.panels.lock().unwrap();
        let found = panels
            .values()
            .find(|p| p.shown() && self.roles.of(p) == Some(role));
        found.cloned()
    }

    /// 役割が `role` のパネルを、動き終わるのを待って返す。見つからなければ、見えているパネルを並べて止める。
    fn settled(&self, role: &str) -> Panel {
        let deadline = Instant::now() + TIMEOUT;
        let mut last: Option<Panel> = None;
        loop {
            let now = self.find(role);
            if let (Some(a), Some(b)) = (&last, &now)
                && a.position == b.position
                && a.orientation == b.orientation
                && a.width_m == b.width_m
            {
                return b.clone();
            }
            if Instant::now() > deadline {
                let shown = scene::describe(&self.snapshot(), &self.roles);
                panic!("no {role} stays still. shown:\n{shown}");
            }
            last = now;
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// 指す所の、エミュレーターの画面の位置。
    fn locate(&self, target: &Target) -> Vec2 {
        self.on(&self.settled(target.role()), target.at())
    }

    /// パネルの左上を 0、右下を 1 とした位置 `[u, v]` の、エミュレーターの画面の位置。
    fn on(&self, panel: &Panel, [u, v]: [f32; 2]) -> Vec2 {
        let height = panel.height().expect("the panel has a picture");
        let local = Vec3::new((u - 0.5) * panel.width_m, (0.5 - v) * height, 0.0);
        self.emu.project(panel.position + panel.orientation * local)
    }

    /// トリガーで押し、画面が変わり終わるのを待つ。
    fn click(&self, target: &Target) {
        let at = self.locate(target);
        self.emu.point(Some(at));
        std::thread::sleep(Duration::from_millis(150));
        self.emu.button(Button::Trigger, true);
        std::thread::sleep(Duration::from_millis(80));
        self.emu.button(Button::Trigger, false);
        std::thread::sleep(Duration::from_millis(900));
    }

    /// ダッシュボードのバーの、描かれた範囲の左端から `from_left`（px）の所を押す。
    fn press_bar(&self, from_left: u32) {
        let bar = self.settled("dashboard");
        let texture = bar.texture.clone().unwrap();
        let left = texture.drawn_left().expect("the bar is drawn");
        let at = [(left + from_left) as f32 / texture.width as f32, 0.5];
        self.click(&Target::At {
            on: "dashboard".into(),
            at,
        });
        self.emu.point(None);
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
            let frames = if scene.png.is_empty() {
                Vec::new()
            } else {
                sharp(s.remote)
            };
            let dir = s.out(look, &scene.out);
            scene::write(&dir, &panels, &s.roles, &scene.png, &frames, DENSITY)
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
            image.write_png(&s.out(look, &shot.out)).unwrap();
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

/// 台本の名前（`dark` など）を、設定の値にする。
fn parse<T: DeserializeOwned>(name: &str) -> T {
    toml::Value::String(name.into())
        .try_into()
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// 録画の途中: 別のスレッドが、コマの間隔でオーバーレイの状態を写し取る。
struct Recording<'a> {
    picture: &'a Picture,
    stop: std::sync::Arc<AtomicBool>,
    thread: JoinHandle<Vec<Panels>>,
}

impl<'a> Recording<'a> {
    fn start(picture: &'a Picture, panels: Shared) -> Self {
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let interval = Duration::from_secs_f64(1.0 / f64::from(picture.fps()));
        let thread = std::thread::spawn(move || {
            let mut frames = Vec::new();
            let mut next = Instant::now();
            while !stopped.load(Ordering::Relaxed) {
                frames.push(panels.lock().unwrap().clone());
                next += interval;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            frames
        });
        Self {
            picture,
            stop,
            thread,
        }
    }

    /// 写し取ったコマを描いて、動画（と最後のコマの画像）に書き出す。
    fn finish(self, session: &Session, look: &Look) {
        self.stop.store(true, Ordering::Relaxed);
        let frames = self.thread.join().unwrap();
        let picture = self.picture;
        let composer = session.composer(picture, look);
        let size = composer.size();
        let out = session.out(look, &picture.out);
        media::mp4(
            size,
            picture.fps(),
            frames.iter().map(|f| composer.draw(f)),
            &out,
        )
        .unwrap();
        if let Some(poster) = &picture.poster {
            let last = frames.last().expect("nothing was recorded");
            media::still(size, composer.draw(last), &session.out(look, poster)).unwrap();
        }
        println!(
            "studio: {} ({} frames)",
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
fn sharp(remote: &Sender<ui::Remote>) -> Vec<Image> {
    rescale(remote, DENSITY as f32);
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
