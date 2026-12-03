//! ウィンドウ、メニュー、カーソルの画像を作る。共有メモリの画像を CPU で重ねる。

use super::*;

impl Managed {
    /// 画像を作って配信に渡す。`dialogs` は重ねて映すダイアログ（[`State::dialogs`]）。
    pub(super) fn publish_frame(
        &self,
        dialogs: &[(Window, Point<i32, Logical>)],
        ime: Option<&ImePopup>,
    ) -> bool {
        let Some(frame) = render(&self.window) else {
            return false;
        };
        *self.view.frame.lock().unwrap() = Some(frame);
        *self.view.popups.lock().unwrap() = render_popups(&self.window, dialogs, ime);
        for (_, wake) in &self.subscribers {
            wake();
        }
        true
    }
}

/// ポップアップの識別子。プロトコルの ID（`protocol_id`）はクライアントごとにしか一意でなく、変換候補の窓（IME の
/// クライアント）とアプリのメニューが同じ値を持ちうる。クライアントも含むオブジェクトの ID から作る。
fn popup_id(surface: &WlSurface) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    surface.id().hash(&mut hasher);
    hasher.finish()
}

/// ウィンドウを、ウィンドウの範囲（xdg の window geometry）の RGBA の画像にする。メニューは含めない（[`render_popups`]）。
// ponytail: 共有メモリの画像を CPU で重ねる。DMA-BUF の画像は扱わない（GPU で描くアプリは linux-dmabuf で対応する）。
fn render(window: &Window) -> Option<Frame> {
    let canvas = draw(window.toplevel()?.wl_surface(), window.geometry())?;
    Some(Frame {
        width: canvas.width,
        height: canvas.height,
        rgba: canvas.rgba,
    })
}

/// 重ねて映す面と、その範囲（面の座標）を置く位置（ウィンドウの範囲の左上から）。
type Part = (WlSurface, Point<i32, Logical>, Rectangle<i32, Logical>);

/// ウィンドウの手前に出ているメニュー（xdg_popup）、ダイアログ（`dialogs`。[`State::dialogs`]）とそのメニュー、
/// IME の変換候補の窓を、1 つずつ画像にする（手前のものから順に）。位置と大きさは、ウィンドウの範囲の幅・高さを 1 と
/// した値。
pub(super) fn render_popups(
    window: &Window,
    dialogs: &[(Window, Point<i32, Logical>)],
    ime: Option<&ImePopup>,
) -> Vec<Popup> {
    let Some(root) = window.toplevel().map(|t| t.wl_surface().clone()) else {
        return Vec::new();
    };
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return Vec::new();
    }
    // 重ねる面: ウィンドウ自身（左上は範囲の左上）と、ダイアログ（範囲の中の位置）。奥から順に。
    let layers: Vec<(&Window, WlSurface, Point<i32, Logical>)> =
        std::iter::once((window, root, Point::from((0, 0))))
            .chain(
                dialogs
                    .iter()
                    .filter_map(|(d, at)| Some((d, d.toplevel()?.wl_surface().clone(), *at))),
            )
            .collect();
    let mut parts: Vec<Part> = Vec::new();
    for (i, (layer, surface, at)) in layers.iter().enumerate() {
        if i > 0 {
            // ダイアログ自身。範囲（window geometry）を描く。
            parts.push((surface.clone(), *at, layer.geometry()));
        }
        parts.extend(
            PopupManager::popups_for_surface(surface)
                .filter(|(popup, _)| popup.alive() && mapped(popup.wl_surface()))
                .map(|(popup, location)| {
                    // window geometry を指定しないメニューは、サーフェスの外接矩形をメニューの範囲とする。
                    let geometry = Some(popup.geometry())
                        .filter(|g| !g.is_empty())
                        .unwrap_or_else(|| bbox_from_surface_tree(popup.wl_surface(), (0, 0)));
                    (popup.wl_surface().clone(), *at + location, geometry)
                }),
        );
    }
    // 変換候補の窓は、文字のカーソル（アプリが伝えた矩形）の真下に出す。
    // ponytail: 文字入力欄がサブサーフェスにある場合、その位置のずれは足さない（GTK、Qt、ブラウザーは最上位の面に描く）。
    if let Some(p) = ime.filter(|p| p.alive() && mapped(p.wl_surface()))
        && let Some(parent) = p.get_parent()
        && let Some((layer, _, at)) = layers.iter().find(|(_, s, _)| *s == parent.surface)
    {
        let rect = p.text_input_rectangle();
        let place = *at + rect.loc + Point::from((0, rect.size.h)) - layer.geometry().loc;
        let geometry = bbox_from_surface_tree(p.wl_surface(), (0, 0));
        parts.push((p.wl_surface().clone(), place, geometry));
    }
    let mut popups: Vec<Popup> = parts
        .into_iter()
        .filter_map(|(surface, location, geometry)| {
            let canvas = draw(&surface, geometry)?;
            let (w, h) = (f64::from(size.w), f64::from(size.h));
            Some(Popup {
                id: popup_id(&surface),
                area: [
                    (f64::from(location.x) / w) as f32,
                    (f64::from(location.y) / h) as f32,
                    (f64::from(geometry.size.w) / w) as f32,
                    (f64::from(geometry.size.h) / h) as f32,
                ],
                image: Image {
                    width: canvas.width,
                    height: canvas.height,
                    rgba: canvas.rgba.into(),
                },
            })
        })
        .collect();
    popups.reverse();
    popups
}

