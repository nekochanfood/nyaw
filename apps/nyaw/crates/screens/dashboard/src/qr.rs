//! QR コードリーダー（nyaw の機能。バーに常にボタンを置く）。押すとダッシュボードを隠して読み取りを始め、頭にゆるく
//! 付いてくる1枚のパネルに1行のガイドを出し、両手のグリップで枠を出せるようにする。枠を放すと、キャプチャーした画像から
//! QR コードを別スレッドで読み取り、同じパネルをガイド → スピナー（読んでいる間）→ 結果と変える（内容はフェードで
//! 入れ替え、大きさも伸び縮みさせる）。結果は X か、ダッシュボードを開いて閉じると消える。
//! 枠の中をキャプチャーできないランタイム（`PanelControl::capture_available` が `false`）では、ボタンを出さない。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use design::animation::{Motion, Transition};
use design::components::{self, Variant};
use design::cue::Cue;
use design::{Theme, drive, font_size, icons, spacing};
use gpui::{
    AnyElement, App, Context, FontWeight, IntoElement, RenderImage, SharedString, WeakEntity,
    Window, canvas, div, img, prelude::*, px,
};
use kernel::audio::Sound;
use kernel::vr::{Hand, MirrorImage, Pose, Vec2, Vec3};
use kernel::{Capture, LazyFollow, PanelCommand, PanelId};
use ui::{PanelControl, PanelSpec, commands};

use crate::compose::end_compose;
use crate::{Dashboard, compact, hide};

mod rounded;

/// 頭から保つ距離（m）と、パネルの高さ（頭の高さから下へ。m）。
const DISTANCE: f32 = 0.9;
const HEIGHT: f32 = -0.4;
/// 1段のパネルの大きさ（px。影の余白を含む）と密度（px/m）。複数件のときだけ文字用の段を追加する。
const PANEL_PX: (u32, u32) = (
    720,
    (components::NAV_BAR_HEIGHT + 2.0 * components::PANEL_MARGIN) as u32,
);
const MULTI_HEIGHT: u32 = PANEL_PX.1 + (components::NAV_BAR_HEIGHT + spacing::SM) as u32;
const PX_PER_M: f32 = 1200.0;
/// 段ごとの面の幅（px）: スピナー（正方形）、結果（パネルいっぱい）。ガイドは文言の幅に合わせる。
const READING_W: f32 = components::NAV_BAR_HEIGHT;
const RESULT_W: f32 = PANEL_PX.0 as f32 - 2.0 * components::PANEL_MARGIN;
/// スピナーの大きさ（px）。
const SPINNER_PX: f32 = 32.0;
/// デバッグ用に切り抜いた画像を見せるパネルの、画像の一辺の上限（px）と、結果の面との隙間（m）。
const DEBUG_IMAGE_PX: f32 = 480.0;
const DEBUG_GAP: f32 = 0.01;
/// 枠の伸び縮みで刻み音を鳴らす間隔（対角線の長さ。m）と、音の高さを決める対角線の長さの範囲（m）。
const STRETCH_STEP: f32 = 0.06;
const STRETCH_MIN: f32 = 0.07;
const STRETCH_MAX: f32 = 0.8;
/// 枠を確定したときのシャッター音。グリップを放す音より5 dB 大きくした。
const SHUTTER_SOUND: &[u8] = include_bytes!("../assets/qr/shutter.wav");
/// 読めたときと読めなかったときの音（ダッシュボードの開閉音を使ったメロディー。`assets/qr/melody.py` で作る）。
const SUCCESS_SOUND: &[u8] = include_bytes!("../assets/qr/success.wav");
const FAILURE_SOUND: &[u8] = include_bytes!("../assets/qr/failure.wav");

/// 読み取りの状態（[`Dashboard`] が持つ）。ガイド、読んでいる間、結果は、同じパネル（[`QrPanel`]）を変えて見せる。
#[derive(Default)]
pub(crate) struct Reader {
    /// 読み取り中: ガイドのパネルと、始めてからダッシュボードが隠れたのを見たか（隠す前の自分の状態で取り消さない
    /// ため）。
    scan: Option<Scan>,
    /// キャプチャーした画像を読んでいる間のパネル（ガイドからスピナーへ変えたもの）。
    reading: Option<PanelId>,
    /// 結果を出しているパネルと、出してからダッシュボードが開いたのを見たか（開いて閉じたら消す）。
    result: Option<(PanelId, bool)>,
    /// 開く前に読み取りをやめたパネル（開いたらすぐ閉じる）。
    closing: Vec<PanelId>,
    /// 読み取りを始めた回数。別スレッドで読んだ結果が、現在の読み取りのものかを確認する。
    round: u64,
    /// キャプチャーした画像を別スレッドで読んでいる間。その間にダッシュボードを開いたら、回を進めて結果を出さない。
    decoding: bool,
    /// 現在の回のパネルの内容。
    view: Option<(PanelId, WeakEntity<QrPanel>)>,
}

