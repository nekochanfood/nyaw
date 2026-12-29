//! GPUI の非表示描画先・リードバック・描画密度。
use std::sync::Arc;

use ::gpui::{
    App, AppContext, Entity, Render, RenderImage, Window, WindowHandle, WindowOptions, px, size,
};
mod lod;
pub use lod::set_render_lod;
#[cfg(target_os = "linux")]
mod linux;

/// パネルを描画する GPUI アプリケーション。Windows では GPUI 標準のプラットフォームが非表示のウィンドウを生成し、
/// Linux では表示サーバー上に生成しないオフスクリーンのウィンドウを用いる（[`linux`]）。
pub fn application() -> ::gpui::Application {
    #[cfg(target_os = "linux")]
    {
        ::gpui::Application::with_platform(std::rc::Rc::new(linux::OffscreenPlatform::new()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        gpui_platform::application()
    }
}

/// パネルの描画と同じ文字処理（[`application`] と同じく、実際のフォントで字形と字幅を扱う）。テストで字幅を実測するのに使う。
///
/// # Panics
///
/// Windows ではプラットフォームごと初期化するため、COM を MTA で初期化済みのスレッドから呼ぶと OLE の初期化に失敗して
/// パニックする。
pub fn text_system() -> Arc<dyn ::gpui::PlatformTextSystem> {
    #[cfg(target_os = "linux")]
    {
        linux::text_system()
    }
    #[cfg(not(target_os = "linux"))]
    {
        gpui_platform::current_platform(false).text_system()
    }
}

/// CPU にリードバックした UI の1フレーム（RGBA8、行間に詰め物なし）。
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// ウィンドウを再描画し、画面に表示せずにオフスクリーンへ描画してリードバックする。
/// 大きさはデバイスピクセル（論理サイズ × 拡大率）。
// ponytail: `gpui` の `render_to_image` は `test-support` フィーチャー限定。上流で一般公開されたらフィーチャーを外す。
pub fn capture(window: &mut Window, cx: &mut App) -> gpui::Result<Frame> {
    window.draw(cx).clear(cx);
    let frame = read_back(window)?;
    // リードバックは1回遅れのため、いま描画した画像を受け取る（キューイングされていなければ返った画像が現在の画像）。
    collect(window)
        .or(frame)
        .ok_or_else(|| std::io::Error::other("cannot read the drawn picture back").into())
}

/// 再描画済みのシーンを GPU で描画し、リードバックをキューイングする（[`capture`] の後半。プロファイラーが別々に計測するため分離してある）。
/// GPU の完了を待機せず、前にキューイングしたリードバックの画像を返す。それを [`collect`] で受け取り済みなら `None`
/// （直前に返した画像が最新のまま）。いま描画した画像は、次のフレームの [`collect`] か、次の `read_back` で受け取る。
/// 開いた直後と大きさを変えた直後は、完了を待っていまの画像を返す。
pub fn read_back(window: &mut Window) -> gpui::Result<Option<Frame>> {
    match window.render_to_image() {
        Ok(img) => Ok(Some(Frame {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })),
        #[cfg(windows)]
        Err(e) if e.is::<gpui_platform_windows::ReadbackPending>() => Ok(None),
        #[cfg(target_os = "linux")]
        Err(e) if e.is::<gpui_renderer_wgpu::ReadbackPending>() => Ok(None),
        Err(e) => Err(e),
    }
}

/// 再描画済みのシーンを GPU で描画し、CPU へ読み戻さずに渡す。GPU の完了は待たない。`gpu` は受け取る側の GPU
/// （[`vr::ImportFormats::gpu`]）で、別の GPU で描いているなど渡せない場合はエラーを返す（[`read_back`] を使う）。
pub fn share(window: &mut Window, gpu: vr::GpuId) -> gpui::Result<vr::ExternalImage> {
    #[cfg(windows)]
    {
        let frame = gpui_platform_windows::share_frame(gpu, || window.render_to_image())?;
        let lease = frame.lease;
        vr::ExternalImage::new(
            frame.width,
            frame.height,
            vr::PixelFormat::Bgra,
            vr::Memory::D3d11(frame.handle),
            move || drop(lease),
        )
        .ok_or_else(|| std::io::Error::other("the shared picture is empty").into())
    }
    #[cfg(target_os = "linux")]
    {
        linux::share(gpu, || window.render_to_image())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (window, gpu);
        Err(std::io::Error::other("panels are not drawn into shared textures here").into())
    }
}

/// GPUI が自身のフレームでウィンドウを描画し、その画像をまだリードバックしていないか（取り出すと未読でなくなる）。フレームの
/// コールバックで更新したビューは、そのフレームの描画で `Window::is_dirty` が消えるため、これを見て再描画してリードバックする。
/// Linux の描画ホストだけが、リードバックせずに GPUI のフレームを描く（Windows では常に `false`）。
pub fn take_unread(window: &Window) -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::take_unread(window.window_handle().window_id())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        false
    }
}

/// 前の [`read_back`] でキューイングしたリードバックを、再描画せずに受け取る。キューイングされていなければ `None`。
pub fn collect(window: &mut Window) -> Option<Frame> {
    #[cfg(windows)]
    let img = gpui_platform_windows::collect_readback(|| window.render_to_image());
    #[cfg(target_os = "linux")]
    let img = linux::collect_readback(|| window.render_to_image());
    img.ok().map(|img| Frame {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// RGBA（行間にパディングなし）のピクセルを GPUI の画像に変換する（GPUI の画像は BGRA）。ピクセルがサイズに不足であれば `None`。
/// ピクセルの並べ替えは画像のサイズに比例して要するため、大きな画像はフレームループの外で生成する。
pub fn render_image(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Arc<RenderImage>> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bgra = image::RgbaImage::from_raw(width, height, rgba)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])))
}

/// 指定された表示方針でウィンドウを開く。Windows の非表示ウィンドウのレンダーターゲットは
/// 1x1 のまま生成されるため、明示的にリサイズして実寸にする（反映は非同期。最初の数フレームは 1x1）。
/// 描画スケールは、モニターの表示スケールに関わらず1にする（描画先の大きさは `resolution` と一致する）。
pub fn open_window<V: Render>(
    cx: &mut App,
    mut options: WindowOptions,
    resolution: (u32, u32),
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui::Result<WindowHandle<V>> {
    // OS の最小幅に小さな描画先が拡張されないよう枠を除去する。
    options.kind = gpui::WindowKind::PopUp;
    options.window_min_size = Some(size(px(1.), px(1.)));
    let window = cx.open_window_sync(options, build)?;
    cx.update_window(window.into(), |_, window, cx| {
        set_render_lod(window, cx, resolution, 0)
    })?;
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::render_image;

    /// 赤と青を入れ替えて BGRA にし、ピクセルが大きさに足りなければ画像にしない。
    #[test]
    fn render_image_reorders_rgba_to_bgra() {
        let image = render_image(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(image.as_bytes(0), Some(&[3, 2, 1, 4, 7, 6, 5, 8][..]));
        assert!(render_image(2, 2, vec![0; 8]).is_none());
    }
}
