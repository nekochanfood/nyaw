//! 再描画テスト（Android の開発者向けオプションの「表示面の更新を表示」に相当）: 描き直した場所をパネルの絵の上に色で
//! 塗って点滅させる。デバッグ画面から切り替える（[`PanelControl::flash_elements`]・[`PanelControl::flash_textures`]）。
//!
//! - 要素: GPUI が組み直して描いたビューの範囲（キャッシュから使い回したビューを除く）。描くたびに塗る（絵が変わらなくても塗る）。
//! - テクスチャ: VR へ送るテクスチャを更新した（絵が変わった）パネル全体。
//!
//! 塗りは GPUI では描かず、送出する直前に読み戻した絵へ重ねる（GPUI で描くと、塗るための描き直しがまた塗りを生み、
//! 止まらない）。薄れていく間は、最後の（塗っていない）絵に塗りを重ねて毎フレーム送り直し、消えたら塗っていない絵を送る。

use super::*;

use gpui::Bounds;

/// 塗りが消えるまでの時間。
const FADE: Duration = Duration::from_millis(300);
/// 塗り始めの不透明度。
const ALPHA: f32 = 0.45;
/// 要素の塗りの色（RGB）。
const ELEMENT: [u8; 3] = [255, 40, 170];
/// テクスチャの塗りの色（RGB）。要素と同時に表示しても見分けられる色にする。
const TEXTURE: [u8; 3] = [40, 220, 90];
/// 読み戻しを待つ描画の範囲を、パネルごとにこれより多くは持たない（届かなかった描画の分が溜まらないように）。
const KEPT_DRAWS: usize = 8;

/// 絵の中の長方形（デバイスピクセル、`x0..x1` × `y0..y1`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Rect {
    fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// `self` から `cut` を除いた部分（重ならない長方形、最大 4 つ）。
    fn minus(self, cut: Rect, out: &mut Vec<Rect>) {
        let i = Rect {
            x0: self.x0.max(cut.x0),
            y0: self.y0.max(cut.y0),
            x1: self.x1.min(cut.x1),
            y1: self.y1.min(cut.y1),
        };
        if i.is_empty() {
            out.push(self);
            return;
        }
        let parts = [
            Rect { y1: i.y0, ..self },
            Rect { y0: i.y1, ..self },
            Rect {
                x1: i.x0,
                y0: i.y0,
                y1: i.y1,
                ..self
            },
            Rect {
                x0: i.x1,
                y0: i.y0,
                y1: i.y1,
                ..self
            },
        ];
        out.extend(parts.into_iter().filter(|r| !r.is_empty()));
    }
}

/// 組み直したビューの範囲から使い回したビューの範囲を除き、`scale` 倍したデバイスピクセルで `size` に収めて返す。
pub(crate) fn element_rects(
    rebuilt: &[Bounds<Pixels>],
    reused: &[Bounds<Pixels>],
    scale: f32,
    size: (u32, u32),
) -> Vec<Rect> {
    let device = |b: &Bounds<Pixels>| {
        let clamp = |v: f32, max: u32| (v.max(0.0).round() as u32).min(max);
        Rect {
            x0: clamp(f32::from(b.origin.x) * scale, size.0),
            y0: clamp(f32::from(b.origin.y) * scale, size.1),
            x1: clamp(f32::from(b.origin.x + b.size.width) * scale, size.0),
            y1: clamp(f32::from(b.origin.y + b.size.height) * scale, size.1),
        }
    };
    let mut rects: Vec<Rect> = rebuilt
        .iter()
        .map(device)
        .filter(|r| !r.is_empty())
        .collect();
    for cut in reused.iter().map(device).filter(|r| !r.is_empty()) {
        let mut next = Vec::with_capacity(rects.len());
        for r in rects {
            r.minus(cut, &mut next);
        }
        rects = next;
    }
    rects
}

/// 塗る範囲。
#[derive(Debug, Clone, PartialEq)]
enum Area {
    Whole,
    Rects(Vec<Rect>),
}

#[derive(Debug, Clone)]
struct Mark {
    at: Instant,
    area: Area,
    color: [u8; 3],
}

#[derive(Debug, Default)]
struct PanelFlash {
    marks: Vec<Mark>,
    /// 描き始めた番号ごとの、組み直した範囲（読み戻した絵が届いたら塗る）。
    draws: Vec<(u64, Vec<Rect>)>,
    /// 最後に送った絵に塗りを重ねていた（塗りが消えたら、塗っていない絵を送り直す）。
    tinted: bool,
}

/// パネルごとの再描画テストの状態。フレームループが持つ。
#[derive(Debug, Default)]
pub(crate) struct Flash {
    panels: HashMap<PanelId, PanelFlash>,
}