struct Scan {
    guide: Option<PanelId>,
    hidden_seen: bool,
    /// 出している枠の伸び縮みの段（音を鳴らした段。枠を出していなければ `None`）。
    stretch: Option<i32>,
}

impl Dashboard {
    /// バーのボタン: 読み取りを始める。ダッシュボードを隠し、前の回のパネルを消し、ガイドを出す。
    pub(crate) fn start_qr(&mut self, cx: &mut Context<Self>) {
        self.close_qr_result(cx);
        self.qr.decoding = false;
        self.close_reading(cx);
        hide(self.panel, cx);
        // コンパクトでは、バーを隠す代わりにコンポーズモードを終える（両手で枠を作れるように）。
        if compact(cx) {
            end_compose(cx);
        }
        self.qr.round += 1;
        cx.default_global::<PanelControl>().captures.clear();
        self.qr.scan = Some(Scan {
            guide: None,
            hidden_seen: false,
            stretch: None,
        });
        let (this, round) = (cx.weak_entity(), self.qr.round);
        let spec = qr_spec(move |panel, _, cx| {
            let view = cx.weak_entity();
            let _ = this.update(cx, |d, cx| {
                match &mut d.qr.scan {
                    // ガイドを開けてから、枠を出せるようにする（開けなければ、両手の操作を取らない）。続けて押して
                    // 次の読み取りを始めていれば、前の回のガイドは閉じる。
                    Some(scan) if d.qr.round == round && scan.guide.is_none() => {
                        scan.guide = Some(panel);
                        d.qr.view = Some((panel, view));
                        cx.default_global::<ui::FrameGesture>().on = true;
                    }
                    // 開く前にやめていれば、すぐ閉じる。
                    _ => d.qr.closing.push(panel),
                }
            });
            QrPanel::new(panel, this)
        });
        cx.default_global::<PanelControl>().spawns.push(spec);
    }

    /// フレームループが状態を書き戻すたびに呼ぶ: 読み取りの取り消し、キャプチャーの結果、結果のパネルのクリーンアップ。
    pub(crate) fn follow_qr(&mut self, cx: &mut Context<Self>) {
        for panel in std::mem::take(&mut self.qr.closing) {
            commands(panel, [PanelCommand::Close], cx);
        }
        // コンパクトでは、コンポーズモードを開いたのをダッシュボードを開いたのと同じに扱う。
        let hidden = self.closed_now(cx);
        // 読んでいる間にダッシュボードを開いたら、やめたものとして、その回の結果を出さない（閉じ直しても出さない）。
        if self.qr.decoding && !hidden {
            self.qr.decoding = false;
            self.qr.round += 1;
            self.close_reading(cx);
        }
        if let Some(scan) = &mut self.qr.scan {
            scan.hidden_seen |= hidden;
            // 読み取り中にダッシュボードを開いたら、やめる。
            if scan.hidden_seen && !hidden {
                self.stop_qr(cx);
            }
        }
        self.sound_frame(cx);
        let ctl = cx.global::<PanelControl>();
        if let Some(scan) = &self.qr.scan
            && (ctl.capture_pending || !ctl.captures.is_empty())
            && self.qr.reading.is_none()
            && let Some(guide) = scan.guide
        {
            self.qr.reading = Some(guide);
            let center = cx.default_global::<ui::FrameGesture>().center;
            let center = center.unwrap_or_default();
            commands(
                guide,
                [
                    PanelCommand::LazyFollow(Some(qr_follow())),
                    PanelCommand::PlayAtPoint {
                        sound: Sound::Wav(SHUTTER_SOUND),
                        position: center,
                        pitch: 1.0,
                        volume: 1.0,
                    },
                ],
                cx,
            );
            vibrate_both(guide, Cue::Click, 1.0, cx);
            self.change_view(guide, Stage::Reading, cx);
        }
        if self.qr.scan.is_some() && !cx.global::<PanelControl>().captures.is_empty() {
            let captures = std::mem::take(&mut cx.global_mut::<PanelControl>().captures);
            if let Some(capture) = captures.into_iter().next_back() {
                self.end_scan(cx);
                // デバッグビルドでは、切り抜いた画像を結果から見られるよう残す。GPUI の画像にする（ピクセルを並べ替える）のも、
                // 読み取りと同じ別スレッドで済ませる（大きな画像をフレームループで変換しない）。
                let read = cx.background_executor().spawn(async move {
                    let image = match &capture {
                        Capture::Image(image) if cfg!(debug_assertions) => Cropped::prepare(image),
                        _ => None,
                    };
                    (outcome(capture), image)
                });
                let round = self.qr.round;
                self.qr.decoding = true;
                cx.spawn(async move |this, cx| {
                    let (outcome, image) = read.await;
                    // 読んでいる間に次の読み取りを始めていれば、前の結果は出さない。写し取りはダッシュボードの状態を
                    // 書き戻す前に届くことがあるので、読み終えたときにダッシュボードを開いていれば（同じフレームに
                    // 開いて枠を放したなど）、やめたものとして出さない。
                    let _ = this.update(cx, |d, cx| {
                        if d.qr.round != round {
                            return;
                        }
                        d.qr.decoding = false;
                        if d.closed_now(cx) {
                            d.show_qr_result(outcome, image, cx);
                        } else {
                            d.close_reading(cx);
                        }
                    });
                })
                .detach();
            }
        }
        if let Some((panel, opened)) = &mut self.qr.result {
            let gone =
                (cx.global::<PanelControl>().panels.get(panel)).is_some_and(|p| p.status.closed);
            *opened |= !hidden;
            if gone {
                self.qr.result = None;
            } else if *opened && hidden {
                self.close_qr_result(cx);
            }
        }
    }