/// `surface` とその子を、`area`（`surface` の座標）の範囲の画像にする。
fn draw(surface: &WlSurface, area: Rectangle<i32, Logical>) -> Option<Canvas> {
    let (width, height) = (area.size.w, area.size.h);
    // 配信の画像の上限（`desktop` の `Frame::new` の 256MB）を超える大きさは描かない。
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 64 << 20 {
        return None;
    }
    let mut canvas = Canvas {
        width: width as u32,
        height: height as u32,
        rgba: vec![0; width as usize * height as usize * 4],
    };
    draw_tree(&mut canvas, surface, (-area.loc.x, -area.loc.y).into());
    Some(canvas)
}

/// カーソルの画像（ストレートアルファ）とホットスポット。
pub(super) fn render_cursor(surface: &WlSurface) -> Option<Cursor> {
    let size = with_renderer_surface_state(surface, |s| s.surface_size())??;
    let canvas = draw(surface, Rectangle::from_size(size))?;
    let hotspot = with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .map(|d| d.lock().unwrap().hotspot)
    })
    .unwrap_or_default();
    let argb = canvas.rgba.as_chunks::<4>().0.iter().map(|p| {
        u32::from(p[3]) << 24 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])
    });
    Some(Cursor {
        image: unpremultiply_argb(canvas.width, canvas.height, argb),
        hotspot: (hotspot.x.max(0) as u32, hotspot.y.max(0) as u32),
    })
}

/// 事前乗算済みの ARGB（カーソル）を、ストレートアルファの RGBA にする。
fn unpremultiply_argb(width: u32, height: u32, argb: impl Iterator<Item = u32>) -> Image {
    let rgba: Vec<u8> = argb
        .flat_map(|p| {
            let a = p >> 24;
            let c = |shift: u32| {
                let v = (p >> shift) & 0xff;
                (v * 255).checked_div(a).map_or(0, |v| v.min(255) as u8)
            };
            [c(16), c(8), c(0), a as u8]
        })
        .collect();
    Image {
        width,
        height,
        rgba: rgba.into(),
    }
}

