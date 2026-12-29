mod gesture;

pub use gesture::{StreamGesture, StreamGestures, StreamInput, Streams, touch};

use super::*;
use desktop::{Button, Pixels, Status, Stream, Touch, TouchPhase};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use subsystems::{input::ClickButton, os::keyboard::Held};

pub(super) struct DesktopPanel {
    stream: Option<Stream>,
    /// キャプチャー対象（[`Kernel::start_desktop`] で開始した場合のみ。設定変更時に再起動する）。
    source: Option<desktop::Source>,
    pub status: Status,
    contacts: [Option<Vec2>; 2],
    hovered: [Option<Vec2>; 2],
    /// 接点ごとに OS で押している修飾キー。破棄すると離す。
    held: [Option<Arc<Held>>; 2],
    /// OS のマウスカーソルを操作する手。両手で競合しないよう、もう片方のハンドトラッキング入力は送信しない。既定は利き手で、もう片方の手で
    /// 一度押下するとその手に切り替わる（その押下自体は送信しない）。OS のマウスカーソルは1つなので、それを動かすミラーリング
    /// （[`Stream::moves_os_cursor`]）の間では、どのパネルでも同じ手にする（[`Kernel::take_over`]）。
    active: Hand,
    original_resolution: (u32, u32),
    meter: Meter,
    pub stats: Option<DesktopStats>,
    /// 表示しているキャプチャー元のメニューと、それを表示する子パネル（[`sync_popups`]）。ミラーリングを差し替えても引き継ぎ、次の tick で同期する。
    popups: Vec<(desktop::Popup, PanelId)>,
    /// 最後に合わせたメニューの一覧（[`Stream::popups`] が変わったかを見る）。
    popups_seen: Arc<[desktop::Popup]>,
    /// ウィンドウを閉じるようアプリに要求した（[`PanelCommand::CloseSource`]）。アプリがダイアログ（保存の確認など）を
    /// 表示したら下ろし、次の閉じる操作で再度要求する。要求したまま閉じなければ、次の閉じる操作でパネルのみを閉じる。
    close_asked: bool,
    /// 最後に届いた画像のサイズ。角でパネルのサイズを変更したら（解像度がこれと違えば）、ウィンドウのサイズを変更する。
    frame_size: Option<(u32, u32)>,
    /// ウィンドウに要求したサイズと要求時刻。そのサイズの画像が届くまで（最大 [`RESIZE_WAIT`]）、前のサイズの
    /// 画像でパネルのサイズを戻さない。
    resizing: Option<((u32, u32), Instant)>,
    /// 画面が指定した、角で変更できる解像度の範囲（ミラーリング開始前の値）。ウィンドウのサイズ範囲（アプリの申告）と
    /// 重ねた範囲をパネルに設定する。ミラーリングを差し替えても引き継ぐ。
    base_limits: Option<ResizeLimits>,
    /// ミラーリングが停止した後も最後の画像を表示し続ける（[`Kernel::desktop_showing`]）。特定ウィンドウのミラーリングが、閉じた・
    /// 最小化された・ウィンドウが無いで止まったとき。画面はパネルを隠すか閉じるか映し直すので、その間に画面の描画
    /// （「閉じました」などの表示）を一瞬見せない。再開したミラーリングの最初の画像が届くまで引き継ぐ。
    hold: bool,
}

/// 手の添字（[`DesktopPanel::contacts`]）。
impl DesktopPanel {
    /// このミラーリングへの入力が、OS に1つのマウスカーソルを動かすか。
    fn moves_os_cursor(&self) -> bool {
        self.stream.as_ref().is_some_and(Stream::moves_os_cursor)
    }
}

fn index(hand: Hand) -> usize {
    match hand {
        Hand::Left => 0,
        Hand::Right => 1,
    }
}

/// 画面が指定した範囲 `base` を、アプリが申告したウィンドウのサイズ範囲 `client`（0は制限が無い）と重ねる。
/// 重ならなければ、アプリの申告を優先する（アプリはその範囲の外の大きさにならない）。
fn fit_limits(base: ResizeLimits, client: desktop::SizeLimits) -> ResizeLimits {
    let axis = |lo: u32, hi: u32, c_lo: u32, c_hi: u32| {
        let lo = lo.max(c_lo);
        let hi = if c_hi > 0 { hi.min(c_hi) } else { hi };
        if hi >= lo {
            (lo, hi)
        } else if c_hi > 0 {
            (c_lo.min(c_hi), c_hi)
        } else {
            (lo, lo)
        }
    };
    let (min_w, max_w) = axis(base.min.0, base.max.0, client.min.0, client.max.0);
    let (min_h, max_h) = axis(base.min.1, base.max.1, client.min.1, client.max.1);
    ResizeLimits {
        min: (min_w, min_h),
        max: (max_w, max_h),
        keep_aspect: base.keep_aspect,
    }
}

/// ウィンドウにサイズ変更を要求してから、そのサイズの画像を待つ上限。
const RESIZE_WAIT: Duration = Duration::from_secs(1);

/// ミラーリングパネル `parent` の子パネル `shown` を、キャプチャー元の手前に出ているメニュー `popups`（手前から順）に同期する。
/// メニューはキャプチャー元とは別のウィンドウで映像に含まれないので、親の前面レイヤー（[`Parent::over`]）として表示する。
/// 消えたメニューの子パネルは閉じ、移動・再描画されたメニューは再配置して再送信する。画像はメニューのウィンドウのみを
/// キャプチャーしたもの（透明部分は透過）なので、加工せずに送信する。
fn sync_popups(
    overlay: &mut Overlay,
    vr: &mut dyn VrBackend,
    parent: PanelId,
    shown: &mut Vec<(desktop::Popup, PanelId)>,
    popups: &[desktop::Popup],
) {
    shown.retain(|(popup, panel)| {
        let open = !overlay.panel(*panel).closed && popups.iter().any(|p| p.id == popup.id);
        if !open {
            overlay.close(vr, *panel);
        }
        open
    });
    // 後から開いた子パネルほど上に重なる（`Parent::over`）ので、奥のメニューから開く。
    for popup in popups.iter().rev() {
        let at = shown.iter().position(|(p, _)| p.id == popup.id);
        if at.is_some_and(|i| shown[i].0 == *popup) {
            continue;
        }
        let image = &popup.image;
        let (w, h) = (image.width, image.height);
        let panel = match at {
            Some(i) => {
                shown[i].0 = popup.clone();
                shown[i].1
            }
            None => {
                let pose = overlay.panel(parent).pose;
                let key = format!("{}.popup.{}", subsystems::os::app().id, overlay.len());
                let panel = match overlay.add_panel(vr, &key, pose, Vec2::ONE, (w, h)) {
                    Ok(panel) => panel,
                    Err(error) => {
                        logger::warn!("cannot show a desktop popup", panel = parent, error = ?error);
                        continue;
                    }
                };
                // OS のメニュー自体に出入りの動きがあるので、アニメーションは付けない。
                overlay.set_animated(vr, panel, false);
                overlay.set_panel_capture(panel, true);
                // 親の非表示は下の `set_parent` が継承する。ここでコピーすると、親の再表示後もメニュー自身への要求として残る。
                shown.push((popup.clone(), panel));
                panel
            }
        };
        overlay.set_content_resolution(panel, (w, h));
        overlay.set_parent(
            vr,
            panel,
            Some(Parent {
                panel: parent,
                over: Some(popup.area),
                ..Default::default()
            }),
        );
        overlay.submit_owned(vr, panel, w, h, image.rgba.to_vec());
    }
}

/// ミラーリングの直近1秒の統計。表示用。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DesktopStats {
    /// VR へ渡した画像の数（毎秒）。
    pub fps: f32,
    /// OS が画面をキャプチャーしてから VR へ渡し終えるまで（ms。平均）。
    pub latency_ms: f32,
    /// VR への画像の転送にかかった時間（ms。平均）。
    pub upload_ms: f32,
    /// ワーカーで GPU からリードバックして並べ替えるのに掛かった時間（ms。平均）。
    pub capture_ms: f32,
    pub width: u32,
    pub height: u32,
}

/// 1秒ごとに区切って [`DesktopStats`] にする。
struct Meter {
    since: Instant,
    frames: u32,
    latency: Duration,
    upload: Duration,
    capture: Duration,
}

impl Meter {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            frames: 0,
            latency: Duration::ZERO,
            upload: Duration::ZERO,
            capture: Duration::ZERO,
        }
    }

    fn add(&mut self, latency: Duration, upload: Duration, capture: Duration) {
        self.frames += 1;
        self.latency += latency;
        self.upload += upload;
        self.capture += capture;
    }

    /// 1秒経過していれば区切る。画像が到着しなかった区間（画面が静止している）は、遅延と転送を前の値のまま保持する。
    fn roll(
        &mut self,
        now: Instant,
        last: Option<DesktopStats>,
        size: (u32, u32),
    ) -> Option<DesktopStats> {
        let span = now.saturating_duration_since(self.since);
        if span < Duration::from_secs(1) {
            return last;
        }
        let last = last.unwrap_or_default();
        let ms = |d: Duration| d.as_secs_f32() * 1000.0 / self.frames as f32;
        let stats = DesktopStats {
            fps: self.frames as f32 / span.as_secs_f32(),
            latency_ms: if self.frames == 0 {
                last.latency_ms
            } else {
                ms(self.latency)
            },
            upload_ms: if self.frames == 0 {
                last.upload_ms
            } else {
                ms(self.upload)
            },
            capture_ms: if self.frames == 0 {
                last.capture_ms
            } else {
                ms(self.capture)
            },
            width: size.0,
            height: size.1,
        };
        *self = Self::new(now);
        Some(stats)
    }
}

