//! 画像の素材。JSON に埋め込んだもの（data URL）は自分で読み、外のファイルは呼び出し側に頼む。

use base64::Engine as _;
use kurbo::Size;
use serde_json::Value;
use tiny_skia::{IntSize, Pixmap};

use crate::{Error, Resource};

/// 読み込んだ画像。
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) pixels: Pixmap,
    /// 層の座標での大きさ。画素の数と違うときは、比を保って覆うように広げ、はみ出しを切る（lottie-web と同じ）。
    pub(crate) size: Size,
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
    })
}
