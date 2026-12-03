//! libei（EI プロトコル）による入力の送信。portal の RemoteDesktop の `ConnectToEIS` で得た接続を使う。
//!
//! RemoteDesktop の `NotifyPointerAxisDiscrete` は使わない。KDE Plasma 6.8 は、ノッチ数を換算せずに連続
//! スクロールの量として送るため、アプリには 1 ノッチが量 1（ホイールの 1 ノッチは 15）で届く。EI はノッチを
//! 120 を単位とする値で送る。`ConnectToEIS` を呼んだセッションでは Notify* を呼べないため、ポインタとキーボードも
//! この接続で送る。
//!
//! 受信は専用のスレッドが行い、装置の追加と停止を [`State`] に反映する。送信は呼び出し側のスレッドで行う。

use std::{
    collections::HashMap,
    os::{fd::OwnedFd, unix::net::UnixStream},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

use reis::{
    ei,
    event::{Connection, Device, DeviceCapability, EiEvent},
};

use super::{Button, Error};

/// 接続してから、使う装置が揃うまで待つ時間の上限。
const DEVICES_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    connection: Option<Connection>,
    /// 送信できる状態（resumed）の装置。
    devices: Vec<Device>,
    /// `start_emulating` に渡す通し番号。
    sequence: u32,
    /// 接続が終わった理由。
    closed: Option<String>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub(super) struct Eis {
    shared: Shared,
    /// 終了時に受信のスレッドを止めるための複製。
    socket: UnixStream,
}

/// ポインタの移動先。
pub(super) struct Target<'a> {
    /// 画面の配信のストリームと、EI の領域を対応付ける ID（提供されない場合がある）。
    pub mapping_id: Option<&'a str>,
    /// モニターの左上の位置（論理座標）。
    pub origin: (i32, i32),
}

impl Eis {
    /// 接続し、`wanted` の操作ができる装置が揃うまで待つ。
    pub fn connect(fd: OwnedFd, wanted: &[DeviceCapability]) -> Result<Self, Error> {
        let socket = UnixStream::from(fd);
        let keep = socket.try_clone().map_err(failed)?;
        let context = ei::Context::new(socket).map_err(failed)?;
        let shared = Shared::default();
        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("eis".into())
                .spawn(move || {
                    let reason = receive(&context, &shared);
                    let mut state = lock(&shared.0);
                    state.devices.clear();
                    state.closed = Some(reason);
                    shared.1.notify_all();
                })
                .map_err(failed)?;
        }
        let this = Self {
            shared,
            socket: keep,
        };
        let (state, timeout) = this
            .shared
            .1
            .wait_timeout_while(lock(&this.shared.0), DEVICES_TIMEOUT, |s| {
                s.closed.is_none()
                    && !wanted
                        .iter()
                        .all(|&c| s.devices.iter().any(|d| d.has_capability(c)))
            })
            .unwrap_or_else(|e| e.into_inner());
        if let Some(reason) = &state.closed {
            return Err(failed(reason));
        }
        if timeout.timed_out() {
            // 装置は後から追加されることがあるため、接続は使い続ける。
            logger::warn!("some input devices are not available yet");
        }
        drop(state);
        Ok(this)
    }

    /// `capability` を持つ装置に `f` の操作を送り、1 フレームとして確定する。該当する装置が無ければ何も送らない
    /// （画面のロック中など、コンポジタが装置を停止している間は入力を捨てる）。
    fn emit<T: ei::Interface>(
        &self,
        capability: DeviceCapability,
        f: impl FnOnce(&T),
    ) -> Result<(), Error> {
        let state = lock(&self.shared.0);
        if let Some(reason) = &state.closed {
            return Err(failed(reason));
        }
        // ボタンとホイールは、絶対座標の装置が持っていればそれに送る。
        let device = state
            .devices
            .iter()
            .filter(|d| d.has_capability(capability))
            .max_by_key(|d| d.has_capability(DeviceCapability::PointerAbsolute));
        match (device, &state.connection) {
            (Some(device), Some(connection)) => send(connection, device, f),
            _ => Ok(()),
        }
    }

    /// `target` のモニターの左上を原点とする位置（論理座標）へポインタを動かす。
    pub fn motion(&self, target: &Target, x: f32, y: f32) -> Result<(), Error> {
        let state = lock(&self.shared.0);
        if let Some(reason) = &state.closed {
            return Err(failed(reason));
        }
        let Some(connection) = &state.connection else {
            return Ok(());
        };
        let absolute: Vec<&Device> = state
            .devices
            .iter()
            .filter(|d| d.has_capability(DeviceCapability::PointerAbsolute))
            .collect();
        let areas: Vec<Vec<Area>> = absolute
            .iter()
            .map(|d| {
                d.regions()
                    .iter()
                    .map(|r| Area {
                        mapping_id: r.mapping_id.clone(),
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                    })
                    .collect()
            })
            .collect();
        match locate(&areas, target, x, y) {
            Some((index, (x, y))) => {
                send(connection, absolute[index], |p: &ei::PointerAbsolute| {
                    p.motion_absolute(x, y)
                })
            }
            None => Ok(()),
        }
    }

    pub fn button(&self, button: Button, down: bool) -> Result<(), Error> {
        let state = if down {
            ei::button::ButtonState::Press
        } else {
            ei::button::ButtonState::Released
        };
        self.emit(DeviceCapability::Button, |b: &ei::Button| {
            b.button(super::portal::evdev_button(button) as u32, state)
        })
    }

    /// ホイールをノッチ数で送る（上・右が正）。
    pub fn wheel(&self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        let (x, y) = scroll_amounts(vertical, horizontal);
        self.emit(DeviceCapability::Scroll, |s: &ei::Scroll| {
            s.scroll_discrete(x, y)
        })
    }

    /// キーを evdev のキーコードで送る。押下と解放は別のフレームにする。
    pub fn key(&self, code: u32, down: bool) -> Result<(), Error> {
        let state = if down {
            ei::keyboard::KeyState::Press
        } else {
            ei::keyboard::KeyState::Released
        };
        self.emit(DeviceCapability::Keyboard, |k: &ei::Keyboard| {
            k.key(code, state)
        })
    }
}

