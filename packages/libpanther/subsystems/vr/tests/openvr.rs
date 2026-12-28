//! フェイクの SteamVR（`examples/fake_vrclient.rs`）に接続し、OpenVR のバックエンドが渡す値と、読み取った値の解釈を検証する。
//! 本物と同じく `openvrpaths.vrpath` から探して読み込み、画像はこの PC の GPU（無ければソフトウェアの実装）を通して渡す。
//! フェイクは決まった値を返すだけなので、SteamVR 自体の挙動は検証できない。

use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use libloading::Library;
use vr::{Device, Hand, OverlayId, Pose, Quat, Runtime, Vec3, VrBackend, VrError};

type Visit = unsafe extern "C" fn(*mut c_void, *const u8, usize);

struct Fake {
    /// バックエンドが切断しても、フェイクの状態を残す。
    library: Library,
}

impl Fake {
    fn reset(&self) {
        let reset = unsafe { self.library.get::<unsafe extern "C" fn()>(b"fake_reset\0") };
        unsafe { reset.unwrap()() };
    }

    fn set(&self, key: &str, value: f32) {
        let set = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*const c_char, f32)>(b"fake_set\0")
        };
        let key = CString::new(key).unwrap();
        unsafe { set.unwrap()(key.as_ptr(), value) };
    }

    /// 前に調べてからの呼び出し。
    fn calls(&self) -> Vec<String> {
        unsafe extern "C" fn visit(calls: *mut c_void, text: *const u8, len: usize) {
            let text = unsafe { std::slice::from_raw_parts(text, len) };
            let text = String::from_utf8(text.to_vec()).unwrap();
            unsafe { &mut *calls.cast::<Vec<String>>() }.push(text);
        }
        let take = unsafe {
            self.library
                .get::<unsafe extern "C" fn(Visit, *mut c_void)>(b"fake_take_calls\0")
        };
        let mut calls = Vec::<String>::new();
        unsafe { take.unwrap()(visit, (&raw mut calls).cast()) };
        calls
    }
}

/// フェイクのライブラリー。`cargo test` は example も一緒にビルドする。
fn built() -> PathBuf {
    let file = format!(
        "{}fake_vrclient{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .map(|dir| dir.join("examples").join(&file))
        .find(|path| path.is_file())
        .expect("run `cargo build -p vr --example fake_vrclient` first")
}

/// フェイクを SteamVR と同じ配置で並べ、設定の保存先ごと、このプロセスにだけ見せる。
fn install() -> Fake {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-steamvr");
    let _ = std::fs::remove_dir_all(&root);
    let client = if cfg!(windows) {
        root.join("runtime/bin/vrclient_x64.dll")
    } else {
        root.join("runtime/bin/linux64/vrclient.so")
    };
    std::fs::create_dir_all(client.parent().unwrap()).unwrap();
    std::fs::copy(built(), &client).unwrap();

    let config = root.join("config");
    std::fs::create_dir_all(config.join("openvr")).unwrap();
    let paths = serde_json::json!({ "runtime": [root.join("runtime")] });
    std::fs::write(config.join("openvr/openvrpaths.vrpath"), paths.to_string()).unwrap();
    let key = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_CONFIG_HOME"
    };
    // SAFETY: どのテストも、初めにここを通る（ほかのスレッドは、終わるのを待っている）。
    unsafe {
        std::env::set_var(key, &config);
        std::env::remove_var("VR_OVERRIDE");
    }
    Fake {
        library: unsafe { Library::new(&client) }.unwrap(),
    }
}

/// フェイクの状態はプロセスで1つなので、テストは1つずつ使う。
fn fake() -> (&'static Fake, MutexGuard<'static, ()>) {
    static FAKE: OnceLock<Fake> = OnceLock::new();
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let fake = FAKE.get_or_init(install);
    fake.reset();
    (fake, one)
}

fn connect() -> Box<dyn VrBackend> {
    vr::connect_exact(Runtime::OpenVr).unwrap()
}

fn position(p: &Pose) -> [f32; 3] {
    p.position.to_array().map(|v| (v * 1000.0).round() / 1000.0)
}

