//! 内蔵コンポジターに依存するアプリを、このプロセスが終了する前に終了させることを、実際のプロセスで確認する。ランチャー
//! と同じ起動（`desktop::launch`）で、このテストのバイナリを Wayland のクライアントとして子プロセスで動かす。一覧、閉じる
//! 要求、ダイアログを出して閉じないアプリ、強制終了、終了時のクリーンアップ（ウィンドウの無いプロセスを含む）、終了シグナル。
//! ホストの表示サーバーは不要。コンポジターはプロセスに1つで、環境変数も書き換えるので、テストは1つだけにする。
#![cfg(target_os = "linux")]

use std::{
    fs,
    os::fd::AsFd,
    thread,
    time::{Duration, Instant},
};

use desktop::EmbeddedApp;
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// 子プロセスのクライアントの動き。`closes` は閉じる要求で終わる。`unsaved` はダイアログを出して閉じない。
/// `stubborn` はそのうえ SIGTERM も無視する。
const MODE: &str = "PANTHER_QUIT_CLIENT";
const SIDE: i32 = 64;
/// ウィンドウの無いアプリの代わり。ほかのプロセスと判別できる秒数にする。
const SLEEP: &str = "3601.25";

#[test]
fn apps_are_closed_before_the_process_quits() {
    let data = std::env::temp_dir().join(format!("test-quit-{}", std::process::id()));
    fs::create_dir_all(data.join("applications")).unwrap();
    let exe = std::env::current_exe().unwrap();
    let entry = |id: &str, exec: String| {
        fs::write(
            data.join(format!("applications/{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName=App {id}\nExec={exec}\n"),
        )
        .unwrap();
    };
    for mode in ["closes", "unsaved", "stubborn"] {
        entry(
            mode,
            format!(
                "env {MODE}={mode} \"{}\" --exact client --ignored",
                exe.display()
            ),
        );
    }
    entry("sleeper", format!("sleep {SLEEP}"));
    // SAFETY: このプロセスのテストは1つで、他のスレッドを始める前に書き換える。
    unsafe { std::env::set_var("XDG_DATA_HOME", &data) };

    assert!(desktop::embedded_apps().is_empty());
    // 依存するアプリが無ければ、待たずに戻る。
    let started = Instant::now();
    desktop::shutdown_embedded_apps();
    assert!(started.elapsed() < Duration::from_secs(1));
    let socket = desktop::embedded_display().expect("start the compositor");

    for id in ["closes", "stubborn", "sleeper"] {
        desktop::launch(id).expect(id);
    }
    let apps = wait_apps(|apps| apps.len() == 2);
    let find = |apps: &[EmbeddedApp], id: &str| apps.iter().find(|a| a.id == id).cloned();
    assert_eq!(find(&apps, "closes").unwrap().name, "App closes");
    assert_eq!(find(&apps, "stubborn").unwrap().dialogs, 0);

    desktop::close_embedded_app("closes");
    wait_apps(|apps| find(apps, "closes").is_none());

    // 保存していないアプリは、ダイアログを出して閉じない。
    desktop::close_embedded_app("stubborn");
    wait_apps(|apps| find(apps, "stubborn").is_some_and(|a| a.dialogs == 1));
    // SIGTERM を無視するアプリは、強制終了で終わる。
    desktop::terminate_embedded_app("stubborn", false);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(desktop::embedded_apps().len(), 1);
    desktop::terminate_embedded_app("stubborn", true);
    wait_apps(|apps| apps.is_empty());

    // 終了時のクリーンアップ: 閉じるアプリは閉じ、閉じないアプリとウィンドウの無いプロセスには SIGTERM を送る。
    for id in ["closes", "unsaved"] {
        desktop::launch(id).expect(id);
    }
    wait_apps(|apps| apps.len() == 2);
    assert!(!processes(&["sleep", SLEEP]).is_empty());
    desktop::shutdown_embedded_apps();
    // `xwayland-satellite`（導入されていれば）も、コンポジターより先に終了する。
    assert_eq!(satellites(&socket), Vec::<u32>::new());
    assert_eq!(desktop::embedded_apps(), []);
    assert_eq!(processes(&["sleep", SLEEP]), Vec::<u32>::new());
    assert_eq!(
        processes(&["--exact", "client", "--ignored"]),
        Vec::<u32>::new()
    );

    // 終了シグナルは、直ちに終了させずに通知する。
    desktop::handle_termination_signals();
    assert!(!desktop::termination_requested());
    // SAFETY: 受け取る処理を登録した後で、自分にシグナルを送る。
    unsafe { libc::raise(libc::SIGTERM) };
    assert!(desktop::termination_requested());
    let _ = fs::remove_dir_all(&data);
}

fn wait_apps(done: impl Fn(&[EmbeddedApp]) -> bool) -> Vec<EmbeddedApp> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let apps = desktop::embedded_apps();
        if done(&apps) {
            return apps;
        }
        assert!(Instant::now() < deadline, "timed out: {apps:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// 表示先が `socket` の、生きている xwayland-satellite。
fn satellites(socket: &str) -> Vec<u32> {
    let display = format!("WAYLAND_DISPLAY={socket}");
    fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            // `comm` は15文字に切られる。
            let comm = fs::read_to_string(entry.path().join("comm")).ok()?;
            let environ = fs::read(entry.path().join("environ")).ok()?;
            (comm.trim() == "xwayland-satell"
                && environ.split(|&b| b == 0).any(|v| v == display.as_bytes()))
            .then_some(pid)
        })
        .collect()
}