/// 装置の領域（EI の座標系の矩形）。
struct Area {
    mapping_id: Option<String>,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// `target` のモニターの左上を原点とする位置 (`x`, `y`) を、装置（`devices[i]` はその領域の一覧）と、
/// その装置の座標系の位置にする。対応する ID の領域があれば、その領域の位置を使う。無ければ、
/// モニターの位置を含む領域を持つ装置に送る。どれにも当たらなければ `None`。
fn locate(devices: &[Vec<Area>], target: &Target, x: f32, y: f32) -> Option<(usize, (f32, f32))> {
    let mapped = target.mapping_id.and_then(|id| {
        devices.iter().enumerate().find_map(|(i, areas)| {
            areas
                .iter()
                .find(|r| r.mapping_id.as_deref() == Some(id))
                .map(|r| (i, (r.x as f32 + x, r.y as f32 + y)))
        })
    });
    mapped.or_else(|| {
        let (px, py) = (target.origin.0 as f32 + x, target.origin.1 as f32 + y);
        let inside = |v: f32, start: u32, len: u32| v >= start as f32 && v < (start + len) as f32;
        devices
            .iter()
            .position(|areas| {
                areas
                    .iter()
                    .any(|r| inside(px, r.x, r.width) && inside(py, r.y, r.height))
            })
            .map(|i| (i, (px, py)))
    })
}

/// ノッチ数（上・右が正）を、EI の離散スクロールの量（水平, 垂直）にする。EI の軸は下・右が正で、1 ノッチは 120。
fn scroll_amounts(vertical: i32, horizontal: i32) -> (i32, i32) {
    (horizontal * 120, -vertical * 120)
}

impl Drop for Eis {
    fn drop(&mut self) {
        // 受信のスレッドは読み込みの終端で終了する。
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error(format!("libei: {e}"))
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn send<T: ei::Interface>(
    connection: &Connection,
    device: &Device,
    f: impl FnOnce(&T),
) -> Result<(), Error> {
    let Some(interface) = device.interface::<T>() else {
        return Ok(());
    };
    f(&interface);
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let micros = now.tv_sec as u64 * 1_000_000 + now.tv_nsec as u64 / 1_000;
    device.device().frame(connection.serial(), micros);
    connection.flush().map_err(failed)
}

/// 接続が終わるまでイベントを受け取り、装置の状態を `shared` に反映する。戻り値は終わった理由。
fn receive(context: &ei::Context, shared: &Shared) -> String {
    let (connection, events) =
        match context.handshake_blocking("nyaw", ei::handshake::ContextType::Sender) {
            Ok(started) => started,
            Err(e) => return e.to_string(),
        };
    lock(&shared.0).connection = Some(connection.clone());
    // 追加されたが、まだ送信できない装置。
    let mut paused: HashMap<ei::Device, Device> = HashMap::new();
    for event in events {
        let event = match event {
            Ok(event) => event,
            Err(e) => return e.to_string(),
        };
        match event {
            EiEvent::SeatAdded(e) => e.seat.bind_capabilities(
                DeviceCapability::PointerAbsolute
                    | DeviceCapability::Button
                    | DeviceCapability::Scroll
                    | DeviceCapability::Keyboard,
            ),
            EiEvent::DeviceAdded(e) => {
                paused.insert(e.device.device().clone(), e.device);
            }
            EiEvent::DeviceResumed(e) => {
                if let Some(device) = paused.remove(e.device.device()) {
                    let mut state = lock(&shared.0);
                    device
                        .device()
                        .start_emulating(connection.serial(), state.sequence);
                    state.sequence = state.sequence.wrapping_add(1);
                    state.devices.push(device);
                    shared.1.notify_all();
                }
            }
            EiEvent::DevicePaused(e) => {
                lock(&shared.0).devices.retain(|d| d != &e.device);
                paused.insert(e.device.device().clone(), e.device);
            }
            EiEvent::DeviceRemoved(e) => {
                paused.remove(e.device.device());
                lock(&shared.0).devices.retain(|d| d != &e.device);
            }
            EiEvent::Disconnected(e) => {
                return e.explanation.unwrap_or_else(|| "disconnected".into());
            }
            _ => {}
        }
        if let Err(e) = connection.flush() {
            return e.to_string();
        }
    }
    "disconnected".into()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
