//! E2E: 本番のフレームループ（`ui::run_with`）で実物のダッシュボードを描き、バーに固定したプラグイン（例の数を数えるページ）の
//! ボタンを押したときと同じくページをはめて、バーとページを実 GPU で描画できることを確認する。続けて、
//! 同梱の再生中の画面のプラグインを、サンプルの曲で開いて描画する。
//!
//! 画像を `target/tmp/dashboard-plugin-*.bmp` に書き出す。`--ignored` のときのみ実行する。

use crate::common;

use gpui::AppContext as _;

use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::Driven;
use dashboard::{Dashboard, Page};
use kernel::{Kernel, VrBackend};

const SCREEN: (u32, u32) = (1280, 720);
const COUNTER: &str = "net.chanfoo.nyaw.example.counter";
const NOW_PLAYING: &str = "net.chanfoo.nyaw.extras.now-playing";

pub fn main() -> ExitCode {
    if !common::should_run("dashboard_plugin") {
        return ExitCode::SUCCESS;
    }
    let (backend, _emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let mut kernel =
        Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, Default::default());
    // フレームループは毎フレーム、再生中のメディアを Kernel から写すため、サンプルの曲は Kernel に固定する。
    let (media, _commands) = kernel::subsystems::media::Media::fixed(Some((*song()).clone()));
    kernel.set_media(media);
    let summon: dashboard::Summon = |from, opened| {
        ui::PanelSpec::spawn(from, |id, _, cx| {
            opened(id, cx);
            testing::Testing::new(id)
        })
    };
    let mut panels = vec![dashboard::spec(|_, _| {}, summon, summon, false)];
    panels.extend(beam::specs());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&remote))).is_ok();
        println!("dashboard_plugin: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: false,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("dashboard_plugin", &result)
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

/// プラグイン `key` のページ。
fn plugin(key: &'static str, cx: &gpui::App) -> Page {
    let found = plugins::list(cx).into_iter().find(|p| p.key == key);
    Page::Plugin {
        key: key.into(),
        dir: found.expect("the plugin is loaded").dir,
    }
}

fn dashboard(cx: &mut gpui::App) -> gpui::Entity<Dashboard> {
    cx.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ui::PanelRoot>())
        .find_map(|w| {
            w.read(cx)
                .ok()
                .and_then(|r| r.view().downcast::<Dashboard>().ok())
        })
        .expect("the dashboard")
}

/// バーとプラグインのページのウィンドウ（見つかったものだけ）。
fn windows(cx: &mut gpui::App) -> Vec<(&'static str, gpui::AnyWindowHandle)> {
    let roots: Vec<_> = (cx.windows().into_iter())
        .filter_map(|w| w.downcast::<ui::PanelRoot>())
        .collect();
    let mut found = Vec::new();
    for w in roots {
        let Ok(view) = w.read(cx).map(|r| r.view()) else {
            continue;
        };
        let page = view.clone().downcast::<plugins::PluginPage>().is_ok();
        if view.downcast::<Dashboard>().is_ok() {
            found.push(("bar", w.into()));
        } else if page {
            found.push(("page", w.into()));
        }
    }
    found
}

/// フレームループのタスクで、バーとページを1枚ずつ撮る（`Remote` の中ではパネルを更新中のため描画できない）。
fn capture(remote: &Sender<ui::Remote>) -> Vec<(&'static str, ui::Frame)> {
    let shots = Arc::new(Mutex::new(Vec::new()));
    let out = shots.clone();
    on_app(remote, move |cx| {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            for (name, h) in cx.update(windows) {
                let shot =
                    cx.update(|cx| cx.update_window(h, |_, window, cx| ui::capture(window, cx)));
                if let Ok(Ok(f)) = shot {
                    out.lock().unwrap().push((name, f));
                }
            }
        })
        .detach();
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while shots.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    shots.lock().unwrap().clone()
}

