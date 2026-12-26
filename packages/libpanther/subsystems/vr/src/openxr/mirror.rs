//! Linux の主アプリに読み込ませた API Layer から左目の一部を受け取る。
//! 1接続につき1枚。古い要求の結果が次のキャプチャーに混ざらないようにする。
use std::fs::{self, File};
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg, sockopt};
use rustix::process::geteuid;

use crate::{MirrorImage, MirrorRead};

struct Listener {
    path: PathBuf,
    socket: UnixListener,
    _lock: File,
}

impl Listener {
    fn bind(runtime: &Path, app: os::AppInfo) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(runtime)?;
        if !runtime.is_absolute()
            || !metadata.is_dir()
            || metadata.uid() != geteuid().as_raw()
            || metadata.mode() & 0o777 != 0o700
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "XDG_RUNTIME_DIR must be an absolute, user-owned directory with mode 0700",
            ));
        }
        let path = runtime.join(format!("{}-qr-v1.sock", app.config_name()));
        let address = SocketAddr::from_pathname(&path)?;
        // プロセスが異常終了しても、次の待受はロックを取って古いソケットを除去できる。
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_socket() => fs::remove_file(&path)?,
            Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "not a socket")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let socket = UnixListener::bind_addr(&address)?;
        let listener = Self {
            path,
            socket,
            _lock: lock,
        };
        listener.socket.set_nonblocking(true)?;
        Ok(listener)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // ロックを保持している間に名前を解放する。
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Default)]
pub(super) struct Source {
    enabled: bool,
    retry: Option<Instant>,
    /// 待受の作成はファイルを読み書きするため、背景のスレッドで行い結果をここで受け取る。
    binding: Option<Receiver<io::Result<Listener>>>,
    listener: Option<Listener>,
    peer: Option<UnixStream>,
}

impl Source {
    pub(super) fn new(enabled: bool) -> Self {
        let mut source = Self {
            enabled,
            ..Self::default()
        };
        source.ensure_listener();
        source
    }

    fn ensure_listener(&mut self) {
        if !self.enabled || self.listener.is_some() {
            return;
        }
        if self.binding.is_none() {
            if self.retry.is_some_and(|retry| Instant::now() < retry) {
                return;
            }
            let app = os::app();
            self.bind_in_background(move || {
                let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is unset")
                })?;
                Listener::bind(Path::new(&runtime), app)
            });
        }
        self.take_listener();
    }

    /// 作成を待つ間は待受なしでフレームを進める。
    fn bind_in_background(&mut self, bind: impl FnOnce() -> io::Result<Listener> + Send + 'static) {
        let (reply, binding) = mpsc::channel();
        match std::thread::Builder::new()
            .name("openxr-qr-bind".into())
            .spawn(move || {
                // 受け取る側がなければ、待受はここで破棄されて名前も解放される。
                let _ = reply.send(bind());
            }) {
            Ok(_) => self.binding = Some(binding),
            Err(error) => self.failed(error),
        }
    }

    fn take_listener(&mut self) {
        let Some(binding) = &self.binding else {
            return;
        };
        let result = match binding.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("the OpenXR capture socket thread stopped"))
            }
        };
        self.binding = None;
        match result {
            Ok(listener) => {
                self.listener = Some(listener);
                self.retry = None;
            }
            Err(error) => self.failed(error),
        }
    }

    fn failed(&mut self, error: io::Error) {
        if self.retry.is_none() {
            logger::warn!(
                "could not bind the OpenXR capture socket; will retry",
                error = error
            );
        }
        self.retry = Some(Instant::now() + Duration::from_secs(1));
    }

    pub(super) fn poll(&mut self) {
        self.ensure_listener();
        let Some(listener) = &self.listener else {
            return;
        };
        if let Some(peer) = &mut self.peer {
            // 応答は撮影時だけ。切断されたら次の主アプリを待つ。
            if matches!(peer.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock) {
                return;
            }
            self.peer = None;
        }
        if let Ok((peer, _)) = listener.socket.accept()
            && sockopt::socket_peercred(&peer).is_ok_and(|c| c.uid == geteuid())
            && peer.set_nonblocking(true).is_ok()
        {
            self.peer = Some(peer);
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.peer.is_some()
    }

    pub(super) fn begin(&mut self, region: [f32; 4]) -> Result<MirrorRead, String> {
        let mut peer = self.peer.take().ok_or("no OpenXR capture layer")?;
        peer.write_all(&region.map(f32::to_ne_bytes).concat())
            .map_err(|e| e.to_string())?;
        Ok(Box::new(move || receive(peer).map_err(|e| e.to_string())))
    }
}