impl Flash {
    /// `drawn` 枚目に描き始めた絵で組み直した範囲を記録する。
    pub(crate) fn drew(&mut self, panel: PanelId, drawn: u64, rects: Vec<Rect>) {
        let state = self.panels.entry(panel).or_default();
        state.draws.push((drawn, rects));
        if state.draws.len() > KEPT_DRAWS {
            state.draws.remove(0);
        }
    }

    /// `from` 枚目に描き始めた絵が届いた。その描画で組み直した範囲を塗り始める。
    pub(crate) fn received(&mut self, panel: PanelId, from: u64, now: Instant) {
        let Some(state) = self.panels.get_mut(&panel) else {
            return;
        };
        let mut rects = None;
        state.draws.retain_mut(|(drawn, r)| {
            if *drawn == from {
                rects = Some(std::mem::take(r));
            }
            *drawn > from
        });
        if let Some(rects) = rects.filter(|r| !r.is_empty()) {
            state.marks.push(Mark {
                at: now,
                area: Area::Rects(rects),
                color: ELEMENT,
            });
        }
    }

    /// パネルのテクスチャを更新した。パネル全体を塗り始める。
    pub(crate) fn updated(&mut self, panel: PanelId, now: Instant) {
        self.panels.entry(panel).or_default().marks.push(Mark {
            at: now,
            area: Area::Whole,
            color: TEXTURE,
        });
    }

    /// 送る絵。`last` は最後に読み戻した（塗っていない）絵、`fresh` はこの反復で `last` を新しくしたか。塗りがあれば
    /// 重ねた絵を、塗りが消えた直後や新しい絵で塗りがなければ塗っていない絵を返す。送らなくてよければ `None`。
    pub(crate) fn present(
        &mut self,
        panel: PanelId,
        last: Option<&Frame>,
        fresh: bool,
        now: Instant,
    ) -> Option<Frame> {
        let state = self.panels.entry(panel).or_default();
        state.marks.retain(|m| now.duration_since(m.at) < FADE);
        let last = last?;
        if state.marks.is_empty() {
            let send = fresh || state.tinted;
            state.tinted = false;
            return send.then(|| last.clone());
        }
        let mut frame = last.clone();
        for mark in &state.marks {
            let fade = 1.0 - now.duration_since(mark.at).as_secs_f32() / FADE.as_secs_f32();
            let alpha = ALPHA * fade.clamp(0.0, 1.0);
            match &mark.area {
                Area::Whole => {
                    let whole = full(&frame);
                    tint(&mut frame, whole, mark.color, alpha)
                }
                Area::Rects(rects) => {
                    for &r in rects {
                        tint(&mut frame, r, mark.color, alpha);
                    }
                }
            }
        }
        state.tinted = true;
        Some(frame)
    }

    /// 塗りが残っているか、消えた後の送り直しが済んでいない。
    pub(crate) fn active(&self, panel: PanelId) -> bool {
        self.panels
            .get(&panel)
            .is_some_and(|s| s.tinted || !s.marks.is_empty())
    }

    /// 要素の塗りをやめた。描いた範囲の記録を捨てる（再開したときに古い範囲を塗らない）。
    pub(crate) fn stop_elements(&mut self) {
        for state in self.panels.values_mut() {
            state.draws.clear();
        }
    }

    /// 閉じたパネルの状態を捨てる。
    pub(crate) fn retain(&mut self, open: impl Fn(PanelId) -> bool) {
        self.panels.retain(|&p, _| open(p));
    }
}

fn full(frame: &Frame) -> Rect {
    Rect {
        x0: 0,
        y0: 0,
        x1: frame.width,
        y1: frame.height,
    }
}

