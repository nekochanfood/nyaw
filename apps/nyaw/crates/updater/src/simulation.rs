//! デバッグ画面で実際の更新状態を退避する。終了時にタイマーも破棄する。
use super::*;

struct Simulation {
    saved: Updater,
    task: Option<gpui::Task<()>>,
}

impl gpui::Global for Simulation {}

pub fn simulating(cx: &App) -> bool {
    cx.has_global::<Simulation>()
}

pub fn simulate(title: String, notes: String, cx: &mut App) {
    if simulating(cx) {
        stop(cx);
        return;
    }
    if !matches!(state(cx).step, Step::Idle) {
        return;
    }
    let saved = cx.remove_global::<Updater>();
    let release = Release {
        build: u32::MAX,
        version: "2099.0.1-demo".into(),
        title,
        notes,
        prerelease: false,
        published_at: None,
        page: String::new(),
        installer: Installer {
            name: String::new(),
            url: String::new(),
            sha256: String::new(),
            size: 100,
        },
    };
    cx.set_global(Updater {
        build: saved.build,
        // 確認もダウンロードも通信しない（`simulating` で分ける）。画面の表示を実際の状態に揃えるために残す。
        feed: saved.feed.clone(),
        dir: PathBuf::new(),
        launch: |_, _| unreachable!("simulation cannot run an installer"),
        found: vec![release],
        downloaded: None,
        step: Step::Idle,
        checked: true,
        error: None,
        incomplete_attempt: None,
        reveal: false,
    });
    cx.set_global(Simulation { saved, task: None });
    auto_update(cx);
}

pub(super) fn stop(cx: &mut App) {
    let sim = cx.remove_global::<Simulation>();
    cx.set_global(sim.saved);
    cx.default_global::<ui::notification::UpdateNotice>().0 = None;
}

pub(super) fn download(installer: Installer, progress: Arc<AtomicU64>, cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        for n in 1..=100 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            progress.store(n, std::sync::atomic::Ordering::Relaxed);
        }
        cx.update(|cx| {
            let u = cx.global_mut::<Updater>();
            u.downloaded = Some((installer, PathBuf::new()));
            u.step = Step::Idle;
            auto_update(cx);
        })
    });
    cx.global_mut::<Simulation>().task = Some(task);
}

pub(super) fn apply(cx: &mut App) {
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(|cx| {
            cx.global_mut::<Updater>().step = Step::Ready(PathBuf::new());
            ui::notification::update_ready(cx);
        })
    });
    cx.global_mut::<Simulation>().task = Some(task);
}
