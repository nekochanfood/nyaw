//! 触らずに置いたとき、パネルが再描画されないこと（イベントのときだけ描画すること）を確認する。
//! `cargo test -p scenarios --test gpu -- --ignored redraw_idle`
use crate::common;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::Driven;
use dashboard::{Dashboard, Page};
use kernel::{Kernel, PanelId, VrBackend};

const SCREEN: (u32, u32) = (1280, 720);
const SETTLE: Duration = Duration::from_secs(8);
const WINDOW: Duration = Duration::from_secs(10);

type Snapshot = BTreeMap<PanelId, (u64, bool, bool)>;

pub fn main() -> ExitCode {
    if !common::should_run("redraw_idle") {
        return ExitCode::SUCCESS;
    }
    let (backend, emu) = Driven::headless(SCREEN.0, SCREEN.1);
    let _ = &emu;
    let kernel = Kernel::with_backend(Box::new(backend) as Box<dyn VrBackend>, Default::default());
    let mut panels = vec![dashboard::spec(
        |_, _| {},
        |from, opened| settings::spec(from, opened),
        |from, opened| testing::spec(from, move |id, cx| opened(id, cx)),
        false,
    )];
    panels.extend(beam::specs());
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&remote))).is_ok();
        println!("redraw_idle: {}", if ok { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
    });
    let hooks = ui::Hooks {
        remote: Some(rx),
        hide_profiler: true,
    };
    ui::run_with(kernel, panels, None, hooks);
    common::exit_code("redraw_idle", &result)
}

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

fn snapshot(remote: &Sender<ui::Remote>) -> Snapshot {
    on_app(remote, |cx| {
        let panels = &cx.default_global::<ui::PanelControl>().panels;
        panels
            .iter()
            .map(|(id, s)| (*id, (s.drawn, false, s.live)))
            .collect()
    })
}

fn open(remote: &Sender<ui::Remote>, page: Page) {
    on_app(remote, move |cx| {
        let bar = cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<ui::PanelRoot>())
            .find_map(|w| {
                w.read(cx)
                    .ok()
                    .and_then(|r| r.view().downcast::<Dashboard>().ok())
            })
            .expect("the dashboard");
        bar.update(cx, |d, cx| d.toggle(page, cx));
    });
}

fn scenario(remote: &Sender<ui::Remote>) {
    std::thread::sleep(Duration::from_secs(3));
    let mut known = snapshot(remote);
    let mut names: BTreeMap<PanelId, String> = BTreeMap::new();
    for &id in known.keys() {
        names.insert(id, "(startup)".into());
    }
    // イベントでは描画されること: ビューの `cx.notify()`（`ui::notify` なし）で、すぐ再描画される。
    std::thread::sleep(SETTLE);
    let quiet0 = snapshot(remote);
    std::thread::sleep(Duration::from_millis(500));
    let before = snapshot(remote);
    let idle: u64 = before
        .iter()
        .map(|(id, v)| v.0 - quiet0.get(id).map_or(0, |b| b.0))
        .sum();
    println!("redraw_idle: untouched -> {idle} draws within 0.5s");
    on_app(remote, |cx| {
        let bar = cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<ui::PanelRoot>())
            .find_map(|w| {
                w.read(cx)
                    .ok()
                    .and_then(|r| r.view().downcast::<Dashboard>().ok())
            })
            .expect("the dashboard");
        bar.update(cx, |_, cx| cx.notify());
    });
    std::thread::sleep(Duration::from_millis(500));
    let after = snapshot(remote);
    let drew: u64 = after
        .iter()
        .map(|(id, v)| v.0 - before.get(id).map_or(0, |b| b.0))
        .sum();
    println!("redraw_idle: view cx.notify() -> {drew} draws within 0.5s");
    for (id, v) in &after {
        let n = v.0 - before.get(id).map_or(0, |b| b.0);
        if n > 0 {
            println!("redraw_idle:   notify -> panel {id}: {n} draws");
        }
    }
    // 通知したダッシュボード（パネル0）が再描画されること（他のパネルの描画で通らないよう、そのパネルの数で確認する）。
    let bar = after.get(&0).map_or(0, |v| v.0) - before.get(&0).map_or(0, |v| v.0);
    assert!(bar >= 1, "a notified view is redrawn");
    // 同じ通知を、再描画要求つき（`ui::notify` 相当）でも。
    for label in ["ui::notify-like", "cx.notify() again"] {
        std::thread::sleep(SETTLE);
        let before = snapshot(remote);
        let with_request = label.starts_with("ui::");
        on_app(remote, move |cx| {
            let bar = cx
                .windows()
                .into_iter()
                .filter_map(|w| w.downcast::<ui::PanelRoot>())
                .find_map(|w| {
                    w.read(cx)
                        .ok()
                        .and_then(|r| r.view().downcast::<Dashboard>().ok())
                })
                .expect("the dashboard");
            bar.update(cx, |_, cx| cx.notify());
            if with_request {
                ui::redraw(0, cx);
            }
        });
        std::thread::sleep(Duration::from_millis(1500));
        let after = snapshot(remote);
        let n = after.get(&0).map_or(0, |v| v.0) - before.get(&0).map_or(0, |v| v.0);
        println!("redraw_idle: {label} -> panel 0: {n} draws within 1.5s");
        assert!(n >= 1, "{label}: a notified view is redrawn");
    }
    let steps: [(&str, Option<Page>); 6] = [
        ("bar only", None),
        ("+ QuickSettings", Some(Page::QuickSettings)),
        ("+ Launcher", Some(Page::Launcher)),
        ("+ NowPlaying", Some(Page::NowPlaying)),
        ("+ Settings", Some(Page::Settings)),
        ("+ Debug", Some(Page::Debug)),
    ];
    for (label, page) in steps {
        if let Some(page) = page {
            open(remote, page);
        }
        std::thread::sleep(SETTLE);
        let now = snapshot(remote);
        for id in now.keys() {
            names.entry(*id).or_insert_with(|| label.to_string());
        }
        let _ = &mut known;
        let a = snapshot(remote);
        std::thread::sleep(WINDOW);
        let b = snapshot(remote);
        println!("redraw_idle: === {label} ({}s untouched)", WINDOW.as_secs());
        for (id, (drawn, still, live)) in &b {
            let before = a.get(id).map_or(0, |v| v.0);
            let per_sec = (*drawn - before) as f64 / WINDOW.as_secs_f64();
            // 触らない間は描画しない（アニメーション終了時の1回などは許す）。
            assert!(
                (*drawn - before) <= 2,
                "{label}: panel {id} [{}] redrew {} times while untouched",
                names[id],
                *drawn - before
            );
            if per_sec > 0.0 {
                println!(
                    "redraw_idle:   panel {id:>2} [{}] {per_sec:.1} draws/s still={still} live={live}",
                    names[id]
                );
            }
        }
        known = b;
    }
}
