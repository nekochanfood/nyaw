//! 画像（RGBA）: 縮小、色の読み取り、PNG の読み書き。

use std::path::Path;

/// 絵（RGBA。アルファは乗算しない）
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// 透明な絵
    pub fn new(width: u32, height: u32) -> Self {
        Self::filled(width, height, [0; 4])
    }

    /// 一色の絵
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        Self {
            width,
            height,
            rgba: rgba.repeat((width * height) as usize),
        }
    }

    /// (x, y) の画素
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].try_into().unwrap()
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].copy_from_slice(&rgba);
    }

    /// 長いほうの辺を `side` 画素にする（縦横比は保つ）。
    pub fn fit(&self, side: u32) -> Image {
        let (w, h) = (self.width as f32, self.height as f32);
        let scale = side as f32 / w.max(h);
        let size = (
            ((w * scale).round() as u32).max(1),
            ((h * scale).round() as u32).max(1),
        );
        self.shrink(size.0, size.1)
    }

    /// 面積の比で縮める（色はアルファで重み付けする）。
    pub fn shrink(&self, width: u32, height: u32) -> Image {
        let (sx, sy) = (
            self.width as f32 / width as f32,
            self.height as f32 / height as f32,
        );
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let span =
            |from: f32, to: f32, i: u32| (to.min(i as f32 + 1.0) - from.max(i as f32)).max(0.0);
        for oy in 0..height {
            let (y0, y1) = (oy as f32 * sy, (oy + 1) as f32 * sy);
            for ox in 0..width {
                let (x0, x1) = (ox as f32 * sx, (ox + 1) as f32 * sx);
                let mut rgb = [0.0f32; 3];
                let (mut alpha, mut area) = (0.0, 0.0);
                for iy in y0 as u32..(y1.ceil() as u32).min(self.height) {
                    for ix in x0 as u32..(x1.ceil() as u32).min(self.width) {
                        let weight = span(x0, x1, ix) * span(y0, y1, iy);
                        let p = self.pixel(ix, iy);
                        let a = f32::from(p[3]) * weight;
                        for (c, s) in rgb.iter_mut().zip(&p[..3]) {
                            *c += f32::from(*s) * a;
                        }
                        alpha += a;
                        area += weight;
                    }
                }
                let color = if alpha > 0.0 {
                    rgb.map(|c| (c / alpha).round() as u8)
                } else {
                    [0; 3]
                };
                rgba.extend(color);
                rgba.push((alpha / area).round() as u8);
            }
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    /// 描かれた（透明でない画素のある）いちばん左の列。何も描かれていなければ `None`
    pub fn drawn_left(&self) -> Option<u32> {
        (0..self.width).find(|&x| (0..self.height).any(|y| self.pixel(x, y)[3] > 0))
    }

    /// 描かれた（透明でない画素のある）いちばん右の列。何も描かれていなければ `None`
    pub fn drawn_right(&self) -> Option<u32> {
        (0..self.width)
            .rev()
            .find(|&x| (0..self.height).any(|y| self.pixel(x, y)[3] > 0))
    }

    /// PNG で書き出す（フォルダがなければ作る）。
    pub fn write_png(&self, path: &Path) -> Result<(), String> {
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
        }
        let file = std::fs::File::create(path).map_err(|e| fail(&e))?;
        let mut png = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        png.set_color(png::ColorType::Rgba);
        png.set_compression(png::Compression::High);
        png.write_header()
            .and_then(|mut w| w.write_image_data(&self.rgba))
            .map_err(|e| fail(&e))
    }

    /// RGBA の PNG を読む（ほかの形式は [`crate::media::decode`]）。
    pub fn read_png(bytes: &[u8]) -> Result<Image, String> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .map_err(|e| e.to_string())?;
        let mut rgba = vec![0; reader.output_buffer_size().ok_or("too large")?];
        let info = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(format!("not 8-bit RGBA: {:?}", info.color_type));
        }
        rgba.truncate(info.buffer_size());
        Ok(Image {
            width: info.width,
            height: info.height,
            rgba,
        })
    }
}

/// `#rrggbb` を色にする。
pub fn color(hex: &str) -> Result<[u8; 3], String> {
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    let channel = |i: usize| {
        digits
            .get(i..i + 2)
            .and_then(|d| u8::from_str_radix(d, 16).ok())
    };
    match (digits.len(), channel(0), channel(2), channel(4)) {
        (6, Some(r), Some(g), Some(b)) => Ok([r, g, b]),
        _ => Err(format!("not a color (#rrggbb): {hex}")),
    }
}