impl<B: VrBackend> Kernel<B> {
    /// テストでも本番と同じ受け渡しで、ミラーリングを既存のパネルへ接続する。
    pub fn set_desktop_stream(
        &mut self,
        panel: PanelId,
        stream: Stream,
    ) -> Result<(), desktop::Error> {
        let p = self.overlay.panel(panel);
        if p.closed || p.pointer.is_some() {
            return Err(desktop::Error(
                "desktop stream needs an open content panel".into(),
            ));
        }
        self.replace_desktop(panel, Some(stream), Status::Starting);
        self.overlay.set_panel_capture(panel, true);
        Ok(())
    }

    /// `panel` のミラーリングを `stream` に差し替える。開始前の解像度と表示中のメニューは引き継ぐ。
    fn replace_desktop(&mut self, panel: PanelId, stream: Option<Stream>, status: Status) {
        self.stream_gestures.interrupted(panel);
        // OS のマウスカーソルを動かすミラーリングがほかにあれば、それを操作している手に同期する。
        let shares = stream.as_ref().is_some_and(Stream::moves_os_cursor);
        let active = (self.desktop_panels.iter())
            .find(|(id, p)| shares && **id != panel && p.moves_os_cursor())
            .map_or(self.config.kernel.dominant_hand.hand(), |(_, p)| p.active);
        let (original_resolution, popups, base_limits, hold) =
            self.desktop_panels.remove(&panel).map_or(
                (
                    self.overlay.panel(panel).resolution,
                    Vec::new(),
                    self.overlay.panel(panel).corner_resize,
                    false,
                ),
                |p| {
                    let base = p.base_limits.or(self.overlay.panel(panel).corner_resize);
                    (p.original_resolution, p.popups, base, p.hold)
                },
            );
        self.desktop_panels.insert(
            panel,
            DesktopPanel {
                stream,
                source: None,
                status,
                contacts: [None; 2],
                hovered: [None; 2],
                held: [None, None],
                active,
                original_resolution,
                meter: Meter::new(Instant::now()),
                stats: None,
                popups,
                popups_seen: Arc::from([]),
                close_asked: false,
                frame_size: None,
                resizing: None,
                base_limits,
                hold,
            },
        );
    }

    /// `panel` がミラーリングしているウィンドウを閉じるようアプリに要求する。要求できなければ `false`（[`PanelCommand::CloseSource`]）。
    pub(super) fn close_desktop(&mut self, panel: PanelId) -> bool {
        let Some(p) = self.desktop_panels.get_mut(&panel) else {
            return false;
        };
        let Some(stream) = p.stream.as_ref().filter(|_| p.status == Status::Streaming) else {
            return false;
        };
        if !desktop::capabilities().close || p.close_asked || stream.window().is_none() {
            return false;
        }
        match stream.close() {
            Ok(()) => {
                p.close_asked = true;
                true
            }
            Err(error) => {
                logger::warn!("cannot close desktop source", panel = panel, error = error);
                false
            }
        }
    }

    /// パネルにミラーリング画像を表示している（ミラーリング中か、停止後も最後の画像を表示し続けている）。表示中は画面の描画を
    /// パネルに送らない。
    pub fn desktop_showing(&self, panel: PanelId) -> bool {
        self.desktop_streaming(panel) || self.desktop_panels.get(&panel).is_some_and(|p| p.hold)
    }

    pub fn desktop_streaming(&self, panel: PanelId) -> bool {
        self.desktop_panels
            .get(&panel)
            .is_some_and(|p| p.stream.is_some() && p.status == Status::Streaming)
    }

    pub(super) fn start_desktop(
        &mut self,
        panel: PanelId,
        source: Option<desktop::Source>,
        frame_rate: u32,
    ) {
        if let Some(source) = source {
            let window = source.kind == desktop::SourceKind::Window;
            match Stream::start_with_capture(
                source.clone(),
                frame_rate,
                self.subsystems.backend.import_formats(),
                self.config.desktop.monitor_capture,
            )
            .and_then(|stream| self.set_desktop_stream(panel, stream))
            {
                Ok(()) => {
                    if let Some(p) = self.desktop_panels.get_mut(&panel) {
                        p.source = Some(source);
                    }
                    // ミラーリング開始時にウィンドウを前面化する（そのまま操作できるようにする）。
                    if window {
                        self.focus_desktop(panel);
                    }
                }
                Err(error) => {
                    logger::warn!("desktop capture failed", panel = panel, error = error);
                    self.overlay.set_panel_capture(panel, false);
                    self.replace_desktop(panel, None, Status::Failed(error));
                }
            }
        } else if let Some(mut p) = self.desktop_panels.remove(&panel) {
            sync_popups(
                &mut self.overlay,
                &mut self.subsystems.backend,
                panel,
                &mut p.popups,
                &[],
            );
            self.overlay.set_panel_capture(panel, false);
            self.overlay.set_os_cursor(panel, None);
            self.overlay
                .set_content_resolution(panel, p.original_resolution);
        }
    }

    /// 設定を変更した種類のミラーリングのみを再起動する（ウィンドウの前面化は行わない）。
    pub(super) fn restart_desktops(&mut self, kind: Option<desktop::SourceKind>) {
        let frame_rate = self.mirror_frame_rate();
        let running: Vec<_> = self
            .desktop_panels
            .iter()
            .filter_map(|(&id, p)| {
                let source = p.source.as_ref()?;
                // 失敗したパネルも開き直す。FPS の変更（`kind` が `None`）では、閉じたウィンドウを開き直さないようモニターに限る。
                let retry = matches!(p.status, Status::Failed(_))
                    && (kind.is_some() || source.kind == desktop::SourceKind::Screen);
                (kind.is_none_or(|k| k == source.kind) && (p.stream.is_some() || retry))
                    .then(|| (id, source.clone()))
            })
            .collect();
        for (panel, source) in running {
            // DXGI は同じ出力を同時に二度開けない。FPS 変更時も先に前のセッションを閉じる。
            if source.kind == desktop::SourceKind::Screen
                && self.config.desktop.monitor_capture == desktop::MonitorCapture::Dxgi
                && desktop::capabilities().monitor_capture
                && let Some(p) = self.desktop_panels.get_mut(&panel)
            {
                p.stream = None;
            }
            match Stream::start_with_capture(
                source.clone(),
                frame_rate,
                self.subsystems.backend.import_formats(),
                self.config.desktop.monitor_capture,
            )
            .and_then(|stream| self.set_desktop_stream(panel, stream))
            {
                Ok(()) => {
                    if let Some(p) = self.desktop_panels.get_mut(&panel) {
                        p.source = Some(source);
                    }
                }
                Err(error) => {
                    logger::warn!("desktop restart failed", panel = panel, error = error);
                    // 前のミラーリングを先に閉じていた場合（DXGI）は、キャプチャー元を残したまま失敗にする。設定を変えると再試行できる。
                    if let Some(p) = self.desktop_panels.get_mut(&panel)
                        && p.stream.is_none()
                    {
                        p.status = Status::Failed(error);
                        p.stats = None;
                        p.contacts = [None; 2];
                        p.hovered = [None; 2];
                        self.stream_gestures.interrupted(panel);
                        self.overlay.set_panel_capture(panel, false);
                    }
                }
            }
        }
    }

    /// パネル `panel` がミラーリング中のウィンドウ（モニターや未開始時は `None`）。
    pub fn mirrored_window(&self, panel: PanelId) -> Option<u64> {
        self.desktop_panels.get(&panel)?.stream.as_ref()?.window()
    }

    /// パネル `panel` でミラーリング中のウィンドウを前面化する。ミラーリング中でなければ何もしない。
    pub(super) fn focus_desktop(&mut self, panel: PanelId) {
        if let Some(stream) = self
            .desktop_panels
            .get(&panel)
            .and_then(|p| p.stream.as_ref())
            && let Err(error) = stream.focus()
        {
            logger::warn!("cannot focus desktop source", panel = panel, error = error);
        }
    }

    pub(super) fn minimize_desktop(&mut self, panel: PanelId) {
        if let Some(stream) = self
            .desktop_panels
            .get(&panel)
            .and_then(|p| p.stream.as_ref())
            && let Err(error) = stream.minimize()
        {
            logger::warn!(
                "cannot minimize desktop source",
                panel = panel,
                error = error
            );
        }
    }