fn receive(peer: UnixStream) -> io::Result<(MirrorImage, [f32; 4])> {
    peer.set_nonblocking(false)?;
    peer.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut marker = [0];
    recvmsg(
        &peer,
        &mut [IoSliceMut::new(&mut marker)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )?;
    let Some(RecvAncillaryMessage::ScmRights(mut fds)) = control.drain().next() else {
        return Err(io::Error::other("OpenXR image unavailable"));
    };
    let fd = fds
        .next()
        .ok_or_else(|| io::Error::other("missing OpenXR image"))?;
    read_image(File::from(fd))
}

// memfd の先頭は左目全体の幅・高さと切り抜いた矩形（原点と大きさ）。続いて RGBA8。
fn read_image(file: File) -> io::Result<(MirrorImage, [f32; 4])> {
    let mut header = [0; 24];
    file.read_exact_at(&mut header, 0)?;
    let [w, h, x, y, width, height] =
        std::array::from_fn(|i| u32::from_ne_bytes(header[i * 4..][..4].try_into().unwrap()));
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || width > w
        || height > h
        || x > w - width
        || y > h - height
        || file.metadata()?.len() != 24 + u64::from(width) * u64::from(height) * 4
    {
        return Err(io::Error::other("invalid OpenXR image bounds"));
    }
    let mut rgba = vec![0; (width * height * 4) as usize];
    file.read_exact_at(&mut rgba, 24)?;
    Ok((
        MirrorImage {
            width,
            height,
            rgba,
        },
        [
            x as f32 / w as f32,
            y as f32 / h as f32,
            (x + width) as f32 / w as f32,
            (y + height) as f32 / h as f32,
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::fs::{MemfdFlags, memfd_create};
    use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
    use std::io::IoSlice;
    use std::os::fd::AsFd;

    fn image(bounds: [u32; 6]) -> File {
        let mut file = File::from(memfd_create("test", MemfdFlags::CLOEXEC).unwrap());
        file.write_all(&bounds.map(u32::to_ne_bytes).concat())
            .unwrap();
        file.write_all(&[1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        file
    }

    #[test]
    fn receives_one_crop_and_its_pixel_aligned_bounds() {
        let (peer, mut layer) = UnixStream::pair().unwrap();
        let mut source = Source {
            peer: Some(peer),
            ..Source::default()
        };
        let read = source.begin([0.26, 0.5, 0.74, 1.0]).unwrap();
        assert!(!source.ready());
        let mut request = [0; 16];
        layer.read_exact(&mut request).unwrap();
        assert_eq!(request[..4], 0.26_f32.to_ne_bytes());
        let file = image([4, 2, 1, 1, 2, 1]);
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        let fds = [file.as_fd()];
        assert!(control.push(SendAncillaryMessage::ScmRights(&fds)));
        sendmsg(
            &layer,
            &[IoSlice::new(&[1])],
            &mut control,
            SendFlags::empty(),
        )
        .unwrap();
        let (pixels, bounds) = read().unwrap();
        assert_eq!(bounds, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(pixels.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn rejects_invalid_bounds_and_truncated_data() {
        for bounds in [
            [4, 2, 3, 0, 2, 1],
            [4, 2, u32::MAX, 0, 2, 1],
            [0, 2, 0, 0, 0, 1],
            [4, 2, 0, 0, 4, 2],
            [8192, 1, 0, 0, 8192, 1],
        ] {
            assert!(read_image(image(bounds)).is_err());
        }
    }

    #[test]
    fn capture_is_available_only_while_a_layer_is_connected() {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

        let runtime = std::env::temp_dir().join(format!("xr-qr-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let app = os::AppInfo {
            id: "capture-test",
            ..os::AppInfo::UNNAMED
        };
        let path = runtime.join(format!("{}-qr-v1.sock", app.config_name()));
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o770)).unwrap();
        assert_eq!(
            Listener::bind(&runtime, app).err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();

        // 異常終了で残ったソケットを回収するが、稼働中の待受は置き換えない。
        drop(UnixListener::bind(&path).unwrap());
        let mut source = Source {
            listener: Some(Listener::bind(&runtime, app).unwrap()),
            ..Source::default()
        };
        assert!(Listener::bind(&runtime, app).is_err());
        source.poll();
        assert!(!source.ready());
        let layer = UnixStream::connect(&path).unwrap();
        source.poll();
        assert!(source.ready());
        source.poll();
        assert!(source.ready());
        drop(layer);
        source.poll();
        assert!(!source.ready());
        drop(source);
        assert!(!path.exists());
        fs::remove_dir_all(runtime).unwrap();
    }

    #[test]
    fn binds_off_the_frame_loop_and_retries_after_a_failure() {
        use std::os::unix::fs::DirBuilderExt;

        fn settle(source: &mut Source) {
            let start = Instant::now();
            while source.binding.is_some() {
                assert!(start.elapsed() < Duration::from_secs(5));
                source.take_listener();
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        let mut source = Source {
            enabled: true,
            ..Source::default()
        };
        source.bind_in_background(|| Err(io::Error::other("unavailable")));
        settle(&mut source);
        assert!(source.listener.is_none());
        assert!(source.retry.is_some());
        // 再試行の時刻までは作り直さない。
        source.ensure_listener();
        assert!(source.binding.is_none());

        let runtime = std::env::temp_dir().join(format!("xr-qr-bg-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let app = os::AppInfo {
            id: "capture-bg-test",
            ..os::AppInfo::UNNAMED
        };
        let dir = runtime.clone();
        source.bind_in_background(move || Listener::bind(&dir, app));
        settle(&mut source);
        assert!(source.listener.is_some());
        assert!(source.retry.is_none());
        drop(source);
        fs::remove_dir_all(runtime).unwrap();
    }

    #[test]
    fn disconnect_does_not_return_an_older_image() {
        let (peer, layer) = UnixStream::pair().unwrap();
        drop(layer);
        assert!(receive(peer).is_err());
    }

    #[test]
    #[ignore = "API Layer を有効にし、中央に openxr-capture の QR コードを描画する"]
    fn reads_openxr_qr() {
        use crate::{Eye, VrBackend};
        let mut backend = super::super::OpenXrBackend::new(false).unwrap();
        for _ in 0..2 {
            let start = std::time::Instant::now();
            while !backend.can_mirror() {
                assert!(start.elapsed() < Duration::from_secs(10));
                backend.poll();
                std::thread::sleep(Duration::from_millis(10));
            }
            let view = backend.eye_view(Eye::Left).unwrap();
            assert!(view.left < view.right && view.down < view.up);
            let read = backend
                .begin_mirror(Eye::Left, [0.25, 0.25, 0.75, 0.75])
                .unwrap();
            let (image, region) = read().unwrap();
            eprintln!("{}x{} {region:?}", image.width, image.height);
            let w = image.width as usize;
            let mut prepared =
                rqrr::PreparedImage::prepare_from_greyscale(w, image.height as usize, |x, y| {
                    image.rgba[4 * (y * w + x)]
                });
            assert!(
                prepared
                    .detect_grids()
                    .iter()
                    .any(|grid| grid.decode().is_ok_and(|(_, s)| s == "openxr-capture"))
            );
        }
    }
}
