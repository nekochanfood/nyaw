//! 変換の関数の単体テストと、テスト内の EI サーバー（`reis` のサーバー側。コンポジタの役）に接続して、
//! 送った入力を受け取る検証。

use std::{io::ErrorKind, thread, time::Instant};

use reis::{
    PendingRequestResult, eis, handshake::EisHandshaker, request::EisRequest,
    request::EisRequestConverter,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::*;

use DeviceCapability::{Button as Buttons, Keyboard, PointerAbsolute, Scroll};

const TIMEOUT: Duration = Duration::from_secs(5);

/// 装置の領域（mapping_id、x、y、幅、高さ）。
type Region = (Option<&'static str>, u32, u32, u32, u32);

/// サーバーが提供する装置。
#[derive(Clone, Copy)]
pub(in crate::linux) struct Offer {
    name: &'static str,
    capabilities: &'static [DeviceCapability],
    regions: &'static [Region],
}

pub(in crate::linux) const MOUSE: Offer = Offer {
    name: "mouse",
    capabilities: &[Buttons, Scroll],
    regions: &[],
};
pub(in crate::linux) const LEFT: Offer = Offer {
    name: "left",
    capabilities: &[PointerAbsolute, Buttons, Scroll],
    regions: &[(Some("left"), 0, 0, 100, 100)],
};
const RIGHT: Offer = Offer {
    name: "right",
    capabilities: &[PointerAbsolute],
    regions: &[(Some("right"), 500, 20, 100, 100)],
};
pub(in crate::linux) const KEYS: Offer = Offer {
    name: "keys",
    capabilities: &[Keyboard],
    regions: &[],
};

pub(in crate::linux) struct Server {
    context: eis::Context,
    requests: EisRequestConverter,
    devices: Vec<reis::request::Device>,
}

/// クライアントの次の要求。
fn read(context: &eis::Context) -> eis::Request {
    loop {
        match context.pending_request() {
            Some(PendingRequestResult::Request(request)) => return request,
            Some(_) => panic!("the client sent an invalid request"),
            None => {
                readable(context);
                context.read().expect("the client closed the connection");
            }
        }
    }
}

fn readable(context: &eis::Context) {
    let timeout = Timespec {
        tv_sec: TIMEOUT.as_secs() as _,
        tv_nsec: 0,
    };
    let ready = poll(&mut [PollFd::new(context, PollFlags::IN)], Some(&timeout)).unwrap();
    assert!(ready > 0, "no request from the client");
}

impl Server {
    /// ハンドシェイクの後、クライアントが操作を選んだら `offers` の装置を使える状態で追加する。
    pub(in crate::linux) fn start(socket: UnixStream, offers: &[Offer]) -> Self {
        let context = eis::Context::new(socket).unwrap();
        let mut handshaker = EisHandshaker::new(&context, 1);
        let handshake = loop {
            if let Some(done) = handshaker.handle_request(read(&context)).unwrap() {
                break done;
            }
        };
        let mut this = Self {
            requests: EisRequestConverter::new(&context, handshake, 1),
            context,
            devices: Vec::new(),
        };
        let seat = this
            .requests
            .handle()
            .add_seat(Some("seat"), PointerAbsolute | Buttons | Scroll | Keyboard);
        this.flush();
        assert!(matches!(this.next(), EisRequest::Bind(_)));
        for offer in offers {
            let device = seat.add_device(
                Some(offer.name),
                eis::device::DeviceType::Virtual,
                offer.capabilities.iter().copied().collect(),
                |device| {
                    for &(mapping_id, x, y, width, height) in offer.regions {
                        if let Some(id) = mapping_id {
                            device.device().region_mapping_id(id);
                        }
                        device.device().region(x, y, width, height, 1.0);
                    }
                },
            );
            device.resumed();
            this.devices.push(device);
        }
        this.flush();
        this
    }

    fn flush(&self) {
        self.requests.handle().flush().unwrap();
    }

    fn next(&mut self) -> EisRequest {
        loop {
            if let Some(request) = self.requests.next_request() {
                return request;
            }
            let request = read(&self.context);
            self.requests.handle_request(request).unwrap();
        }
    }

    /// 次の入力と、受け取った装置の名前。フレームの区切りは読み飛ばす。
    pub(in crate::linux) fn input(&mut self) -> (String, EisRequest) {
        loop {
            let request = self.next();
            if matches!(request, EisRequest::Frame(_)) {
                continue;
            }
            let name = request.device().and_then(|d| d.name()).unwrap_or_default();
            return (name.to_owned(), request);
        }
    }

    pub(in crate::linux) fn started(&mut self, name: &str) {
        let (device, request) = self.input();
        assert!(
            matches!(request, EisRequest::DeviceStartEmulating(_)),
            "{request:?}"
        );
        assert_eq!(device, name);
    }

    /// クライアントが接続を閉じるのを待つ。
    fn closed(&self) {
        loop {
            readable(&self.context);
            match self.context.read() {
                Ok(_) => while self.context.pending_request().is_some() {},
                Err(e) => return assert_eq!(e.kind(), ErrorKind::UnexpectedEof),
            }
        }
    }
}

/// `offers` の装置を持つサーバーに、`wanted` の操作で接続する。
fn connect(offers: &'static [Offer], wanted: &'static [DeviceCapability]) -> (Eis, Server) {
    let (client, server) = UnixStream::pair().unwrap();
    let server = thread::spawn(move || Server::start(server, offers));
    let eis =
        Eis::connect(client.into(), wanted).unwrap_or_else(|e| panic!("cannot connect: {}", e.0));
    let mut server = server.join().unwrap();
    wait(&eis, |s| s.devices.len() == offers.len());
    for offer in offers {
        server.started(offer.name);
    }
    (eis, server)
}

/// 受信のスレッドが状態を反映するまで待つ。
fn wait(eis: &Eis, done: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !done(&lock(&eis.shared.0)) {
        assert!(start.elapsed() < TIMEOUT, "the connection did not change");
        thread::sleep(Duration::from_millis(5));
    }
}

pub(in crate::linux) fn ok(result: Result<(), Error>) {
    result.unwrap_or_else(|e| panic!("{}", e.0));
}

fn pressed(server: &mut Server) -> (String, u32, bool) {
    match server.input() {
        (name, EisRequest::Button(b)) => {
            (name, b.button, b.state == eis::button::ButtonState::Press)
        }
        (_, other) => panic!("expected a button: {other:?}"),
    }
}

#[test]
fn buttons_and_the_wheel_go_to_the_absolute_device() {
    let (eis, mut server) = connect(&[LEFT, MOUSE], &[PointerAbsolute, Buttons, Scroll]);

    ok(eis.button(Button::Left, true));
    ok(eis.button(Button::Right, false));
    assert_eq!(pressed(&mut server), ("left".into(), 0x110, true));
    assert_eq!(pressed(&mut server), ("left".into(), 0x111, false));

    // 1 ノッチは 120。上は負。
    ok(eis.wheel(1, 0));
    match server.input() {
        (name, EisRequest::ScrollDiscrete(s)) => {
            assert_eq!(
                (name.as_str(), s.discrete_dx, s.discrete_dy),
                ("left", 0, -120)
            );
        }
        (_, other) => panic!("expected a scroll: {other:?}"),
    }

    // 接続を捨てると、ソケットも閉じる。
    drop(eis);
    server.closed();
}

#[test]
fn keys_are_sent_as_evdev_codes() {
    let (eis, mut server) = connect(&[KEYS], &[Keyboard]);
    for down in [true, false] {
        ok(eis.key(30, down));
        match server.input() {
            (_, EisRequest::KeyboardKey(k)) => {
                assert_eq!(k.key, 30);
                assert_eq!(k.state == eis::keyboard::KeyState::Press, down);
            }
            (_, other) => panic!("expected a key: {other:?}"),
        }
    }
    // 該当する装置が無い操作は、何も送らずに成功する。
    ok(eis.button(Button::Left, true));
    ok(eis.key(31, true));
    assert!(matches!(server.input(), (_, EisRequest::KeyboardKey(k)) if k.key == 31));
}

#[test]
fn the_pointer_moves_on_the_device_of_the_monitor() {
    let (eis, mut server) = connect(&[LEFT, RIGHT], &[PointerAbsolute]);
    let mut moved = |mapping_id, origin| {
        let target = Target { mapping_id, origin };
        ok(eis.motion(&target, 3.0, 4.0));
        match server.input() {
            (name, EisRequest::PointerMotionAbsolute(m)) => (name, m.dx_absolute, m.dy_absolute),
            (_, other) => panic!("expected a motion: {other:?}"),
        }
    };
    // 対応する ID の領域があれば、その領域の位置を使う。
    assert_eq!(moved(Some("right"), (0, 0)), ("right".into(), 503.0, 24.0));
    // 無ければ、モニターの位置を含む領域の装置に送る。
    assert_eq!(moved(None, (0, 0)), ("left".into(), 3.0, 4.0));
    assert_eq!(moved(None, (500, 20)), ("right".into(), 503.0, 24.0));

    // どの領域にも無い位置は送らない。次に届くのは、その後の移動。
    let outside = Target {
        mapping_id: None,
        origin: (5000, 0),
    };
    ok(eis.motion(&outside, 3.0, 4.0));
    assert_eq!(moved(None, (0, 0)).0, "left");
}

#[test]
fn input_is_dropped_while_the_device_is_paused_or_removed() {
    let (eis, mut server) = connect(&[LEFT], &[Buttons]);
    server.devices[0].paused();
    server.flush();
    wait(&eis, |s| s.devices.is_empty());
    ok(eis.button(Button::Left, true));

    // 再開すると使い直す。停止中の操作が届いていれば、`start_emulating` より先に現れる。
    server.devices[0].resumed();
    server.flush();
    server.started("left");
    ok(eis.button(Button::Middle, true));
    assert_eq!(pressed(&mut server), ("left".into(), 0x112, true));

    server.devices[0].remove();
    server.flush();
    wait(&eis, |s| s.devices.is_empty());
    ok(eis.button(Button::Left, true));
}

#[test]
fn input_fails_after_the_server_disconnects() {
    let (eis, server) = connect(&[LEFT], &[Buttons]);
    server
        .requests
        .handle()
        .disconnected(eis::connection::DisconnectReason::Disconnected, Some("bye"));
    wait(&eis, |s| s.closed.is_some());
    let target = Target {
        mapping_id: None,
        origin: (0, 0),
    };
    for result in [
        eis.button(Button::Left, true),
        eis.motion(&target, 1.0, 1.0),
    ] {
        assert_eq!(result.err().map(|e| e.0), Some("libei: bye".into()));
    }
}

#[test]
fn connecting_fails_when_the_server_closes() {
    let (client, server) = UnixStream::pair().unwrap();
    drop(server);
    let error = Eis::connect(client.into(), &[Buttons]).err().map(|e| e.0);
    assert!(error.is_some_and(|e| e.starts_with("libei: ")));
}

/// 使う装置が時間内に揃わなくても、ある装置は使える。
#[test]
fn a_connection_without_every_device_is_kept() {
    let (eis, mut server) = connect(&[KEYS], &[Keyboard, PointerAbsolute]);
    ok(eis.key(30, true));
    assert!(matches!(server.input(), (_, EisRequest::KeyboardKey(_))));
}

fn area(mapping_id: Option<&str>, x: u32, y: u32, width: u32, height: u32) -> Area {
    Area {
        mapping_id: mapping_id.map(str::to_owned),
        x,
        y,
        width,
        height,
    }
}

#[test]
fn a_notch_is_120_and_down_and_right_are_positive() {
    assert_eq!(scroll_amounts(1, 0), (0, -120));
    assert_eq!(scroll_amounts(-2, 0), (0, 240));
    assert_eq!(scroll_amounts(0, 1), (120, 0));
    assert_eq!(scroll_amounts(0, -1), (-120, 0));
}

#[test]
fn the_region_with_the_mapping_id_wins_over_the_origin() {
    let devices = [
        vec![area(Some("a"), 0, 0, 100, 100)],
        vec![area(Some("b"), 500, 20, 100, 100)],
    ];
    let target = Target {
        mapping_id: Some("b"),
        origin: (0, 0),
    };
    assert_eq!(
        locate(&devices, &target, 3.0, 4.0),
        Some((1, (503.0, 24.0)))
    );
}

#[test]
fn without_a_mapping_the_region_containing_the_monitor_is_used() {
    let devices = [
        vec![area(None, 0, 0, 1920, 1080)],
        vec![area(None, 1920, 0, 1920, 1080)],
    ];
    let target = Target {
        mapping_id: None,
        origin: (1920, 0),
    };
    assert_eq!(
        locate(&devices, &target, 10.0, 5.0),
        Some((1, (1930.0, 5.0)))
    );
    // 不明な ID は、位置による探索に落ちる。
    let target = Target {
        mapping_id: Some("missing"),
        origin: (0, 0),
    };
    assert_eq!(locate(&devices, &target, 10.0, 5.0), Some((0, (10.0, 5.0))));
}

#[test]
fn a_position_outside_every_region_is_dropped() {
    let devices = [vec![area(None, 0, 0, 100, 100)]];
    let target = Target {
        mapping_id: None,
        origin: (0, 0),
    };
    // 領域の端（幅の位置）は外。
    assert_eq!(locate(&devices, &target, 100.0, 0.0), None);
    assert_eq!(locate(&devices, &target, -1.0, 0.0), None);
    assert_eq!(locate(&[], &target, 0.0, 0.0), None);
}