    /// 枠の伸縮と撮影の音は両手の間から鳴らす: 出したらパネルを掴む音、伸び縮みでスライダーの刻み音（大きいほど高い）、写し取らずに
    /// 消えたらパネルを放す音（写し取るときはシャッター音を鳴らす）。段が変わったときだけ鳴らす（鳴らすと
    /// `PanelControl` が変わり、この監視がまた呼ばれる）。枠は両手で持つので、音に合わせて両手を振動させる。
    fn sound_frame(&mut self, cx: &mut App) {
        let ctl = cx.global::<PanelControl>();
        let captured = ctl.capture_pending || !ctl.captures.is_empty();
        let frame = cx.default_global::<ui::FrameGesture>();
        let size = frame.area.map(|a| a.size);
        let center = frame.center.unwrap_or_default();
        let Some(scan) = &mut self.qr.scan else {
            return;
        };
        let Some(guide) = scan.guide else {
            return;
        };
        let step = size.map(|s| (s.length() / STRETCH_STEP) as i32);
        let sound = match (scan.stretch, step) {
            (None, Some(_)) => {
                let hold = PanelCommand::Play(Sound::Wav(ui::HOLD_SOUND), false);
                Some((hold, Cue::Grab, 1.0))
            }
            (Some(before), Some(now)) if before != now => {
                let t = size.map_or(0.0, |s| {
                    (s.length() - STRETCH_MIN) / (STRETCH_MAX - STRETCH_MIN)
                });
                // スライダーと同じく、真ん中が等速で、両端で半オクターブずつ。
                let pitch = (t.clamp(0.0, 1.0) - 0.5).exp2();
                let tick = PanelCommand::PlayAtPoint {
                    sound: Sound::Wav(ui::TICK_SOUND),
                    position: center,
                    pitch,
                    volume: ui::TICK_VOLUME,
                };
                Some((tick, Cue::Tick(0), pitch))
            }
            (Some(_), None) if !captured => {
                let release = PanelCommand::Play(Sound::Wav(ui::RELEASE_SOUND), false);
                Some((release, Cue::Release, 1.0))
            }
            _ => None,
        };
        scan.stretch = step;
        if let Some((sound, cue, pitch)) = sound {
            commands(guide, [sound], cx);
            vibrate_both(guide, cue, pitch, cx);
        }
    }

    /// 読み取りを終える: 枠を出させず、残った写し取りを捨てる。ガイドのパネルを返す（閉じるかどうかは呼び出し側）。
    fn end_scan(&mut self, cx: &mut App) -> Option<PanelId> {
        // やめた後に届いた写し取り（ダッシュボードを開いたのと同じフレームに放した枠など）は読まずに捨てる。
        cx.default_global::<ui::FrameGesture>().on = false;
        cx.default_global::<PanelControl>().captures.clear();
        self.qr.scan.take().and_then(|scan| scan.guide)
    }

    /// 読み取りをやめる（枠を出さず、ガイドを閉じ、残った写し取りを捨てる）。
    fn stop_qr(&mut self, cx: &mut App) {
        self.qr.reading = None;
        if let Some(guide) = self.end_scan(cx) {
            self.close_panel(guide, cx);
        }
    }

