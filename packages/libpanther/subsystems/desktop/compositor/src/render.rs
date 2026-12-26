//! ウィンドウ、メニュー、カーソルの画像を作る。共有メモリーと DMA-BUF の画像を CPU で重ねる。

use super::*;
use smithay::{
    backend::{
        allocator::{
            Buffer as _, Format, Fourcc, Modifier,
            dmabuf::{Dmabuf, DmabufMappingMode, DmabufSyncFlags},
        },
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{ExportMem, ImportDma, Renderer, gles::GlesRenderer},
    },
    wayland::dmabuf::{
        DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf,
    },
};

impl Managed {
    /// 画像を作ってミラーリングに渡す。`dialogs` は重ねて表示するダイアログ（[`State::dialogs`]）。
    pub(super) fn publish_frame(
        &self,
        dialogs: &[(Window, Point<i32, Logical>)],
        ime: Option<&ImePopup>,
    ) -> bool {
        let Some(frame) = render(&self.window) else {
            return false;
        };
        *self.view.popups.lock().unwrap() = render_popups(&self.window, dialogs, ime);
        *self.view.frame.lock().unwrap() = Some(frame);
        for (_, wake) in &self.subscribers {
            wake();
        }
        true
    }
}

/// ポップアップの識別子。プロトコルの ID（`protocol_id`）はクライアントごとにしか一意でなく、変換候補ウィンドウ（IME の
/// クライアント）とアプリのメニューが同じ値を持ちうる。クライアントも含むオブジェクトの ID から作る。
fn popup_id(surface: &WlSurface) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    surface.id().hash(&mut hasher);
    hasher.finish()
}

/// ウィンドウを、ウィンドウの範囲（xdg の window geometry）の RGBA の画像にする。メニューは含めない（[`render_popups`]）。
// ponytail: 重ね合わせは CPU で行う。DMA-BUF は GPU からリードバックする（[`blend_dmabuf`]）。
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

/// ウィンドウの手前に出ているメニュー（`xdg_popup`）、ダイアログ（`dialogs`。[`State::dialogs`]）とそのメニュー、
/// IME の変換候補ウィンドウを、1つずつ画像にする（手前のものから順に）。位置と大きさは、ウィンドウの範囲の幅・高さを1と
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
        let first = parts.len();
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
        // Smithay は入力判定と同じく、ポップアップを手前から返す。この層も奥から並べる。
        parts[first..].reverse();
    }
    // 変換候補ウィンドウは、文字カーソル（アプリが伝えた矩形）の真下に出す。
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
    // ミラーリングの画像の上限（`desktop` の `Frame::new` の256MB）を超える大きさは描画しない。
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
    with_surface_tree_upward(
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
            let Some(size) = data.buffer_size() else {
                return;
            };
            let sample = Sample {
                src: view.src,
                dst: view.dst,
                size,
                scale: f64::from(data.buffer_scale()),
                transform: data.buffer_transform(),
            };
            let sample = (!sample.identity()).then_some(&sample);
            let shared = shm::with_buffer_contents(buffer, |ptr, len, info| {
                // SAFETY: `smithay` が `len` バイトの共有メモリーを、この呼び出しの間だけ写像している。
                let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                blend(canvas, bytes, info, at, sample);
            });
            if shared.is_err()
                && let Ok(dmabuf) = get_dmabuf(buffer)
            {
                blend_dmabuf(canvas, dmabuf, at, sample);
            }
        },
        |_, _, _| true,
    );
}

/// NVIDIA のブロックリニア（`DRM_FORMAT_MOD_NVIDIA_BLOCK_LINEAR_2D(c = 0, s = 1, g = 2, k = 6, h)`）の modifier。
/// Turing 以降の GPU が、圧縮の無い32ビットの画像に使う。`h` はブロックの高さの GOB 数の2を底とする対数
/// （0〜5）。
fn nvidia_block_linear(h: u32) -> Modifier {
    Modifier::from(0x03 << 56 | 1 << 22 | 2 << 20 | 6 << 12 | 0x10 | u64::from(h))
}

