//! ffmpeg での動画と画像の読み書き（ffmpeg を PATH に置く）。PNG は ffmpeg なしで読み書きする。

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::Image;

/// 同じ大きさのフレーム（RGBA）を、`ffmpeg` で `out` に書き出す。`args` は書き出し方（コーデックなど）。
fn ffmpeg(
    size: (u32, u32),
    fps: u32,
    frames: impl Iterator<Item = Vec<u8>>,
    args: &[&str],
    out: &Path,
) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", out.display());
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    #[rustfmt::skip]
    let input = [
        "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba",
        "-s", &format!("{}x{}", size.0, size.1), "-r", &fps.to_string(), "-i", "-",
    ];
    let mut child = Command::new("ffmpeg")
        .args(input)
        .args(args)
        .arg(out)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| fail(&format!("ffmpeg is needed (put it on PATH): {e}")))?;
    let mut stdin = child.stdin.take().expect("piped");
    let written = frames
        .map(|frame| stdin.write_all(&frame))
        .find(Result::is_err);
    drop(stdin);
    let output = child.wait_with_output().map_err(|e| fail(&e))?;
    if !output.status.success() || written.is_some() {
        return Err(fail(&String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
}

/// フレームを VP9 の WebM にする。
pub fn webm(
    size: (u32, u32),
    fps: u32,
    frames: impl Iterator<Item = Vec<u8>>,
    out: &Path,
) -> Result<(), String> {
    #[rustfmt::skip]
    let args = [
        "-c:v", "libvpx-vp9", "-crf", "28", "-b:v", "0", "-cpu-used", "1", "-row-mt", "1",
        "-pix_fmt", "yuv420p",
        "-vf", "scale=out_color_matrix=bt709:out_range=tv",
        "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
    ];
    ffmpeg(size, fps, frames, &args, out)
}

/// 1枚の画像（RGBA）を書き出す。拡張子で形式を決める（`.png` か `.webp`）。
pub fn still(size: (u32, u32), frame: Vec<u8>, out: &Path) -> Result<(), String> {
    match out.extension().and_then(|e| e.to_str()) {
        Some("png") => Image {
            width: size.0,
            height: size.1,
            rgba: frame,
        }
        .write_png(out),
        Some("webp") => {
            let args = ["-frames:v", "1", "-c:v", "libwebp", "-quality", "90"];
            ffmpeg(size, 1, std::iter::once(frame), &args, out)
        }
        _ => Err(format!("{}: write .png or .webp", out.display())),
    }
}

/// 画像を可逆の WebP にする（透明度も保つ）。
pub fn lossless(image: &Image, out: &Path) -> Result<(), String> {
    #[rustfmt::skip]
    let args = ["-frames:v", "1", "-c:v", "libwebp", "-lossless", "1", "-compression_level", "6"];
    let frame = std::iter::once(image.rgba.clone());
    ffmpeg((image.width, image.height), 1, frame, &args, out)
}

/// 画像を読む。RGBA の PNG はそのまま、RGB などの PNG やほかの形式（WebP、JPEG など）は ffmpeg で RGBA にして読む。
pub fn decode(path: &Path) -> Result<Image, String> {
    if path.extension().is_some_and(|e| e == "png") {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Ok(image) = Image::read_png(&bytes) {
            return Ok(image);
        }
    }
    let output = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "image2pipe", "-c:v", "png", "-pix_fmt", "rgba", "-"])
        .output()
        .map_err(|e| format!("ffmpeg is needed (put it on PATH): {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{}: {}", path.display(), error.trim()));
    }
    Image::read_png(&output.stdout).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("studio-media-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn stills_are_written_by_their_extension() {
        let dir = dir("still");
        let frame = Image::filled(4, 2, [10, 20, 30, 255]);
        still((4, 2), frame.rgba.clone(), &dir.join("a.png")).unwrap();
        assert_eq!(decode(&dir.join("a.png")).unwrap(), frame);
        let e = still((4, 2), frame.rgba.clone(), &dir.join("a.gif")).unwrap_err();
        assert!(e.contains(".png or .webp"), "{e}");
        assert!(decode(&dir.join("none.png")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `ffmpeg` で書いてリードバックする（CI では `ffmpeg` を入れて実行する）。
    #[test]
    fn videos_and_webp_go_through_ffmpeg() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let dir = dir("ffmpeg");
        let frame = Image::filled(16, 8, [200, 100, 50, 255]);
        still((16, 8), frame.rgba.clone(), &dir.join("a.webp")).unwrap();
        let back = decode(&dir.join("a.webp")).unwrap();
        assert_eq!((back.width, back.height), (16, 8));
        let p = back.pixel(8, 4);
        assert!(p[0].abs_diff(200) < 8 && p[1].abs_diff(100) < 8, "{p:?}");
        let frames = (0..3).map(|_| frame.rgba.clone());
        webm((16, 8), 30, frames, &dir.join("v/a.webm")).unwrap();
        assert!(std::fs::metadata(dir.join("v/a.webm")).unwrap().len() > 0);
        lossless(&frame, &dir.join("l.webp")).unwrap();
        assert_eq!(decode(&dir.join("l.webp")).unwrap(), frame);
        // RGB PNG も ffmpeg 経由で RGBA に揃えて読める
        let mut rgb_png = Vec::new();
        let mut enc = png::Encoder::new(&mut rgb_png, 2, 1);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header()
            .unwrap()
            .write_image_data(&[10, 20, 30, 40, 50, 60])
            .unwrap();
        std::fs::write(dir.join("rgb.png"), &rgb_png).unwrap();
        let rgb = decode(&dir.join("rgb.png")).unwrap();
        assert_eq!(rgb.pixel(0, 0), [10, 20, 30, 255]);
        assert_eq!(rgb.pixel(1, 0), [40, 50, 60, 255]);
        // 読めない画像と、大きさの合わないフレームはエラーとして返す
        std::fs::write(dir.join("bad.webp"), b"nope").unwrap();
        assert!(decode(&dir.join("bad.webp")).is_err());
        let wrong = std::iter::once(vec![0u8; 3]);
        assert!(webm((16, 8), 30, wrong, &dir.join("b.webm")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