/// 接続の順序: アプリを名乗ってから入力の manifest を登録する（バインドがそのアプリに紐付く）。切断は1度だけ通知する。
#[test]
fn connects_as_an_overlay_and_disconnects_once() {
    let (fake, _one) = fake();
    fake.set("installed", 1.0);
    let vr = connect();
    assert_eq!(vr.runtime(), Runtime::OpenVr);
    let calls = fake.calls();
    // `VRApplication_Overlay` は2。
    assert_eq!(calls[0], "Init 2");
    assert!(calls[1].starts_with("IdentifyApplication 0 "), "{calls:?}");
    assert_eq!(calls[2..], ["SetActionManifestPath exists=true"]);
    drop(vr);
    assert_eq!(fake.calls(), ["Cleanup"]);
}

/// 接続できなければ、SteamVR の説明を付けたエラーにする。初期化していないので、切断は通知しない。
#[test]
fn a_failed_connection_says_why() {
    let (fake, _one) = fake();
    fake.set("init_fails", 1.0);
    let error = match vr::connect_exact(Runtime::OpenVr) {
        Ok(_) => panic!("connected"),
        Err(e) => e,
    };
    assert!(matches!(error, VrError::Runtime(_)));
    let text = error.to_string();
    assert!(text.contains("no headset (fake)"), "{text}");
    assert_eq!(fake.calls(), ["Init 2"]);
}

/// オーバーレイの作成から破棄まで。値は範囲に収め、破棄した後の操作は失敗として返す。
#[test]
fn overlays_get_their_size_look_and_place() {
    let (fake, _one) = fake();
    let mut vr = connect();
    fake.calls();
    let id = vr.create_overlay("panel", 0.5).unwrap();
    assert_eq!(id, OverlayId(1));
    assert_eq!(
        fake.calls(),
        [
            "CreateOverlay panel",
            "SetOverlayWidthInMeters 1 0.5",
            "SetOverlayFlag 1 IsPremultiplied true",
            "ShowOverlay 1",
        ]
    );
    vr.set_overlay_alpha(id, 1.5);
    vr.set_overlay_tint(id, -1.0);
    vr.set_overlay_sort(id, 7);
    // 右へ90°回すと、手前（+z）の軸が +x を向く。
    let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    vr.set_overlay_pose(id, Pose::new(Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY));
    vr.set_overlay_pose(id, Pose::new(Vec3::ZERO, turned));
    assert_eq!(
        fake.calls(),
        [
            "SetOverlayAlpha 1 1",
            "SetOverlayColor 1 0 0 0",
            "SetOverlaySortOrder 1 7",
            "SetOverlayTransformAbsolute 1 [1.0, 2.0, 3.0]",
            "SetOverlayTransformAbsolute 1 [0.0, 0.0, 0.0] \
             [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]",
        ]
    );
    assert_eq!(vr::openvr_overlay_state(id).unwrap(), (0.5, 1.0, true));
    assert!(vr.set_overlay_visible(id, false));
    assert_eq!(vr::openvr_overlay_state(id).unwrap(), (0.5, 1.0, false));

    vr.destroy_overlay(id);
    assert_eq!(fake.calls(), ["HideOverlay 1", "DestroyOverlay 1"]);
    assert!(!vr.set_overlay_visible(id, true));
}