/// `modifier` が NVIDIA のブロックリニアなら、`h`（[`nvidia_block_linear`]）。
fn block_height(modifier: Modifier) -> Option<u32> {
    let value = u64::from(modifier);
    (0..=5).find(|&h| value == u64::from(nvidia_block_linear(h)))
}

/// 主デバイスが NVIDIA の GPU か。NVIDIA のドライバーは、LINEAR を示してもブロックリニアで描画するため、見せる modifier を
/// 分ける（[`dmabuf_formats`]）。
static NVIDIA: AtomicBool = AtomicBool::new(false);

/// DMA-BUF で渡せる形式。CPU で読める4バイトの形式だけにする。NVIDIA ではブロックリニア、それ以外では LINEAR。
fn dmabuf_formats() -> Vec<Format> {
    let modifiers: Vec<_> = if NVIDIA.load(Ordering::Relaxed) {
        (0..=5).map(nvidia_block_linear).collect()
    } else {
        vec![Modifier::Linear]
    };
    modifiers
        .into_iter()
        .flat_map(|modifier| {
            [
                Fourcc::Argb8888,
                Fourcc::Xrgb8888,
                Fourcc::Abgr8888,
                Fourcc::Xbgr8888,
            ]
            .map(|code| Format { code, modifier })
        })
        .collect()
}

/// ブロックリニア（GOB は64バイト × 8行、ブロックは縦に `1 << h` 個の GOB）の画像で、行 `y` の `x` バイト目の
/// 位置。GOB の中は、x の下位4ビット、y の下位2ビット、x の4ビット目、y の2ビット目、x の5ビット目の順。
fn block_linear_offset(x: i64, y: i64, pitch: i64, h: u32) -> i64 {
    let rows = 1_i64 << h;
    let gobs = pitch / 64;
    let (gob_row, y) = (y / 8, y % 8);
    let in_gob =
        (x & 0xf) | (y & 3) << 4 | (x >> 4 & 1) << 6 | (y >> 2 & 1) << 7 | (x >> 5 & 1) << 8;
    ((gob_row / rows * gobs + x / 64) * rows + gob_row % rows) * 512 + in_gob
}

/// 最初の描画ノード。
fn render_node() -> Option<std::path::PathBuf> {
    std::fs::read_dir("/dev/dri")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| e.path())
        .min()
}

/// `zwp_linux_dmabuf_v1` を公開する。NVIDIA の Vulkan などは、これが無いと Wayland の表示先の形式を得られず、
/// Blender のように Vulkan で描くアプリが起動できない。主デバイスには、最初の描画ノードを示す。描画ノードが
/// 無い（GPU が無い）ときは公開しない。
pub(super) fn dmabuf_state(dh: &DisplayHandle) -> Option<(DmabufState, DmabufGlobal)> {
    use std::os::unix::fs::MetadataExt;
    let node = render_node()?;
    let device = node.metadata().ok()?.rdev();
    let vendor = std::fs::read_to_string(
        std::path::Path::new("/sys/class/drm")
            .join(node.file_name()?)
            .join("device/vendor"),
    );
    NVIDIA.store(
        vendor.is_ok_and(|v| v.trim() == "0x10de"),
        Ordering::Relaxed,
    );
    let feedback = DmabufFeedbackBuilder::new(device, dmabuf_formats())
        .build()
        .ok()?;
    let mut state = DmabufState::new();
    let global = state.create_global_with_default_feedback::<State>(dh, &feedback);
    Some((state, global))
}

/// DMA-BUF の画像を `at` の位置に重ねる。GPU でリードバックし、できなければメモリーへの写像を CPU で読む。
fn blend_dmabuf(
    canvas: &mut Canvas,
    dmabuf: &Dmabuf,
    at: Point<i32, Logical>,
    sample: Option<&Sample>,
) {
    if !read_back(canvas, dmabuf, at, sample) {
        blend_mapped(canvas, dmabuf, at, sample);
    }
}

