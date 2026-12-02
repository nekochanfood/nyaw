//! ウェブサイトの機能のページの絵: アプリを操作して画面を進め、パネルの画素をテーマと言語ごとに
//! `apps/web/public/features/<テーマ>-<言語>/<名前>.png` へ書き出す（背景は透明）。時計は止め、通知は見本を渡し、
//! バーには実在のアプリのウィンドウを並べる（アプリが入っていなければ失敗する）。手順は `apps/web/AGENT.md` の
//! 「アプリのキャプチャ」。
//! `cargo test -p ui --test gpu -- --ignored site` で実行する。

use crate::common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone};
use common::Driven;
use kernel::desktop::{self, InstalledApp, InstalledApps, Source, Sources};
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

/// 書き出す絵の組。GPUI のアプリは 1 プロセスで 1 回しか起動できず、配信や通知はやり直せないので、組と言語ごとに
/// 別のケースにする（`main.rs`）。
#[derive(Clone, Copy, PartialEq)]
pub enum Shot {
    /// Chrome のゲストのウィンドウを配信してバーに付けた姿と、そのときのバー。
    Mirroring,
    /// 通知センターをバーに付けた姿と、そのときのバー。
    Notifications,
    /// 腕時計の文字盤。
    Wrist,
}

/// 時計を止める日時（土曜日の 10:09:36。アナログの文字盤で針が数字に重ならない）。
fn fixed_time() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 5, 10, 9, 36).unwrap()
}

/// バーに並べるアプリ: 開き方（URL か、インストールされているアプリの名前の先頭）と、ウィンドウの実行ファイル名。
/// 絵ごとに替える。
const BAR_APPS: [(Shot, &[(&str, &str)]); 2] = [
    (
        Shot::Mirroring,
        &[("spotify:", "Spotify.exe"), ("discord://", "Discord.exe")],
    ),
    (
        Shot::Notifications,
        &[
            ("steam://open/main", "steamwebhelper.exe"),
            ("OBS Studio", "obs64.exe"),
        ],
    ),
];

/// Chrome のゲストのウィンドウで開くページと、ウィンドウの大きさ（配信の画面と同じ 4:3）。
const CHROME_PAGE: &str = "https://nyaw.chanfoo.net/en/docs/installation";
const CHROME_SIZE: (u32, u32) = (1280, 960);