/// 画像は、大きさと内容がそのまま届く。高さを決めたオーバーレイは、画像の縦横比が変わるたびにテクセルの比で合わせる。
#[test]
fn pictures_reach_the_overlay() {
    let (fake, _one) = fake();
    let mut vr = connect();
    let id = vr.create_overlay("panel", 0.5).unwrap();
    fake.calls();
    let sent = |calls: Vec<String>, size: &str| {
        // 渡した画像の内容まで読むのは Windows だけ（フェイクが D3D11 でリードバックする）。
        let pixel = if cfg!(windows) { " [9, 8, 7, 255]" } else { "" };
        assert_eq!(calls[0], format!("SetOverlayTexture 1 {size}{pixel}"));
        calls[1..].to_vec()
    };
    // 右下のピクセルだけ色が違う画像。
    let picture = |w: u32, h: u32| {
        let mut rgba = [1u8, 2, 3, 255].repeat((w * h) as usize);
        rgba[(w * h * 4) as usize - 4..].copy_from_slice(&[9, 8, 7, 255]);
        rgba
    };
    for _ in 0..4 {
        assert!(vr.submit_overlay_pixels(id, 64, 32, &picture(64, 32)));
        assert!(sent(fake.calls(), "64x32").is_empty());
    }
    // 幅0.5m、高さ0.5m に64×32の画像: ピクセルの縦を2倍に伸ばす（横 / 縦 = 0.5）。
    vr.set_overlay_height(id, 0.5);
    assert_eq!(fake.calls(), ["SetOverlayTexelAspect 1 0.5"]);
    assert!(vr.submit_overlay_pixels(id, 32, 32, &picture(32, 32)));
    assert_eq!(sent(fake.calls(), "32x32"), ["SetOverlayTexelAspect 1 1"]);
    vr.set_overlay_width(id, 1.0);
    assert_eq!(
        fake.calls(),
        ["SetOverlayWidthInMeters 1 1", "SetOverlayTexelAspect 1 2"]
    );
    let (w, h, rgba) = vr::openvr_overlay_image(id).unwrap();
    assert_eq!((w, h, rgba.len()), (32, 32, 32 * 32 * 4));

    vr.destroy_overlay(id);
    assert!(!vr.submit_overlay_pixels(id, 32, 32, &picture(32, 32)));
    assert!(vr::openvr_overlay_image(id).is_err());
}

/// SteamVR のメニューを開いている間は、出しているオーバーレイだけを隠し、閉じたら戻す。画面の読み取り中も隠す。
#[test]
fn overlays_step_aside_for_the_dashboard_and_captures() {
    let (fake, _one) = fake();
    let mut vr = connect();
    let shown = vr.create_overlay("shown", 0.5).unwrap();
    let hidden = vr.create_overlay("hidden", 0.5).unwrap();
    vr.set_overlay_visible(hidden, false);
    vr.poll();
    fake.calls();
    assert_eq!((shown.0, hidden.0), (1, 2));

    fake.set("dashboard", 1.0);
    vr.poll();
    assert_eq!(fake.calls(), ["HideOverlay 1"]);
    // 開いている間に出したものも、閉じるまで隠しておく。
    vr.set_overlay_visible(hidden, true);
    assert_eq!(fake.calls(), ["HideOverlay 2"]);
    fake.set("dashboard", 0.0);
    vr.poll();
    let mut calls = fake.calls();
    calls.sort();
    assert_eq!(calls, ["ShowOverlay 1", "ShowOverlay 2"]);

    vr.set_overlay_visible(hidden, false);
    fake.calls();
    vr.hide_for_capture(true);
    vr.hide_for_capture(true);
    vr.hide_for_capture(false);
    assert_eq!(fake.calls(), ["HideOverlay 1", "ShowOverlay 1"]);
}

/// 毎フレームの読み取り: 姿勢、機種ごとの入力、切断されていないトラッカー、電池（範囲に収める）、終了の要求。
#[test]
fn a_frame_has_the_devices_and_their_inputs() {
    let (fake, _one) = fake();
    fake.set("select_right", 1.0);
    fake.set("trigger_right", 0.75);
    fake.set("menu_left", 1.0);
    let mut vr = connect();
    let frame = vr.poll();
    assert!(!frame.quit && !frame.hmd_lost);
    assert_eq!(position(&frame.hmd), [0.0, 1.6, 0.0]);

    let [left, right] = &frame.controllers[..] else {
        panic!("{:?}", frame.controllers);
    };
    assert_eq!((left.hand, right.hand), (Hand::Left, Hand::Right));
    assert_eq!(position(&left.aim), [-0.2, 1.0, -0.4]);
    assert_eq!(left.model, "knuckles_left");
    // Index のメニューは B ボタン。
    assert_eq!(left.profile, "valve/index_controller");
    assert_eq!(left.input("b/click"), Some(1.0));
    assert_eq!(left.input("select/click"), Some(0.0));
    assert_eq!(right.profile, "oculus/touch_controller");
    assert_eq!(right.input("select/click"), Some(1.0));
    assert_eq!(right.input("trigger/value"), Some(0.75));
    assert_eq!(right.input("menu/click"), Some(0.0));

    let [(serial, waist)] = &frame.trackers[..] else {
        panic!("{:?}", frame.trackers);
    };
    assert_eq!(
        (serial.as_str(), position(waist)),
        ("LHR-WAIST", [0.0, 0.1, 0.0])
    );
    let mut batteries: Vec<_> = (frame.batteries.iter())
        .map(|b| (format!("{:?}", b.device), b.level, b.charging))
        .collect();
    batteries.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        batteries,
        [
            ("Controller(Left)".to_owned(), 0.5, false),
            ("Controller(Right)".to_owned(), 1.0, true),
        ]
    );

    fake.set("quit", 1.0);
    fake.set("hmd_lost", 1.0);
    let frame = vr.poll();
    assert!(frame.quit && frame.hmd_lost);
    assert!(!vr.poll().quit);
}

