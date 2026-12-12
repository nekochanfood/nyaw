//! QR コードリーダー（`nyaw.qr`。`capture` の権限）。`on_scan` を登録したプラグインが動いている間、両手のグリップで枠を
//! 出せるようにし、放して写し取った枠の中の絵から QR コードを読んで、文字だけをプラグインへ渡す（絵は渡さない）。
//! 写し取れるのは OpenVR（Windows）だけ。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{App, BorrowAppContext};
use kernel::Capture;
use kernel::vr::MirrorImage;

use crate::Plugins;

/// `nyaw.qr` を使う権限。
pub const PERMISSION: &str = "capture";

/// 写し取りの結果と枠を出すかを見直す間隔。
const POLL: Duration = Duration::from_millis(100);

/// このランタイムで写し取れるか（`nyaw.qr.available`。見直すたびに書く）。
static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub(crate) fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// 絵 `image` の中の QR コードを読む。いくつもあれば最初に読めたもの。
pub(crate) fn decode(image: &MirrorImage) -> Result<String, String> {
    let (w, h) = (image.width as usize, image.height as usize);
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let i = (y * w + x) * 4;
        let p = &image.rgba[i..i + 3];
        ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8
    });
    let grids = prepared.detect_grids();
    if grids.is_empty() {
        return Err("no QR code in the frame".into());
    }
    let mut last = String::new();
    for grid in grids {
        match grid.decode() {
            Ok((_, text)) => return Ok(text),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("cannot read the QR code ({last})"))
}

/// 写し取りの結果を読んでプラグインへ渡し、`on_scan` を登録したプラグインが動いている間だけ枠を出す。
pub(crate) fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POLL).await;
            let captures = cx.update(|cx| {
                // 今の許可で動いてよいプラグインだけを数える（ほかの nyaw が取り消し、読み直す前の VM のために枠を出さない）。
                let plugins = cx.global::<Plugins>();
                let scanning = plugins.list.iter().any(|p| {
                    crate::allowed_by(p, &plugins.approvals)
                        && p.vm.as_ref().is_some_and(|vm| vm.scans())
                });
                let ctl = cx.default_global::<ui::PanelControl>();
                AVAILABLE.store(ctl.capture_available, Ordering::Relaxed);
                ctl.frame_gesture = scanning;
                std::mem::take(&mut ctl.captures)
            });
            for capture in captures {
                let result = match capture {
                    Capture::Image(image) => {
                        cx.background_executor()
                            .spawn(async move { decode(&image) })
                            .await
                    }
                    Capture::Unavailable => Err("the runtime cannot capture the frame".into()),
                    Capture::Failed(e) => Err(e),
                };
                cx.update(|cx| deliver(&result, cx));
            }
        }
    })
    .detach();
}

/// 読んだ結果を、`on_scan` を登録して動いているプラグインのすべてへ渡す。ほかの nyaw が許可を取り消し、読み直す
/// 前の VM には渡さない（通信と同じ規則）。引数を作れなければ（VM のメモリーが上限など）、そのプラグインを止める。
fn deliver(result: &Result<String, String>, cx: &mut App) {
    let mut targets = Vec::new();
    let mut failed = Vec::new();
    cx.update_global::<Plugins, _>(|plugins, _| {
        for plugin in plugins.list.iter_mut() {
            if !crate::allowed_by(plugin, &plugins.approvals) {
                continue;
            }
            let Some(vm) = plugin.vm.as_ref() else {
                continue;
            };
            match vm.scanned(result) {
                Ok(Some((f, args))) => targets.push((plugin.key(), plugin.generation, f, args)),
                Ok(None) => {}
                Err(e) => {
                    plugin.fail(e.to_string());
                    failed.push(plugin.key());
                }
            }
        }
        for key in &failed {
            plugins.prune(key);
        }
    });
    // 止めたことを、開いているページと文字盤に知らせる。
    for key in failed {
        crate::notify(&key, cx);
    }
    for (key, generation, f, args) in targets {
        crate::call(&key, generation, &f, args, None, cx);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 「nyaw」を符号化した QR コード（21x21、余白 4 モジュール、1 モジュール 4px）を読める。
    /// 「nyaw」の QR コードを描いた絵（1 モジュール 4px、余白 4 モジュール）。
    pub(crate) fn nyaw_image() -> MirrorImage {
        // 符号化のクレートを足さないよう、「nyaw」の QR コード（版 1、誤り訂正 L）の模様をそのまま書いた。
        let rows = QR_NYAW;
        let (modules, scale, quiet) = (rows.len(), 4, 4);
        let side = (modules + quiet * 2) * scale;
        let mut rgba = vec![255u8; side * side * 4];
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                if c != '#' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        let i = (py * side + px) * 4;
                        rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
        MirrorImage {
            width: side as u32,
            height: side as u32,
            rgba,
        }
    }

    #[test]
    fn decodes_a_qr_code() {
        assert_eq!(decode(&nyaw_image()), Ok("nyaw".to_string()));
        let blank = MirrorImage {
            width: 64,
            height: 64,
            rgba: vec![255; 64 * 64 * 4],
        };
        assert!(decode(&blank).is_err());
    }

    #[rustfmt::skip]
    const QR_NYAW: [&str; 21] = [
        "#######...#.#.#######",
        "#.....#.....#.#.....#",
        "#.###.#.#.#...#.###.#",
        "#.###.#.....#.#.###.#",
        "#.###.#..#.##.#.###.#",
        "#.....#..###..#.....#",
        "#######.#.#.#.#######",
        "........#.#..........",
        "###.#####.#.###...#..",
        "#.###..#..##.#.#.##.#",
        "#..##.#.####.###.####",
        "#....#..######.##..##",
        ".###..#.####.###...#.",
        "........###...#..#.##",
        "#######.#...#...#####",
        "#.....#.#.....#....#.",
        "#.###.#.#.#.#.#.##.##",
        "#.###.#..#.#.#.#...#.",
        "#.###.#.####.###.#..#",
        "#.....#.##.###.###.#.",
        "#######.#..#.###..###",
    ];
}