fn scenario(remote: &Sender<ui::Remote>) {
    // フレームループが回り出すまで待つ（`dashboard_real` と同じ）。
    std::thread::sleep(Duration::from_secs(2));
    on_app(remote, |cx| {
        let example = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../plugins/examples/counter"
        );
        plugins::load_now(std::path::Path::new(example), plugins::Source::Dev, cx);
        plugins::pin(COUNTER, true, cx);
        plugins::load_extras(cx);
        let bar = dashboard(cx);
        bar.update(cx, |_, cx| cx.notify());
    });
    std::thread::sleep(Duration::from_millis(1500));
    // バーのボタンを押したときと同じく、ページを開いてはめる。
    on_app(remote, |cx| {
        let bar = dashboard(cx);
        let page = plugin(COUNTER, cx);
        bar.update(cx, |d, cx| d.toggle(page, cx));
    });
    std::thread::sleep(Duration::from_millis(1500));
    let (current, page) = on_app(remote, |cx| {
        let bar = dashboard(cx);
        (bar.read(cx).current(cx), plugin(COUNTER, cx))
    });
    assert_eq!(current, Some(page), "the page is docked");
    save(capture(remote), "dashboard-plugin");
    // 開いているページのボタンをもう一度押したときと同じく、閉じる。続けて、再生中の画面を開く。
    on_app(remote, |cx| {
        let bar = dashboard(cx);
        let page = plugin(COUNTER, cx);
        bar.update(cx, |d, cx| d.toggle(page, cx));
        let page = plugin(NOW_PLAYING, cx);
        bar.update(cx, |d, cx| d.toggle(page, cx));
    });
    // 滑り込みが収まるまで待つ。
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        on_app(remote, |_| dashboard::bar_button_u(NOW_PLAYING)).is_some(),
        "the now playing button is on the bar"
    );
    let (current, page) = on_app(remote, |cx| {
        (dashboard(cx).read(cx).current(cx), plugin(NOW_PLAYING, cx))
    });
    assert_eq!(current, Some(page), "the now playing page is docked");
    save(capture(remote), "dashboard-now-playing");
}

/// サンプルの曲（ジャケットは色の段階）。
fn song() -> Arc<kernel::subsystems::media::NowPlaying> {
    use kernel::subsystems::media;
    let size = 64u32;
    let rgba: Vec<u8> = (0..size * size)
        .flat_map(|i| {
            let (x, y) = (i % size, i / size);
            [(x * 4) as u8, (y * 4) as u8, 160, 255]
        })
        .collect();
    let image = media::Image {
        width: size,
        height: size,
        rgba: rgba.into(),
    };
    Arc::new(media::NowPlaying {
        title: "Sample Song".into(),
        artist: "Sample Artist".into(),
        album: "Album".into(),
        playing: true,
        position: Duration::from_secs(65),
        duration: Some(Duration::from_secs(200)),
        at: std::time::Instant::now(),
        app: media::App {
            id: "Player.exe".into(),
            name: "Player".into(),
            icon: None,
            exe: None,
        },
        art: Some(image.clone()),
        backdrop: Some(image),
        light: Some(false),
        controls: media::Controls {
            play_pause: true,
            next: true,
            previous: true,
            seek: true,
            raise: true,
        },
        session: Default::default(),
        sessions: 2,
    })
}

/// バーとページの画像を `<prefix>-<名前>.bmp` に書き出し、何か描画できていることを確認する。
fn save(shots: Vec<(&'static str, ui::Frame)>, prefix: &str) {
    let names: Vec<_> = shots.iter().map(|(n, _)| *n).collect();
    assert!(
        names.contains(&"bar") && names.contains(&"page"),
        "{names:?}"
    );
    for (name, frame) in &shots {
        crate::dashboard_real::save(frame, &format!("{prefix}-{name}.bmp"));
        // 何か描画されている（背景色だけではない）。
        let first = &frame.rgba[..4];
        let varied = frame.rgba.as_chunks::<4>().0.iter().any(|p| p != first);
        assert!(varied, "{name} is blank");
    }
}
