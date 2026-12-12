mod forward;

pub(crate) use forward::CarryHold;
pub use forward::{DropTarget, Forwarding};

use super::*;
use desktop::{Button, Pixels, Status, Stream, Touch, TouchPhase};
use std::time::{Duration, Instant};
use subsystems::input::ClickButton;

pub(super) struct DesktopPanel {
    stream: Option<Stream>,
    /// 配信対象（[`Kernel::start_desktop`] で開始した場合のみ。FPS 変更時に再起動する）。
    source: Option<desktop::Source>,
    pub status: Status,
    contacts: [Option<Vec2>; 2],
    hovered: [Option<Vec2>; 2],
    /// OS のマウスを操作する手。両手で競合しないよう、もう片方の手の入力は送信しない。既定は利き手で、もう片方の手で
    /// 一度押下するとその手に切り替わる（その押下自体は送信しない）。
    active: Hand,
    original_resolution: (u32, u32),
    meter: Meter,
    pub stats: Option<DesktopStats>,
    /// 映している取得元のメニューと、それを映す子パネル（[`sync_popups`]）。配信を差し替えても引き継ぎ、次の tick で合わせる。
    popups: Vec<(desktop::Popup, PanelId)>,
    /// 最後に合わせたメニューの一覧（[`Stream::popups`] が変わったかを見る）。
    popups_seen: Arc<[desktop::Popup]>,
    /// ウィンドウを閉じるようアプリに頼んだ（[`PanelCommand::CloseSource`]）。アプリがダイアログ（保存の確認など）を
    /// 出したら下ろし、次の閉じる操作でまた頼む。頼んだまま閉じなければ、次の閉じる操作でパネルだけを閉じる。
    close_asked: bool,
    /// 最後に届いた画像の大きさ。角でパネルの大きさを変えたら（解像度がこれと違えば）、ウィンドウの大きさを変える。
    frame_size: Option<(u32, u32)>,
    /// ウィンドウに頼んだ大きさと、頼んだ時刻。その大きさの画像が届くまで（長くても [`RESIZE_WAIT`]）、前の大きさの
    /// 画像でパネルの大きさを戻さない。
    resizing: Option<((u32, u32), Instant)>,
    /// 画面が指定した、角で変えられる解像度の範囲（配信を始める前の値）。ウィンドウの大きさの範囲（アプリの申告）と
    /// 重ねた範囲をパネルに設定する。配信を差し替えても引き継ぐ。
    base_limits: Option<ResizeLimits>,
    /// 配信が止まった後も、最後の画像を出し続ける（[`Kernel::desktop_showing`]）。特定のウィンドウの配信が、閉じた・
    /// 最小化された・ウィンドウが無いで止まったとき。画面はパネルを隠すか閉じるか映し直すので、その間に画面の描画
    /// （「閉じました」などの表示）を一瞬見せない。始め直した配信の最初の画像が届くまで引き継ぐ。
    hold: bool,
    /// 押している手の、文字のドラッグ（[`forward`]）。
    forward: Option<forward::Forward>,
    /// 配信で運んだ中身を、ゲームへ送ったか（[`Kernel::take_game_drops`] が取り出すまで）。
    game_dropped: bool,
}

/// 手の添字（[`DesktopPanel::contacts`]）。
fn index(hand: Hand) -> usize {
    match hand {
        Hand::Left => 0,
        Hand::Right => 1,
    }
}

/// 画面が指定した範囲 `base` を、アプリが申告したウィンドウの大きさの範囲 `client`（0 は制限が無い）と重ねる。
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

/// ウィンドウに大きさを変えるよう頼んでから、その大きさの画像を待つ上限。
const RESIZE_WAIT: Duration = Duration::from_secs(1);

/// 配信パネル `parent` の子パネル `shown` を、取得元の手前に出ているメニュー `popups`（手前から順）に合わせる。
/// メニューは取得元とは別のウィンドウで映像に含まれないので、親の面の同じ所に重ねる子パネル（[`Parent::over`]）で見せる。
/// 消えたメニューの子パネルは閉じ、動いた・描き変わったメニューは置き直して送り直す。画像はメニューのウィンドウだけを
/// 取り込んだもの（透明な所は透ける）なので、加工せずに送る。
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