/// 手に付けたオーバーレイは、レーザーの出口からの位置を保つ。同じ場所には送り直さない。入力が一瞬途切れても、前の位置を使う。
#[test]
fn attached_overlays_follow_the_tip_of_the_controller() {
    let (fake, _one) = fake();
    let mut vr = connect();
    let id = vr.create_overlay("wrist", 0.1).unwrap();
    let left = Device::Controller(Hand::Left);
    let offset = Pose::new(Vec3::new(0.0, 0.05, 0.0), Quat::IDENTITY);
    assert!(
        !vr.set_overlay_pose_relative(id, &left, offset),
        "no device has been seen yet"
    );
    vr.poll();
    fake.calls();
    for _ in 0..2 {
        assert!(vr.set_overlay_pose_relative(id, &left, offset));
    }
    let attached = "SetOverlayTransformTrackedDeviceRelative 1 1 [0.0, 0.05, -0.1]";
    assert_eq!(fake.calls(), [attached]);

    fake.set("hands_lost", 1.0);
    let frame = vr.poll();
    assert!(frame.controllers.is_empty());
    let hands: Vec<_> = (frame.hand_devices.iter())
        .map(|(hand, pose)| (*hand, position(pose)))
        .collect();
    assert_eq!(
        hands,
        [
            (Hand::Left, [-0.2, 1.0, -0.4]),
            (Hand::Right, [0.2, 1.0, -0.4])
        ]
    );
    assert!(vr.set_overlay_pose_relative(id, &left, offset));
    assert!(fake.calls().is_empty());

    // 空間に置いてから付け直すと、同じ位置でも送る。
    vr.set_overlay_pose(id, Pose::IDENTITY);
    assert!(vr.set_overlay_pose_relative(id, &left, offset));
    assert_eq!(fake.calls()[1..], [attached]);
}

