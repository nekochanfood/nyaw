//! X11（Xwayland を含む）のウィンドウへのドロップ。XDND の送り手になり、ファイルの URI や文字を渡す。XDND は
//! ウィンドウ宛てのメッセージでやり取りするので、ポインターは動かさず、ウィンドウの位置の操作もしない。ホストの
//! アプリがドラッグしている形式も、ここで調べる。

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
        XdndTypeList,
        TARGETS,
        TIMESTAMP,
        UTF8_STRING,
        TEXT,
        PANTHER_TARGETS,
    }
}

pub(super) const URI_LIST: &str = "text/uri-list";
/// キャプチャー元から文字列を読む候補の形式。コンポジター側の `TEXT_TYPES` と統一する。
/// 読んだバイト列の符号化は形式によって異なるため、受け手に提示する形式は [`TEXT_SEND`] で分ける。
pub(super) const TEXT: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
/// 受け手に提示する文字の形式。送るバイト列は UTF-8 に変換してあるため、`STRING`（Latin-1）や
/// `TEXT`（複合テキスト）は変換せずには提示しない。
pub(super) const TEXT_SEND: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// 相手の返事を待つ上限。
const REPLY_WAIT: Duration = Duration::from_secs(3);
/// 読み取る内容の上限（バイト）。大きすぎるデータはメモリーを圧迫する前に諦める。
const MAX_DATA: usize = 256 << 20;
/// 形式一覧（`TARGETS`）の上限（バイト）。一覧はユーザーの操作なしに調べるため、内容の上限とは別に小さくする。
const MAX_TARGETS_DATA: usize = 64 << 10;
/// 形式の一覧の件数の上限と、名前を調べる時間の上限。
const MAX_TARGETS: usize = 1024;
const VERSION: u32 = 5;

fn atom(conn: &RustConnection, name: &str) -> Result<u32, Error> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// ルートの座標 `(x, y)` にある、ドロップを受け付けるウィンドウ。
pub(super) fn window_at(
    conn: &RustConnection,
    root: Window,
    (x, y): (i16, i16),
) -> Result<Option<Window>, Error> {
    let aware = atom(conn, "XdndAware")?;
    let mut window = root;
    loop {
        window = conn
            .translate_coordinates(root, window, x, y)?
            .reply()?
            .child;
        if window == x11rb::NONE {
            return Ok(None);
        }
        let property = conn
            .get_property(false, window, aware, AtomEnum::ANY, 0, 1)?
            .reply()?;
        if property.value_len > 0 {
            return Ok(Some(window));
        }
    }
}

