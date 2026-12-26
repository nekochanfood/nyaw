//! 本番の描画ループで、キーボード画面を追加した後も描画と操作が継続することを確認する。
use crate::{common, keyboard_shots::keys_drawn};

use common::SharedMock;
use kernel::{Kernel, Pose, VrBackend};
use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex,
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};
use ui::{PanelControl, PanelSpec};

pub(crate) fn save(texture: &kernel::vr::mock::MockTexture, name: &str) {
    let mut bmp = vec![0u8; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54 + texture.rgba.len() as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&texture.width.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-(texture.height as i32)).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
    for p in texture.rgba.as_chunks::<4>().0 {
        bmp.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join(name), bmp).unwrap();
}

pub(crate) fn wait(step: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "keyboard scenario timed out: {step}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) fn on_app<R: Send + 'static>(
    remote: &Sender<ui::Remote>,
    f: impl FnOnce(&mut gpui::App) -> R + Send + 'static,
) -> R {
    on_app_within(remote, Instant::now() + Duration::from_secs(10), f)
        .expect("UI thread stopped responding")
}

/// [`on_app`] と同じく UI のスレッドで `f` を実行し、答えを期限 `deadline` まで待つ。間に合わなければ `None`。
/// 残りの時間は待ち始める直前に測る（すでに期限を過ぎていれば待たない）。
pub(crate) fn on_app_within<R: Send + 'static>(
    remote: &Sender<ui::Remote>,
    deadline: Instant,
    f: impl FnOnce(&mut gpui::App) -> R + Send + 'static,
) -> Option<R> {
    let (tx, rx) = channel();
    remote
        .send(Box::new(move |cx| {
            // 待つ側が先に諦めた後の答えは捨てる。
            let _ = tx.send(f(cx));
        }))
        .unwrap();
    let left = deadline.checked_duration_since(Instant::now())?;
    rx.recv_timeout(left).ok()
}