pub fn main(language: Language, shot: Shot) -> ExitCode {
    if !common::should_run("site") {
        return ExitCode::SUCCESS;
    }
    ui::clock::fix(fixed_time());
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
            scenario(&emu, &remote, &quads, language, shot)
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

/// 通知センターに並べる見本の通知（届いた順）。アプリの名前とアイコンは、インストールされているアプリのもの。人の名前は
/// nekochanfood にする。
fn samples(language: Language) -> Vec<Notification> {
    let ja = language == Language::JA;
    let list = [
        // Chrome が中継するサイトの通知（動画の公開）。2 行目はサイト。
        (
            "Google Chrome",
            if ja {
                "nekochanfood さんが動画を公開しました"
            } else {
                "nekochanfood uploaded a video"
            },
            if ja {
                "VR デスクツアー 2026
youtube.com"
            } else {
                "VR desk tour 2026
youtube.com"
            },
            25,
        ),
        // メールの着信。題名は差出人、本文は件名。
        (
            "Thunderbird",
            "nekochanfood",
            if ja {
                "週末の写真を共有します"
            } else {
                "Photos from the weekend"
            },
            9,
        ),
        (
            "Discord",
            "nekochanfood",
            if ja {
                "今夜のワールド、21時からだけど来る？"
            } else {
                "Joining the world tonight? We start at 9."
            },
            2,
        ),
    ];
    let apps = installed_apps();
    (1..)
        .zip(list)
        .map(|(id, (app, title, body, minutes))| {
            let app = find_app(&apps, app);
            Notification {
                id,
                app: NotificationApp {
                    icon: desktop::app_icon(&app.id),
                    id: app.id,
                    name: app.name,
                },
                title: title.into(),
                body: body.into(),
                arrived: (fixed_time() - chrono::Duration::minutes(minutes)).into(),
                url: None,
                actions: Vec::new(),
            }
        })
        .collect()
}

fn installed_apps() -> Vec<InstalledApp> {
    let pending = InstalledApps::refresh().expect("cannot list installed apps");
    loop {
        if let Some(apps) = pending.poll() {
            return apps.expect("cannot list installed apps");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 名前が `name` で始まるアプリ。絵に出すアプリが入っていなければ書き出せない。
fn find_app(apps: &[InstalledApp], name: &str) -> InstalledApp {
    apps.iter()
        .find(|a| a.name.starts_with(name))
        .unwrap_or_else(|| panic!("install {name} to write the website's pictures"))
        .clone()
}

/// `found` に当たるウィンドウが出るまで待つ。
fn wait_window(what: &str, found: impl Fn(&Source) -> bool) -> Source {
    for _ in 0..120 {
        let pending = Sources::refresh().expect("cannot list windows");
        let sources = loop {
            if let Some(sources) = pending.poll() {
                break sources.expect("cannot list windows");
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if let Some(source) = sources.into_iter().find(|s| found(s)) {
            return source;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("no window of {what}");
}

/// ダッシュボードで `source` を配信する（`docked` ならバーに付ける）。
fn mirror(remote: &Sender<ui::Remote>, source: Source, docked: bool) {
    let _ = remote.send(Box::new(move |cx| {
        let dashboard = cx.windows().into_iter().find_map(|handle| {
            let root = handle.downcast::<ui::PanelRoot>()?;
            let view = root.read(cx).ok()?.view();
            view.downcast::<dashboard::Dashboard>().ok()
        });
        let dashboard = dashboard.expect("the dashboard is open");
        dashboard.update(cx, |d, cx| d.mirror(source, docked, cx));
    }));
    std::thread::sleep(Duration::from_secs(2));
}

/// バーに付いた配信が、ウィンドウの絵を送り始めるまで待つ。画面がロックされていると、キャプチャは始まらない。
fn wait_streaming(remote: &Sender<ui::Remote>) {
    for _ in 0..30 {
        let (tx, rx) = channel();
        let _ = remote.send(Box::new(move |cx| {
            let streaming = ui::docked(cx).is_some_and(|id| {
                cx.global::<ui::PanelControl>()
                    .panels
                    .get(&id)
                    .is_some_and(|p| matches!(p.status.desktop, Some(desktop::Status::Streaming)))
            });
            let _ = tx.send(streaming);
        }));
        if rx.recv_timeout(common::TIMEOUT).expect("no answer") {
            // 最初の絵が届くのを待つ。
            std::thread::sleep(Duration::from_secs(2));
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("the window is not mirrored: unlock the desktop to write the website's pictures");
}

/// Chrome をゲストで、英語の表示で開く。ユーザーの Chrome とは別のプロファイルの場所を使い、別のプロセスにする。
fn open_chrome() -> std::process::Child {
    let program = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let profile = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/site-chrome");
    let _ = std::fs::remove_dir_all(&profile);
    std::process::Command::new(Path::new(&program).join(r"Google\Chrome\Application\chrome.exe"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--guest",
            "--lang=en-US",
            "--accept-lang=en-US",
            "--no-first-run",
        ])
        .args(["--no-default-browser-check", "--window-position=0,0"])
        .arg(format!("--window-size={},{}", CHROME_SIZE.0, CHROME_SIZE.1))
        .arg(CHROME_PAGE)
        .spawn()
        .expect("install Google Chrome to write the website's pictures")
}

fn scenario(
    emu: &common::Emu,
    remote: &Sender<ui::Remote>,
    quads: &Quads,
    language: Language,
    shot: Shot,
) {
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
    // 案内を最後まで進めて閉じる（案内の間は、バーのボタンが囲まれる）。
    crate::tutorial::pass_setup(emu);
    crate::tutorial::open_dashboard(emu);
    for (_, spot) in crate::tutorial::STEPS {
        crate::tutorial::click(emu, crate::tutorial::forward(emu, spot));
    }
    emu.point(None);
    if shot == Shot::Wrist {
        for design in WRIST_DESIGNS {
            let _ = remote.send(Box::new(move |cx| {
                preferences::set(Preference::WristDesign(design), cx);
            }));
            shoot("wrist", &[("wrist", &format!("wrist-{}", design.key()))]);
        }
        return;
    }
    let apps = installed_apps();
    let bar = BAR_APPS.iter().find(|(s, _)| *s == shot).unwrap().1;
    for (open, exe) in bar {
        if open.contains(':') {
            // URL はシェルに開かせる（常駐しているアプリも、ウィンドウを出す）。
            let _ = std::process::Command::new("explorer").arg(open).status();
        } else {
            desktop::launch(&find_app(&apps, open).id).expect("cannot open the app");
        }
        let window = wait_window(exe, |s| {
            s.app
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(exe))
        });
        mirror(remote, window, false);
    }
    match shot {
        Shot::Mirroring => {
            let mut chrome = open_chrome();
            let page = wait_window("Chrome", |s| {
                s.app
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case("chrome.exe"))
                    && s.name.contains("nyaw")
            });
            // ページを読み終えるのを待つ。
            std::thread::sleep(Duration::from_secs(5));
            mirror(remote, page, true);
            wait_streaming(remote);
            shoot(
                "mirroring",
                &[("dashboard", "mirroring-bar"), ("mirroring", "mirroring")],
            );
            let _ = chrome.kill();
            let _ = chrome.wait();
        }
        Shot::Notifications => {
            press_clock(emu, quads);
            shoot(
                "quick-settings",
                &[
                    ("dashboard", "notifications-bar"),
                    ("quick-settings", "notifications"),
                ],
            );
        }
        Shot::Wrist => unreachable!(),
    }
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
        if let Some(other) = found.next() {
            let size = |q: &Quad| q.texture.as_ref().map(|t| (t.0, t.1));
            panic!(
                "{look}/{moment}: two panels are {want} ({} {:?}, {} {:?})",
                quad.key,
                size(quad),
                other.key,
                size(other)
            );
        }
        let texture = quad.texture.as_ref().unwrap();
        // 配信の絵はウィンドウの画素をそのまま送っている（GPUI のウィンドウはない）。
        let streamed;
        let frame = if *want == "mirroring" {
            streamed = ui::Frame {
                width: texture.0,
                height: texture.1,
                rgba: texture.2.clone(),
            };
            &streamed
        } else {
            sharp_of(frames, texture).unwrap_or_else(|| panic!("{want}: no window"))
        };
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
