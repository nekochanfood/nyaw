//! ウィンドウをまたぐドラッグ＆ドロップと、選択した部分の読み取り（`Stream::drag_to`、`Stream::selection`）。
//! 取得元のクライアントは、押されたら文字を選択してドラッグを始め、移動先のクライアントは、落とされた文字を読む。

use std::{
    io::{Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use desktop::{Stream, TouchPhase};
use rustix::fs;
use wayland_client::{
    Connection, Dispatch, QueueHandle, event_created_child,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager,
        wl_data_offer, wl_data_source, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use wayland_protocols::{
    wp::primary_selection::zv1::client::{
        zwp_primary_selection_device_manager_v1 as primary_manager,
        zwp_primary_selection_device_v1 as primary_device,
        zwp_primary_selection_offer_v1 as primary_offer,
        zwp_primary_selection_source_v1 as primary_source,
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};

use super::{rgb, touch, wait, window};

const SIZE: (i32, i32) = (64, 32);
const ICON: i32 = 4;
const MIME: &str = "text/plain;charset=utf-8";

#[derive(Default)]
struct Client {
    /// 押されたら、選択してドラッグを始める。
    drags: bool,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    data: Option<wl_data_device_manager::WlDataDeviceManager>,
    primary: Option<primary_manager::ZwpPrimarySelectionDeviceManagerV1>,
    configured: bool,
    closed: bool,
    close_parent: bool,
    pressed: Option<u32>,
    offer: Option<wl_data_offer::WlDataOffer>,
    dropped: bool,
    events: Arc<Mutex<Vec<String>>>,
}

impl Client {
    fn record(&self, event: impl Into<String>) {
        self.events.lock().unwrap().push(event.into());
    }
}

fn send(fd: OwnedFd, text: &str) {
    std::fs::File::from(fd).write_all(text.as_bytes()).unwrap();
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
                "wl_seat" => state.seat = Some(registry.bind(name, 5, qh, ())),
                "wl_data_device_manager" => state.data = Some(registry.bind(name, 3, qh, ())),
                "zwp_primary_selection_device_manager_v1" => {
                    state.primary = Some(registry.bind(name, 1, qh, ()))
                }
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

impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(
        state: &mut Self,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.record("icon frame");
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, bool> for Client {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        is_parent: &bool,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, xdg_toplevel::Event::Close) {
            if *is_parent {
                state.close_parent = true;
            } else {
                state.closed = true;
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: wayland_client::WEnum::Value(wl_pointer::ButtonState::Pressed),
            ..
        } = event
        {
            state.pressed = Some(serial);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => send(fd, "dragged"),
            wl_data_source::Event::Cancelled => state.record("cancelled"),
            _ => {}
        }
    }
}

impl Dispatch<primary_source::ZwpPrimarySelectionSourceV1, ()> for Client {
    fn event(
        _: &mut Self,
        _: &primary_source::ZwpPrimarySelectionSourceV1,
        event: primary_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_source::Event::Send { mime_type, fd } = event {
            let bytes = if mime_type == "STRING" {
                &b"s\xe9lection"[..]
            } else {
                &b"selected"[..]
            };
            std::fs::File::from(fd).write_all(bytes).unwrap();
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter { serial, id, .. } if !state.drags => {
                if let Some(offer) = &id {
                    offer.accept(serial, Some(MIME.into()));
                    let copy = wl_data_device_manager::DndAction::Copy;
                    offer.set_actions(copy, copy);
                }
                state.offer = id;
                state.record("enter");
            }
            wl_data_device::Event::Drop => state.dropped = true,
            _ => {}
        }
    }

    event_created_child!(Client, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<primary_device::ZwpPrimarySelectionDeviceV1, ()> for Client {
    fn event(
        _: &mut Self,
        _: &primary_device::ZwpPrimarySelectionDeviceV1,
        _: primary_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Client, primary_device::ZwpPrimarySelectionDeviceV1, [
        primary_device::EVT_DATA_OFFER_OPCODE => (primary_offer::ZwpPrimarySelectionOfferV1, ()),
    ]);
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
    wl_surface::WlSurface,
    wl_seat::WlSeat,
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::WlDataOffer,
    primary_manager::ZwpPrimarySelectionDeviceManagerV1,
    primary_offer::ZwpPrimarySelectionOfferV1
);

/// `display` に `app_id` のウィンドウを開くクライアントを、テストが終わるまで動かす。受け取ったことを返す。
fn open(
    display: &str,
    app_id: &'static str,
    parent_app_id: Option<&'static str>,
    drags: bool,
) -> Arc<Mutex<Vec<String>>> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR"));
    let socket = UnixStream::connect(runtime.join(display)).expect("connect to the compositor");
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut state = Client {
        drags,
        events: events.clone(),
        ..Client::default()
    };
    thread::spawn(move || {
        let conn = Connection::from_socket(socket).unwrap();
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        queue.roundtrip(&mut state).unwrap();
        let seat = state.seat.clone().unwrap();
        seat.get_pointer(&qh, ());
        let device = state.data.as_ref().unwrap().get_data_device(&seat, &qh, ());
        let manager = state.primary.clone().expect("primary selection is offered");
        let primary = manager.get_device(&seat, &qh, ());
        let compositor = state.compositor.clone().unwrap();
        // ウィンドウの画像の後ろに、ドラッグの絵を置く（どちらも白）。
        let window_len = SIZE.0 * SIZE.1 * 4;
        let total = window_len + ICON * ICON * 4;
        let fd = fs::memfd_create(c"test-drag", fs::MemfdFlags::CLOEXEC).unwrap();
        std::fs::File::from(fd.try_clone().unwrap())
            .write_all(&vec![255; total as usize])
            .unwrap();
        let pool = state
            .shm
            .as_ref()
            .unwrap()
            .create_pool(fd.as_fd(), total, &qh, ());
        let buffer = |offset: i32, w: i32, h: i32| {
            pool.create_buffer(offset, w, h, w * 4, wl_shm::Format::Argb8888, &qh, ())
        };
        let wm = state.wm.clone().unwrap();
        let open = |state: &mut Client,
                    queue: &mut wayland_client::EventQueue<Client>,
                    app_id: &str,
                    parent: Option<&xdg_toplevel::XdgToplevel>,
                    is_parent| {
            state.configured = false;
            let surface = compositor.create_surface(&qh, ());
            let xdg = wm.get_xdg_surface(&surface, &qh, ());
            let toplevel = xdg.get_toplevel(&qh, is_parent);
            toplevel.set_app_id(app_id.into());
            if let Some(parent) = parent {
                toplevel.set_parent(Some(parent));
            }
            surface.commit();
            while !state.configured {
                queue.blocking_dispatch(state).unwrap();
            }
            surface.attach(Some(&buffer(0, SIZE.0, SIZE.1)), 0, 0);
            surface.commit();
            queue.roundtrip(state).unwrap();
            (surface, xdg, toplevel)
        };
        let mut parent = parent_app_id.map(|app| open(&mut state, &mut queue, app, None, true));
        let (surface, _xdg, _toplevel) = open(
            &mut state,
            &mut queue,
            app_id,
            parent.as_ref().map(|(_, _, toplevel)| toplevel),
            false,
        );
        let icon = compositor.create_surface(&qh, ());
        let icon_buffer = buffer(window_len, ICON, ICON);
        let mut selection_mime = MIME;
        state.record("ready");
        loop {
            if queue.blocking_dispatch(&mut state).is_err() || state.closed {
                return;
            }
            if std::mem::take(&mut state.close_parent)
                && let Some((surface, xdg, toplevel)) = parent.take()
            {
                toplevel.destroy();
                xdg.destroy();
                surface.destroy();
            }
            if let Some(serial) = state.pressed.take().filter(|_| state.drags) {
                let selection = manager.create_source(&qh, ());
                selection.offer(selection_mime.into());
                selection_mime = "STRING";
                primary.set_selection(Some(&selection), serial);
                let data = state.data.as_ref().unwrap().create_data_source(&qh, ());
                data.offer(MIME.into());
                data.set_actions(wl_data_device_manager::DndAction::Copy);
                device.start_drag(Some(&data), &surface, Some(&icon), serial);
                icon.attach(Some(&icon_buffer), 0, 0);
                icon.frame(&qh, ());
                icon.commit();
                state.record("dragging");
            }
            if std::mem::take(&mut state.dropped)
                && let Some(offer) = state.offer.take()
            {
                let (mut reader, writer) = std::io::pipe().unwrap();
                offer.receive(MIME.into(), writer.as_fd());
                drop(writer);
                conn.flush().unwrap();
                let mut text = String::new();
                reader.read_to_string(&mut text).unwrap();
                offer.finish();
                state.record(format!("dropped {text}"));
            }
            conn.flush().unwrap();
        }
    });
    events
}

/// 取得元で押して、移動先の上へ運んで離すと、移動先に文字が届く。運んでいる間は、選択した文字とドラッグの絵が読める。
pub fn between_windows(display: &str) {
    let source = open(display, "nyaw-drag-source", Some("nyaw-drag-parent"), true);
    let target = open(display, "nyaw-drag-target", None, false);
    let from = Stream::start(window("nyaw-drag-parent")).unwrap();
    let onto = Stream::start(window("nyaw-drag-target")).unwrap();
    wait("the source frame", Duration::from_secs(5), rgb(&from));
    wait("the target frame", Duration::from_secs(5), rgb(&onto));
    let has = |events: &Arc<Mutex<Vec<String>>>, event: &str| {
        events.lock().unwrap().iter().any(|e| e == event)
    };

    wait("the child to be mapped", Duration::from_secs(5), || {
        has(&source, "ready").then_some(())
    });
    from.touch(touch(TouchPhase::Down, 0.25, 0.5)).unwrap();
    wait("the drag to start", Duration::from_secs(5), || {
        has(&source, "dragging").then_some(())
    });
    let check_selection = |from: &Stream, expected| {
        wait("the selection", Duration::from_secs(5), || {
            let selection = from
                .selection([0.25, 0.5])
                .recv_timeout(Duration::from_secs(3))
                .ok()?;
            (selection.text.as_deref() == Some(expected)).then_some(())
        });
    };
    check_selection(&from, "selected");
    assert!(
        onto.selection([0.5, 0.5])
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .text
            .is_none()
    );
    let icon = wait("the drag icon", Duration::from_secs(5), || {
        from.drag_image()
    });
    assert_eq!((icon.width, icon.height), (ICON as u32, ICON as u32));

    wait(
        "the static icon frame callback",
        Duration::from_secs(5),
        || has(&source, "icon frame").then_some(()),
    );

    from.drag_to(touch(TouchPhase::Move, 0.5, 0.5), &onto)
        .unwrap();
    wait(
        "the drag to enter the target",
        Duration::from_secs(5),
        || has(&target, "enter").then_some(()),
    );
    from.drag_to(touch(TouchPhase::Up, 0.5, 0.5), &onto)
        .unwrap();
    wait("the drop", Duration::from_secs(5), || {
        has(&target, "dropped dragged").then_some(())
    });

    // A target that disappears before release must not strand the active drag in the seat.
    from.touch(touch(TouchPhase::Down, 0.25, 0.5)).unwrap();
    wait("the next drag to start", Duration::from_secs(5), || {
        (source
            .lock()
            .unwrap()
            .iter()
            .filter(|e| *e == "dragging")
            .count()
            == 2)
            .then_some(())
    });
    check_selection(&from, "sélection");
    onto.close().unwrap();
    wait("the target to close", Duration::from_secs(5), || {
        (onto.poll()?.status == desktop::Status::Closed).then_some(())
    });
    from.drag_to(touch(TouchPhase::Up, 0.5, 0.5), &onto)
        .unwrap();
    wait("the drag to be cancelled", Duration::from_secs(5), || {
        has(&source, "cancelled").then_some(())
    });

    // 親が閉じて、子が単独の取得元になっても、子の選択が読める。
    from.close().unwrap();
    let child = Stream::start(window("nyaw-drag-source")).unwrap();
    check_selection(&child, "sélection");
}