    fn close_reading(&mut self, cx: &mut App) {
        if let Some(panel) = self.qr.reading.take() {
            self.close_panel(panel, cx);
        }
    }

    fn close_qr_result(&mut self, cx: &mut App) {
        if let Some((panel, _)) = self.qr.result.take() {
            self.close_panel(panel, cx);
        }
    }

    fn close_panel(&mut self, panel: PanelId, cx: &mut App) {
        commands(panel, [PanelCommand::Close], cx);
        if self.qr.view.as_ref().is_some_and(|(p, _)| *p == panel) {
            self.qr.view = None;
        }
    }

    /// パネル `panel` の内容を `stage` へ変える（フェードと大きさの変化でつなぐ）。
    fn change_view(&mut self, panel: PanelId, stage: Stage, cx: &mut App) {
        let Some((_, view)) = self.qr.view.as_ref().filter(|(p, _)| *p == panel) else {
            return;
        };
        let _ = view.update(cx, |v, cx| v.change(stage, cx));
    }

    /// 読んでいるパネルを結果へ変え、読めたかどうかのメロディーを鳴らす。`image` は切り抜いた画像（デバッグビルドだけ。
    /// デバッグボタンで見せる）。
    fn show_qr_result(
        &mut self,
        outcome: Result<Vec<String>, Failure>,
        image: Option<Cropped>,
        cx: &mut App,
    ) {
        let Some(panel) = self.qr.reading.take() else {
            return;
        };
        let melody = if outcome.is_ok() {
            SUCCESS_SOUND
        } else {
            FAILURE_SOUND
        };
        commands(panel, [PanelCommand::Play(Sound::Wav(melody), false)], cx);
        self.qr.result = Some((panel, false));
        let shown = Shown {
            outcome,
            selected: 0,
            copied: false,
            image,
            debug: None,
            opening: None,
        };
        if shown.multiple() {
            commands(panel, [PanelCommand::Resize(PANEL_PX.0, MULTI_HEIGHT)], cx);
        }
        self.change_view(panel, Stage::Result(shown), cx);
    }
}

/// 枠を持つ両手を、音 `cue` に合わせて振動させる。`pitch` は音の再生速度。
fn vibrate_both(panel: PanelId, cue: Cue, pitch: f32, cx: &mut App) {
    let both = [Hand::Left, Hand::Right].map(|hand| ui::vibrate(cue, pitch, hand, cx));
    commands(panel, both.into_iter().flatten(), cx);
}

/// 撮影ガイドだけ HUD にし、枠の確定後は通常の追従に戻す。
fn qr_follow() -> LazyFollow {
    LazyFollow::new(DISTANCE).at_height(HEIGHT).facing_head()
}

/// 撮影ガイドを出す位置（頭から見た最初の姿勢と、頭にゆるく付いてくる HUD の追従）。フォーカスモードの表示も同じ所に出す。
pub fn hud_spot() -> (Pose, LazyFollow) {
    let at = Pose::new(
        Vec3::new(0.0, HEIGHT, -DISTANCE),
        kernel::vr::Quat::IDENTITY,
    );
    (at, qr_follow().hud())
}

/// 頭にゆるく付いてくる、下寄りのパネル（ガイド、スピナー、結果を順に出す）。
fn qr_spec<V: Render>(
    build: impl FnOnce(PanelId, &mut Window, &mut Context<V>) -> V + 'static,
) -> PanelSpec {
    let (at, follow) = hud_spot();
    PanelSpec::root(at, build)
        .in_view(at)
        .sized(
            Vec2::new(PANEL_PX.0 as f32, PANEL_PX.1 as f32) / PX_PER_M,
            PANEL_PX,
        )
        .without_nav_bar()
        .without_resize()
        .lazy_follow(follow)
}

/// 読めなかった理由（ユーザーに見せるメッセージを選ぶ）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// 枠の中に QR コードが無かった。
    NotFound,
    /// QR コードはあったが読めなかった、または写し取れなかった（理由はログに出す）。
    Unreadable,
}

/// 写し取りの結果から、読んだ文字か、読めなかった理由。
fn outcome(capture: Capture) -> Result<Vec<String>, Failure> {
    match capture {
        Capture::Image(image) => decode(&image),
        Capture::Unavailable => {
            logger::warn!("the runtime cannot capture the frame");
            Err(Failure::Unreadable)
        }
        Capture::Failed(e) => {
            logger::warn!("cannot capture the frame", error = e);
            Err(Failure::Unreadable)
        }
    }
}