    pub(super) fn poll_desktop(&mut self) {
        self.desktop_panels
            .retain(|id, _| !self.overlay.panel(*id).closed);
        // 非表示のミラーリングはキャプチャーを一時停止する。再表示すると停止中の最新の画像から再開する。
        // 表示周期より速くはキャプチャーしない。離れたミラーリングは、ほかのパネルの再描画（[`Kernel::panel_frame_due`]）と
        // 同じく、LOD `n` で `2^n` フレームに1回にする。
        let display = (!self.desktop_panels.is_empty())
            .then(|| self.subsystems.backend.display_interval())
            .flatten()
            .unwrap_or_default();
        for (&id, panel) in &self.desktop_panels {
            if let Some(stream) = &panel.stream {
                stream.set_paused(!self.panel_seen(id));
                stream.set_min_interval(display * (1 << self.panel_lod(id)));
            }
        }
        let now = Instant::now();
        let resizable = desktop::capabilities().resize;
        for (&id, panel) in &mut self.desktop_panels {
            if panel.stream.is_some() && panel.status == Status::Streaming {
                let size = self.overlay.panel(id).resolution;
                panel.stats = panel.meter.roll(now, panel.stats, size);
                // 角で変えられる範囲を、アプリが申告したウィンドウの大きさの範囲に合わせる。
                if let (Some(base), Some(client)) = (
                    panel.base_limits,
                    panel.stream.as_ref().and_then(Stream::size_limits),
                ) {
                    let fit = fit_limits(base, client);
                    if self.overlay.panel(id).corner_resize != Some(fit) {
                        self.overlay.set_corner_resize(id, Some(fit));
                    }
                }
                // 角でパネルの大きさを変えた（解像度が画像の大きさと違う）。ウィンドウをその大きさにする。
                if let Some(stream) = panel
                    .stream
                    .as_ref()
                    .filter(|s| resizable && s.window().is_some())
                    && panel.frame_size.is_some_and(|f| f != size)
                    && panel.resizing.is_none_or(|(asked, _)| asked != size)
                {
                    match stream.resize(size.0, size.1) {
                        Ok(()) => panel.resizing = Some((size, now)),
                        Err(error) => {
                            logger::warn!("cannot resize desktop source", panel = id, error = error)
                        }
                    }
                }
            }
            let Some(update) = panel.stream.as_ref().and_then(Stream::poll) else {
                continue;
            };
            if panel.status != Status::Streaming && update.status == Status::Streaming {
                // 開始待ちの時間を最初の1秒に混ぜない。
                panel.meter = Meter::new(now);
            }
            panel.status = update.status;
            if let Status::Failed(error) = &panel.status {
                logger::warn!("desktop capture stopped", panel = id, error = error);
            }
            let window = panel
                .source
                .as_ref()
                .is_some_and(|s| s.kind == desktop::SourceKind::Window && s.concrete());
            panel.hold = match &panel.status {
                Status::Streaming => false,
                Status::Closed | Status::Minimized => window || panel.hold,
                Status::Failed(error) => {
                    error.reason() == desktop::Reason::WindowUnavailable && (window || panel.hold)
                }
                Status::Starting | Status::Permission => panel.hold,
            };
            if let Some(frame) = update.frame {
                let size = (frame.width, frame.height);
                panel.frame_size = Some(size);
                // サイズ変更を要求した後に届いた旧サイズの画像ではパネルを戻さない（戻すと一度戻って見える）。
                let waiting = panel.resizing.is_some_and(|(asked, at)| {
                    asked != size && now.saturating_duration_since(at) < RESIZE_WAIT
                });
                if !waiting {
                    panel.resizing = None;
                    // 標準より狭いウィンドウは引き伸ばさず、ピクセル密度を保つ幅にする。角で変えたサイズは解像度が
                    // 先に同じになっているため二重には変更しない。ミラーリングの最初の画像は標準幅からの変化とする。
                    if let Some(standard) = panel.stream.as_ref().and_then(Stream::standard_width) {
                        let shown = self.overlay.panel(id).resolution;
                        let from = if shown == panel.original_resolution {
                            standard
                        } else {
                            shown.0.min(standard)
                        };
                        let factor = size.0.min(standard) as f32 / from as f32;
                        self.overlay
                            .scale_width(&mut self.subsystems.backend, id, factor);
                    }
                    self.overlay.set_content_resolution(id, size);
                }
                let started = Instant::now();
                // ピクセルデータは1枚で数 MB あるため、キャプチャーしたバッファーをそのまま渡す。
                let frame = Arc::unwrap_or_clone(frame);
                match frame.pixels {
                    // GPU にある画像は、ランタイムの GPU が直接取り込む。取り込めなければ、ミラーリングに RGBA での受け渡しを求める。
                    Pixels::External(image) => {
                        let sent = self.overlay.submit_external(
                            &mut self.subsystems.backend,
                            id,
                            image,
                            true,
                        );
                        if let Err(error) = sent
                            && panel.stream.as_ref().is_some_and(Stream::reject_external)
                        {
                            logger::warn!(
                                "cannot import a desktop image; switching to RGBA",
                                panel = id,
                                error = error
                            );
                        }
                    }
                    Pixels::Rgba(rgba) => self.overlay.submit_owned(
                        &mut self.subsystems.backend,
                        id,
                        frame.width,
                        frame.height,
                        rgba,
                    ),
                }
                let done = Instant::now();
                panel.meter.add(
                    done.saturating_duration_since(frame.captured),
                    done - started,
                    frame.cost,
                );
            }
            if matches!(
                panel.status,
                Status::Closed | Status::Minimized | Status::Failed(_)
            ) {
                // ミラーリングが止まる前に、押したままの接点を取り消す（消す前に送る。送らずに消すと、キャプチャー元に接点が残る）。
                if let Some(stream) = &panel.stream {
                    let (width, height) = self.overlay.panel(id).resolution;
                    for (index, contact) in panel.contacts.iter_mut().enumerate() {
                        if let Some(at) = contact.take()
                            && let Err(error) = stream.touch(Touch {
                                id: index as u32,
                                phase: TouchPhase::Cancel,
                                x: at.x / width as f32,
                                y: at.y / height as f32,
                            })
                        {
                            logger::warn!("desktop input failed", panel = id, error = error);
                        }
                    }
                }
                panel.stream = None;
                panel.stats = None;
                self.stream_gestures.interrupted(id);
                panel.contacts = [None; 2];
                panel.hovered = [None; 2];
                // 接点の修飾キーは、ミラーリングのワーカーを通さずに破棄して解放する。
                panel.held = [None, None];
                self.overlay.set_panel_capture(id, false);
            }
        }
        self.step_stream_gesture();
        // ミラーリングが止まったら（失敗も含む）メニューも消す。
        for (&id, panel) in &mut self.desktop_panels {
            let popups = panel
                .stream
                .as_ref()
                .filter(|_| panel.status == Status::Streaming)
                .map(Stream::popups);
            let vr = &mut self.subsystems.backend;
            match popups {
                Some(popups) if !Arc::ptr_eq(&popups, &panel.popups_seen) => {
                    // 閉じるよう要求した後にダイアログ（保存の確認など）が出たら、次の閉じる操作で再度要求する。
                    if !popups.is_empty() {
                        panel.close_asked = false;
                    }
                    sync_popups(&mut self.overlay, vr, id, &mut panel.popups, &popups);
                    panel.popups_seen = popups;
                }
                None if !panel.popups.is_empty() => {
                    sync_popups(&mut self.overlay, vr, id, &mut panel.popups, &[]);
                }
                _ => {}
            }
        }
        // OS のマウスカーソルは映像に含めず、指している手のポインターを差し替えて描画する。ジェスチャーが隠している間は
        // 差し替えない。
        for (&id, panel) in &self.desktop_panels {
            let cursor = panel
                .stream
                .as_ref()
                .filter(|_| panel.status == Status::Streaming)
                .filter(|_| !self.stream_gestures.hides_cursor(id))
                .and_then(Stream::cursor)
                .map(|c| (panel.active, c));
            for p in std::iter::once(id).chain(panel.popups.iter().map(|(_, p)| *p)) {
                self.overlay.set_os_cursor(p, cursor.clone());
            }
        }
    }

    fn desktop_panel_at(&self, panel: PanelId) -> Option<(PanelId, Option<[f32; 4]>)> {
        self.desktop_panels.iter().find_map(|(&id, p)| {
            if id == panel {
                return Some((id, None));
            }
            p.popups
                .iter()
                .find(|(_, child)| *child == panel)
                .map(|(popup, _)| (id, Some(popup.area)))
        })
    }

    fn desktop_position(&self, panel: PanelId, area: Option<[f32; 4]>, pos: Vec2) -> Vec2 {
        match area {
            None => pos / self.face(panel),
            Some([x, y, w, h]) => Vec2::new(x, y) + pos / self.face(panel) * Vec2::new(w, h),
        }
    }

    fn translate_desktop_event(
        &self,
        event: &mut UiEvent,
        parent: PanelId,
        area: Option<[f32; 4]>,
        clamp: bool,
    ) {
        if let PointerEvent::Move { pos }
        | PointerEvent::Down { pos }
        | PointerEvent::Up { pos }
        | PointerEvent::DownButton { pos, .. }
        | PointerEvent::UpButton { pos, .. }
        | PointerEvent::Scroll { pos, .. } = &mut event.event
        {
            let size = self.face(parent);
            if area.is_some() {
                *pos = self.desktop_position(event.panel, area, *pos) * size;
            } else if clamp {
                *pos = pos.clamp(Vec2::ZERO, size);
            }
        }
        event.panel = parent;
    }

    /// ミラーリング `pressed` を操作する手を `hand` に替える。OS のマウスカーソルは1つしかなく、別々のパネルを両手で操作すると
    /// 競合するため、マウスカーソルを動かすほかのミラーリングもすべて同じ手に替え、前の手の接点を取り消す。
    fn take_over(&mut self, pressed: PanelId, hand: Hand) {
        let shared = self.desktop_panels[&pressed].moves_os_cursor();
        for (&id, panel) in &mut self.desktop_panels {
            let affected = id == pressed || shared && panel.moves_os_cursor();
            if !affected || panel.active == hand {
                continue;
            }
            let old = index(std::mem::replace(&mut panel.active, hand));
            self.stream_gestures.interrupted(id);
            panel.hovered[old] = None;
            let contact = panel.contacts[old].take();
            let Some(stream) = &panel.stream else {
                continue;
            };
            let resolution = self.overlay.panel(id).resolution;
            if let Some(pos) = contact
                && let Err(error) = stream.touch(Touch {
                    id: old as u32,
                    phase: TouchPhase::Cancel,
                    x: pos.x / resolution.0 as f32,
                    y: pos.y / resolution.1 as f32,
                })
            {
                logger::warn!("desktop input failed", panel = id, error = error);
            }
            release_held(&mut panel.held[old], stream);
        }
    }

