//! QR コードリーダー（nyaw の機能。バーに常にボタンを置く）。押すとダッシュボードを隠して読み取りを始め、頭にゆるく
//! 付いてくる 1 行のガイドを出し、両手のグリップで枠を出せるようにする。枠を放すと、写し取った絵から QR コードを
//! 別のスレッドで読み、下に結果のパネルを出す。結果のパネルは X か、ダッシュボードを開いて閉じると消える。
//! 枠の中を写し取れないランタイム（`PanelControl::capture_available` が偽）では、ボタンを出さない。

use design::components::{self, Variant};
use design::{Theme, font_size, icons, spacing};
use gpui::{App, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px};
use kernel::vr::{MirrorImage, Pose, Vec2, Vec3};
use kernel::{Capture, LazyFollow, PanelCommand, PanelId};
use ui::{PanelControl, PanelSpec, commands};

use crate::{Dashboard, hide};

/// 頭から保つ距離（m）と、ガイドと結果のパネルの高さ（頭の高さから下へ。m）。
const DISTANCE: f32 = 0.9;
const HEIGHT: f32 = -0.3;
/// ガイドと結果のパネルの大きさ（px）と密度（px/m）。
const GUIDE_PX: (u32, u32) = (640, 88);
const RESULT_PX: (u32, u32) = (720, 104);
const PX_PER_M: f32 = 1200.0;

/// 読み取りの状態（[`Dashboard`] が持つ）。
#[derive(Default)]
pub(crate) struct Reader {
    /// 読み取り中: ガイドのパネルと、始めてからダッシュボードが隠れたのを見たか（隠す前の自分の状態で取り消さない
    /// ため）。
    scan: Option<Scan>,
    /// 結果のパネルと、出してからダッシュボードが開いたのを見たか（開いて閉じたら消す）。
    result: Option<(PanelId, bool)>,
    /// 開く前に読み取りをやめたガイド（開いたらすぐ閉じる）。
    closing: Vec<PanelId>,
    /// 読み取りを始めた回数。別のスレッドで読んだ結果が、今の読み取りのものかを確かめる。
    round: u64,
    /// 写し取った絵を別のスレッドで読んでいる間。その間にダッシュボードを開いたら、回を進めて結果を出さない。
    decoding: bool,
}

struct Scan {
    guide: Option<PanelId>,
    hidden_seen: bool,
}

impl Dashboard {
    /// バーのボタン: 読み取りを始める。ダッシュボードを隠し、前の結果を消し、ガイドを出す。
    pub(crate) fn start_qr(&mut self, cx: &mut Context<Self>) {
        self.close_qr_result(cx);
        hide(self.panel, cx);
        self.qr.round += 1;
        cx.default_global::<PanelControl>().captures.clear();
        self.qr.scan = Some(Scan {
            guide: None,
            hidden_seen: false,
        });
        let (this, round) = (cx.weak_entity(), self.qr.round);
        let spec = follow_spec(GUIDE_PX, move |panel, _, cx| {
            let _ = this.update(cx, |d, cx| {
                match &mut d.qr.scan {
                    // ガイドを開けてから、枠を出せるようにする（開けなければ、両手の操作を取らない）。続けて押して
                    // 次の読み取りを始めていれば、前の回のガイドは閉じる。
                    Some(scan) if d.qr.round == round && scan.guide.is_none() => {
                        scan.guide = Some(panel);
                        cx.default_global::<PanelControl>().frame_gesture = true;
                    }
                    // 開く前にやめていれば、すぐ閉じる。
                    _ => d.qr.closing.push(panel),
                }
            });
            Guide
        });
        cx.default_global::<PanelControl>().spawns.push(spec);
    }