/// `window` か、その先祖のうち最初に `_NET_WM_PID` を持つウィンドウのプロセス。分からなければ `None`。
pub(super) fn owner_pid(conn: &RustConnection, root: Window, mut window: Window) -> Option<u32> {
    let wm_pid = conn
        .intern_atom(false, b"_NET_WM_PID")
        .ok()?
        .reply()
        .ok()?
        .atom;
    while window != root && window != x11rb::NONE {
        let property = conn
            .get_property(false, window, wm_pid, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        if let Some(pid) = property.value32().and_then(|mut v| v.next()) {
            return Some(pid);
        }
        window = conn.query_tree(window).ok()?.reply().ok()?.parent;
    }
    None
}

/// `data` を `types` の形式として、`target` の `at`（ルートの座標。`None` は中央）へのドロップとして渡す。
pub(super) fn drop_data(
    conn: &RustConnection,
    root: Window,
    target: Window,
    at: Option<(i16, i16)>,
    types: &[&str],
    data: &[u8],
) -> Result<(), Error> {
    let atoms = Atoms::new(conn)?.reply()?;
    let version = conn
        .get_property(false, target, atoms.XdndAware, AtomEnum::ANY, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut v| v.next())
        .ok_or_else(|| Error("the window does not accept drops".into()))?
        .min(VERSION);
    let types = types
        .iter()
        .map(|t| atom(conn, t))
        .collect::<Result<Vec<_>, _>>()?;
    let source = window(conn, root)?;
    // 途中で失敗しても、送信元のウィンドウは必ず破棄する。
    let result = (|| {
        conn.change_property32(
            PropMode::REPLACE,
            source,
            atoms.XdndTypeList,
            AtomEnum::ATOM,
            &types,
        )?;
        conn.set_selection_owner(source, atoms.XdndSelection, x11rb::CURRENT_TIME)?;
        Drag {
            conn,
            atoms,
            source,
            target,
            types,
            data,
        }
        .run(root, version, at)
    })();
    let _ = conn.destroy_window(source);
    let _ = conn.flush();
    result
}

/// メッセージと選択のやり取りに使う、画面に出ないウィンドウ。
fn window(conn: &RustConnection, root: Window) -> Result<Window, Error> {
    let window = conn.generate_id()?;
    conn.create_window(
        0,
        window,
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
    Ok(window)
}

/// `XdndSelection` の `target` を要求して値を読む。持ち主が応答しなければ `None`。
/// 大きいデータはプロパティーを少しずつ読み切る（64KiB で途中で切らない）。
fn convert(
    conn: &RustConnection,
    root: Window,
    target: impl FnOnce(&Atoms) -> u32,
) -> Result<Option<Vec<u8>>, Error> {
    convert_within(conn, root, target, MAX_DATA)
}

/// `limit` バイトを超える内容は読まず、`None` を返す（プロパティーの読み取りが終わらない事態を防ぐ）。
fn convert_within(
    conn: &RustConnection,
    root: Window,
    target: impl FnOnce(&Atoms) -> u32,
    limit: usize,
) -> Result<Option<Vec<u8>>, Error> {
    let atoms = Atoms::new(conn)?.reply()?;
    let requestor = window(conn, root)?;
    // 途中で失敗しても、要求元のウィンドウは必ず破棄する。
    let result = convert_inner(conn, &atoms, requestor, target, limit);
    let _ = conn.destroy_window(requestor);
    let _ = conn.flush();
    result
}

fn convert_inner(
    conn: &RustConnection,
    atoms: &Atoms,
    requestor: Window,
    target: impl FnOnce(&Atoms) -> u32,
    limit: usize,
) -> Result<Option<Vec<u8>>, Error> {
    conn.convert_selection(
        requestor,
        atoms.XdndSelection,
        target(atoms),
        atoms.PANTHER_TARGETS,
        x11rb::CURRENT_TIME,
    )?;
    conn.flush()?;
    let deadline = Instant::now() + REPLY_WAIT;
    while Instant::now() < deadline {
        match conn.poll_for_event()? {
            Some(Event::SelectionNotify(n)) if n.requestor == requestor => {
                if n.property == x11rb::NONE {
                    return Ok(None);
                }
                let mut data = Vec::new();
                let mut offset = 0u32;
                loop {
                    let reply = conn
                        .get_property(true, requestor, n.property, AtomEnum::ANY, offset, 1 << 14)?
                        .reply()?;
                    let advance = (reply.value.len() as u32).div_ceil(4);
                    if advance == 0 {
                        // 最初から空のプロパティー（要素数0の `TARGETS` など）は空として扱い、監視を続ける。
                        if data.is_empty() && reply.bytes_after == 0 {
                            return Ok(Some(data));
                        }
                        return Err(Error("the dragged contents are empty".into()));
                    }
                    offset += advance;
                    let more = reply.bytes_after > 0;
                    data.extend(reply.value);
                    if data.len() > limit {
                        return Ok(None);
                    }
                    if !more {
                        return Ok(Some(data));
                    }
                }
            }
            Some(_) => {}
            None => thread::sleep(Duration::from_millis(2)),
        }
    }
    Ok(None)
}

/// ホストのアプリがドラッグで渡している形式（XdndSelection の TARGETS）。分からなければ空。
pub(super) fn offered(conn: &RustConnection, root: Window) -> Result<Vec<String>, Error> {
    // 一覧は監視スレッドがユーザーのデータを読む前に調べるため、サイズ・件数・時間に上限を設ける。
    let targets: Vec<u32> = convert_within(conn, root, |atoms| atoms.TARGETS, MAX_TARGETS_DATA)?
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect();
    let deadline = Instant::now() + REPLY_WAIT;
    let mut names = Vec::new();
    for target in targets.into_iter().take(MAX_TARGETS) {
        if Instant::now() >= deadline {
            break;
        }
        let name = conn.get_atom_name(target)?.reply()?.name;
        names.push(String::from_utf8_lossy(&name).into_owned());
    }
    Ok(names)
}

/// ホストのアプリがドラッグで渡している `mime` 形式の内容。
pub(super) fn read(
    conn: &RustConnection,
    root: Window,
    mime: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let target = atom(conn, mime)?;
    convert(conn, root, |_| target)
}

struct Drag<'a> {
    conn: &'a RustConnection,
    atoms: Atoms,
    source: Window,
    target: Window,
    types: Vec<u32>,
    data: &'a [u8],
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

    fn run(&self, root: Window, version: u32, at: Option<(i16, i16)>) -> Result<(), Error> {
        let (x, y) = match at {
            Some(at) => at,
            None => {
                let size = self.conn.get_geometry(self.target)?.reply()?;
                let (x, y) = (size.width as i16 / 2, size.height as i16 / 2);
                let center = self
                    .conn
                    .translate_coordinates(self.target, root, x, y)?
                    .reply()?;
                (center.dst_x, center.dst_y)
            }
        };
        let at = (u32::from(x as u16) << 16) | u32::from(y as u16);
        let mut first = [0; 3];
        for (slot, t) in first.iter_mut().zip(&self.types) {
            *slot = *t;
        }
        // 3つを超える形式は `XdndTypeList` を読ませる。
        let more = u32::from(self.types.len() > 3);
        self.send(
            self.atoms.XdndEnter,
            [version << 24 | more, first[0], first[1], first[2]],
        )?;
        // 受け手は、受け付けるかを決めるためにデータを読むことがある。返事が来るまで位置を送り直す。
        let position = [0, at, x11rb::CURRENT_TIME, self.atoms.XdndActionCopy];
        self.send(self.atoms.XdndPosition, position)?;
        // 返事が来なければ、抜ける前に離れる（受け手にドラッグ状態を残さない）。
        let mut accepted = match self.wait(self.atoms.XdndStatus) {
            Ok(status) => status[1] & 1 != 0,
            Err(error) => {
                let _ = self.send(self.atoms.XdndLeave, [0; 4]);
                return Err(error);
            }
        };
        let deadline = Instant::now() + REPLY_WAIT;
        while !accepted && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
            self.send(self.atoms.XdndPosition, position)?;
            accepted = match self.wait(self.atoms.XdndStatus) {
                Ok(status) => status[1] & 1 != 0,
                Err(error) => {
                    let _ = self.send(self.atoms.XdndLeave, [0; 4]);
                    return Err(error);
                }
            };
        }
        if !accepted {
            self.send(self.atoms.XdndLeave, [0; 4])?;
            return Err(Error("the game window refused the drop".into()));
        }
        self.send(self.atoms.XdndDrop, [0, x11rb::CURRENT_TIME, 0, 0])?;
        // 完了の成功／失敗も見る（失敗したドロップを成功として扱わない）。
        // 成功フラグはバージョン5以降の定義であり、バージョン4の受け手は付けない。
        let finished = self.wait(self.atoms.XdndFinished)?;
        if version >= 5 && finished[1] & 1 == 0 {
            return Err(Error("the drop was not accepted".into()));
        }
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
                    let written = if self.types.contains(&request.target) {
                        self.conn.change_property8(
                            PropMode::REPLACE,
                            request.requestor,
                            property,
                            request.target,
                            self.data,
                        )?;
                        property
                    } else if request.target == self.atoms.TARGETS {
                        self.conn.change_property32(
                            PropMode::REPLACE,
                            request.requestor,
                            property,
                            AtomEnum::ATOM,
                            &self.types,
                        )?;
                        property
                    } else if request.target == self.atoms.TEXT {
                        // 送るバイト列は UTF-8 のため、`TEXT` の要求にも実際の符号化である `UTF8_STRING` で返す。
                        self.conn.change_property8(
                            PropMode::REPLACE,
                            request.requestor,
                            property,
                            self.atoms.UTF8_STRING,
                            self.data,
                        )?;
                        property
                    } else {
                        // TIMESTAMP など、答えられない要求は拒否する。選択を取得した時点の
                        // X サーバー時刻を持たないため、別の時刻系の値を返さない。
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