/// 事前乗算済みの RGBA の画像。
struct Canvas {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// `surface` とその子（サブサーフェス）を、下から順に `origin` の位置へ重ねる。
fn draw_tree(canvas: &mut Canvas, surface: &WlSurface, origin: Point<i32, Logical>) {
    with_surface_tree_downward(
        surface,
        origin,
        |_, states, location| {
            let view = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|d| d.lock().unwrap().view());
            match view {
                Some(view) => TraversalAction::DoChildren(*location + view.offset),
                None => TraversalAction::SkipChildren,
            }
        },
        |_, states, location| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return;
            };
            let data = data.lock().unwrap();
            let (Some(view), Some(buffer)) = (data.view(), data.buffer()) else {
                return;
            };
            let at = *location + view.offset;
            let _ = shm::with_buffer_contents(buffer, |ptr, len, info| {
                // SAFETY: smithay が `len` バイトの共有メモリを、この呼び出しの間だけ写像している。
                let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                blend(canvas, bytes, info, at);
            });
        },
        |_, _, _| true,
    );
}

/// 共有メモリの画像を `at` の位置に重ねる（source over）。対応する形式は ARGB8888 と XRGB8888。
fn blend(canvas: &mut Canvas, bytes: &[u8], info: shm::BufferData, at: Point<i32, Logical>) {
    let opaque = match info.format {
        wl_shm::Format::Argb8888 => false,
        wl_shm::Format::Xrgb8888 => true,
        _ => return,
    };
    let (width, height, stride, offset) = (
        info.width.max(0) as i64,
        info.height.max(0) as i64,
        info.stride.max(0) as i64,
        info.offset.max(0) as i64,
    );
    for y in 0..height {
        let cy = i64::from(at.y) + y;
        if cy < 0 || cy >= i64::from(canvas.height) {
            continue;
        }
        let row = offset + y * stride;
        for x in 0..width {
            let cx = i64::from(at.x) + x;
            if cx < 0 || cx >= i64::from(canvas.width) {
                continue;
            }
            let src = (row + x * 4) as usize;
            let Some(&[b, g, r, a]) = bytes
                .get(src..src + 4)
                .map(|s| <&[u8; 4]>::try_from(s).unwrap())
            else {
                return;
            };
            let a = if opaque { 255 } else { a };
            let dst = ((cy * i64::from(canvas.width) + cx) * 4) as usize;
            let d = &mut canvas.rgba[dst..dst + 4];
            if a == 255 {
                d.copy_from_slice(&[r, g, b, 255]);
            } else if a != 0 {
                let keep = u16::from(255 - a);
                let over =
                    |s: u8, d: u8| s.saturating_add(((u16::from(d) * keep + 127) / 255) as u8);
                d.copy_from_slice(&[over(r, d[0]), over(g, d[1]), over(b, d[2]), over(a, d[3])]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(width: u32, height: u32) -> Canvas {
        Canvas {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        }
    }

    fn info(width: i32, height: i32, format: wl_shm::Format) -> shm::BufferData {
        shm::BufferData {
            offset: 0,
            width,
            height,
            stride: width * 4,
            format,
        }
    }

    /// 共有メモリの BGRA を RGBA にし、範囲の外は切り落とす。透明度の無い形式は不透明にする。
    #[test]
    fn buffers_are_placed_and_clipped() {
        let mut c = canvas(2, 2);
        // 1×2 の画像を (1, 1) に置くと、下の画素ははみ出す。
        let bytes = [1, 2, 3, 0, 9, 9, 9, 9];
        blend(
            &mut c,
            &bytes,
            info(1, 2, wl_shm::Format::Xrgb8888),
            (1, 1).into(),
        );
        assert_eq!(c.rgba[12..16], [3, 2, 1, 255]);
        assert_eq!(c.rgba[..12], [0; 12]);
    }

    /// 事前乗算の画像を source over で重ねる。
    #[test]
    fn translucent_pixels_are_blended_over() {
        let mut c = canvas(1, 1);
        blend(
            &mut c,
            &[0, 0, 200, 255],
            info(1, 1, wl_shm::Format::Argb8888),
            (0, 0).into(),
        );
        blend(
            &mut c,
            &[64, 0, 0, 128],
            info(1, 1, wl_shm::Format::Argb8888),
            (0, 0).into(),
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
        // 対応しない形式は描かない。
        blend(
            &mut c,
            &[1, 1, 1, 1],
            info(1, 1, wl_shm::Format::Rgb565),
            (0, 0).into(),
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
    }
}
