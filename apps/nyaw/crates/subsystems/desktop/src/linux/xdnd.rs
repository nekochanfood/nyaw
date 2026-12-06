//! X11（Xwayland を含む）のウィンドウへのファイルのドロップ。XDND の送り手になり、`text/uri-list` を渡す。XDND は
//! ウィンドウ宛てのメッセージでやり取りするので、ポインターは動かさず、ウィンドウの位置の操作もしない。

use std::{
    thread,
    time::{Duration, Instant},
};

use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::Error;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware,
        XdndSelection,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndActionCopy,
        TARGETS,
        URI_LIST: b"text/uri-list",
    }
}

/// 相手の返事を待つ上限。
const REPLY_WAIT: Duration = Duration::from_secs(3);
const VERSION: u32 = 5;

/// `uris`（`file://` の URI）を、`target` の中央へのドロップとして渡す。
pub(super) fn drop_uris(
    conn: &RustConnection,
    root: Window,
    target: Window,
    uris: &[String],
) -> Result<(), Error> {
    let atoms = Atoms::new(conn)?.reply()?;
    let version = conn
        .get_property(false, target, atoms.XdndAware, AtomEnum::ANY, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut v| v.next())
        .ok_or_else(|| Error("the game window does not accept drops".into()))?
        .min(VERSION);
    let source = conn.generate_id()?;
    conn.create_window(
        0,
        source,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )?;
    conn.set_selection_owner(source, atoms.XdndSelection, x11rb::CURRENT_TIME)?;
    let result = Drag {
        conn,
        atoms,
        source,
        target,
        data: uris.iter().map(|u| format!("{u}\r\n")).collect(),
    }
    .run(root, version);
    conn.destroy_window(source)?;
    conn.flush()?;
    result
}

struct Drag<'a> {
    conn: &'a RustConnection,
    atoms: Atoms,
    source: Window,
    target: Window,
    data: String,
}

impl Drag<'_> {
    fn send(&self, kind: u32, data: [u32; 4]) -> Result<(), Error> {
        let [a, b, c, d] = data;
        let message = ClientMessageEvent::new(32, self.target, kind, [self.source, a, b, c, d]);
        self.conn
            .send_event(false, self.target, EventMask::NO_EVENT, message)?;
        self.conn.flush()?;
        Ok(())
    }

    fn run(&self, root: Window, version: u32) -> Result<(), Error> {
        let size = self.conn.get_geometry(self.target)?.reply()?;
        let (x, y) = (size.width as i16 / 2, size.height as i16 / 2);
        let at = self
            .conn
            .translate_coordinates(self.target, root, x, y)?
            .reply()?;
        let at = (u32::from(at.dst_x as u16) << 16) | u32::from(at.dst_y as u16);
        self.send(
            self.atoms.XdndEnter,
            [version << 24, self.atoms.URI_LIST, 0, 0],
        )?;
        // 受け手は、受け付けるかを決めるためにデータを読むことがある。返事が来るまで位置を送り直す。
        let position = [0, at, x11rb::CURRENT_TIME, self.atoms.XdndActionCopy];
        self.send(self.atoms.XdndPosition, position)?;
        let mut accepted = self.wait(self.atoms.XdndStatus)?[1] & 1 != 0;
        let deadline = Instant::now() + REPLY_WAIT;
        while !accepted && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
            self.send(self.atoms.XdndPosition, position)?;
            accepted = self.wait(self.atoms.XdndStatus)?[1] & 1 != 0;
        }
        if !accepted {
            self.send(self.atoms.XdndLeave, [0; 4])?;
            return Err(Error("the game window refused the drop".into()));
        }
        self.send(self.atoms.XdndDrop, [0, x11rb::CURRENT_TIME, 0, 0])?;
        self.wait(self.atoms.XdndFinished)?;
        Ok(())
    }

    /// `kind` の返事を待つ。その間の、データの要求に応える。
    fn wait(&self, kind: u32) -> Result<[u32; 5], Error> {
        let deadline = Instant::now() + REPLY_WAIT;
        while Instant::now() < deadline {
            let Some(event) = self.conn.poll_for_event()? else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            match event {
                Event::ClientMessage(m) if m.window == self.source && m.type_ == kind => {
                    return Ok(m.data.as_data32());
                }
                Event::SelectionRequest(request) if request.owner == self.source => {
                    // 古い受け手は属性を指定しないので、形式の名前の属性に置く。
                    let property = if request.property == x11rb::NONE {
                        request.target
                    } else {
                        request.property
                    };
                    let written = if request.target == self.atoms.URI_LIST {
                        self.conn.change_property8(
                            PropMode::REPLACE,
                            request.requestor,
                            property,
                            request.target,
                            self.data.as_bytes(),
                        )?;
                        property
                    } else if request.target == self.atoms.TARGETS {
                        self.conn.change_property32(
                            PropMode::REPLACE,
                            request.requestor,
                            property,
                            AtomEnum::ATOM,
                            &[self.atoms.URI_LIST],
                        )?;
                        property
                    } else {
                        x11rb::NONE
                    };
                    let reply = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: request.time,
                        requestor: request.requestor,
                        selection: request.selection,
                        target: request.target,
                        property: written,
                    };
                    self.conn
                        .send_event(false, request.requestor, EventMask::NO_EVENT, reply)?;
                    self.conn.flush()?;
                }
                _ => {}
            }
        }
        Err(Error("the game window did not answer the drop".into()))
    }
}