thread_local! {
    /// リードバックに使うレンダラー（コンポジターのスレッドで、最初の DMA-BUF のときに作る）。作れなければ `None`。
    static READER: std::cell::RefCell<Option<Option<GlesRenderer>>> = const { std::cell::RefCell::new(None) };
}

/// 最初の描画ノード（[`dmabuf_state`] が主デバイスに示すもの）の GPU に、描画先を持たないレンダラーを作る。
fn reader() -> Option<GlesRenderer> {
    let node = render_node()?;
    let device = EGLDevice::enumerate()
        .ok()?
        .find(|d| d.render_device_path().is_ok_and(|p| p == node))?;
    // SAFETY: `EGLDevice` のディスプレイは、ほかの EGL のユーザー（ホストの表示サーバー）のものを引き継がない。
    let display = unsafe { EGLDisplay::new(device) }.ok()?;
    let context = EGLContext::new(&display).ok()?;
    // SAFETY: コンテキストは作ったばかりで、このスレッドだけが使う。
    unsafe { GlesRenderer::new(context) }.ok()
}

/// DMA-BUF を GPU のテクスチャーとして取り込み、ホストのメモリーへリードバックして重ねる。失敗したら `false`。
fn read_back(
    canvas: &mut Canvas,
    dmabuf: &Dmabuf,
    at: Point<i32, Logical>,
    sample: Option<&Sample>,
) -> bool {
    READER.with_borrow_mut(|slot| {
        let Some(renderer) = slot.get_or_insert_with(|| {
            let renderer = reader();
            if renderer.is_none() {
                logger::warn!("cannot read dmabuf images on the GPU; reading them on the CPU");
            }
            renderer
        }) else {
            return false;
        };
        // 破棄されたバッファーのテクスチャーと、前のリードバックのバッファーを解放する。
        let _ = renderer.cleanup_texture_cache();
        let size = dmabuf.size();
        let Ok(texture) = renderer.import_dmabuf(dmabuf, None) else {
            return false;
        };
        let region = Rectangle::from_size(size);
        let Ok(mapping) = renderer.copy_texture(&texture, region, Fourcc::Abgr8888) else {
            return false;
        };
        let Ok(bytes) = renderer.map_texture(&mapping) else {
            return false;
        };
        let layout = Layout {
            width: size.w.max(0) as i64,
            height: size.h.max(0) as i64,
            stride: i64::from(size.w.max(0)) * 4,
            offset: 0,
            opaque: matches!(dmabuf.format().code, Fourcc::Xrgb8888 | Fourcc::Xbgr8888),
            // リードバックしたピクセルは、元の形式によらず R, G, B, A の順になる。
            swapped: true,
            block: None,
        };
        blend_layout(canvas, bytes, layout, at, sample);
        true
    })
}