/// 画像 `image` の中の QR コードを読む。読めたものを左から順にすべて返す。
fn decode(image: &MirrorImage) -> Result<Vec<String>, Failure> {
    let (w, h) = (image.width as usize, image.height as usize);
    let gray: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8)
        .collect();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| gray[y * w + x]);
    let mut results = Vec::new();
    let mut last = String::new();
    for grid in prepared.detect_grids() {
        match grid.decode() {
            Ok((_, text)) => {
                let center = grid
                    .bounds
                    .iter()
                    .map(|p| Vec2::new(p.x as f32, p.y as f32))
                    .sum::<Vec2>()
                    * 0.25;
                results.push((center, text));
            }
            Err(e) => last = e.to_string(),
        }
    }
    // 通常の QR と角丸の QR が混在するため、通常の検出で拾えなかった位置も調べる。
    rounded::recover(&gray, w, h, &mut results);
    if !results.is_empty() {
        results.sort_by(|(a, _), (b, _)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        return Ok(results.into_iter().map(|(_, text)| text).collect());
    }
    if last.is_empty() {
        return Err(Failure::NotFound);
    }
    logger::warn!("cannot read the QR code", error = last);
    Err(Failure::Unreadable)
}

/// ブラウザーで開ける URL か（`http` と `https` だけ。開く前には確認のダイアログを出す）。
fn is_url(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && ["http", "https"]
                .iter()
                .any(|s| scheme.eq_ignore_ascii_case(s))
    })
}

/// パネルに出すもの。
enum Stage {
    /// 読み取り中のガイド（1行）。
    Guide,
    /// キャプチャーした画像を読んでいる間（スピナーだけ）。
    Reading,
    /// 結果。
    Result(Shown),
}

/// 結果: 閉じる、読んだ文字（読めなければ理由）、コピー、デバッグ（デバッグビルドだけ）、開く（URL のときだけ）。
struct Shown {
    outcome: Result<Vec<String>, Failure>,
    selected: usize,
    copied: bool,
    /// 切り抜いた画像（デバッグビルドでキャプチャーできたときだけ）と、それを見せているパネル。
    image: Option<Cropped>,
    debug: Option<PanelId>,
    /// 切り抜いた画像のパネルを開くよう要求したフラグ。要求（[`PanelSpec`]）が開かれるのを待つ間は、要求も同じ `Rc` を持つので
    /// 数が2以上になる。開けずに破棄されれば1に戻る（次に押せば再要求する）。
    opening: Option<Rc<()>>,
}

impl Shown {
    fn multiple(&self) -> bool {
        self.outcome.as_ref().is_ok_and(|texts| texts.len() > 1)
    }

    fn current(&self) -> Result<&String, &Failure> {
        self.outcome.as_ref().map(|texts| &texts[self.selected])
    }

    fn step(&mut self, next: bool) {
        if let Ok(texts) = &self.outcome {
            let n = texts.len();
            self.selected = (self.selected + if next { 1 } else { n - 1 }) % n;
            self.copied = false;
        }
    }
}

/// QR コードリーダーのパネル。面（カード）をパネルの中央に置き、段が変わると、前の内容をフェードアウトしてから
/// 新しい内容をフェードインし、その間に面の幅を新しい段の幅へ伸び縮みさせる。
struct QrPanel {
    dashboard: WeakEntity<Dashboard>,
    panel: PanelId,
    stage: Stage,
    /// 変わる前の段（ガイドかスピナー。フェードアウトする内容）。
    previous: Option<Stage>,
    /// 変わる前の面の幅（px）と、変わり具合（0から1）。
    from_width: f32,
    change: Transition,
    /// 直前に描いたガイドの面の幅（px）。
    guide_width: Rc<Cell<f32>>,
}

impl QrPanel {
    fn new(panel: PanelId, dashboard: WeakEntity<Dashboard>) -> Self {
        Self {
            dashboard,
            panel,
            stage: Stage::Guide,
            previous: None,
            from_width: RESULT_W,
            change: Transition::rest(1.0),
            guide_width: Rc::new(Cell::new(RESULT_W)),
        }
    }

    /// 今の面の幅（px）と、変わっている途中か。
    fn width(&self) -> (f32, f32, bool) {
        let (t, moving) = self.change.at(drive::now());
        let to = match self.stage {
            Stage::Guide => self.guide_width.get(),
            Stage::Reading => READING_W,
            Stage::Result(_) => RESULT_W,
        };
        let width = self.from_width + (to - self.from_width) * t;
        (width, t, moving)
    }

