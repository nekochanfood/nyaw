//! Lottie の再生。[`Animation::from_json`] で読み、[`Animation::render`] で指定フレームを描き、
//! [`Animation::hit`] で押した位置にある部品の `cl` を返す。区間の名前（マーカー）は [`Animation::marker`]。
//! [`bgra`] は、描いた画像を GPUI のピクセルの並びにする。
//! 対応する機能と、対応しないものの扱いは AGENT.md を参照。

mod blend;
mod doc;
mod effect;
mod expression;
mod image;
mod matrix;
mod model;
mod modify;
mod pixels;
mod render;
mod scene;
mod script;
mod style;
mod text;
mod value;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use kurbo::{Affine, Point};
pub use tiny_skia::Pixmap;

use doc::{Cx, Doc, Scope};
use model::{Comp, Reader};
use render::Shutter;
use text::Fonts;

/// 読み込みの失敗。
#[derive(Debug)]
pub enum Error {
    Json(serde_json::Error),
    /// JSON の形が Lottie として読めない。
    Format(&'static str),
    /// このクレートが描けない機能を使っている。
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(e) => write!(f, "JSON を読めない: {e}"),
            Error::Format(m) => write!(f, "Lottie の形でない: {m}"),
            Error::Unsupported(m) => write!(f, "対応していない機能: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// JSON に入っていない素材（[`Animation::from_json_with`]）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resource<'a> {
    /// 画像のファイル。内容は PNG、JPEG、WebP、GIF のどれか。
    Image(&'a str),
    /// フォントのファイル（TrueType か OpenType）。文字の形が JSON に入っていないときだけ求める。
    Font {
        family: &'a str,
        style: &'a str,
        path: &'a str,
    },
}

/// 名前の付いた区間（Lottie のマーカー）。
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub name: String,
    /// 始まりのフレーム。
    pub start: f64,
    /// 長さ（フレーム）。
    pub duration: f64,
}

impl Marker {
    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

/// 読み込んだアニメーション。描画はどのスレッドからでも呼べる（[`Send`] + [`Sync`]）。
#[derive(Debug)]
pub struct Animation {
    /// 合成の大きさ。
    pub width: f64,
    pub height: f64,
    /// 1秒あたりのフレーム数。
    pub frame_rate: f64,
    /// 最初と最後（含まない）のフレーム。
    pub in_point: f64,
    pub out_point: f64,
    root: Comp,
    assets: HashMap<String, Comp>,
    shutter: Option<Shutter>,
    markers: Vec<Marker>,
}

impl Animation {
    /// 読み込む。外のファイルの画像やフォントが要る素材は断る（[`Self::from_json_with`] を使う）。
    pub fn from_json(json: &str) -> Result<Self, Error> {
        Self::from_json_with(json, &|_| None)
    }

    /// 読み込む。JSON に入っていない素材は、`load` に内容を要求する（`None` を返すと断る）。
    pub fn from_json_with(
        json: &str,
        load: &dyn Fn(Resource) -> Option<Vec<u8>>,
    ) -> Result<Self, Error> {
        let root: serde_json::Value = serde_json::from_str(json).map_err(Error::Json)?;
        let num = |name: &str| {
            root.get(name)
                .and_then(serde_json::Value::as_f64)
                .ok_or(Error::Format("合成の値がない"))
        };
        let markers = root
            .get("markers")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| {
                Some(Marker {
                    name: m.get("cm")?.as_str()?.to_owned(),
                    start: m.get("tm")?.as_f64()?,
                    duration: m.get("dr")?.as_f64()?,
                })
            })
            .collect();
        let (width, height, frame_rate) = (num("w")?, num("h")?, num("fr")?);
        let (in_point, out_point) = (num("ip")?, num("op")?);
        let shutter = root.get("mb").and_then(|mb| {
            let num = |name: &str, d: f64| {
                mb.get(name)
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(d)
            };
            let angle = num("sa", 0.);
            (angle > 0.).then(|| Shutter {
                angle: angle.min(720.),
                phase: num("sp", 0.),
                samples: num("spf", 16.).clamp(1., 64.) as u32,
            })
        });
        let doc = Arc::new(Doc::new(root, frame_rate));
        let scope = Scope {
            comp: None,
            layer: usize::MAX,
        };
        let fonts = Arc::new(Fonts::read(Cx { doc: &doc, scope }, load)?);
        // 文字の範囲を調べるエクスプレッションも、同じフォントを使う
        let fonts = doc.fonts.get_or_init(|| fonts).clone();
        let mut reader = Reader {
            doc: &doc,
            load,
            pictures: HashMap::new(),
            fonts,
        };
        let root = model::comp(&mut reader, None)?;
        let assets = model::assets(&mut reader)?;
        model::drawable(&root, &assets, shutter.map_or(1, |s| s.samples))?;
        Ok(Animation {
            width,
            height,
            frame_rate,
            in_point,
            out_point,
            root,
            assets,
            shutter,
            markers,
        })
    }

    /// 名前 `name` の区間。
    pub fn marker(&self, name: &str) -> Option<&Marker> {
        self.markers.iter().find(|m| m.name == name)
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// `frame` を `width` × `height` ピクセルに描く（合成の全体をその大きさに合わせる）。
    /// ピクセルは乗算済みの RGBA。大きさが0なら `None`。
    pub fn render(&self, frame: f64, width: u32, height: u32) -> Option<Pixmap> {
        let mut pixmap = Pixmap::new(width, height)?;
        let base =
            Affine::scale_non_uniform(width as f64 / self.width, height as f64 / self.height);
        let ctx = render::Ctx {
            assets: &self.assets,
            frame_rate: self.frame_rate,
            shutter: self.shutter,
            width,
            height,
        };
        render::layers(&ctx, &self.root, frame, base, &mut pixmap, None);
        Some(pixmap)
    }

    /// `frame` で、合成の座標 `(x, y)` にある、`cl` の付いた塗りか線の `cl` を返す（手前のものを優先）。
    /// 型やマスクによる切り抜きと、カメラの遠近は考えない。
    pub fn hit(&self, frame: f64, x: f64, y: f64) -> Option<String> {
        render::hit(
            &self.assets,
            self.frame_rate,
            &self.root,
            frame,
            Affine::IDENTITY,
            Point::new(x, y),
        )
    }
}

/// 描いた画像の色だけを指定した灰色にする（透け方はそのまま）。
pub fn tint_gray(pixmap: &mut Pixmap, gray: u8) {
    for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
        let value = (u16::from(gray) * u16::from(pixel[3]) + 127) / 255;
        pixel[..3].fill(value as u8);
    }
}

/// 描いた画像のピクセルを、GPUI の画像の並び（乗算していない BGRA）にする。
/// 全ピクセルを処理するので、開発ビルドでも最適化するこのクレートに置く。
pub fn bgra(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        out.extend_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    out
}