/// DMA-BUF をメモリーに写像して読む。GPU が書き込み中の内容を読むため、読む間は同期を取る。
// ponytail: 専用 GPU のメモリーは CPU からの読み出しが非常に遅い（NVIDIA では1フレームに数百 ms）。GPU で読めない場合だけ使う。
fn blend_mapped(
    canvas: &mut Canvas,
    dmabuf: &Dmabuf,
    at: Point<i32, Logical>,
    sample: Option<&Sample>,
) {
    let swapped = match dmabuf.format().code {
        Fourcc::Argb8888 | Fourcc::Xrgb8888 => false,
        Fourcc::Abgr8888 | Fourcc::Xbgr8888 => true,
        _ => return,
    };
    let opaque = matches!(dmabuf.format().code, Fourcc::Xrgb8888 | Fourcc::Xbgr8888);
    let Some(stride) = dmabuf.strides().next() else {
        return;
    };
    let Ok(mapping) = dmabuf.map_plane(0, DmabufMappingMode::READ) else {
        return;
    };
    let size = dmabuf.size();
    let layout = Layout {
        width: size.w.max(0) as i64,
        height: size.h.max(0) as i64,
        stride: i64::from(stride),
        // `map_plane` が、平面の始まりから写像している。
        offset: 0,
        opaque,
        swapped,
        block: block_height(dmabuf.format().modifier),
    };
    let _ = dmabuf.sync_plane(0, DmabufSyncFlags::START | DmabufSyncFlags::READ);
    // SAFETY: `map_plane` が `length` バイトを、`mapping` が生きている間だけ写像している。
    let mapped =
        unsafe { std::slice::from_raw_parts(mapping.ptr().cast::<u8>(), mapping.length()) };
    // GPU のメモリーは、ピクセルごとに読むと遅く（4MB で数秒かかり、コンポジターのスレッドが止まる）、一括で読んでから処理する。
    let bytes = mapped.to_vec();
    let _ = dmabuf.sync_plane(0, DmabufSyncFlags::END | DmabufSyncFlags::READ);
    blend_layout(canvas, &bytes, layout, at, sample);
}

/// ウィンドウの論理座標から、共有メモリーまたは DMA-BUF 内のピクセルを引く。
struct Sample {
    src: Rectangle<f64, Logical>,
    dst: smithay::utils::Size<i32, Logical>,
    size: smithay::utils::Size<i32, Logical>,
    scale: f64,
    transform: Transform,
}

impl Sample {
    fn identity(&self) -> bool {
        self.scale == 1.0
            && self.transform == Transform::Normal
            && self.src == Rectangle::from_size(self.size.to_f64())
            && self.dst == self.size
    }

    fn pixel(&self, x: i64, y: i64) -> (i64, i64) {
        // 出力ピクセルの中心でサンプルする。回転や反転ではピクセルの境界ではなく中心を変換する。
        let point = self.src.loc
            + Point::from((
                (x as f64 + 0.5) * self.src.size.w / f64::from(self.dst.w),
                (y as f64 + 0.5) * self.src.size.h / f64::from(self.dst.h),
            ));
        let pixel = point.to_buffer(self.scale, self.transform, &self.size.to_f64());
        (pixel.x.floor() as i64, pixel.y.floor() as i64)
    }
}

/// 4バイトのピクセルの並び。
struct Layout {
    width: i64,
    height: i64,
    stride: i64,
    offset: i64,
    /// 透明度の無い形式（X を含む）。
    opaque: bool,
    /// バイト順が R, G, B, A（既定は B, G, R, A）。
    swapped: bool,
    /// NVIDIA のブロックリニアのとき、ブロックの高さの対数（[`block_linear_offset`]）。
    block: Option<u32>,
}

/// 共有メモリーの画像を `at` の位置に重ねる（source over）。対応する形式は ARGB8888 と XRGB8888。
fn blend(
    canvas: &mut Canvas,
    bytes: &[u8],
    info: shm::BufferData,
    at: Point<i32, Logical>,
    sample: Option<&Sample>,
) {
    let opaque = match info.format {
        wl_shm::Format::Argb8888 => false,
        wl_shm::Format::Xrgb8888 => true,
        _ => return,
    };
    let layout = Layout {
        width: info.width.max(0) as i64,
        height: info.height.max(0) as i64,
        stride: info.stride.max(0) as i64,
        offset: info.offset.max(0) as i64,
        opaque,
        swapped: false,
        block: None,
    };
    blend_layout(canvas, bytes, layout, at, sample);
}