    /// フレームループが状態を書き戻すたびに呼ぶ: 読み取りの取り消し、写し取りの結果、結果のパネルの片付け。
    pub(crate) fn follow_qr(&mut self, cx: &mut Context<Self>) {
        for panel in std::mem::take(&mut self.qr.closing) {
            commands(panel, [PanelCommand::Close], cx);
        }
        let hidden = self.hidden(cx);
        // 読んでいる間にダッシュボードを開いたら、やめたものとして、その回の結果を出さない（閉じ直しても出さない）。
        if self.qr.decoding && !hidden {
            self.qr.decoding = false;
            self.qr.round += 1;
        }
        if let Some(scan) = &mut self.qr.scan {
            scan.hidden_seen |= hidden;
            // 読み取り中にダッシュボードを開いたら、やめる。
            if scan.hidden_seen && !hidden {
                self.stop_qr(cx);
            }
        }
        // `PanelControl` を書き換えると、この監視がまた呼ばれる。積まれているときだけ取り出す。
        if self.qr.scan.is_some() && !cx.global::<PanelControl>().captures.is_empty() {
            let captures = std::mem::take(&mut cx.global_mut::<PanelControl>().captures);
            if let Some(capture) = captures.into_iter().next() {
                self.stop_qr(cx);
                let read = cx
                    .background_executor()
                    .spawn(async move { outcome(capture) });
                let round = self.qr.round;
                self.qr.decoding = true;
                cx.spawn(async move |this, cx| {
                    let outcome = read.await;
                    // 読んでいる間に次の読み取りを始めていれば、前の結果は出さない。写し取りはダッシュボードの状態を
                    // 書き戻す前に届くことがあるので、読み終えたときにダッシュボードを開いていれば（同じフレームに
                    // 開いて枠を放したなど）、やめたものとして出さない。
                    let _ = this.update(cx, |d, cx| {
                        if d.qr.round == round {
                            d.qr.decoding = false;
                        }
                        if d.qr.round == round && d.hidden(cx) {
                            d.show_qr_result(round, outcome, cx);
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

    /// 読み取りをやめる（枠を出さず、ガイドを閉じ、残った写し取りを捨てる）。
    fn stop_qr(&mut self, cx: &mut App) {
        // やめた後に届いた写し取り（ダッシュボードを開いたのと同じフレームに放した枠など）は読まずに捨てる。
        let ctl = cx.default_global::<PanelControl>();
        ctl.frame_gesture = false;
        ctl.captures.clear();
        if let Some(scan) = self.qr.scan.take()
            && let Some(guide) = scan.guide
        {
            commands(guide, [PanelCommand::Close], cx);
        }
    }

    fn close_qr_result(&mut self, cx: &mut App) {
        if let Some((panel, _)) = self.qr.result.take() {
            commands(panel, [PanelCommand::Close], cx);
        }
    }

    /// 読み取りの回 `round` の結果のパネルを下に出す。
    fn show_qr_result(
        &mut self,
        round: u64,
        outcome: Result<String, Failure>,
        cx: &mut Context<Self>,
    ) {
        self.close_qr_result(cx);
        let this = cx.weak_entity();
        let spec = follow_spec(RESULT_PX, move |panel, _, cx| {
            // 開くまでの間に次の読み取りを始めていれば、前の回の結果は閉じる。
            let _ = this.update(cx, |d, _| {
                if d.qr.round == round {
                    d.qr.result = Some((panel, false));
                } else {
                    d.qr.closing.push(panel);
                }
            });
            QrResult {
                panel,
                outcome,
                copied: false,
            }
        });
        cx.default_global::<PanelControl>().spawns.push(spec);
    }
}

/// 頭にゆるく付いてくる、下寄りのパネル（ガイドと結果）。
fn follow_spec<V: Render>(
    size: (u32, u32),
    build: impl FnOnce(PanelId, &mut Window, &mut Context<V>) -> V + 'static,
) -> PanelSpec {
    let at = Pose::new(
        Vec3::new(0.0, HEIGHT, -DISTANCE),
        kernel::vr::Quat::IDENTITY,
    );
    PanelSpec::root(at, build)
        .in_view(at)
        .sized(Vec2::new(size.0 as f32, size.1 as f32) / PX_PER_M, size)
        .without_nav_bar()
        .without_resize()
        .lazy_follow(LazyFollow::new(DISTANCE).at_height(HEIGHT))
}

/// 読めなかった理由（利用者に見せる文言を選ぶ）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// 枠の中に QR コードが無かった。
    NotFound,
    /// QR コードはあったが読めなかった、または写し取れなかった（理由はログに出す）。
    Unreadable,
}

/// 写し取りの結果から、読んだ文字か、読めなかった理由。
fn outcome(capture: Capture) -> Result<String, Failure> {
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

/// 絵 `image` の中の QR コードを読む。いくつもあれば最初に読めたもの。
fn decode(image: &MirrorImage) -> Result<String, Failure> {
    let (w, h) = (image.width as usize, image.height as usize);
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let i = (y * w + x) * 4;
        let p = &image.rgba[i..i + 3];
        ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8
    });
    let grids = prepared.detect_grids();
    if grids.is_empty() {
        return Err(Failure::NotFound);
    }
    let mut last = String::new();
    for grid in grids {
        match grid.decode() {
            Ok((_, text)) => return Ok(text),
            Err(e) => last = e.to_string(),
        }
    }
    logger::warn!("cannot read the QR code", error = last);
    Err(Failure::Unreadable)
}

/// ブラウザで開ける URL か（`http` と `https` だけ。開く前には確認のダイアログを出す）。
fn is_url(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && ["http", "https"]
                .iter()
                .any(|s| scheme.eq_ignore_ascii_case(s))
    })
}

/// 読み取り中のガイド（1 行）。
struct Guide;

impl Render for Guide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        components::card_panel(&theme)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(spacing::MD))
            .child(design::icon(&icons::QR_CODE).size(px(font_size::LG)))
            .child(
                div()
                    .debug_selector(|| "qr-guide".into())
                    .text_size(px(font_size::MD))
                    .child(i18n::t(cx, "qr.guide")),
            )
    }
}

/// 結果のパネル: 閉じる、読んだ文字（読めなければ理由）、コピー、開く（URL のときだけ）。
struct QrResult {
    panel: PanelId,
    outcome: Result<String, Failure>,
    copied: bool,
}

impl Render for QrResult {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let close = components::icon_button(
            &theme,
            "qr-close",
            &icons::X,
            i18n::t(cx, "qr.close"),
            Variant::Ghost,
        )
        .on_click(move |_, _, cx| commands(panel, [PanelCommand::Close], cx));
        let (label, color): (SharedString, _) = match &self.outcome {
            Ok(text) => (text.clone().into(), theme.neutral_text),
            Err(Failure::NotFound) => (i18n::t(cx, "qr.not_found"), theme.neutral_text_low),
            Err(Failure::Unreadable) => (i18n::t(cx, "qr.unreadable"), theme.neutral_text_low),
        };
        let mut row = components::card_panel(&theme)
            .size_full()
            .flex()
            .items_center()
            .gap(px(spacing::SM))
            .px(px(spacing::MD))
            .child(close)
            .child(
                div()
                    .debug_selector(|| "qr-text".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(gpui::rgba(color))
                    .child(label),
            );
        if let Ok(text) = &self.outcome {
            let copy_text = text.clone();
            let (glyph, tip) = if self.copied {
                (&icons::CHECK, i18n::t(cx, "qr.copied"))
            } else {
                (&icons::COPY, i18n::t(cx, "qr.copy"))
            };
            row = row.child(
                components::icon_button(&theme, "qr-copy", glyph, tip, Variant::Default).on_click(
                    // 貼り付け（ゲームなどへの文字の転送）が終わるのを待つことがあるので、別のスレッドで写す。
                    cx.listener(move |_, _, _, cx| {
                        // 頼んだ順は押した時点で決める（最後に押したコピーの中身を残す）。
                        let copy = kernel::desktop::copy_text(copy_text.clone());
                        let copy = cx.background_executor().spawn(async move { copy() });
                        cx.spawn(async move |this, cx| match copy.await {
                            Ok(()) => {
                                let _ = this.update(cx, |this, cx| {
                                    this.copied = true;
                                    ui::notify(this.panel, cx);
                                });
                            }
                            Err(e) => logger::warn!("cannot copy the QR code", error = e),
                        })
                        .detach();
                    }),
                ),
            );
            if is_url(text) {
                let url = text.clone();
                row = row.child(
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
        }
        row
    }
}

#[cfg(test)]
mod tests;