    pub(super) fn route_desktop(&mut self, events: &mut Vec<UiEvent>) {
        // 親の閉鎖や外側クリックによって、この tick 内で閉じられたミラーリングも止める。
        self.desktop_panels
            .retain(|id, _| !self.overlay.panel(*id).closed);
        events.retain(|event| !self.route_stream_gesture(event));
        // メニューの子パネルへの入力は、ミラーリングパネルのピクセル座標に変換してミラーリングパネルへの入力にする（はみ出したメニューは面の外）。
        // ミラーリングパネルへの入力は面の中に留める（押したまま外へ出たら端を指す）。
        for event in events.iter_mut() {
            let Some((parent, area)) = self.desktop_panel_at(event.panel) else {
                continue;
            };
            self.translate_desktop_event(event, parent, area, true);
        }
        events.retain(|event| {
            let Some(panel) = self.desktop_panels.get_mut(&event.panel) else {
                return true;
            };
            if panel.stream.is_none() || panel.status != Status::Streaming {
                return true;
            }
            if event.hand != panel.active {
                // 操作していない手は送らない。押したらその手に替え、その押下（と離す）は送らない。
                if matches!(
                    event.event,
                    PointerEvent::Down { .. } | PointerEvent::DownButton { .. }
                ) {
                    self.take_over(event.panel, event.hand);
                }
                return false;
            }
            let Some(stream) = &panel.stream else {
                return true;
            };
            let id = index(event.hand);
            let resolution = self.overlay.panel(event.panel).resolution;
            // どちらの手も乗っていなかったパネルにポインターが入ったら、そのウィンドウを前に出す（キャプチャー元を操作できるように）。
            if matches!(
                event.event,
                PointerEvent::Move { .. }
                    | PointerEvent::Down { .. }
                    | PointerEvent::DownButton { .. }
            ) && panel.hovered == [None; 2]
                && let Err(error) = stream.focus()
            {
                logger::warn!(
                    "cannot focus desktop source",
                    panel = event.panel,
                    error = error
                );
            }
            let contact = &mut panel.contacts[id];
            let hovered = &mut panel.hovered[id];
            let touch = match event.event {
                PointerEvent::Down { pos } | PointerEvent::DownButton { pos, .. }
                    if contact.is_none() =>
                {
                    *contact = Some(pos);
                    *hovered = Some(pos);
                    self.desktop_presses.push((event.panel, event.hand));
                    // キーボードで押している修飾キーを、この押下から離すまで OS でも押す（Ctrl+クリックなど）。
                    // 押せなかったら、この接点の押下から離すまでを送らない（修飾の無いクリックにしない）。
                    if !self.click_modifiers.is_empty() && self.click_target == event.panel {
                        let watcher = self.os_keyboard.get_or_insert_with(desktop::os_keyboard);
                        // ミラーリング中のウィンドウが前面になってから押す（ほかのアプリにキーだけ届かないように）。
                        let target = stream.window().unwrap_or(0);
                        // レーザーを載せたまま別のアプリが前面になっていても戻せるよう、確認前に前面化を要求する
                        // （ふだんのクリックは押下で前面化するが、修飾キーはその押下より先に押す）。
                        if target != 0
                            && let Err(error) = stream.focus()
                        {
                            logger::warn!(
                                "cannot focus desktop source",
                                panel = event.panel,
                                error = error
                            );
                        }
                        let held = Arc::new(watcher.hold(&self.click_modifiers, target));
                        panel.held[id] = Some(held.clone());
                        let (used, generation) =
                            (self.used_click_generation.clone(), self.click_generation);
                        // 送れなかった場合は、続く押下も送れずに下で扱う。
                        let _ = stream.gate(id as u32, move || {
                            let pressed = held.press();
                            if pressed {
                                used.fetch_max(generation + 1, Ordering::AcqRel);
                            }
                            pressed
                        });
                    }
                    Some((TouchPhase::Down, pos))
                }
                PointerEvent::Move { pos } if *hovered != Some(pos) => {
                    *hovered = Some(pos);
                    if contact.is_some() {
                        *contact = Some(pos);
                    }
                    (contact.is_some() || desktop::capabilities().hover)
                        .then_some((TouchPhase::Move, pos))
                }
                PointerEvent::Up { pos } | PointerEvent::UpButton { pos, .. }
                    if contact.take().is_some() =>
                {
                    *hovered = Some(pos);
                    Some((TouchPhase::Up, pos))
                }
                PointerEvent::Leave => {
                    *hovered = None;
                    contact.take().map(|p| (TouchPhase::Cancel, p))
                }
                _ => None,
            };
            let result = if let Some((phase, pos)) = touch {
                let touch = Touch {
                    id: id as u32,
                    phase,
                    x: pos.x / resolution.0 as f32,
                    y: pos.y / resolution.1 as f32,
                };
                match event.event {
                    PointerEvent::DownButton { button, .. }
                    | PointerEvent::UpButton { button, .. } => stream.button(
                        touch,
                        match button {
                            ClickButton::Left => Button::Left,
                            ClickButton::Middle => Button::Middle,
                            ClickButton::Right => Button::Right,
                        },
                    ),
                    _ => stream.touch(touch),
                }
            } else if let PointerEvent::Scroll { pos, delta } = event.event {
                stream.scroll(
                    pos.x / resolution.0 as f32,
                    pos.y / resolution.1 as f32,
                    delta.x,
                    delta.y,
                )
            } else {
                return false;
            };
            match result {
                // 接点が終われば、離す入力のすぐ後で修飾キーを離す（同じ tick の後のスクロールなどに付けない）。
                Ok(()) if panel.contacts[id].is_none() => release_held(&mut panel.held[id], stream),
                Ok(()) => {}
                Err(error) => {
                    logger::warn!("desktop input failed", panel = event.panel, error = error);
                    panel.status = Status::Failed(error);
                    panel.stream = None;
                    panel.contacts = [None; 2];
                    panel.hovered = [None; 2];
                    // ミラーリングのワーカーを通さずに解放する（破棄で解放）。
                    panel.held = [None, None];
                    self.overlay.set_panel_capture(event.panel, false);
                }
            }
            false
        });
        // ほかの経路で接点がなくなっていれば（ミラーリングが止まった場合など）、修飾キーを解放する。
        for panel in self.desktop_panels.values_mut() {
            for (contact, held) in panel.contacts.iter().zip(&mut panel.held) {
                match &panel.stream {
                    Some(stream) if contact.is_none() => release_held(held, stream),
                    Some(_) => {}
                    // ミラーリングのワーカーが無ければ、破棄して解放する。
                    None => *held = None,
                }
            }
        }
    }
}

