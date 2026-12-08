use super::*;
use std::{
    io::Write as _,
    os::unix::net::UnixStream,
    sync::{Arc, mpsc},
};
use wayland_protocols_wlr::data_control::v1::server::{
    zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1 as Device},
    zwlr_data_control_manager_v1::{self as manager, ZwlrDataControlManagerV1 as Manager},
    zwlr_data_control_offer_v1::{self as offer, ZwlrDataControlOfferV1 as Offer},
};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New,
    protocol::wl_seat::{self, WlSeat},
};

const MIMES: [&str; 2] = ["text/plain", "text/html"];

struct SelectionServer {
    replace: bool,
    device: Option<Device>,
}

impl SelectionServer {
    fn select(&self, handle: &DisplayHandle, client: &Client, replacement: bool) {
        let device = self.device.as_ref().unwrap();
        let offer = client
            .create_resource::<Offer, _, Self>(handle, 1, replacement)
            .unwrap();
        device.data_offer(&offer);
        for mime in MIMES {
            offer.offer(mime.into());
        }
        device.selection(Some(&offer));
    }
}

macro_rules! global {
    ($ty:ty) => {
        impl GlobalDispatch<$ty, ()> for SelectionServer {
            fn bind(
                _: &mut Self,
                _: &DisplayHandle,
                _: &Client,
                resource: New<$ty>,
                _: &(),
                init: &mut DataInit<'_, Self>,
            ) {
                init.init(resource, ());
            }
        }
    };
}

global!(WlSeat);
global!(Manager);

impl Dispatch<WlSeat, ()> for SelectionServer {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlSeat,
        _: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<Device, ()> for SelectionServer {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Device,
        _: device::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<Manager, ()> for SelectionServer {
    fn request(
        state: &mut Self,
        client: &Client,
        _: &Manager,
        request: manager::Request,
        _: &(),
        handle: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let manager::Request::GetDataDevice { id, .. } = request {
            state.device = Some(init.init(id, ()));
            state.select(handle, client, false);
        }
    }
}

impl Dispatch<Offer, bool> for SelectionServer {
    fn request(
        state: &mut Self,
        client: &Client,
        _: &Offer,
        request: offer::Request,
        replacement: &bool,
        handle: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let offer::Request::Receive { mime_type, fd } = request {
            if std::mem::take(&mut state.replace) {
                // Announce another copy with the same MIME types before the first pipe closes.
                state.select(handle, client, true);
            }
            let prefix = if *replacement { "new" } else { "old" };
            write!(std::fs::File::from(fd), "{prefix} {mime_type}").unwrap();
        }
    }
}

#[test]
fn snapshot_rejects_a_new_copy_with_identical_mime_types() {
    for replace in [false, true] {
        let (client, server) = UnixStream::pair().unwrap();
        let conn = Connection::from_socket(client).unwrap();
        let mut display = Display::<SelectionServer>::new().unwrap();
        let mut handle = display.handle();
        handle.create_global::<SelectionServer, WlSeat, _>(2, ());
        handle.create_global::<SelectionServer, Manager, _>(1, ());
        handle.insert_client(server, Arc::new(())).unwrap();
        let (running, stop) = mpsc::channel::<()>();
        let worker = thread::spawn(move || {
            let mut state = SelectionServer {
                replace,
                device: None,
            };
            while matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                display.dispatch_clients(&mut state).unwrap();
                display.flush_clients().unwrap();
                thread::sleep(Duration::from_millis(1));
            }
        });
        let result = save_selection(&conn);
        drop(running);
        worker.join().unwrap();
        if replace {
            assert!(result.unwrap_err().0.contains("selection changed"));
        } else {
            let mut result = result.unwrap();
            result.sort();
            assert_eq!(
                result,
                [
                    ("text/html".into(), b"old text/html".to_vec()),
                    ("text/plain".into(), b"old text/plain".to_vec()),
                ]
            );
        }
    }
}