/// `frames`（`density` 倍の画素で描いたパネルの絵）のうち、等倍の絵 `texture` と同じ絵。大きさの合うものの中から、
/// 間引いた画素がいちばん近いものを選ぶ。
pub fn sharp_of<'a>(frames: &'a [Image], texture: &Image, density: u32) -> Option<&'a Image> {
    let (w, h) = (texture.width, texture.height);
    let sized = frames
        .iter()
        .filter(|f| (f.width, f.height) == (w * density, h * density));
    sized.min_by_key(|f| {
        let mut diff = 0u64;
        for y in (0..h).step_by(4) {
            for x in (0..w).step_by(4) {
                let (a, b) = (texture.pixel(x, y), f.pixel(x * density, y * density));
                diff += a
                    .iter()
                    .zip(b)
                    .map(|(a, b)| u64::from(a.abs_diff(b)))
                    .sum::<u64>();
            }
        }
        diff
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_averages_by_area_and_weights_colour_by_alpha() {
        let mut image = Image::new(2, 2);
        image.set_pixel(0, 0, [255, 0, 0, 255]);
        image.set_pixel(1, 0, [0, 0, 255, 255]);
        let one = image.shrink(1, 1);
        // 透明な画素の色（黒）は混ぜない。アルファは面積の平均
        assert_eq!(one.rgba, vec![128, 0, 128, 128]);
        let empty = Image::new(2, 2).shrink(1, 1);
        assert_eq!(empty.rgba, vec![0, 0, 0, 0]);
    }

    #[test]
    fn fitting_keeps_the_aspect_ratio() {
        let image = Image::filled(400, 100, [1, 2, 3, 255]);
        let fit = image.fit(100);
        assert_eq!((fit.width, fit.height), (100, 25));
        assert_eq!(fit.pixel(50, 10), [1, 2, 3, 255]);
        let tall = Image::filled(10, 1000, [0; 4]).fit(10);
        assert_eq!((tall.width, tall.height), (1, 10));
    }

    #[test]
    fn the_drawn_left_edge_is_the_first_column_with_alpha() {
        let mut image = Image::new(5, 3);
        assert_eq!(image.drawn_left(), None);
        assert_eq!(image.drawn_right(), None);
        image.set_pixel(3, 2, [0, 0, 0, 1]);
        image.set_pixel(4, 0, [0, 0, 0, 255]);
        assert_eq!(image.drawn_left(), Some(3));
        assert_eq!(image.drawn_right(), Some(4));
    }

    #[test]
    fn colours_are_read_from_hex() {
        assert_eq!(color("#f0f0f0"), Ok([240, 240, 240]));
        assert_eq!(color("00ff80"), Ok([0, 255, 128]));
        for bad in ["#fff", "#gggggg", "#0000000", "", "#ｆｆｆｆ"] {
            assert!(color(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn png_round_trips() {
        let dir = std::env::temp_dir().join(format!("studio-png-{}", std::process::id()));
        let path = dir.join("a/b.png");
        let mut image = Image::new(3, 2);
        image.set_pixel(2, 1, [9, 8, 7, 6]);
        image.write_png(&path).unwrap();
        let read = Image::read_png(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(read, image);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(Image::read_png(b"not a png").is_err());
        // 書けない場所は誤りとして返す
        assert!(image.write_png(&dir.join("x.png/\0")).is_err());
    }

    #[test]
    fn png_other_than_rgba_is_refused() {
        let mut bytes = Vec::new();
        let mut png = png::Encoder::new(&mut bytes, 1, 1);
        png.set_color(png::ColorType::Grayscale);
        png.write_header().unwrap().write_image_data(&[0]).unwrap();
        assert!(Image::read_png(&bytes).unwrap_err().contains("RGBA"));
    }

    #[test]
    fn the_sharp_frame_is_the_closest_one_of_the_right_size() {
        let texture = Image::filled(8, 8, [10, 10, 10, 255]);
        let frames = [
            Image::filled(16, 16, [200, 0, 0, 255]),
            Image::filled(16, 16, [12, 10, 10, 255]),
            // 大きさが違うものは選ばない
            Image::filled(8, 8, [10, 10, 10, 255]),
        ];
        let sharp = sharp_of(&frames, &texture, 2).unwrap();
        assert_eq!(sharp.pixel(0, 0), [12, 10, 10, 255]);
        assert!(sharp_of(&frames[2..], &texture, 2).is_none());
    }
}