/// 接点の修飾キー `held` を、ミラーリング入力の順序を保って解放する（[`Held::release`] で OS へ送り終えるまで次の入力を待たせる）。
/// 解放できなければミラーリングを止め、修飾が残ったままの入力を送らない（監視スレッドは解放できるまで再試行する）。
fn release_held(held: &mut Option<Arc<Held>>, stream: &Stream) {
    if let Some(held) = held.take() {
        let _ = stream.run_in_order_or_stop(move || held.release());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use desktop::{Frame, Update, mock};
    use std::sync::Arc;
    use vr::{Quat, RawController, Vec3, mock::MockBackend};

    pub(super) fn setup() -> (Kernel<MockBackend>, PanelId, mock::Controller) {
        let mut config = Config::default();
        config.overlay.pointer_smoothing = Some(0.0);
        config.kernel.pointer_mode = Some(PointerMode::Mouse);
        let mut kernel = Kernel::with_backend(MockBackend::default(), config);
        let panel = kernel
            .add_panel(
                "desktop",
                Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(panel, PanelCommand::Animated(false));
        let (stream, control) = mock::stream();
        kernel.set_desktop_stream(panel, stream).unwrap();
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
        });
        kernel.tick();
        (kernel, panel, control)
    }

    /// ウィンドウ（識別子7）をミラーリングしているパネル。
    fn window_setup() -> (Kernel<MockBackend>, PanelId, mock::Controller) {
        let (mut kernel, panel, _) = setup();
        let (stream, control) = mock::window_stream(7);
        kernel.set_desktop_stream(panel, stream).unwrap();
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
        });
        kernel.tick();
        (kernel, panel, control)
    }

    #[test]
    fn changing_monitor_capture_keeps_the_window_stream() {
        let (mut kernel, panel, control) = window_setup();
        kernel.desktop_panels.get_mut(&panel).unwrap().source = Some(mock::with_target(
            mock::source("Editor", desktop::SourceKind::Window),
            7,
        ));
        kernel.set(Setting::MonitorCapture(desktop::MonitorCapture::Dxgi));
        frame(&control, 8, 4);
        kernel.tick();
        assert_eq!(kernel.mirrored_window(panel), Some(7));
        assert_eq!(kernel.desktop_panels[&panel].frame_size, Some((8, 4)));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "switches a running mirror on the interactive Windows desktop"]
    fn switch_running_monitor_capture() {
        use desktop::MonitorCapture::{Dxgi, Wgc};
        let sources = desktop::Sources::refresh().unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let screen = loop {
            if let Some(list) = sources.poll() {
                break list
                    .unwrap()
                    .into_iter()
                    .find(|s| s.kind == desktop::SourceKind::Screen)
                    .unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        let (mut kernel, panel, _) = setup();
        kernel.start_desktop(panel, Some(screen), 60);
        let wait = |kernel: &mut Kernel<MockBackend>| {
            assert_eq!(kernel.desktop_panels[&panel].status, Status::Starting);
            let deadline = Instant::now() + Duration::from_secs(15);
            while !kernel.desktop_streaming(panel) {
                kernel.poll_desktop();
                let status = &kernel.desktop_panels[&panel].status;
                assert!(
                    matches!(status, Status::Starting | Status::Streaming)
                        && Instant::now() < deadline,
                    "{status:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut kernel);
        for setting in [
            Setting::MonitorCapture(Dxgi),
            Setting::MirrorFrameRate(30),
            Setting::MonitorCapture(Wgc),
        ] {
            kernel.set(setting);
            wait(&mut kernel);
        }
    }

    fn frame(control: &mock::Controller, width: u32, height: u32) {
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(
                Frame::new(width, height, vec![128; (width * height * 4) as usize]).unwrap(),
            )),
        });
    }

    /// 閉じるボタンは、ウィンドウを閉じるようアプリに要求する（パネルはウィンドウが閉じたら画面が閉じる）。アプリが
    /// ダイアログを出したら、次の閉じる操作で再度要求する。要求しても閉じなければ、次の閉じる操作でパネルのみを閉じる。
    /// 要求できない OS と、モニターのミラーリングは、パネルのみを閉じる。
    #[test]
    fn closing_asks_the_window_then_closes_only_the_panel() {
        let (mut kernel, panel, control) = window_setup();
        kernel.apply(panel, PanelCommand::CloseSource);
        if !desktop::capabilities().close {
            assert!(kernel.panel(panel).closed);
            return;
        }
        assert_eq!(control.closes(), 1);
        assert!(!kernel.panel(panel).closed);
        control.set_popups(vec![desktop::Popup {
            id: 1,
            area: [0.25, 0.25, 0.5, 0.5],
            image: desktop::Icon {
                width: 1,
                height: 1,
                rgba: Arc::from([0u8, 0, 0, 255]),
            },
        }]);
        kernel.tick();
        kernel.apply(panel, PanelCommand::CloseSource);
        assert_eq!(control.closes(), 1);
        assert!(!kernel.panel(panel).closed);
        kernel.apply(panel, PanelCommand::CloseSource);
        assert_eq!(control.closes(), 0);
        assert!(kernel.panel(panel).closed);

        let (mut kernel, screen, control) = setup();
        kernel.apply(screen, PanelCommand::CloseSource);
        assert_eq!(control.closes(), 0);
        assert!(kernel.panel(screen).closed);
    }

    /// 標準の幅より狭いウィンドウのパネルは、ピクセル密度を保つ幅にする。標準の幅以上のウィンドウは、幅を変えない。
    #[test]
    fn narrow_windows_get_narrow_panels() {
        let (mut kernel, ..) = setup();
        // ミラーリング未開始のパネル（幅が標準幅に当たる）。
        let panel = kernel
            .add_panel(
                "window",
                Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(panel, PanelCommand::Animated(false));
        let width = kernel.panel(panel).size.x;
        let (stream, control) = mock::sized_window_stream(7, 8);
        kernel.set_desktop_stream(panel, stream).unwrap();
        let mut widths = Vec::new();
        for (w, h) in [(4, 8), (4, 8), (8, 4), (16, 4), (2, 2)] {
            frame(&control, w, h);
            kernel.tick();
            widths.push(kernel.panel(panel).size.x / width);
            let size = kernel.panel(panel).size;
            assert!((size.y / size.x - h as f32 / w as f32).abs() < 1e-5);
        }
        assert_eq!(widths, [0.5, 0.5, 1.0, 1.0, 0.25]);
        // 角で変えた大きさ（解像度が先に変わる）は、届いた画像でさらに縮めない。
        kernel.apply(panel, PanelCommand::Resize(4, 2));
        let resized = kernel.panel(panel).size.x;
        kernel.tick();
        frame(&control, 4, 2);
        kernel.tick();
        assert_eq!(kernel.panel(panel).size.x, resized);
    }

    /// 角でパネルサイズ（解像度）を変更すると、ウィンドウをそのサイズにする。旧サイズの画像が届いても、要求サイズの
    /// 画像が届くまではパネルを戻さない。
    #[test]
    fn resizing_the_panel_resizes_the_window() {
        let (mut kernel, panel, control) = window_setup();
        assert_eq!(kernel.panel(panel).resolution, (4, 2));
        kernel.apply(panel, PanelCommand::Resize(8, 4));
        kernel.tick();
        if !desktop::capabilities().resize {
            assert!(control.resizes().is_empty());
            return;
        }
        assert_eq!(control.resizes(), [(8, 4)]);
        frame(&control, 4, 2);
        kernel.tick();
        assert_eq!(kernel.panel(panel).resolution, (8, 4));
        frame(&control, 8, 4);
        kernel.tick();
        assert_eq!(kernel.panel(panel).resolution, (8, 4));
        assert!(control.resizes().is_empty());
        // 画面は大きさを変えない。
        let (mut kernel, screen, control) = setup();
        kernel.apply(screen, PanelCommand::Resize(8, 4));
        kernel.tick();
        assert!(control.resizes().is_empty());
    }

    /// 特定ウィンドウのミラーリングが閉じた・最小化されたで停止しても、最後の画像を表示し続ける（画面の描画を送らない）。
    /// 再開したミラーリングは、最初の画像が届くまで表示し続ける。ほかの理由で停止したものと、特定ウィンドウを指さないものは
    /// 表示し続けない（画面が理由と再試行のボタンを描く）。
    #[test]
    fn a_stopped_window_keeps_its_last_picture() {
        let (mut kernel, panel, mut control) = window_setup();
        let window = mock::with_target(mock::source("Editor", desktop::SourceKind::Window), 7);
        kernel.desktop_panels.get_mut(&panel).unwrap().source = Some(window.clone());
        for status in [Status::Minimized, Status::Closed] {
            control.publish(Update {
                status: Status::Streaming,
                frame: None,
            });
            kernel.tick();
            control.publish(Update {
                status,
                frame: None,
            });
            kernel.tick();
            assert!(!kernel.desktop_streaming(panel));
            assert!(kernel.desktop_showing(panel));
            let (stream, next) = mock::window_stream(7);
            kernel.set_desktop_stream(panel, stream).unwrap();
            kernel.desktop_panels.get_mut(&panel).unwrap().source = Some(window.clone());
            kernel.tick();
            assert!(kernel.desktop_showing(panel), "until the first picture");
            frame(&next, 4, 2);
            kernel.tick();
            assert!(kernel.desktop_streaming(panel));
            // 次の周回は、再開したミラーリングで確認する。
            control = next;
        }
        let (mut kernel, panel, control) = window_setup();
        control.publish(Update {
            status: Status::Closed,
            frame: None,
        });
        kernel.tick();
        assert!(!kernel.desktop_showing(panel), "not a particular window");
    }

    /// 角で変えられる範囲は、画面が指定した範囲と、アプリが申告したウィンドウの大きさの範囲を重ねたものになる。
    #[test]
    fn corner_limits_follow_the_window() {
        let (mut kernel, panel, control) = window_setup();
        let base = ResizeLimits {
            min: (320, 240),
            max: (3840, 2160),
            keep_aspect: false,
        };
        kernel.apply(panel, PanelCommand::CornerResize(Some(base)));
        // 範囲を指定してからミラーリングを再開したことにする（画面は範囲を指定してから開始する）。
        let (stream, control) = {
            drop(control);
            mock::window_stream(7)
        };
        kernel.set_desktop_stream(panel, stream).unwrap();
        frame(&control, 4, 2);
        control.set_size_limits(Some(desktop::SizeLimits {
            min: (500, 100),
            max: (1200, 0),
        }));
        kernel.tick();
        kernel.tick();
        assert_eq!(
            kernel.panel(panel).corner_resize,
            Some(ResizeLimits {
                min: (500, 240),
                max: (1200, 2160),
                keep_aspect: false,
            })
        );
        // 申告が無くなれば、画面の範囲に戻る。
        control.set_size_limits(Some(desktop::SizeLimits::default()));
        kernel.tick();
        assert_eq!(kernel.panel(panel).corner_resize, Some(base));
    }

    pub(super) fn hand(kernel: &mut Kernel<MockBackend>, x: f32, select: bool) {
        kernel.subsystems.backend.frame.controllers = vec![RawController {
            hand: Hand::Right,
            profile: "khr/simple_controller".into(),
            model: String::new(),
            aim: Pose::new(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY),
            inputs: vec![("select/click".into(), if select { 1.0 } else { 0.0 })],
        }];
    }

    #[test]
    fn streams_are_limited_to_the_display_interval() {
        let (mut kernel, _, control) = setup();
        assert_eq!(control.min_interval(), Duration::ZERO);
        let display = Duration::from_micros(11_111);
        kernel.subsystems.backend.display_interval = Some(display);
        kernel.tick();
        assert_eq!(control.min_interval(), display);
    }

    /// ミラーリングの間引きは見かけの大きさで決まる。キャプチャー元の解像度が高くても、近くで見る間は間引かない。
    #[test]
    fn distant_streams_are_captured_less_often_whatever_their_resolution() {
        let (mut kernel, panel, control) = setup();
        let display = Duration::from_millis(10);
        kernel.subsystems.backend.display_interval = Some(display);
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(3840, 1, vec![0; 3840 * 4]).unwrap())),
        });
        kernel.tick();
        kernel.tick();
        // 横幅 1m のパネルを 1m 先で見ている。
        assert_eq!(kernel.panel_lod(panel), 0);
        assert_eq!(control.min_interval(), display);
        // 3m 先（Mid の LOD1 は 2m から）。段階は tick の終わりに決まるので、次の tick で反映される。
        kernel.subsystems.backend.frame.hmd.position.z = 2.0;
        kernel.tick();
        kernel.tick();
        assert_eq!(kernel.panel_lod(panel), 1);
        assert_eq!(control.min_interval(), display * 2);
    }

    #[test]
    fn latest_frame_reaches_overlay_and_gpui_cannot_overwrite_it() {
        let (mut kernel, panel, control) = setup();
        assert_eq!(kernel.panel(panel).resolution, (4, 2));
        assert_eq!(kernel.panel(panel).size, Vec2::new(1.0, 0.5));
        kernel.submit(panel, 1, 1, &[255; 4]);
        assert_eq!(
            kernel.subsystems.backend.overlays[0]
                .texture
                .as_ref()
                .unwrap()
                .rgba,
            vec![128; 32]
        );
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(2, 4, vec![64; 32]).unwrap())),
        });
        kernel.tick();
        assert_eq!(kernel.panel(panel).size, Vec2::new(1.0, 2.0));
        assert_eq!(kernel.status(panel).desktop, Some(Status::Streaming));
    }

    /// 幅 `width`・高さ1の、共有メモリー上の BGRX 画像。
    fn shared_image(
        width: u32,
        pixels: &'static [u8],
        release: impl FnOnce() + Send + 'static,
    ) -> vr::ExternalImage {
        // SAFETY: `pixels` は書き換えず、プロセスの終了まで有効である。
        let memory = unsafe { vr::HostMemory::new(pixels.as_ptr(), pixels.len(), 0, width * 4) };
        let memory = vr::Memory::Host(memory);
        vr::ExternalImage::new(width, 1, vr::PixelFormat::Bgrx, memory, release).unwrap()
    }

    /// 表示サーバーの画像は RGBA に並べ替えずランタイムへ渡し、ランタイムが解放したら書き込み元へ返す。
    #[test]
    fn external_frames_go_to_the_runtime_without_rgba() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut kernel, panel, control) = setup();
        let returned = Arc::new(AtomicBool::new(false));
        let flag = returned.clone();
        let pixels: &'static [u8] =
            Box::leak(vec![10, 20, 30, 0, 40, 50, 60, 0].into_boxed_slice());
        let image = shared_image(2, pixels, move || flag.store(true, Ordering::Release));
        kernel.subsystems.backend.import = Some(Default::default());
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::external(image))),
        });
        kernel.tick();
        let overlay = &kernel.subsystems.backend.overlays[0];
        assert_eq!(overlay.external_submissions, 1);
        assert_eq!(
            overlay.texture.as_ref().unwrap().rgba,
            [30, 20, 10, 255, 60, 50, 40, 255]
        );
        assert_eq!(kernel.panel(panel).resolution, (2, 1));
        assert!(
            !returned.load(Ordering::Acquire),
            "held while the GPU reads it"
        );
        kernel.subsystems.backend.held = None;
        assert!(returned.load(Ordering::Acquire));
    }

    /// ランタイムが画像を取り込めなければ、ミラーリングに RGBA での受け渡しを求め、画像は書き込み元へ返す。
    #[test]
    fn a_rejected_external_frame_asks_the_stream_for_rgba() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut kernel, _, control) = setup();
        let returned = Arc::new(AtomicBool::new(false));
        let flag = returned.clone();
        let pixels: &'static [u8] = &[0; 4];
        let image = shared_image(1, pixels, move || flag.store(true, Ordering::Release));
        kernel.subsystems.backend.import = Some(Default::default());
        kernel.subsystems.backend.reject_external = true;
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::external(image))),
        });
        assert!(!control.external_rejected());
        kernel.tick();
        assert!(control.external_rejected());
        assert!(returned.load(Ordering::Acquire));
        assert!(!control.stopped(), "配信は続ける");
    }

    #[test]
    fn pointer_becomes_desktop_input_and_keeps_capture_even_in_mouse_mode() {
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, true);
        assert!(kernel.tick().is_empty());
        assert_eq!(
            control.touches().last(),
            Some(&Touch {
                id: 1,
                phase: TouchPhase::Down,
                x: 0.5,
                y: 0.5
            })
        );
        hand(&mut kernel, 0.8, true);
        kernel.tick();
        assert_eq!(
            control.touches()[0],
            Touch {
                id: 1,
                phase: TouchPhase::Move,
                x: 1.0,
                y: 0.5
            }
        );
        hand(&mut kernel, 0.8, false);
        kernel.tick();
        assert!(control.touches().iter().any(|t| t.phase == TouchPhase::Up));
    }

    /// `100×100` ピクセルのメニュー（キャプチャー元の幅・高さを1とした `area` に出ている）。
    fn popup(id: u64, area: [f32; 4]) -> desktop::Popup {
        desktop::Popup {
            id,
            area,
            image: desktop::Icon {
                width: 100,
                height: 100,
                rgba: [200; 100 * 100 * 4].into(),
            },
        }
    }

    /// 空間の点 (`x`, `y`) を正面から押して離す。届いた押下を返す。
    fn press_at(
        kernel: &mut Kernel<MockBackend>,
        control: &mock::Controller,
        x: f32,
        y: f32,
    ) -> Touch {
        kernel.subsystems.backend.frame.controllers = vec![RawController {
            hand: Hand::Right,
            profile: "khr/simple_controller".into(),
            model: String::new(),
            aim: Pose::new(Vec3::new(x, y, 0.0), Quat::IDENTITY),
            inputs: vec![("select/click".into(), 1.0)],
        }];
        kernel.tick();
        let down = control
            .touches()
            .into_iter()
            .find(|t| t.phase == TouchPhase::Down)
            .expect("the press reaches the source");
        kernel.subsystems.backend.frame.controllers[0].inputs[0].1 = 0.0;
        kernel.tick();
        down
    }

    /// キャプチャー元の手前にメニューが出たら、ミラーリングパネルを親にして前面レイヤーを開き、メニュー画像をそのまま送る。
    /// 子パネルへの入力はキャプチャー元の座標（ウィンドウ外へはみ出した箇所も）で送る。
    /// メニューが消えたら、またはミラーリングが止まったら子パネルを閉じる。
    #[test]
    fn popups_become_child_panels_over_the_stream_and_take_input() {
        let (mut kernel, panel, control) = setup();
        // ミラーリングパネルのナビゲーションバー。下へはみ出すメニューはこれより上に描画する。
        let bar = kernel
            .add_panel("bar", Pose::IDENTITY, Vec2::new(1.0, 0.1), (100, 10))
            .unwrap();
        kernel
            .overlay
            .set_nav_bar(&mut kernel.subsystems.backend, bar, panel);
        // ミラーリングパネルは幅 1m・高さ 0.5m で、中心が `(0, 0)`。メニューは右下へはみ出す（キャプチャー元の幅・高さを1として
        // `x 0.75〜1.25, y 0.5〜1.5`。空間では `x 0.25〜0.75m, y 0〜-0.5m`）。
        let menu = popup(9, [0.75, 0.5, 0.5, 1.0]);
        control.set_popups(vec![menu.clone()]);
        kernel.tick();
        let child = kernel.overlay.len() - 1;
        let p = kernel.panel(child);
        assert_eq!(
            p.parent.map(|q| (q.panel, q.over)),
            Some((panel, Some(menu.area)))
        );
        assert_eq!(p.resolution, (100, 100));
        let texture = kernel
            .subsystems
            .backend
            .overlays
            .iter()
            .find(|o| o.key.starts_with("app.popup."))
            .and_then(|o| o.texture.as_ref())
            .map(|t| t.rgba.clone())
            .unwrap();
        assert_eq!(
            texture[..],
            menu.image.rgba[..],
            "the menu as captured, nothing added"
        );
        // メニューの右下寄り（ミラーリングパネルの外）を押すと、キャプチャー元の外の座標で届く。
        let down = press_at(&mut kernel, &control, 0.6, -0.4);
        assert!(
            (down.x - 1.1).abs() < 1e-4 && (down.y - 1.3).abs() < 1e-4,
            "{down:?}"
        );
        // メニューの左端寄り（ミラーリングパネルの上）を押すと、メニューの面がそのまま `area` に重なっている所に届く。
        let down = press_at(&mut kernel, &control, 0.27, -0.1);
        assert!(
            (down.x - 0.77).abs() < 1e-4 && (down.y - 0.7).abs() < 1e-4,
            "{down:?}"
        );
        control.set_popups(Vec::new());
        kernel.tick();
        assert!(kernel.panel(child).closed);
        // 手前のメニュー（一覧の先頭）ほど後に開き、上に重なる。
        let submenu = popup(10, [1.25, 0.6, 0.5, 1.0]);
        control.set_popups(vec![submenu.clone(), menu]);
        kernel.tick();
        let child = kernel.overlay.len() - 1;
        assert!(!kernel.panel(child).closed);
        assert_eq!(
            kernel.panel(child).parent.and_then(|q| q.over),
            Some(submenu.area)
        );
        // 描画順は下から、ミラーリングパネル・ナビゲーションバー・メニュー・サブメニュー。
        kernel.tick();
        let order = [panel, bar, child - 1, child].map(|id| kernel.panel(id).draw_order());
        assert!(order.is_sorted_by(|a, b| a < b), "{order:?}");
        control.publish(Update {
            status: Status::Closed,
            frame: None,
        });
        kernel.tick();
        assert!(kernel.panel(child).closed);
    }

    pub(super) fn phases(control: &mock::Controller) -> Vec<TouchPhase> {
        control.touches().iter().map(|t| t.phase).collect()
    }

    /// 親が隠れている間に開いたメニューは親に合わせて隠れ、親が戻ればメニューも戻る。
    /// メニュー自身への非表示要求としては残らない。
    #[test]
    fn popup_opened_under_a_hidden_parent_returns_with_the_parent() {
        let (mut kernel, panel, control) = setup();
        kernel.apply(panel, PanelCommand::Hide(true));
        control.set_popups(vec![popup(11, [0.75, 0.5, 0.5, 1.0])]);
        kernel.tick();
        let child = kernel.overlay.len() - 1;
        assert!(kernel.panel(panel).hidden);
        assert!(kernel.panel(child).hidden, "inherited from the parent");
        kernel.apply(panel, PanelCommand::Hide(false));
        kernel.tick();
        assert!(
            !kernel.panel(child).hidden,
            "showing the parent shows the popup again"
        );
        let down = press_at(&mut kernel, &control, 0.6, -0.4);
        assert!(
            (down.x - 1.1).abs() < 1e-4 && (down.y - 1.3).abs() < 1e-4,
            "{down:?}"
        );
    }

    #[test]
    fn mirror_receives_stick_scroll() {
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, false);
        let c = &mut kernel.subsystems.backend.frame.controllers[0];
        c.profile = "oculus/touch_controller".into();
        c.inputs = vec![("thumbstick/y".into(), 1.0)];
        kernel.tick();
        assert_eq!(control.scrolls(), [(0.5, 0.5, 0.0, 1.0)]);
    }

    #[test]
    fn held_modifiers_wrap_a_press_on_a_mirrored_stream() {
        use std::sync::mpsc;
        use subsystems::os::keyboard::{Host, Output, Settings, Watcher};
        struct Keys(mpsc::Sender<Vec<(u16, bool)>>);
        impl Host for Keys {
            fn settings(&mut self) -> Settings {
                Settings::default()
            }
            fn send(&mut self, output: Output) -> std::io::Result<()> {
                if let Output::Keys(keys) = output {
                    let _ = self.0.send(keys.iter().map(|k| (k.code, k.down)).collect());
                }
                Ok(())
            }
        }
        let (mut kernel, panel, control) = setup();
        let (sent, keys) = mpsc::channel();
        kernel.os_keyboard = Some(Watcher::with_host(Keys(sent)));
        // ほかのパネルに向けた修飾キーは付けない。
        kernel.set_click_modifiers(panel + 1, &[29, 42]);
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        hand(&mut kernel, 0.0, true);
        kernel.tick();
        assert_eq!(control.run_queued(), 0);
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        control.run_queued();
        kernel.set_click_modifiers(panel, &[29, 42]);
        let next = || {
            keys.recv_timeout(std::time::Duration::from_secs(2))
                .unwrap()
        };
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        hand(&mut kernel, 0.0, true);
        kernel.tick();
        assert_eq!(control.run_queued(), 1);
        assert_eq!(next(), [(29, true), (42, true)]);
        assert!(kernel.click_modifiers_used());
        // 修飾キーを変えたら、前のクリックはその修飾キーには数えない。
        kernel.set_click_modifiers(panel, &[29]);
        assert!(!kernel.click_modifiers_used());
        kernel.set_click_modifiers(panel, &[29, 42]);
        assert!(keys.try_recv().is_err(), "押している間は離さない");
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        assert_eq!(control.run_queued(), 1);
        assert_eq!(next(), [(42, false), (29, false)]);
    }

    #[test]
    fn a_modified_click_waits_for_the_mirrored_window_to_come_to_the_front() {
        use mock::Queued;
        use std::sync::atomic::AtomicU64;
        use subsystems::os::keyboard::{Host, Output, Settings, Watcher};
        struct Front(Arc<AtomicU64>);
        impl Host for Front {
            fn settings(&mut self) -> Settings {
                Settings {
                    foreground: self.0.load(Ordering::Relaxed),
                    ..Settings::default()
                }
            }
            fn send(&mut self, _: Output) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (mut kernel, panel, control) = window_setup();
        let front = Arc::new(AtomicU64::new(9));
        kernel.os_keyboard = Some(Watcher::with_host(Front(front.clone())));
        kernel.set_click_modifiers(panel, &[29]);
        let click = |kernel: &mut Kernel<MockBackend>| {
            hand(kernel, 0.0, false);
            kernel.tick();
            control.queued();
            hand(kernel, 0.0, true);
            kernel.tick();
            let pressed = control.queued();
            hand(kernel, 0.0, false);
            kernel.tick();
            control.queued();
            pressed
        };
        // ミラーリング中のウィンドウ（7）が前面にならなければ、修飾キーを押さず、そのクリックも送らない。
        let pressed = click(&mut kernel);
        assert!(pressed.contains(&Queued::Gate(false)), "{pressed:?}");
        assert!(!kernel.click_modifiers_used());
        front.store(7, Ordering::Relaxed);
        let pressed = click(&mut kernel);
        assert!(pressed.contains(&Queued::Gate(true)), "{pressed:?}");
        assert!(kernel.click_modifiers_used());
    }

    #[test]
    fn held_modifiers_are_released_right_after_the_contact_ends() {
        use mock::Queued;
        use subsystems::os::keyboard::{Host, Output, Settings, Watcher};
        struct Keys;
        impl Host for Keys {
            fn settings(&mut self) -> Settings {
                Settings::default()
            }
            fn send(&mut self, _: Output) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (mut kernel, panel, control) = setup();
        kernel.os_keyboard = Some(Watcher::with_host(Keys));
        kernel.set_click_modifiers(panel, &[29]);
        let trigger = |kernel: &mut Kernel<MockBackend>, on: bool, stick: f32| {
            hand(kernel, 0.0, false);
            let c = &mut kernel.subsystems.backend.frame.controllers[0];
            c.profile = "oculus/touch_controller".into();
            c.inputs = vec![
                ("trigger/value".into(), if on { 1.0 } else { 0.0 }),
                ("thumbstick/y".into(), stick),
            ];
        };
        trigger(&mut kernel, false, 0.0);
        kernel.tick();
        control.queued();
        trigger(&mut kernel, true, 0.0);
        kernel.tick();
        let pressed = control.queued();
        assert!(pressed.contains(&Queued::Gate(true)), "{pressed:?}");
        // 離した tick にスクロールも届いても、修飾キーは離す入力のすぐ後で離す（スクロールに付けない）。
        trigger(&mut kernel, false, 1.0);
        kernel.tick();
        let released = control.queued();
        let run = released.iter().position(|q| *q == Queued::Run);
        let up = released.iter().position(|q| {
            matches!(
                q,
                Queued::Touch(TouchPhase::Up) | Queued::Button(TouchPhase::Up)
            )
        });
        assert!(
            matches!((up, run), (Some(up), Some(run)) if run == up + 1),
            "{released:?}"
        );
        if let Some(scroll) = released.iter().position(|q| *q == Queued::Scroll) {
            assert!(scroll > run.unwrap(), "{released:?}");
        }
    }

    #[test]
    fn mirror_keeps_the_button_chosen_on_press() {
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, true);
        let c = &mut kernel.subsystems.backend.frame.controllers[0];
        c.profile = "oculus/touch_controller".into();
        c.inputs = vec![("trigger/value".into(), 1.0), ("b/touch".into(), 1.0)];
        kernel.tick();
        assert_eq!(control.buttons()[0].1, Button::Middle);
        kernel.subsystems.backend.frame.controllers[0]
            .inputs
            .clear();
        kernel.tick();
        assert_eq!(control.buttons()[0].1, Button::Middle);
    }

    #[test]
    fn desktop_hover_moves_without_pressing_when_supported() {
        if !desktop::capabilities().hover {
            return;
        }
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        assert_eq!(
            control.touches().as_slice(),
            &[Touch {
                id: 1,
                phase: TouchPhase::Move,
                x: 0.5,
                y: 0.5,
            }]
        );
        kernel.tick();
        assert!(
            control.touches().is_empty(),
            "stationary hover should not resend movement"
        );
    }

    /// ポインターが入ったときに1度だけ、ミラーリング中のウィンドウを前に出す。
    #[test]
    fn pointer_entering_focuses_the_source_once() {
        let (mut kernel, _, control) = setup();
        control.focuses();
        hand(&mut kernel, 0.0, false);
        kernel.tick();
        assert_eq!(control.focuses(), 1);
        hand(&mut kernel, 0.4, false);
        kernel.tick();
        assert_eq!(control.focuses(), 0);
    }

    #[test]
    fn lost_controller_cancels_contact_and_closing_stops_worker() {
        let (mut kernel, panel, control) = setup();
        hand(&mut kernel, 0.0, true);
        kernel.tick();
        control.touches();
        kernel.subsystems.backend.frame.controllers.clear();
        kernel.tick();
        assert_eq!(control.touches()[0].phase, TouchPhase::Cancel);
        kernel.apply(panel, PanelCommand::Close);
        kernel.tick();
        assert!(control.stopped());
    }

    /// OS のマウスは利き手（既定は右）だけが動かす。もう片方の手は一度押すと操作する手に替わり、その押下と離すは送らない
    /// （前の手の接点は取り消す）。
    #[test]
    fn off_hand_takes_over_with_one_unsent_press() {
        let (mut kernel, panel, control) = setup();
        hand(&mut kernel, 0.0, true);
        let mut left = kernel.subsystems.backend.frame.controllers[0].clone();
        left.hand = Hand::Left;
        left.inputs.clear();
        kernel.subsystems.backend.frame.controllers.push(left);
        kernel.tick();
        assert!(control.touches().iter().all(|t| t.id == 1));
        assert_eq!(kernel.take_desktop_presses(), [(panel, Hand::Right)]);
        kernel.subsystems.backend.frame.controllers[1].inputs = vec![("select/click".into(), 1.0)];
        kernel.tick();
        assert_eq!(kernel.take_desktop_presses(), [], "送らない押下");
        let pressed = |touches: Vec<Touch>| -> Vec<Touch> {
            touches
                .into_iter()
                .filter(|t| t.phase != TouchPhase::Move)
                .collect()
        };
        assert_eq!(
            pressed(control.touches()),
            [Touch {
                id: 1,
                phase: TouchPhase::Cancel,
                x: 0.5,
                y: 0.5
            }]
        );
        let set = |kernel: &mut Kernel<MockBackend>, i: usize, on: bool| {
            kernel.subsystems.backend.frame.controllers[i].inputs =
                vec![("select/click".into(), if on { 1.0 } else { 0.0 })];
            kernel.tick();
        };
        set(&mut kernel, 0, false);
        set(&mut kernel, 1, false);
        assert!(
            pressed(control.touches()).is_empty(),
            "右の離す・左の離すは送らない"
        );
        set(&mut kernel, 1, true);
        assert!(
            control
                .touches()
                .iter()
                .any(|t| t.id == 0 && t.phase == TouchPhase::Down)
        );
        assert_eq!(kernel.take_desktop_presses(), [(panel, Hand::Left)]);
        // OS のマウスカーソルも操作している手（左）に出す。
        let cursor = desktop::Cursor {
            image: desktop::Icon {
                width: 1,
                height: 1,
                rgba: [255; 4].into(),
            },
            hotspot: (0, 0),
        };
        control.set_cursor(Some(cursor));
        kernel.tick();
        assert_eq!(
            kernel.panel(panel).os_cursor.as_ref().map(|(h, _)| *h),
            Some(Hand::Left)
        );
    }

    /// OS のマウスカーソルは1つなので、別々のモニターを両手で操作しても、送るのは最後に押した手だけにする。
    #[test]
    fn both_hands_on_separate_screens_do_not_fight_over_the_cursor() {
        let (mut kernel, _, first) = setup();
        let second_panel = kernel
            .add_panel(
                "second",
                Pose::new(Vec3::new(3.0, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(second_panel, PanelCommand::Animated(false));
        let (stream, second) = mock::stream();
        kernel.set_desktop_stream(second_panel, stream).unwrap();
        second.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
        });
        // 右手で1枚目を押したまま、左手を2枚目に向ける。
        hand(&mut kernel, 0.0, true);
        let mut left = kernel.subsystems.backend.frame.controllers[0].clone();
        left.hand = Hand::Left;
        left.aim.position.x = 3.0;
        left.inputs = vec![("select/click".into(), 0.0)];
        kernel.subsystems.backend.frame.controllers.push(left);
        kernel.tick();
        assert!(first.touches().iter().any(|t| t.phase == TouchPhase::Down));
        assert!(second.touches().is_empty(), "右手で操作している");
        // 左手で2枚目を押すと操作する手が替わり、1枚目の接点を取り消す。
        kernel.subsystems.backend.frame.controllers[1].inputs = vec![("select/click".into(), 1.0)];
        kernel.tick();
        assert!(
            first
                .touches()
                .iter()
                .any(|t| t.phase == TouchPhase::Cancel)
        );
        for (x, on) in [(0.1, 0.0), (0.2, 1.0)] {
            let controllers = &mut kernel.subsystems.backend.frame.controllers;
            controllers[0].aim.position.x = x;
            controllers[1].aim.position.x = 3.0 + x;
            controllers[1].inputs = vec![("select/click".into(), on)];
            kernel.tick();
        }
        assert!(first.touches().is_empty(), "右手はもうカーソルを動かさない");
        let sent = second.touches();
        assert!(
            sent.iter()
                .any(|t| t.id == 0 && t.phase == TouchPhase::Down)
        );
    }

    /// グラブすると押していた接点を取り消す。
    #[test]
    fn grabbing_cancels_the_contact() {
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, true);
        kernel.tick();
        control.touches();
        // `simple_controller` のグラブ入力は無いため、ここだけ Index の共通アクション変換を通す。
        kernel.subsystems.backend.frame.controllers[0].profile = "valve/index_controller".into();
        kernel.subsystems.backend.frame.controllers[0].inputs =
            vec![("trigger/value".into(), 1.0), ("squeeze/value".into(), 1.0)];
        kernel.tick();
        assert!(
            control
                .touches()
                .iter()
                .any(|t| t.id == 1 && t.phase == TouchPhase::Cancel)
        );
    }

    /// ミラーリング中は OS のマウスカーソルをパネルに渡し、止めたら外す。
    #[test]
    fn os_cursor_follows_the_stream() {
        let (mut kernel, panel, control) = setup();
        let cursor = desktop::Cursor {
            image: desktop::Icon {
                width: 1,
                height: 1,
                rgba: [255; 4].into(),
            },
            hotspot: (0, 0),
        };
        control.set_cursor(Some(cursor.clone()));
        kernel.tick();
        assert_eq!(
            kernel
                .panel(panel)
                .os_cursor
                .as_ref()
                .map(|(h, c)| (*h, &**c)),
            Some((Hand::Right, &cursor))
        );
        kernel.apply(
            panel,
            PanelCommand::Stream(None, desktop::DEFAULT_FRAME_RATE),
        );
        assert_eq!(kernel.panel(panel).os_cursor, None);
    }

    #[test]
    fn meter_averages_each_second_and_keeps_latency_while_the_screen_is_still() {
        let t0 = Instant::now();
        let mut meter = Meter::new(t0);
        meter.add(
            Duration::from_millis(10),
            Duration::from_millis(2),
            Duration::from_millis(5),
        );
        meter.add(
            Duration::from_millis(30),
            Duration::from_millis(4),
            Duration::from_millis(7),
        );
        assert_eq!(
            meter.roll(t0 + Duration::from_millis(500), None, (4, 2)),
            None
        );
        let stats = meter
            .roll(t0 + Duration::from_secs(2), None, (4, 2))
            .unwrap();
        assert_eq!(stats.fps, 1.0);
        assert!((stats.latency_ms - 20.0).abs() < 1e-3);
        assert!((stats.upload_ms - 3.0).abs() < 1e-3);
        assert!((stats.capture_ms - 6.0).abs() < 1e-3);
        assert_eq!((stats.width, stats.height), (4, 2));
        let still = meter
            .roll(t0 + Duration::from_secs(3), Some(stats), (4, 2))
            .unwrap();
        assert_eq!(still.fps, 0.0);
        assert_eq!(still.latency_ms, stats.latency_ms);
    }

    /// `FocusSource` はミラーリング中のウィンドウを前面化するよう要求する。未開始のパネルでは何もしない。
    #[test]
    fn focus_source_asks_the_stream_to_raise_its_window() {
        let (mut kernel, panel, control) = setup();
        kernel.apply(panel, PanelCommand::FocusSource);
        assert_eq!(control.focuses(), 1);
        kernel.apply(
            panel,
            PanelCommand::Stream(None, desktop::DEFAULT_FRAME_RATE),
        );
        kernel.apply(panel, PanelCommand::FocusSource);
        assert_eq!(control.focuses(), 0);
    }

    #[test]
    fn hidden_panel_pauses_its_stream() {
        let (mut kernel, panel, control) = setup();
        assert!(!control.paused());
        kernel.apply(panel, PanelCommand::Hide(true));
        kernel.tick();
        assert!(control.paused());
        kernel.apply(panel, PanelCommand::Hide(false));
        kernel.tick();
        assert!(!control.paused());
    }

    #[test]
    fn minimize_source_asks_the_stream_and_releases_it_on_os_minimize() {
        let (mut kernel, panel, control) = setup();
        kernel.apply(panel, PanelCommand::MinimizeSource);
        assert_eq!(control.minimizes(), 1);
        control.publish(Update {
            status: Status::Minimized,
            frame: None,
        });
        kernel.tick();
        assert!(control.stopped());
        assert_eq!(kernel.status(panel).desktop, Some(Status::Minimized));
    }

    #[test]
    fn stopping_restores_original_aspect_and_failure_releases_stream() {
        let (mut kernel, panel, control) = setup();
        kernel.apply(
            panel,
            PanelCommand::Stream(None, desktop::DEFAULT_FRAME_RATE),
        );
        assert!(control.stopped());
        assert_eq!(kernel.panel(panel).resolution, (100, 50));
        assert_eq!(kernel.status(panel).desktop, None);
        let (stream, control) = mock::stream();
        kernel.set_desktop_stream(panel, stream).unwrap();
        control.publish(Update {
            status: Status::Failed(desktop::Error("source closed".into())),
            frame: None,
        });
        kernel.tick();
        assert!(control.stopped());
        assert!(matches!(
            kernel.status(panel).desktop,
            Some(Status::Failed(_))
        ));
    }
}