/// 引数の末尾が `tail` の、生きているプロセス。
fn processes(tail: &[&str]) -> Vec<u32> {
    fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let cmdline = fs::read(entry.path().join("cmdline")).ok()?;
            let args: Vec<&[u8]> = cmdline
                .split(|&b| b == 0)
                .filter(|a| !a.is_empty())
                .collect();
            args.ends_with(&tail.iter().map(|a| a.as_bytes()).collect::<Vec<_>>())
                .then_some(pid)
        })
        .collect()
}

#[derive(Default)]
struct Client {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    /// 再描画を待っているサーフェス（親とダイアログ）。
    configured: Vec<wl_surface::WlSurface>,
    close: bool,
}

/// 子プロセスで動かすクライアント（[`MODE`] が無ければ何もしない）。
#[test]
#[ignore = "apps_are_closed_before_the_process_quits が子プロセスで実行する"]
fn client() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    if mode == "stubborn" {
        // SAFETY: シグナルを無視する指定だけをする。
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }
    let connection = Connection::connect_to_env().expect("connect to the compositor");
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    connection.display().get_registry(&qh, ());
    let mut client = Client::default();
    queue.roundtrip(&mut client).unwrap();
    let compositor = client.compositor.clone().expect("wl_compositor");
    let wm = client.wm.clone().expect("xdg_wm_base");
    let buffer = buffer(client.shm.as_ref().expect("wl_shm"), &qh);
    let window = |title: &str| {
        let surface = compositor.create_surface(&qh, ());
        let xdg = wm.get_xdg_surface(&surface, &qh, surface.clone());
        let toplevel = xdg.get_toplevel(&qh, ());
        toplevel.set_app_id(mode.clone());
        toplevel.set_title(title.into());
        surface.commit();
        (surface, toplevel)
    };
    let (_, main) = window("main");
    let mut dialog = None;
    loop {
        queue.blocking_dispatch(&mut client).unwrap();
        for surface in client.configured.drain(..) {
            surface.attach(Some(&buffer), 0, 0);
            surface.damage(0, 0, SIDE, SIDE);
            surface.commit();
        }
        if std::mem::take(&mut client.close) {
            if mode == "closes" {
                return;
            }
            dialog.get_or_insert_with(|| {
                let (surface, toplevel) = window("unsaved changes");
                toplevel.set_parent(Some(&main));
                (surface, toplevel)
            });
        }
    }
}

fn buffer(shm: &wl_shm::WlShm, qh: &QueueHandle<Client>) -> wl_buffer::WlBuffer {
    let size = SIDE * SIDE * 4;
    let fd = rustix::fs::memfd_create("test-quit", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, size as u64).unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, qh, ());
    pool.create_buffer(0, SIDE, SIDE, SIDE * 4, wl_shm::Format::Argb8888, qh, ())
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, 4, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(
        _: &mut Self,
        wm: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, wl_surface::WlSurface> for Client {
    fn event(
        state: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        surface: &wl_surface::WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.configured.push(surface.clone());
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Client {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            state.close = true;
        }
    }
}

macro_rules! ignore {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for Client {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wl_surface::WlSurface
);
