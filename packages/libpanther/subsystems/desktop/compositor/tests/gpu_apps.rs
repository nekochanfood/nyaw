//! GPU で描画して DMA-BUF で画面を渡すアプリの映像が、実用的なフレームレートで取得できることを確認する。描画ノードと
//! `vkgears` が必要（別のアプリは `PANTHER_TEST_GPU_APP` で指定する）。
#![cfg(target_os = "linux")]

use std::{
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const HOST: compositor::Host = compositor::Host {
    system_layout: || None,
};

/// GPU のメモリーを CPU で直接読むと4fps 程度になる。GPU でリードバックすれば、デバッグビルドでも200fps を超える
/// （RTX 4070 Ti SUPER、1920x1080で計測）。
const MIN_FPS: u32 = 30;
const SECONDS: u32 = 3;

#[test]
#[ignore = "needs a GPU and starts a real app"]
fn a_gpu_app_streams_at_a_usable_frame_rate() {
    let name = std::env::var("PANTHER_TEST_GPU_APP").unwrap_or_else(|_| "vkgears".into());
    let handle = compositor::shared(HOST).unwrap();
    let mut command = Command::new(&name);
    handle.configure_app(&mut command);
    let mut app = command.stdout(Stdio::null()).spawn().unwrap();

    let started = Instant::now();
    let window = loop {
        if let Some(window) = compositor::windows().first() {
            break window.id;
        }
        assert!(started.elapsed() < Duration::from_secs(15), "no window");
        thread::sleep(Duration::from_millis(20));
    };
    let mut capture = compositor::Capture::new(HOST, window, Arc::new(|| {})).unwrap();
    capture.resize(1920, 1080).unwrap();

    // 大きさが変わった後の画像だけを数える。
    let mut next = || {
        thread::sleep(Duration::from_millis(1));
        capture.frame().unwrap().map(|f| (f.width, f.height))
    };
    let started = Instant::now();
    while next() != Some((1920, 1080)) {
        assert!(started.elapsed() < Duration::from_secs(15), "not resized");
    }
    let started = Instant::now();
    let mut frames = 0;
    while started.elapsed() < Duration::from_secs(SECONDS.into()) {
        frames += u32::from(next().is_some());
    }
    let _ = app.kill();
    let _ = app.wait();
    let fps = frames / SECONDS;
    eprintln!("{name}: {fps} fps");
    assert!(fps >= MIN_FPS, "{name}: {fps} fps");
}
