//! 描き直しの重いパネルが同時に動くとき、1 フレームに重ねて描かず、どのパネルも動き続けることを、本番のフレームループで
//! 確かめる。`cargo test -p scenarios --test gpu -- --ignored draw_budget`
use crate::common;

use std::{
    process::ExitCode,
    sync::{Arc, Mutex, atomic::Ordering, mpsc::channel},
    time::{Duration, Instant},
};

use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px, rgb};
use kernel::{Config, Kernel, Pose, Vec2, VrBackend, vr::Quat, vr::Vec3};
use ui::PanelSpec;

const PANELS: usize = 4;
/// 1 枚の描画に掛ける時間。90Hz の 1 フレーム（11.1ms）に 2 枚は収まらない。
const COST: Duration = Duration::from_millis(6);
/// あるパネルが次に描かれるまでに、ほかのパネルが描いてよい回数。時間でなく回数で見るので、遅い PC でも結果は変わらない。
/// 順番に描けば `PANELS - 1` 回で、遠くの 1 枚は間引かれるフレームの分だけ多い。
const MAX_WAIT: usize = PANELS * 4;

/// 描いたパネルと、描き始めた時刻、何フレーム目か（`common::FRAMES`）。
type Renders = Arc<Mutex<Vec<(usize, Instant, usize)>>>;

struct Heavy(usize, Renders);

impl Render for Heavy {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        std::thread::sleep(COST);
        design::drive::keep_drawing(window, cx);
        let mut renders = self.1.lock().unwrap();
        renders.push((self.0, start, common::FRAMES.load(Ordering::Relaxed)));
        // 毎回違う絵にして、読み戻しと送出も通す。
        let x = (renders.len() % 300) as f32;
        div()
            .size_full()
            .bg(rgb(0x204060))
            .child(div().absolute().left(px(x)).size(px(64.)).bg(rgb(0x00ff00)))
    }
}

pub fn main() -> ExitCode {
    if !common::should_run("draw_budget") {
        return ExitCode::SUCCESS;
    }
    let mock = common::SharedMock::default();
    let kernel = Kernel::with_backend(Box::new(mock) as Box<dyn VrBackend>, Config::default());
    let renders = Renders::default();
    let panels = (0..PANELS)
        .map(|id| {
            // 最後の 1 枚は遠くに置き、距離によるフレームの間引きも通す。
            let away = if id == PANELS - 1 { 5.0 } else { 1.0 };
            let (col, row) = ((id % 2) as f32, (id / 2) as f32);
            let pose = Pose::new(
                Vec3::new((col - 0.5) * 0.4, 0.15 - row * 0.3, -1.0) * away,
                Quat::IDENTITY,
            );
            let renders = renders.clone();
            PanelSpec::root(pose, move |_, _, _| Heavy(id, renders))
                .sized(Vec2::new(0.3, 0.225), (400, 300))
                .without_animation()
                .without_nav_bar()
        })
        .collect();

    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let done = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&renders)));
        println!("draw_budget: {}", if ok.is_ok() { "ok" } else { "FAILED" });
        *done.lock().unwrap() = Some(ok.is_ok());
        common::quit(&remote, ok.is_ok());
    });
    ui::run_with(
        kernel,
        panels,
        None,
        ui::Hooks {
            remote: Some(rx),
            ..Default::default()
        },
    );
    common::exit_code("draw_budget", &result)
}

fn scenario(renders: &Renders) {
    // 起動と、時間の見積もりのない最初の描画を除く。ウィンドウは、開いたときに上限によらず 1 回ずつ描かれる。起動に掛かる時間は
    // PC によって違うので、どのパネルも数回描かれるまで待つ。
    let start = Instant::now();
    let settled = || {
        let renders = renders.lock().unwrap();
        (0..PANELS).all(|id| renders.iter().filter(|r| r.0 == id).count() > 3)
    };
    while !settled() {
        assert!(
            start.elapsed() < common::TIMEOUT * 4,
            "every panel is drawn"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let from = Instant::now();
    std::thread::sleep(Duration::from_secs(4));
    let to = Instant::now();
    let renders: Vec<_> = renders
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, start, _)| (from..to).contains(start))
        .copied()
        .collect();

    assert!(renders.len() > MAX_WAIT, "only {} draws", renders.len());
    let waits: Vec<_> = (0..PANELS)
        .map(|id| {
            let wait = renders.split(|r| r.0 == id).map(<[_]>::len).max().unwrap();
            let draws = renders.iter().filter(|r| r.0 == id).count();
            println!("panel {id}: {draws} draws, waited for at most {wait} draws of others");
            wait
        })
        .collect();
    for (id, wait) in waits.into_iter().enumerate() {
        assert!(wait <= MAX_WAIT, "panel {id} waited for {wait} draws");
    }
    let shared = renders.windows(2).filter(|w| w[0].2 == w[1].2).count();
    println!(
        "{shared} of {} draws shared a frame with another",
        renders.len()
    );
    assert_eq!(shared, 0, "two heavy panels were drawn in one frame");
}