fn blend_layout(
    canvas: &mut Canvas,
    bytes: &[u8],
    layout: Layout,
    at: Point<i32, Logical>,
    sample: Option<&Sample>,
) {
    let Layout {
        width,
        height,
        stride,
        offset,
        opaque,
        swapped,
        block,
    } = layout;
    let (dst_width, dst_height) = sample.map_or((width, height), |sample| {
        (i64::from(sample.dst.w), i64::from(sample.dst.h))
    });
    let left = i64::from(at.x);
    let top = i64::from(at.y);
    let from = (-left).max(0);
    let to = dst_width.min(i64::from(canvas.width) - left);
    if from >= to {
        return;
    }
    for y in (-top).max(0)..dst_height.min(i64::from(canvas.height) - top) {
        let cy = top + y;
        let row = offset + y * stride;
        // 不透明で線形の画像は、はみ出さない範囲を行ごとにまとめて並べ替える（ピクセルごとの計算より大幅に速い）。
        if sample.is_none() && opaque && block.is_none() {
            let Some(src) = bytes.get((row + from * 4) as usize..(row + to * 4) as usize) else {
                return;
            };
            let dst = ((cy * i64::from(canvas.width) + left + from) * 4) as usize;
            let dst = &mut canvas.rgba[dst..dst + src.len()];
            let pixels = dst.as_chunks_mut::<4>().0.iter_mut();
            for (d, &[b, g, r, _]) in pixels.zip(src.as_chunks::<4>().0) {
                *d = if swapped {
                    [b, g, r, 255]
                } else {
                    [r, g, b, 255]
                };
            }
            continue;
        }
        for x in from..to {
            let cx = left + x;
            let (sx, sy) = sample.map_or((x, y), |sample| sample.pixel(x, y));
            if sx < 0 || sy < 0 || sx >= width || sy >= height {
                continue;
            }
            let src = match block {
                Some(h) => offset + block_linear_offset(sx * 4, sy, stride, h),
                None => offset + sy * stride + sx * 4,
            } as usize;
            let Some(&[b, g, r, a]) = bytes
                .get(src..src + 4)
                .map(|s| <&[u8; 4]>::try_from(s).unwrap())
            else {
                return;
            };
            let (r, b) = if swapped { (b, r) } else { (r, b) };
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

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        // グローバルを作らなかった（描画ノードが無い）ときは、クライアントがこの要求を送れない。
        &mut self.dmabuf.as_mut().expect("the dmabuf global exists").0
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        // 取り込みは、描画のたびに CPU で読む（[`blend_dmabuf`]）ため、ここでは読める形式かだけを確認する。
        if dmabuf.num_planes() == 1 && dmabuf_formats().contains(&dmabuf.format()) {
            // クライアントが既に切断していれば失敗するが、見せる相手がいないので何もしない。
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}

smithay::delegate_dmabuf!(State);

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

    /// ピクセルごとの合成は、最適化なしでは 1920x1080の1フレームに70ms 以上かかる。失敗した場合は、ワークスペースの
    /// `Cargo.toml` の `[profile.dev.package.compositor]` を確認する。合成を別のクレートへ移す場合は、そのクレートにも
    /// 指定とこの検査が必要。
    #[test]
    fn built_with_optimization() {
        assert_ne!(env!("PANTHER_OPT_LEVEL"), "0");
    }

    /// 不透明な画像を行ごとにまとめて並べ替える経路でも、左右と上下のはみ出しを切り落とし、ピクセルの順を保つ。
    #[test]
    fn opaque_rows_are_clipped_on_both_sides() {
        // 4×2の画像のピクセル n は [n, 100 + n, 200, 0]。
        let bytes: Vec<u8> = (0..8).flat_map(|n| [n, 100 + n, 200, 0]).collect();
        for swapped in [false, true] {
            let mut c = canvas(2, 2);
            let layout = Layout {
                width: 4,
                height: 2,
                stride: 16,
                offset: 0,
                opaque: true,
                swapped,
                block: None,
            };
            blend_layout(&mut c, &bytes, layout, (-1, 1).into(), None);
            let pixel = |n: u8| {
                if swapped {
                    [n, 100 + n, 200, 255]
                } else {
                    [200, 100 + n, n, 255]
                }
            };
            assert_eq!(c.rgba[..8], [0; 8]);
            assert_eq!(c.rgba[8..], [pixel(1), pixel(2)].concat());
        }
    }

    /// R, G, B, A の順のピクセル（ABGR8888 と XBGR8888）は、赤と青を入れ替えて RGBA にする。
    #[test]
    fn swapped_pixels_are_reordered() {
        let mut c = canvas(1, 1);
        let layout = Layout {
            width: 1,
            height: 1,
            stride: 4,
            offset: 0,
            opaque: false,
            swapped: true,
            block: None,
        };
        blend_layout(&mut c, &[10, 20, 30, 255], layout, (0, 0).into(), None);
        assert_eq!(c.rgba, [10, 20, 30, 255]);
    }

    /// ブロックリニアの位置は、GOB（64バイト × 8行）の中で重ならず、ブロックの高さの分だけ縦に並ぶ。
    #[test]
    fn block_linear_offsets_cover_the_surface_once() {
        // 幅128バイト（GOB 2つ）、高さ32行、ブロックは2 GOB。
        let mut seen = std::collections::HashSet::new();
        for y in 0..32 {
            for x in 0..128 {
                assert!(seen.insert(block_linear_offset(x, y, 128, 1)));
            }
        }
        assert_eq!(seen.len(), 128 * 32);
        assert_eq!(seen.iter().max(), Some(&(128 * 32 - 1)));
        // 同じ GOB の行は16バイトずつ、次の GOB 行は512バイト先に並ぶ。
        assert_eq!(block_linear_offset(0, 1, 128, 1), 16);
        assert_eq!(block_linear_offset(0, 8, 128, 1), 512);
        // ブロックを越えると、右の GOB（ブロックの高さ2 × 512バイト先）に移る。
        assert_eq!(block_linear_offset(64, 0, 128, 1), 1024);
        assert_eq!(block_linear_offset(0, 16, 128, 1), 2048);
    }

    /// 共有メモリーの BGRA を RGBA にし、範囲の外は切り落とす。透明度の無い形式は不透明にする。
    #[test]
    fn buffers_are_placed_and_clipped() {
        let mut c = canvas(2, 2);
        // 1×2の画像を (1, 1) に置くと、下のピクセルははみ出す。
        let bytes = [1, 2, 3, 0, 9, 9, 9, 9];
        blend(
            &mut c,
            &bytes,
            info(1, 2, wl_shm::Format::Xrgb8888),
            (1, 1).into(),
            None,
        );
        assert_eq!(c.rgba[12..16], [3, 2, 1, 255]);
        assert_eq!(c.rgba[..12], [0; 12]);
    }

    #[test]
    fn cropped_and_rotated_pixels_fill_the_logical_viewport() {
        let mut c = canvas(2, 1);
        let sample = Sample {
            src: Rectangle::new((1.0, 0.0).into(), (1.0, 1.0).into()),
            dst: (2, 1).into(),
            size: (2, 1).into(),
            scale: 2.0,
            transform: Transform::_90,
        };
        // 論理座標の右半分は、回転したバッファーの下半分に当たる。
        let bytes: Vec<u8> = (1..=8).flat_map(|r| [0, 0, r, 0]).collect();
        blend(
            &mut c,
            &bytes,
            info(2, 4, wl_shm::Format::Xrgb8888),
            (0, 0).into(),
            Some(&sample),
        );
        assert_eq!(c.rgba, [6, 0, 0, 255, 8, 0, 0, 255]);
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
            None,
        );
        blend(
            &mut c,
            &[64, 0, 0, 128],
            info(1, 1, wl_shm::Format::Argb8888),
            (0, 0).into(),
            None,
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
        // 対応しない形式は描かない。
        blend(
            &mut c,
            &[1, 1, 1, 1],
            info(1, 1, wl_shm::Format::Rgb565),
            (0, 0).into(),
            None,
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
    }
}