/// 配信の直近一秒の統計。表示用。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DesktopStats {
    /// VR へ渡した画像の数（毎秒）。
    pub fps: f32,
    /// OS が画面を取り込んでから VR へ渡し終えるまで（ms。平均）。
    pub latency_ms: f32,
    /// VR への画像の転送にかかった時間（ms。平均）。
    pub upload_ms: f32,
    /// ワーカーで GPU から読み出して並べ替えるのに掛かった時間（ms。平均）。
    pub capture_ms: f32,
    pub width: u32,
    pub height: u32,
}

/// 一秒ごとに区切って [`DesktopStats`] にする。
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

    /// 1 秒経過していれば区切る。画像が到着しなかった区間（画面が静止している）は、遅延と転送を前の値のまま保持する。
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
    /// テストでも本番と同じ受け渡しで、配信を既存のパネルへ接続する。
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

    /// `panel` の配信を `stream` に差し替える。配信を始める前の解像度と、映しているメニューは引き継ぐ。
    fn replace_desktop(&mut self, panel: PanelId, stream: Option<Stream>, status: Status) {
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
                active: self.config.kernel.dominant_hand.hand(),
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
                forward: None,
                game_dropped: false,
            },
        );
    }

    /// `panel` の配信しているウィンドウを閉じるようアプリに頼む。頼めなければ `false`（[`PanelCommand::CloseSource`]）。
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

    /// パネルに配信の画像を出している（配信中か、止まった後も最後の画像を出し続けている）。出している間、画面の描画は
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
            match Stream::start_with(
                source.clone(),
                frame_rate,
                self.subsystems.backend.import_formats(),
            )
            .and_then(|stream| self.set_desktop_stream(panel, stream))
            {
                Ok(()) => {
                    if let Some(p) = self.desktop_panels.get_mut(&panel) {
                        p.source = Some(source);
                    }
                    // 配信開始時にウィンドウを前面化する（そのまま操作できるようにする）。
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

    /// 配信中のミラーを `frame_rate` で再起動する（ウィンドウの前面化は行わない）。
    pub(super) fn restart_desktops(&mut self, frame_rate: u32) {
        let running: Vec<_> = self
            .desktop_panels
            .iter()
            .filter(|(_, p)| p.stream.is_some())
            .filter_map(|(&id, p)| Some((id, p.source.clone()?)))
            .collect();
        for (panel, source) in running {
            match Stream::start_with(
                source.clone(),
                frame_rate,
                self.subsystems.backend.import_formats(),
            )
            .and_then(|stream| self.set_desktop_stream(panel, stream))
            {
                Ok(()) => {
                    if let Some(p) = self.desktop_panels.get_mut(&panel) {
                        p.source = Some(source);
                    }
                }
                Err(error) => logger::warn!("desktop restart failed", panel = panel, error = error),
            }
        }
    }

    /// パネル `panel` が配信中のウィンドウ（画面や未配信時は `None`）。
    pub fn mirrored_window(&self, panel: PanelId) -> Option<u64> {
        self.desktop_panels.get(&panel)?.stream.as_ref()?.window()
    }

    /// パネル `panel` で配信中のウィンドウを前面化する。配信中でなければ何もしない。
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
        // 非表示の配信は取得を一時停止する。再表示すると停止中の最新の画像から再開する。
        // 表示周期より速くは取り込まない。離れた配信は、ほかのパネルの描き直し（[`Kernel::panel_frame_due`]）と
        // 同じく、LOD n で 2^n フレームに 1 回にする。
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
                // 開始待ちの時間を最初の一秒に混ぜない。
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
                // 大きさを頼んだ後に届いた前の大きさの画像では、パネルを戻さない（戻すと、変えた大きさから一度戻って見える）。
                let waiting = panel.resizing.is_some_and(|(asked, at)| {
                    asked != size && now.saturating_duration_since(at) < RESIZE_WAIT
                });
                if !waiting {
                    panel.resizing = None;
                    // 標準より狭いウィンドウは引き伸ばさず、画素の密度を保つ幅にする。角で変えた大きさは、解像度が
                    // 先に同じになっているので、二重には変えない。配信の最初の画像は、標準の幅からの変化とする。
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
                // 画素は 1 枚で数 MB あるので、取り込んだバッファをそのまま渡す。
                let frame = Arc::unwrap_or_clone(frame);
                match frame.pixels {
                    // 表示サーバーの画像は、ランタイムの GPU が直接取り込む（Linux）。取り込めなければ、
                    // 配信に RGBA での受け渡しを求める。
                    Pixels::External(image) => {
                        let sent =
                            self.overlay
                                .submit_external(&mut self.subsystems.backend, id, image);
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
                // 配信が止まる前に、押したままの接点を取り消す（消す前に送る。送らずに消すと、取得元に接点が残る）。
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
                panel.forward = None;
                panel.contacts = [None; 2];
                panel.hovered = [None; 2];
                self.overlay.set_panel_capture(id, false);
            }
        }
        self.poll_forward();
        // 配信が止まったら（失敗も含む）メニューも消す。
        for (&id, panel) in &mut self.desktop_panels {
            let popups = panel
                .stream
                .as_ref()
                .filter(|_| panel.status == Status::Streaming)
                .map(Stream::popups);
            let vr = &mut self.subsystems.backend;
            match popups {
                Some(popups) if !Arc::ptr_eq(&popups, &panel.popups_seen) => {
                    // 閉じるよう頼んだ後にダイアログ（保存の確認など）が出たら、次の閉じる操作でまた頼む。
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
        // OS のカーソルは映像に含めず、指している手のカーソルを差し替えて描画する。文字をドラッグしている間は
        // 差し替えない。
        for (&id, panel) in &self.desktop_panels {
            let cursor = panel
                .stream
                .as_ref()
                .filter(|_| panel.status == Status::Streaming)
                .filter(|_| {
                    !panel
                        .forward
                        .as_ref()
                        .is_some_and(forward::Forward::carrying)
                })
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

    pub(super) fn route_desktop(&mut self, events: &mut Vec<UiEvent>) {
        // 親の閉鎖や外側クリックによって、この tick 内で閉じられた配信も止める。
        self.desktop_panels
            .retain(|id, _| !self.overlay.panel(*id).closed);
        events.retain(|event| !self.route_forward(event));
        // メニューの子パネルへの入力は、配信パネルの画素に移して配信パネルへの入力にする（はみ出したメニューは面の外）。
        // 配信パネルへの入力は面の中に留める（押したまま外へ出たら端を指す）。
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
            let Some(stream) = &panel.stream else {
                return true;
            };
            if panel.status != Status::Streaming {
                return true;
            }
            let id = index(event.hand);
            let resolution = self.overlay.panel(event.panel).resolution;
            if event.hand != panel.active {
                // 操作していない手は送らない。押したらその手に替え、その押下（と離す）は送らない。
                if matches!(
                    event.event,
                    PointerEvent::Down { .. } | PointerEvent::DownButton { .. }
                ) {
                    let old = index(panel.active);
                    panel.active = event.hand;
                    panel.forward = None;
                    panel.hovered[old] = None;
                    if let Some(pos) = panel.contacts[old].take()
                        && let Err(error) = stream.touch(Touch {
                            id: old as u32,
                            phase: TouchPhase::Cancel,
                            x: pos.x / resolution.0 as f32,
                            y: pos.y / resolution.1 as f32,
                        })
                    {
                        logger::warn!("desktop input failed", panel = event.panel, error = error);
                    }
                }
                return false;
            }
            // どちらの手も乗っていなかったパネルにポインタが入ったら、そのウィンドウを前に出す（配信元を操作できるように）。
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
            if let Err(error) = result {
                logger::warn!("desktop input failed", panel = event.panel, error = error);
                panel.status = Status::Failed(error);
                panel.stream = None;
                panel.contacts = [None; 2];
                panel.hovered = [None; 2];
                self.overlay.set_panel_capture(event.panel, false);
            }
            false
        });
        self.show_forward();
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

    /// ウィンドウ（識別子 7）を配信しているパネル。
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

    fn frame(control: &mock::Controller, width: u32, height: u32) {
        control.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(
                Frame::new(width, height, vec![128; (width * height * 4) as usize]).unwrap(),
            )),
        });
    }

    /// 閉じるボタンは、ウィンドウを閉じるようアプリに頼む（パネルは、ウィンドウが閉じたら画面が閉じる）。アプリが
    /// ダイアログを出したら、次の閉じる操作でまた頼む。頼んでも閉じなければ、次の閉じる操作でパネルだけを閉じる。
    /// 頼めない OS と、画面の配信は、パネルだけを閉じる。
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

    /// 標準の幅より狭いウィンドウのパネルは、画素の密度を保つ幅にする。標準の幅以上のウィンドウは、幅を変えない。
    #[test]
    fn narrow_windows_get_narrow_panels() {
        let (mut kernel, ..) = setup();
        // 配信をまだ始めていないパネル（幅が標準の幅に当たる）。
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

    /// 角でパネルの大きさ（解像度）を変えると、ウィンドウをその大きさにする。前の大きさの画像が届いても、頼んだ大きさの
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

    /// 特定のウィンドウの配信が閉じた・最小化されたで止まっても、最後の画像を出し続ける（画面の描画を送らない）。
    /// 始め直した配信は、最初の画像が届くまで出し続ける。ほかの理由で止まった配信と、特定のウィンドウを指さない配信は
    /// 出し続けない（画面が理由と再試行のボタンを描く）。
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
            // 次の周回は、始め直した配信で確かめる。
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
        // 範囲を指定してから配信を始め直したことにする（画面は範囲を指定してから配信を始める）。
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

    fn hand(kernel: &mut Kernel<MockBackend>, x: f32, select: bool) {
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

    /// 配信の間引きは見かけの大きさで決まる。取り込み元の解像度が高くても、近くで見る間は間引かない。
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

    /// 幅 `width`・高さ 1 の、共有メモリ上の BGRX の画像。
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

    /// 表示サーバーの画像は RGBA に並べ替えずランタイムへ渡し、ランタイムが手放したら書き込み元へ返す。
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

    /// ランタイムが画像を取り込めなければ、配信に RGBA での受け渡しを求め、画像は書き込み元へ返す。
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

    /// 100×100 画素のメニュー（取得元の幅・高さを 1 とした `area` に出ている）。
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

    /// 取得元の手前にメニューが出たら、配信パネルを親にして面の同じ所に重ねる子パネルを開き、メニューの絵をそのまま送る。子パネルへの
    /// 入力は取得元の座標（ウィンドウの外へはみ出した所も）で送る。
    /// メニューが消えたら、また配信が止まったら子パネルを閉じる。
    #[test]
    fn popups_become_child_panels_over_the_stream_and_take_input() {
        let (mut kernel, panel, control) = setup();
        // 配信パネルのナビバー。下へはみ出すメニューはこれより上に描く。
        let bar = kernel
            .add_panel("bar", Pose::IDENTITY, Vec2::new(1.0, 0.1), (100, 10))
            .unwrap();
        kernel
            .overlay
            .set_nav_bar(&mut kernel.subsystems.backend, bar, panel);
        // 配信パネルは幅 1m・高さ 0.5m で、中心が (0, 0)。メニューは右下へはみ出す（取得元の幅・高さを 1 として
        // x 0.75〜1.25, y 0.5〜1.5。空間では x 0.25〜0.75m, y 0〜-0.5m）。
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
        // メニューの右下寄り（配信パネルの外）を押すと、取得元の外の座標で届く。
        let down = press_at(&mut kernel, &control, 0.6, -0.4);
        assert!(
            (down.x - 1.1).abs() < 1e-4 && (down.y - 1.3).abs() < 1e-4,
            "{down:?}"
        );
        // メニューの左端寄り（配信パネルの上）を押すと、メニューの面がそのまま `area` に重なっている所に届く。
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
        // 描画順は下から、配信パネル・ナビバー・メニュー・サブメニュー。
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

    /// 右手のトリガーを押したまま (`x`, 0) を指す。
    fn drag_to(kernel: &mut Kernel<MockBackend>, x: f32, held: bool) {
        hand(kernel, x, held);
        kernel.tick();
    }

    fn phases(control: &mock::Controller) -> Vec<TouchPhase> {
        control.touches().iter().map(|t| t.phase).collect()
    }

    fn text(text: &str) -> desktop::Selection {
        desktop::Selection {
            text: Some(text.into()),
            ..Default::default()
        }
    }

    fn target(kernel: &Kernel<MockBackend>) -> Option<DropTarget> {
        kernel.forwarding(Hand::Right).map(|f| f.target)
    }

    /// 選択した文字を何も無い所で離すと、取得元の操作を取り消してゲームへ入力する。取得元の面へ戻って離すと、
    /// 操作がそのまま続く。
    #[test]
    fn selected_text_released_off_the_panel_is_typed_into_the_game() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        for (release_at, sent) in [(0.9, true), (0.2, false)] {
            drag_to(&mut kernel, 0.0, false);
            drag_to(&mut kernel, 0.0, true);
            control.touches();
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(phases(&control), [], "moves wait for the selection");
            assert_eq!(control.answer_selection(&text("hello")), 1);
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(phases(&control), [], "the drag stays where it was");
            assert_eq!(target(&kernel), Some(DropTarget::Game));
            drag_to(&mut kernel, release_at, true);
            let expected = if sent {
                DropTarget::Game
            } else {
                DropTarget::Cancel
            };
            assert_eq!(target(&kernel), Some(expected));
            control.touches();
            drag_to(&mut kernel, release_at, false);
            assert_eq!(target(&kernel), None);
            // ゲームへ送ったことは、一度だけ取り出せる（UI が、拡張が無いときの案内を出す）。
            assert_eq!(kernel.take_game_drops().len(), usize::from(sent));
            assert!(kernel.take_game_drops().is_empty());
            if sent {
                // 押した点へ戻してから取り消す。
                assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
                assert_eq!(control.typed(), [(42, "hello".to_owned())]);
            } else {
                assert_eq!(phases(&control), [TouchPhase::Up]);
                assert_eq!(control.typed(), []);
            }
            drag_to(&mut kernel, 0.9, false);
        }
    }

    /// 送り先のゲームを特定できないとき（GNOME で拡張が動いていない）は、ゲームへ送るものとして表示し、離すと、
    /// 入力せずに取得元の操作だけを取り消して、離したことを知らせる。特定できるときと違い、特定を待たない。
    #[test]
    fn a_release_without_a_findable_game_is_reported_not_typed() {
        for blocked in [false, true] {
            let (mut kernel, _, control) = setup();
            kernel.set_game_blocked(blocked);
            drag_to(&mut kernel, 0.0, false);
            drag_to(&mut kernel, 0.0, true);
            control.touches();
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(control.answer_selection(&text("hello")), 1);
            drag_to(&mut kernel, 0.9, true);
            let expected = if blocked {
                DropTarget::Game
            } else {
                DropTarget::Window
            };
            assert_eq!(target(&kernel), Some(expected));
            control.touches();
            drag_to(&mut kernel, 0.9, false);
            assert_eq!(kernel.take_game_drops().len(), usize::from(blocked));
            assert_eq!(control.typed(), []);
            if blocked {
                assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
            }
        }
    }

    /// 送り先を特定できるかの最初の確認が終わる前に離しても、操作を捨てずに保持し、確認の結果で案内するか決める。
    #[test]
    fn a_release_before_the_first_check_is_held_for_the_result() {
        for blocked in [false, true] {
            let (mut kernel, _, control) = setup();
            kernel.set_game_checking(true);
            drag_to(&mut kernel, 0.0, false);
            drag_to(&mut kernel, 0.0, true);
            control.touches();
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(control.answer_selection(&text("hello")), 1);
            drag_to(&mut kernel, 0.9, true);
            drag_to(&mut kernel, 0.9, false);
            assert!(kernel.take_game_drops().is_empty());
            assert!(!phases(&control).contains(&TouchPhase::Up));
            kernel.set_game_checking(false);
            kernel.set_game_blocked(blocked);
            kernel.poll_forward();
            assert_eq!(kernel.take_game_drops().len(), usize::from(blocked));
            assert_eq!(control.typed(), []);
        }
    }

    /// 読み終える前に離しても、選択があれば入力する。
    #[test]
    fn releasing_before_the_selection_arrives_still_types() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        drag_to(&mut kernel, 0.9, true);
        drag_to(&mut kernel, 0.9, false);
        drag_to(&mut kernel, 0.9, false);
        control.touches();
        control.answer_selection(&text("hello"));
        kernel.tick();
        assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
        assert_eq!(control.typed(), [(42, "hello".to_owned())]);
    }

    #[test]
    fn minimizing_and_answering_a_released_selection_in_the_same_tick_cancels() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        drag_to(&mut kernel, 0.9, true);
        drag_to(&mut kernel, 0.9, false);
        control.touches();

        assert_eq!(control.answer_selection(&text("hello")), 1);
        control.publish(Update {
            status: Status::Minimized,
            frame: None,
        });
        kernel.tick();

        assert_eq!(phases(&control), [TouchPhase::Cancel]);
        assert!(control.typed().is_empty());
    }

    #[test]
    fn a_late_empty_selection_releases_the_source_contact_once() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        control.touches();

        drag_to(&mut kernel, 0.9, true);
        drag_to(&mut kernel, 0.9, false);
        assert!(control.touches().is_empty());
        assert_eq!(control.answer_selection(&desktop::Selection::default()), 1);
        kernel.poll_forward();
        let touches = control.touches();
        assert_eq!(touches.len(), 1);
        let up = touches[0];
        assert_eq!((up.id, up.phase, up.x), (1, TouchPhase::Up, 1.0));
        assert!((up.y - 0.5).abs() < 1e-4);

        kernel.poll_forward();
        assert!(control.touches().is_empty());
        assert!(control.typed().is_empty());
        assert_eq!(target(&kernel), None);
    }

    #[test]
    fn a_game_that_closes_during_the_drag_is_not_sent_text() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        assert_eq!(control.answer_selection(&text("hello")), 1);
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(target(&kernel), Some(DropTarget::Game));
        control.touches();

        kernel.subsystems.backend.scene_app = None;
        drag_to(&mut kernel, 0.9, false);
        let returned = control.touches();
        assert_eq!(returned.len(), 1);
        let up = returned[0];
        assert_eq!((up.id, up.phase, up.x), (1, TouchPhase::Up, 1.0));
        assert!((up.y - 0.5).abs() < 1e-4);
        assert!(control.typed().is_empty());
        assert_eq!(target(&kernel), None);
    }

    /// 送るものが無ければ、面の外へのドラッグはこれまでどおり取得元へ送る。ゲームが無ければ、選択部分の複製だけを出す。
    #[test]
    fn dragging_off_with_nothing_to_send_keeps_the_drag() {
        let (mut kernel, _, control) = setup();
        for (selection, shown) in [
            (text("hello"), Some(DropTarget::Window)),
            (desktop::Selection::default(), None),
        ] {
            drag_to(&mut kernel, 0.0, false);
            drag_to(&mut kernel, 0.0, true);
            control.touches();
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(control.answer_selection(&selection), 1);
            drag_to(&mut kernel, 0.9, true);
            assert_eq!(phases(&control).first(), Some(&TouchPhase::Move));
            assert_eq!(target(&kernel), shown);
            drag_to(&mut kernel, 0.9, false);
            assert!(phases(&control).contains(&TouchPhase::Up));
            assert_eq!(control.typed(), []);
            drag_to(&mut kernel, 0.9, false);
        }
    }

    /// 別の配信の面へ運んで離すと、取得元の接点をその取得元の座標で動かして離す。ゲームへは送らない。
    #[test]
    fn dragging_onto_another_mirror_drops_there() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        let other = kernel
            .add_panel(
                "other",
                Pose::new(Vec3::new(1.5, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(other, PanelCommand::Animated(false));
        let (stream, onto) = mock::window_stream(9);
        kernel.set_desktop_stream(other, stream).unwrap();
        onto.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
        });
        kernel.tick();
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        drag_to(&mut kernel, 1.5, true);
        control.answer_selection(&text("hello"));
        drag_to(&mut kernel, 1.5, true);
        assert_eq!(target(&kernel), Some(DropTarget::Window));
        drag_to(&mut kernel, 1.5, false);
        drag_to(&mut kernel, 1.5, false);
        let drags = control.drags();
        let over: Vec<_> = drags
            .iter()
            .filter(|(_, onto)| *onto == Some(9))
            .map(|(t, _)| t.phase)
            .collect();
        assert_eq!(over.first(), Some(&TouchPhase::Move));
        assert_eq!(over.last(), Some(&TouchPhase::Up));
        // 取得元の座標へは、離した後の操作を送らない。
        assert!(
            drags
                .iter()
                .all(|(t, onto)| onto.is_some() || t.phase == TouchPhase::Move)
        );
        let at = drags.iter().rfind(|(_, onto)| *onto == Some(9)).unwrap().0;
        assert!(
            (at.x - 0.5).abs() < 0.01 && (at.y - 0.5).abs() < 0.01,
            "{at:?}"
        );
        assert_eq!(control.typed(), []);
        assert_eq!(target(&kernel), None);
    }

    #[test]
    fn a_drop_between_popups_stays_with_their_desktop_streams() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        control.set_popups(vec![popup(1, [-0.4, 0.25, 0.2, 0.5])]);
        let other = kernel
            .add_panel(
                "other",
                Pose::new(Vec3::new(1.5, 0.0, -1.0), Quat::IDENTITY),
                Vec2::new(1.0, 0.5),
                (100, 50),
            )
            .unwrap();
        kernel.apply(other, PanelCommand::Animated(false));
        let (stream, onto) = mock::window_stream(9);
        kernel.set_desktop_stream(other, stream).unwrap();
        onto.publish(Update {
            status: Status::Streaming,
            frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
        });
        onto.set_popups(vec![popup(2, [1.1, 0.25, 0.3, 0.5])]);
        kernel.tick();
        drag_to(&mut kernel, -0.8, true);
        control.answer_selection(&desktop::Selection {
            item: true,
            ..Default::default()
        });
        drag_to(&mut kernel, 2.25, true);
        drag_to(&mut kernel, 2.25, false);
        let (at, _) = control
            .drags()
            .into_iter()
            .find(|(t, target)| t.phase == TouchPhase::Up && *target == Some(9))
            .expect("the drop reached the target popup");
        assert!(
            (at.x - 1.25).abs() < 0.01 && (at.y - 0.5).abs() < 0.01,
            "{at:?}"
        );
        assert!(control.drops().is_empty());
    }

    /// 押した時点では何も出さず、面を出たら、アプリのドラッグの絵（Linux の nyaw の中のコンポジタ）を運ぶ。
    #[test]
    fn the_app_drag_image_is_carried_once_off_the_panel() {
        let (mut kernel, _, control) = setup();
        drag_to(&mut kernel, 0.0, true);
        control.answer_selection(&desktop::Selection::default());
        control.set_drag_image(Some(popup(1, [0.0; 4]).image));
        drag_to(&mut kernel, 0.1, true);
        assert_eq!(target(&kernel), None);
        drag_to(&mut kernel, 0.9, true);
        let carried = kernel.forwarding(Hand::Right).unwrap();
        assert_eq!(carried.target, DropTarget::Window);
        assert_eq!(carried.image.unwrap().width, 100);
        drag_to(&mut kernel, 0.9, false);
        assert_eq!(target(&kernel), None);
    }

    /// 項目（ファイルなど）を何も無い所で離すと、ドラッグしたままゲームのウィンドウへ落とす。文字は入力しない。
    #[test]
    fn an_item_released_off_the_panel_is_dropped_into_the_game() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        control.answer_selection(&desktop::Selection {
            item: true,
            image: Some(popup(1, [0.0; 4]).image),
            ..Default::default()
        });
        drag_to(&mut kernel, 0.1, true);
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(target(&kernel), Some(DropTarget::Game));
        drag_to(&mut kernel, 0.9, false);
        assert_eq!(control.drops(), [(1, 42)]);
        assert_eq!(control.typed(), []);
        assert_eq!(target(&kernel), None);
    }

    /// 運んでいる中身がファイルと分かったら（Linux）、残っていた選択の文字は入力せず、ファイルをドロップする。
    #[test]
    fn a_file_drag_wins_over_a_leftover_selection() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        control.answer_selection(&text("leftover"));
        drag_to(&mut kernel, 0.1, true);
        control.set_dragging_item(true);
        control.set_drag_image(Some(popup(1, [0.0; 4]).image));
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(kernel.forwarding(Hand::Right).unwrap().text, None);
        drag_to(&mut kernel, 0.9, false);
        assert_eq!(control.drops(), [(1, 42)]);
        assert_eq!(control.typed(), []);
    }

    /// 最後の Move のあとに項目と分かった中身も、離すときに拾ってゲームへ落とす。
    #[test]
    fn releasing_after_the_contents_turn_into_a_file_still_drops_it() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        control.answer_selection(&text("leftover"));
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(target(&kernel), Some(DropTarget::Game));
        control.touches();
        // Move はもう来ない。離す直前に、ファイルのドラッグだと分かる。
        control.set_dragging_item(true);
        control.set_drag_image(Some(popup(1, [0.0; 4]).image));
        drag_to(&mut kernel, 0.9, false);
        assert_eq!(control.drops(), [(1, 42)]);
        assert_eq!(control.typed(), []);
    }

    /// 面の外で運んでいる間に配信が止まったら、取得元へ残した接点を取り消す。
    #[test]
    fn stopping_the_stream_cancels_the_held_contact() {
        let (mut kernel, _, control) = setup();
        kernel.subsystems.backend.scene_app = Some(42);
        drag_to(&mut kernel, 0.0, true);
        control.answer_selection(&text("hello"));
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(target(&kernel), Some(DropTarget::Game));
        control.touches();
        control.publish(Update {
            status: Status::Minimized,
            frame: None,
        });
        kernel.tick();
        assert_eq!(phases(&control), [TouchPhase::Cancel]);
        assert_eq!(target(&kernel), None);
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

    /// ポインタが入ったときに一度だけ、配信しているウィンドウを前に出す。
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
        kernel.subsystems.backend.frame.controllers[1].inputs = vec![("select/click".into(), 1.0)];
        kernel.tick();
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
        // OS のカーソルも操作している手（左）に出す。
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

    /// 掴むと押していた接点を取り消す。
    #[test]
    fn grabbing_cancels_the_contact() {
        let (mut kernel, _, control) = setup();
        hand(&mut kernel, 0.0, true);
        kernel.tick();
        control.touches();
        // simple_controller の掴み入力は無いため、ここだけ Index の共通アクション変換を通す。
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

    /// 配信中は OS のカーソルをパネルに渡し、止めたら外す。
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

    /// `FocusSource` は配信しているウィンドウを前に出すよう配信に頼む。配信していないパネルでは何もしない。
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