pub fn main() -> ExitCode {
    if !common::should_run("keyboard") {
        return ExitCode::SUCCESS;
    }
    let mock = SharedMock::default();
    let observer = mock.0.clone();
    let mut config = kernel::Config::default();
    config.kernel.pointer_mode = Some(kernel::PointerMode::Mouse);
    config.overlay.pointer_smoothing = Some(0.);
    let kernel = Kernel::with_backend(Box::new(mock.clone()) as Box<dyn VrBackend>, config);
    let panels = vec![
        PanelSpec::root(
            Pose::new(common::PANEL_POS, Default::default()),
            |id, _, _| testing::Testing::new(id),
        )
        .sized(testing::TESTING_SIZE, testing::TESTING_PX)
        // PanelId と開いているパネル数をカウントするため、ナビゲーションバー（これもパネル）は付与しない。
        .without_nav_bar(),
    ];
    let (remote, rx) = channel::<ui::Remote>();
    let result: Arc<Mutex<Option<bool>>> = Arc::default();
    let out = result.clone();
    std::thread::spawn(move || {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::thread::sleep(Duration::from_secs(1));
            on_app(&remote, |cx| {
                cx.default_global::<PanelControl>()
                    .spawns
                    .push(testing::KeyboardTest::spec(0).without_nav_bar());
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let dimensions = observer
                    .lock()
                    .unwrap()
                    .overlays
                    .get(1)
                    .and_then(|p| p.texture.as_ref())
                    .map(|t| (t.width, t.height));
                if dimensions == Some((1600, 1100)) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "keyboard never produced a frame: {dimensions:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(on_app(&remote, |cx| cx.global::<PanelControl>().open), 2);
            on_app(&remote, |cx| {
                ui::keyboard::show_keyboard(1, ui::keyboard::KeyboardMode::Persistent, cx)
            });
            // 初回のローディング画像ではなく、実際のキーを描画した画像が届くまで待つ（配列読み込みの速さによらない）。
            wait("keyboard keys drawn", || {
                observer
                    .lock()
                    .unwrap()
                    .overlays
                    .get(2)
                    .and_then(|p| p.texture.as_ref())
                    .is_some_and(|t| (t.width, t.height) == (1264, 464) && keys_drawn(t))
            });
            // キーが現れる変化が終わってから、ホバー前の色を採る。
            std::thread::sleep(Duration::from_millis(500));
            let (pose, width_m) = {
                let m = observer.lock().unwrap();
                save(m.overlays[1].texture.as_ref().unwrap(), "keyboard-test.bmp");
                let keyboard = &m.overlays[2];
                let texture = keyboard.texture.as_ref().unwrap();
                // 既定の種類はテンキーレス。閉じるボタンは F キー段の右（地球儀のキーの右）に置くため、キーの上に追加の段がない。
                assert_eq!((texture.width, texture.height), (1264, 464));
                save(texture, "keyboard.bmp");
                (keyboard.pose, keyboard.width_m)
            };
            assert!(!on_app(&remote, |cx| cx.global::<PanelControl>().panels
                [&2]
                .status
                .locked));
            let mut hand = common::Vr::new(mock);
            let key = pose.transform_point(kernel::vr::Vec3::new(
                (184. / 1264. - 0.5) * width_m,
                (0.5 - 264. / 464.) * 464. / 1264. * width_m,
                0.,
            ));
            hand.aim.orientation = kernel::vr::Quat::from_rotation_arc(
                kernel::vr::Vec3::NEG_Z,
                (key - hand.aim.position).normalize(),
            );
            // キー「a」の中の、押す位置の近くのピクセルの明るさ。
            let shade = || {
                let m = observer.lock().unwrap();
                m.overlays[2].texture.as_ref().unwrap().pixel(174, 252)[0]
            };
            let idle = shade();
            hand.send();
            // キーはホバーで少し沈む（暗くなる）。
            wait(&format!("hover (idle shade {idle})"), || shade() < idle);
            // ホバーの色の変化が終わってから、押す前の値にする。
            std::thread::sleep(Duration::from_millis(500));
            let hovered = shade();
            hand.set("trigger/value", 1.);
            // 押している間は押下色（ホバーより沈む）になる。波紋（明るく広がって消える）は明るくするだけなので、
            // 沈んだことで見れば波紋だけでは通らない。押したまま、波紋が過ぎて押下色が見えるまで待つ。
            // 波紋は数フレームで過ぎ、ソフトウェアの GPU では描画間隔によって写らないため、ここでは押下だけを確認する
            // （押すと波紋が始まることは `design` の `press_starts_a_ripple_unless_opted_out` が確認する）。写すのも押下中の画像。
            wait(&format!("press (hovered shade {hovered})"), || {
                shade() + 5 < hovered
            });
            save(
                observer.lock().unwrap().overlays[2]
                    .texture
                    .as_ref()
                    .unwrap(),
                "keyboard-pressed.bmp",
            );
            hand.set("trigger/value", 0.);
            // 閉じるボタン（地球儀のキーの右）は、ホバーで赤くなる。X を避けた、ボタンの左寄りのピクセルで確認する。
            let close = pose.transform_point(kernel::vr::Vec3::new(
                (968. / 1264. - 0.5) * width_m,
                (0.5 - 72. / 464.) * 464. / 1264. * width_m,
                0.,
            ));
            hand.aim.orientation = kernel::vr::Quat::from_rotation_arc(
                kernel::vr::Vec3::NEG_Z,
                (close - hand.aim.position).normalize(),
            );
            let red = || {
                let m = observer.lock().unwrap();
                let [r, g, b, _] = m.overlays[2].texture.as_ref().unwrap().pixel(944, 72);
                i32::from(r) - i32::from(g).max(i32::from(b)) > 80
            };
            // ホバーする前は赤くない（赤いのがホバーのためだと分かるように）。
            assert!(!red(), "close button is red before hover");
            hand.send();
            wait("close button turns red on hover", red);
            save(
                observer.lock().unwrap().overlays[2]
                    .texture
                    .as_ref()
                    .unwrap(),
                "keyboard-close-hover.bmp",
            );
            hand.aim.orientation = kernel::vr::Quat::from_rotation_arc(
                kernel::vr::Vec3::NEG_Z,
                (pose.position - hand.aim.position).normalize(),
            );
            hand.set("squeeze/value", 1.);
            wait("grab", || {
                on_app(&remote, |cx| {
                    cx.global::<PanelControl>().panels[&2].status.grabbed
                })
            });
            hand.aim.position.y += 0.15;
            hand.send();
            wait("move", || {
                observer.lock().unwrap().overlays[2]
                    .pose
                    .position
                    .distance(pose.position)
                    > 0.1
            });
            hand.set("squeeze/value", 0.);
            wait("release", || {
                !on_app(&remote, |cx| {
                    cx.global::<PanelControl>().panels[&2].status.grabbed
                })
            });
        }))
        .is_ok();
        *out.lock().unwrap() = Some(ok);
        common::quit(&remote, ok);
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
    common::exit_code("keyboard", &result)
}
