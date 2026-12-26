//! 画像の素材。JSON に埋め込んだもの（data URL）は自分で読み、外のファイルは呼び出し側に要求する。

use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use kurbo::Size;
use serde_json::Value;
use tiny_skia::{IntSize, Pixmap};

use crate::{Error, Resource};

/// 読み込んだ画像。
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) pixels: Pixmap,
    /// 層の座標での大きさ。ピクセルの数と違うときは、比を保って覆うように広げ、はみ出しを切る（`lottie-web` と同じ）。
    pub(crate) size: Size,
    /// 最後に作った縮小した画像と、何ピクセルごとに平均したか。大きさの変わらない画像を、フレームごとに縮めない。
    small: Mutex<Option<(u32, Arc<Pixmap>)>>,
}

impl Picture {
    /// `every` ピクセル四方ごとに平均した画像。
    pub(crate) fn shrunk(&self, every: u32) -> Option<Arc<Pixmap>> {
        let lock = || self.small.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, small)) = lock().as_ref().filter(|(own, _)| *own == every) {
            return Some(small.clone());
        }
        let small = Arc::new(shrunk(&self.pixels, every)?);
        *lock() = Some((every, small.clone()));
        Some(small)
    }
}

/// `every` ピクセル四方ごとに平均した画像。端で余るピクセルは捨てる。
fn shrunk(pixels: &Pixmap, every: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(pixels.width() / every, pixels.height() / every)?;
    let (width, area) = (pixels.width(), u64::from(every).pow(2));
    let source = pixels.data().as_chunks::<4>().0;
    let columns = out.width();
    for (n, p) in (out.data_mut().as_chunks_mut::<4>().0.iter_mut()).enumerate() {
        let (x, y) = (n as u32 % columns * every, n as u32 / columns * every);
        let mut sum = [0u64; 4];
        for row in y..y + every {
            let from = (row * width + x) as usize;
            for c in &source[from..from + every as usize] {
                (0..4).for_each(|k| sum[k] += u64::from(c[k]));
            }
        }
        *p = sum.map(|s| (s / area) as u8);
    }
    Some(out)
}

pub(crate) fn read(
    asset: &Value,
    load: &dyn Fn(Resource) -> Option<Vec<u8>>,
) -> Result<Picture, Error> {
    let text = |name: &str| asset.get(name).and_then(Value::as_str).unwrap_or_default();
    let name = text("p");
    let bytes = match name.strip_prefix("data:").and_then(|d| d.split_once(',')) {
        Some((kind, data)) if kind.ends_with(";base64") => {
            base64::engine::general_purpose::STANDARD
                .decode(data.trim())
                .map_err(|_| Error::Format("埋め込んだ画像を読めない"))?
        }
        Some(_) => return Err(Error::Unsupported("base64 でない data URL".into())),
        None => {
            let path = format!("{}{name}", text("u"));
            load(Resource::Image(&path))
                .ok_or_else(|| Error::Unsupported(format!("外のファイルの画像 {path}")))?
        }
    };
    let decoded = image::load_from_memory(&bytes)
        .map_err(|e| Error::Unsupported(format!("画像の形式 ({e})")))?
        .into_rgba8();
    let (width, height) = decoded.dimensions();
    let mut data = decoded.into_raw();
    for p in data.as_chunks_mut::<4>().0 {
        let a = u16::from(p[3]);
        p[..3]
            .iter_mut()
            .for_each(|c| *c = ((u16::from(*c) * a + 127) / 255) as u8);
    }
    let pixels = IntSize::from_wh(width, height)
        .and_then(|size| Pixmap::from_vec(data, size))
        .ok_or(Error::Format("画像の大きさが 0"))?;
    let num = |name: &str, d: u32| {
        let own = asset.get(name).and_then(Value::as_f64);
        own.filter(|v| *v > 0.).unwrap_or(d.into())
    };
    Ok(Picture {
        pixels,
        size: Size::new(num("w", width), num("h", height)),
        small: Mutex::default(),
    })
}
