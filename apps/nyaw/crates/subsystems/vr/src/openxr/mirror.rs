//! Linux の主アプリに読み込ませた API Layer から左目の一部を受け取る。
//! 1 接続につき 1 枚。古い要求の結果が次の撮影に混ざらないようにする。
use std::fs::File;
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::FileExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::time::Duration;

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg, sockopt};
use rustix::process::geteuid;

use crate::{MirrorImage, MirrorRead};

#[derive(Default)]
pub(super) struct Source {
    listener: Option<UnixListener>,
    peer: Option<UnixStream>,
}

impl Source {
    pub(super) fn new(enabled: bool) -> Self {
        let mut source = Self::default();
        if enabled {
            let name = format!("nyaw-qr-v1-{}", geteuid().as_raw());
            source.listener = SocketAddr::from_abstract_name(name)
                .and_then(|addr| UnixListener::bind_addr(&addr))
                .and_then(|listener| {
                    listener.set_nonblocking(true)?;
                    Ok(listener)
                })
                .ok();
        }
        source
    }

    pub(super) fn poll(&mut self) {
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
        if let Ok((peer, _)) = listener.accept()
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
            listener: None,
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
        // 実際に動いている nyaw と別の抽象ソケットを使う。
        let addr =
            SocketAddr::from_abstract_name(format!("nyaw-qr-test-{}", std::process::id())).unwrap();
        let listener = UnixListener::bind_addr(&addr).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut source = Source {
            listener: Some(listener),
            peer: None,
        };
        source.poll();
        assert!(!source.ready());
        let layer = UnixStream::connect_addr(&addr).unwrap();
        source.poll();
        assert!(source.ready());
        source.poll();
        assert!(source.ready());
        drop(layer);
        source.poll();
        assert!(!source.ready());
    }

    #[test]
    fn disconnect_does_not_return_an_older_image() {
        let (peer, layer) = UnixStream::pair().unwrap();
        drop(layer);
        assert!(receive(peer).is_err());
    }

    #[test]
    #[ignore = "API Layer を有効にし、中央に nyaw-openxr の QR コードを描画する"]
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
                    .any(|grid| grid.decode().is_ok_and(|(_, s)| s == "nyaw-openxr"))
            );
        }
    }
}