    fn change(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.from_width = self.width().0;
        let previous = std::mem::replace(&mut self.stage, stage);
        // 結果からほかの段へは戻らない。前の内容として描くのはガイドとスピナーだけ。
        self.previous = (!matches!(previous, Stage::Result(_))).then_some(previous);
        self.change = Transition::rest(0.0);
        self.change
            .go(1.0, Motion::Move, drive::now(), drive::animated(cx));
        ui::notify(self.panel, cx);
    }

    /// デバッグボタン: 切り抜いた画像を、結果の面の上に付けたパネルで見せる。見せていれば閉じる。結果を閉じると一緒に
    /// 閉じる（[`PanelSpec::attached_to`]）。
    fn toggle_debug(&mut self, cx: &mut Context<Self>) {
        let Stage::Result(shown) = &mut self.stage else {
            return;
        };
        if let Some(debug) = shown.debug.take() {
            commands(debug, [PanelCommand::Close], cx);
            ui::notify(self.panel, cx);
            return;
        }
        // 開くのを待っている間は再要求しない（同じ tick に両手で押しても、パネルは1枚だけ開く）。
        if shown
            .opening
            .as_ref()
            .is_some_and(|t| Rc::strong_count(t) > 1)
        {
            return;
        }
        let Some(image) = &shown.image else {
            return;
        };
        let opening = Rc::new(());
        let spec = debug_spec(
            self.panel,
            image,
            shown.multiple(),
            cx.weak_entity(),
            opening.clone(),
        );
        shown.opening = Some(opening);
        cx.default_global::<PanelControl>().spawns.push(spec);
    }

    /// 段 `stage` の内容。
    fn content(&self, stage: &Stage, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let base = div().absolute().inset_0().flex().items_center();
        match stage {
            Stage::Guide => Self::guide(cx).absolute().inset_0().into_any_element(),
            Stage::Reading => base
                .justify_center()
                .debug_selector(|| "qr-reading".into())
                .child(components::spinner(&theme, SPINNER_PX))
                .into_any_element(),
            Stage::Result(shown) => self.result(shown, cx).into_any_element(),
        }
    }