/// `frame`（乗算済みアルファの RGBA）の `rect` に `color` を不透明度 `alpha` で重ねる。
fn tint(frame: &mut Frame, rect: Rect, color: [u8; 3], alpha: f32) {
    let x1 = rect.x1.min(frame.width) as usize;
    let y1 = rect.y1.min(frame.height) as usize;
    let (x0, y0) = (rect.x0 as usize, rect.y0 as usize);
    if x0 >= x1 || y0 >= y1 || alpha <= 0.0 {
        return;
    }
    // 乗算済み同士の重ね合わせ: out = c * a + p * (1 - a)（色は a を掛けた値、アルファは 1 * a）。
    let keep = 1.0 - alpha;
    let add = color.map(|c| c as f32 * alpha);
    let add_a = 255.0 * alpha;
    let stride = frame.width as usize * 4;
    for row in frame.rgba[y0 * stride..y1 * stride].chunks_exact_mut(stride) {
        for px in row[x0 * 4..x1 * 4].as_chunks_mut::<4>().0 {
            for c in 0..3 {
                px[c] = (add[c] + px[c] as f32 * keep).round().min(255.0) as u8;
            }
            px[3] = (add_a + px[3] as f32 * keep).round().min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn area(rects: &[Rect]) -> u32 {
        rects.iter().map(|r| (r.x1 - r.x0) * (r.y1 - r.y0)).sum()
    }

    fn frame(w: u32, h: u32, px: [u8; 4]) -> Frame {
        Frame {
            width: w,
            height: h,
            rgba: px.repeat((w * h) as usize),
        }
    }

    fn pixel(f: &Frame, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * f.width + x) * 4) as usize;
        f.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn element_rects_leave_out_reused_views() {
        // 100x50 の全体を組み直し、右の 40x40 は使い回した。
        let rects = element_rects(
            &[bounds(0., 0., 100., 50.)],
            &[bounds(50., 0., 40., 40.)],
            1.0,
            (100, 50),
        );
        assert_eq!(area(&rects), 100 * 50 - 40 * 40);
        for r in &rects {
            let inside = r.x0 >= 50 && r.x1 <= 90 && r.y1 <= 40;
            assert!(!inside, "{r:?} lies in the reused view");
        }
    }

    #[test]
    fn element_rects_scale_and_clamp_to_the_picture() {
        // LOD1（拡大率 0.5）では、論理 200x100 の窓は 100x50 の絵になる。絵の外は塗らない。
        let rects = element_rects(&[bounds(-10., 20., 400., 40.)], &[], 0.5, (100, 50));
        assert_eq!(rects, vec![rect(0, 10, 100, 30)]);
    }

    #[test]
    fn element_rects_drop_views_reused_entirely() {
        let rects = element_rects(
            &[bounds(10., 10., 20., 20.)],
            &[bounds(0., 0., 50., 50.)],
            1.0,
            (100, 100),
        );
        assert!(rects.is_empty());
    }

    #[test]
    fn tint_blends_premultiplied() {
        // 透明な絵に塗ると、塗りの色を不透明度で掛けた値になる。
        let mut f = frame(2, 1, [0, 0, 0, 0]);
        tint(&mut f, rect(0, 0, 1, 1), [255, 0, 100], 0.5);
        assert_eq!(pixel(&f, 0, 0), [128, 0, 50, 128]);
        assert_eq!(pixel(&f, 1, 0), [0, 0, 0, 0], "outside the rect is kept");
        // 不透明な白に塗ると、白と塗りの色の間になる（アルファは 255 のまま）。
        let mut f = frame(1, 1, [255, 255, 255, 255]);
        tint(&mut f, rect(0, 0, 1, 1), [0, 0, 0], 0.25);
        assert_eq!(pixel(&f, 0, 0), [191, 191, 191, 255]);
    }

    #[test]
    fn marks_fade_and_send_the_clean_picture_once() {
        let mut flash = Flash::default();
        let last = frame(4, 4, [10, 20, 30, 255]);
        let t0 = Instant::now();
        flash.updated(0, t0);
        let tinted = flash.present(0, Some(&last), true, t0).unwrap();
        assert_ne!(tinted, last);
        assert!(flash.active(0));
        // 薄れていく間は、塗りが弱くなりながら送り直す。
        let later = flash.present(0, Some(&last), false, t0 + FADE / 2).unwrap();
        let d = |f: &Frame| (pixel(f, 0, 0)[1] as i32 - 20).abs();
        assert!(d(&later) < d(&tinted));
        // 消えたら塗っていない絵を 1 回だけ送る。
        assert_eq!(
            flash.present(0, Some(&last), false, t0 + FADE),
            Some(last.clone())
        );
        assert!(!flash.active(0));
        assert_eq!(flash.present(0, Some(&last), false, t0 + FADE * 2), None);
        // 塗りがなくても、新しい絵は送る。
        assert_eq!(
            flash.present(0, Some(&last), true, t0 + FADE * 2),
            Some(last)
        );
    }

    #[test]
    fn received_paints_the_draw_the_picture_came_from() {
        let mut flash = Flash::default();
        let last = frame(4, 4, [0, 0, 0, 255]);
        let t0 = Instant::now();
        flash.drew(0, 1, vec![rect(0, 0, 1, 1)]);
        flash.drew(0, 2, vec![rect(3, 3, 4, 4)]);
        // 2 枚目の絵が届いた（1 枚目は届かなかった）。2 枚目の範囲だけを塗り、それ以前の記録は捨てる。
        flash.received(0, 2, t0);
        let f = flash.present(0, Some(&last), true, t0).unwrap();
        assert_eq!(pixel(&f, 0, 0), [0, 0, 0, 255]);
        assert_ne!(pixel(&f, 3, 3), [0, 0, 0, 255]);
        flash.received(0, 1, t0);
        assert_eq!(flash.panels[&0].marks.len(), 1);
    }

    #[test]
    fn kept_draws_are_bounded() {
        let mut flash = Flash::default();
        for i in 0..100 {
            flash.drew(0, i, vec![rect(0, 0, 1, 1)]);
        }
        assert_eq!(flash.panels[&0].draws.len(), KEPT_DRAWS);
    }
}