/// ゲームの入力は、指定した手だけを止める。必要な SteamVR の設定は、変えた場合だけ、切断するときに元へ戻す。
#[test]
fn blocking_input_restores_the_setting_it_changed() {
    const SETTING: &str = "steamvr/globalActionSetPriority";
    for (before, restored) in [
        (None, Some(format!("RemoveKeyInSection {SETTING}"))),
        (Some(0.0), Some(format!("SetBool {SETTING} false"))),
        (Some(1.0), None),
    ] {
        let (fake, _one) = fake();
        if let Some(before) = before {
            fake.set(SETTING, before);
        }
        let mut vr = connect();
        vr.poll();
        fake.calls();
        vr.block_app_input(false, true);
        vr.block_app_input(false, true);
        vr.poll();
        let mut expected = Vec::new();
        if restored.is_some() {
            expected.push(format!("SetBool {SETTING} true"));
        }
        expected.push(r#"UpdateActionState blocked=["right"]"#.to_owned());
        assert_eq!(fake.calls(), expected, "{before:?}");
        // メニューを開いている間は、メニューを操作できるよう止めない。
        fake.set("dashboard", 1.0);
        vr.poll();
        assert_eq!(fake.calls(), ["UpdateActionState blocked=[]"]);
        drop(vr);
        let expected: Vec<_> = restored.into_iter().chain(["Cleanup".to_owned()]).collect();
        assert_eq!(fake.calls(), expected, "{before:?}");
    }
}

/// 自動起動は、起動方法を登録してから有効にする。切り替えた直後は、SteamVR が前の値を返しても新しい値を示す。
#[test]
fn auto_launch_registers_the_app_first() {
    let (fake, _one) = fake();
    let mut vr = connect();
    fake.calls();
    assert_eq!(vr.auto_launch(), Some(false));
    vr.set_auto_launch(true);
    let calls = fake.calls();
    assert_eq!(
        calls[0],
        "AddApplicationManifest temporary=false overlay=true"
    );
    assert!(calls[1].starts_with("SetApplicationAutoLaunch ") && calls[1].ends_with(" true"));
    assert_eq!(calls.len(), 2);
    assert_eq!(vr.auto_launch(), Some(true));
    vr.set_auto_launch(false);
    assert_eq!(fake.calls().len(), 1, "the app stays registered");
    assert_eq!(vr.auto_launch(), Some(false));
}

/// 機器の名前、表示の間隔、視野、目の位置、実行中のゲーム。
#[test]
fn the_headset_is_described() {
    let (fake, _one) = fake();
    let mut vr = connect();
    let names = vr.device_names();
    assert_eq!(names.hmd.as_deref(), Some("generic_hmd"));
    assert_eq!(
        names.controllers,
        [
            (Hand::Left, "knuckles_left".to_owned()),
            (Hand::Right, "touch_right".to_owned())
        ]
    );
    let interval = vr.display_interval().unwrap().as_secs_f32();
    assert!((interval - 0.01).abs() < 1e-6, "{interval}");
    assert!(vr.max_overlays().is_some_and(|n| n > 0));

    // 両目に映る範囲なので、左右は内側（30°）になる。
    let fov = vr.fov().unwrap();
    for (got, degrees) in [
        (fov.left, 30.0f32),
        (fov.right, 30.0),
        (fov.up, 45.0),
        (fov.down, 45.0),
    ] {
        assert!((got.to_degrees() - degrees).abs() < 0.01, "{fov:?}");
    }
    let eye = vr.eye_view(vr::Eye::Right).unwrap();
    assert_eq!(position(&eye.to_head), [0.032, 0.0, 0.0]);
    assert!(eye.left < 0.0 && eye.right == 1.0, "{eye:?}");
    assert_eq!((eye.up, eye.down), (1.0, -1.0));

    assert_eq!(vr.scene_app(), None);
    fake.set("scene", 1234.0);
    assert_eq!(vr.scene_app(), Some(1234));
}

/// 合成画像は、両目が左右に並んでいれば片側だけを読む。受け取った画像は、読んだ後に必ず返す。
#[cfg(windows)]
#[test]
fn the_composed_image_is_read_for_one_eye() {
    let (fake, _one) = fake();
    let mut vr = connect();
    fake.calls();
    assert!(vr.can_mirror());
    for (eye, number, pixel) in [
        (vr::Eye::Left, 0, [10, 20, 30, 255]),
        (vr::Eye::Right, 1, [40, 50, 60, 255]),
    ] {
        let (image, region) = vr.mirror(eye, [0.0, 0.0, 1.0, 0.5]).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.rgba, pixel.repeat(2));
        assert_eq!(region, [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(
            fake.calls(),
            [
                format!("GetMirrorTextureD3D11 {number}"),
                "ReleaseMirrorTextureD3D11".to_owned()
            ]
        );
    }
    assert!(vr.mirror(vr::Eye::Left, [0.5, 0.5, 0.5, 0.5]).is_err());
    fake.calls();

    // 続けて読む間は、左目の画像を持ち続ける。
    vr.prepare_mirror(true);
    vr.mirror(vr::Eye::Left, [0.0, 0.0, 1.0, 1.0]).unwrap();
    assert_eq!(fake.calls(), ["GetMirrorTextureD3D11 0"]);
    drop(vr);
    assert_eq!(fake.calls(), ["ReleaseMirrorTextureD3D11", "Cleanup"]);
}

/// Windows 以外では、合成画像を読めないことを理由付きで返す。
#[cfg(not(windows))]
#[test]
fn the_composed_image_cannot_be_read_here() {
    let (_fake, _one) = fake();
    let mut vr = connect();
    assert!(!vr.can_mirror());
    let error = vr.mirror(vr::Eye::Left, [0.0, 0.0, 1.0, 1.0]);
    assert!(error.unwrap_err().contains("Windows"));
}