    /// ガイドの内容。余白と間隔は、フォーカスモードの表示と同じ寸法（[`components::HUD_MARK`]）で決める。
    fn guide(cx: &App) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .px(px(spacing::SM))
            .child(
                div()
                    .debug_selector(|| "qr-guide-mark".into())
                    .flex_none()
                    .size(px(components::HUD_MARK))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(design::icon(&icons::QR_CODE).size(px(components::HUD_ICON))),
            )
            .child(
                div()
                    .debug_selector(|| "qr-guide".into())
                    .min_w_0()
                    .truncate()
                    .mr(px(components::HUD_GAP))
                    .text_size(px(font_size::MD))
                    .child(i18n::t(cx, "qr.guide")),
            )
    }

    fn retry(&self, cx: &mut App) {
        let _ = self.dashboard.update(cx, |dashboard, cx| {
            if dashboard
                .qr
                .result
                .is_some_and(|(panel, _)| panel == self.panel)
            {
                dashboard.start_qr(cx);
            }
        });
    }

    fn result_text(shown: &Shown, theme: &Theme, cx: &App) -> gpui::Div {
        let (label, color): (SharedString, _) = match shown.current() {
            Ok(text) => (text.clone().into(), theme.neutral_text),
            Err(Failure::NotFound) => (i18n::t(cx, "qr.not_found"), theme.neutral_text_low),
            Err(Failure::Unreadable) => (i18n::t(cx, "qr.unreadable"), theme.neutral_text_low),
        };
        div()
            .debug_selector(|| "qr-text".into())
            .px(px(spacing::SM))
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .text_color(gpui::rgba(color))
            .child(label)
    }

    fn result(&self, shown: &Shown, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let close = components::icon_button(
            &theme,
            "qr-close",
            &icons::X,
            i18n::t(cx, "qr.close"),
            Variant::Default,
        )
        .on_click(move |_, _, cx| commands(panel, [PanelCommand::Close], cx));
        let group = || {
            let buttons = div().flex().items_center().gap(px(spacing::SM));
            if shown.multiple() {
                buttons.flex_1()
            } else {
                buttons.flex_none()
            }
        };
        let left = group().child(close).child(
            components::icon_button(
                &theme,
                "qr-retry",
                &icons::ARROW_CLOCKWISE,
                i18n::t(cx, "qr.retry"),
                Variant::Default,
            )
            .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
        );
        let mut row = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .gap(px(spacing::SM))
            .px(px(spacing::SM))
            .child(left);
        if let Ok(texts) = &shown.outcome
            && texts.len() > 1
        {
            // ページ送りは中央に固定し、URL の有無でボタンの位置を動かさない。
            let mut pager = div()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(spacing::SM));
            for (next, id, icon, tip) in [
                (false, "qr-previous", &icons::CARET_LEFT, "qr.previous"),
                (true, "qr-next", &icons::CARET_RIGHT, "qr.next"),
            ] {
                if next {
                    pager = pager.child(div().flex_none().child(format!(
                        "{} / {}",
                        shown.selected + 1,
                        texts.len()
                    )));
                }
                pager = pager.child(
                    components::icon_button(&theme, id, icon, i18n::t(cx, tip), Variant::Default)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Stage::Result(shown) = &mut this.stage {
                                shown.step(next);
                                ui::notify(this.panel, cx);
                            }
                        })),
                );
            }
            row = row.child(pager);
        } else {
            row = row.child(Self::result_text(shown, &theme, cx));
        }
        let mut actions = group().justify_end();
        if let Ok(text) = shown.current() {
            let selected = shown.selected;
            let copy_text = text.clone();
            let (glyph, tip) = if shown.copied {
                (&icons::CHECK, i18n::t(cx, "qr.copied"))
            } else {
                (&icons::COPY, i18n::t(cx, "qr.copy"))
            };
            actions = actions.child(
                components::icon_button(&theme, "qr-copy", glyph, tip, Variant::Default).on_click(
                    // 貼り付け（ゲームなどへの文字の転送）が終わるのを待つことがあるので、別のスレッドで写す。
                    cx.listener(move |_, _, _, cx| {
                        // 要求した順は押した時点で決める（最後に押したコピーの内容を残す）。
                        let copy = kernel::desktop::copy_text(copy_text.clone());
                        let copy = cx.background_executor().spawn(async move { copy() });
                        cx.spawn(async move |this, cx| match copy.await {
                            Ok(()) => {
                                let _ = this.update(cx, |this, cx| {
                                    if let Stage::Result(shown) = &mut this.stage
                                        && shown.selected == selected
                                    {
                                        shown.copied = true;
                                    }
                                    ui::notify(this.panel, cx);
                                });
                            }
                            Err(e) => logger::warn!("cannot copy the QR code", error = e),
                        })
                        .detach();
                    }),
                ),
            );
        }
        // デバッグ用: 切り抜いた画像を見る（デバッグビルドでキャプチャーできたときだけ。読めなかったときも出す）。
        if shown.image.is_some() {
            let variant = if shown.debug.is_some() {
                Variant::Primary
            } else {
                Variant::Default
            };
            actions = actions.child(
                components::icon_button(
                    &theme,
                    "qr-debug",
                    &icons::BUG,
                    i18n::t(cx, "qr.debug"),
                    variant,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_debug(cx))),
            );
        }
        if let Ok(text) = shown.current()
            && is_url(text)
        {
            let url = text.clone();
            actions = actions.child(
                components::icon_button(
                    &theme,
                    "qr-open",
                    &icons::ARROW_SQUARE_OUT,
                    i18n::t(cx, "qr.open"),
                    Variant::Primary,
                )
                .on_click(move |_, window, cx| design::link::open(url.clone(), window, cx)),
            );
        }
        row.child(actions)
    }
}

impl Render for QrPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (width, t, moving) = self.width();
        if moving {
            drive::keep_drawing(window, cx);
        }
        // 前の内容は前半で消し、新しい内容は後半で出す（重ねて見せない）。前の内容がなければ、新しい内容をそのまま出す。
        let (fade_out, fade_in) = match self.previous {
            // 読み出し前の最初の描画からスピナーを見せる。
            _ if matches!(self.stage, Stage::Reading) => (0.0, 1.0),
            Some(_) => (
                (1.0 - t * 2.0).clamp(0.0, 1.0),
                (t * 2.0 - 1.0).clamp(0.0, 1.0),
            ),
            None => (0.0, 1.0),
        };
        let capsule = || {
            components::card_panel_fit(&theme)
                .rounded(px(design::radius::FULL))
                .relative()
                .flex_none()
                .h(px(components::NAV_BAR_HEIGHT))
                .overflow_hidden()
        };
        // ガイドは最初の段なので、伸び縮みの途中では描かない。文言の幅に任せ、次の段へ変わり始める幅として測っておく。
        if matches!(self.stage, Stage::Guide) {
            let measured = self.guide_width.clone();
            return div()
                .size_full()
                .px(px(components::PANEL_MARGIN))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    capsule()
                        .debug_selector(|| "qr-guide-card".into())
                        .max_w_full()
                        .child(Self::guide(cx).h_full())
                        .child(
                            canvas(
                                move |bounds, _, _| measured.set(f32::from(bounds.size.width)),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                );
        }
        let capsule = || capsule().w(px(width));
        let mut card = capsule();
        if let Some(previous) = self.previous.as_ref().filter(|_| fade_out > 0.0) {
            card = card.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(fade_out)
                    .child(self.content(previous, cx)),
            );
        }
        if fade_in > 0.0 {
            card = card.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(fade_in)
                    .child(self.content(&self.stage, cx)),
            );
        }
        let mut stack = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(spacing::SM));
        if let Stage::Result(shown) = &self.stage
            && shown.multiple()
        {
            stack = stack.child(
                capsule()
                    .flex()
                    .items_center()
                    .px(px(spacing::MD))
                    .opacity(fade_in)
                    .child(Self::result_text(shown, &theme, cx)),
            );
        }
        stack.child(card)
    }
}

/// デバッグ用の、切り抜いた画像（GPUI の画像にしたものと、そのピクセル数）。
struct Cropped {
    image: Arc<RenderImage>,
    size: (u32, u32),
}

impl Cropped {
    /// キャプチャーした画像を GPUI の画像にする（ピクセルを並べ替えるので、フレームループの外で呼ぶ）。
    fn prepare(image: &MirrorImage) -> Option<Self> {
        let rendered = ui::render_image(image.width, image.height, image.rgba.clone())?;
        Some(Self {
            image: rendered,
            size: (image.width, image.height),
        })
    }
}

/// 切り抜いた画像 `cropped` を見せるパネル。結果のパネル `result` の上に付ける。開いたら `owner` に保持させる。
/// `opening` は要求したフラグで、この要求が開かれるか破棄されるまで持つ（[`Shown::opening`]）。
fn debug_spec(
    result: PanelId,
    cropped: &Cropped,
    multiple: bool,
    owner: WeakEntity<QrPanel>,
    opening: Rc<()>,
) -> PanelSpec {
    // 画像は縦横比を保って一辺 `DEBUG_IMAGE_PX` に収める（小さい画像は等倍のまま）。
    let (width, height) = cropped.size;
    let scale = (DEBUG_IMAGE_PX / width.max(height).max(1) as f32).min(1.0);
    let shown = (
        (width as f32 * scale).round().max(1.0),
        (height as f32 * scale).round().max(1.0),
    );
    let pad = spacing::SM + components::PANEL_MARGIN;
    let res = ((shown.0 + pad * 2.0) as u32, (shown.1 + pad * 2.0) as u32);
    let size = Vec2::new(res.0 as f32, res.1 as f32) / PX_PER_M;
    // 結果の面の上端から、隙間を空けて上に置く（影の余白は重ねてよいが、面どうしは離す）。
    let margin = components::PANEL_MARGIN / PX_PER_M;
    let height = if multiple { MULTI_HEIGHT } else { PANEL_PX.1 };
    let y = height as f32 / PX_PER_M / 2.0 + size.y / 2.0 - margin * 2.0 + DEBUG_GAP;
    let image = cropped.image.clone();
    PanelSpec::spawn(result, move |panel, _, cx: &mut Context<CroppedImage>| {
        drop(opening);
        let _ = owner.update(cx, |r, cx| {
            if let Stage::Result(s) = &mut r.stage {
                s.debug = Some(panel);
                s.opening = None;
            }
            ui::notify(r.panel, cx);
        });
        CroppedImage { image, shown }
    })
    .sized(size, res)
    .offset(Pose::new(
        Vec3::new(0.0, y, 0.0),
        kernel::vr::Quat::IDENTITY,
    ))
    .attached_to(result)
    .without_nav_bar()
    .without_resize()
}

/// デバッグ用: QR コードを読むのに使った、切り抜いた画像（枠の外を白く塗り、縮めた後のもの）。
struct CroppedImage {
    image: Arc<RenderImage>,
    /// 見せる大きさ（px）。
    shown: (f32, f32),
}

impl Render for CroppedImage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        // `card_panel` は影の余白の内側を埋める（`size_full` で上書きしない）。
        components::card_panel(&theme)
            .flex()
            .items_center()
            .justify_center()
            .debug_selector(|| "qr-cropped".into())
            .child(
                img(self.image.clone())
                    .w(px(self.shown.0))
                    .h(px(self.shown.1)),
            )
    }
}

#[cfg(test)]
mod tests;
