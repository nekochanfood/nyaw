//! 両手のグリップで出す枠。両手を何も無い所で握ると、両手のあいだに枠が出て、手に合わせて位置と大きさが変わる。
//! どちらかを放すと、そのときの枠を [`Overlay::take_framed`] で渡す（QR コードリーダーが枠の中を写し取るため）。
//! 枠を出している間、その両手はレーザーもパネルの操作もしない。

use super::*;

/// 枠の辺の長さの下限（m。両手が近すぎても、枠が潰れないように）。
const FRAME_MIN: f32 = 0.05;
/// 枠の線の太さ（m）と、絵の 1m あたりの画素数・一辺の上限。枠は手元（頭から 0.5m ほど）に出るので、0.9m 先の
/// パネル（1200px/m）の倍ほどの密度で描く（粗いと線の縁がぼやける）。
const FRAME_LINE_M: f32 = 0.0075;
const FRAME_PX_PER_M: f32 = 2400.0;
const FRAME_MAX_PX: u32 = 2048;
/// 枠の描画順（パネルより手前、レーザーより奥）。
const FRAME_SORT: u32 = LASER_SORT - 1;

/// 両手のあいだの枠（頭へ向けた面と、その大きさ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framed {
    /// 枠の中心と向き（面の法線 +Z が頭の方を向く）。
    pub pose: Pose,
    /// 幅と高さ（m）。
    pub size: Vec2,
}

impl Framed {
    /// 両手の位置 `a`、`b` を向かい合う角とし、頭 `eye` へ向けた枠。
    pub fn between(a: Vec3, b: Vec3, eye: Vec3, up: Vec3) -> Self {
        let center = (a + b) / 2.0;
        let orientation = facing(center, eye, up).unwrap_or(Quat::IDENTITY);
        let pose = Pose::new(center, orientation);
        let local = pose.inverse().transform_point(a);
        let size = Vec2::new(
            (local.x.abs() * 2.0).max(FRAME_MIN),
            (local.y.abs() * 2.0).max(FRAME_MIN),
        );
        Self { pose, size }
    }

    /// 枠の四隅（左上、右上、右下、左下。頭から見て）。
    pub fn corners(&self) -> [Vec3; 4] {
        let (w, h) = (self.size.x / 2.0, self.size.y / 2.0);
        [(-w, h), (w, h), (w, -h), (-w, -h)]
            .map(|(x, y)| self.pose.transform_point(Vec3::new(x, y, 0.0)))
    }
}

/// 枠の表示（オーバーレイ層が CPU で描く線の絵と、最後に送った絵の画素数と線の太さ）。
#[derive(Debug)]
pub(crate) struct FrameView {
    surface: Surface,
    height: f32,
    /// 最後に送った絵の画素数と線の太さ（px）。
    sent: Option<((u32, u32), u32)>,
    /// 出具合（枠を出すと 1 へ、消すと 0 へフェードする）。
    shown: Transition,
    /// 最後に置いた枠。消えきるまで、この形のまま薄くする。
    shape: Framed,
    /// 今出している枠を、少しでも見える不透明度で送ったか（フェードインは 0 から始まるので、作った tick にはまだ
    /// 見えていない）。見せる前に放した枠は写し取らない。
    seen: bool,
    flash: bool,
}

impl Overlay {
    /// 両手のグリップで枠を出せるようにする（既定は出せない）。出せなくしたら、出している枠は渡さずに消す。
    pub fn set_frame_gesture(&mut self, on: bool) {
        self.frame_gesture = on;
        if !on {
            self.framing = None;
        }
    }

    /// 新しい枠を出させない（写し取りの途中。放した枠の読み出しを待つ間に次の枠を決めても、その結果は返せないため）。
    /// 出している枠はそのまま動かし、放せば渡す。
    pub fn pause_framing(&mut self, paused: bool) {
        self.frame_paused = paused;
    }

    /// 放した直後のシャッター音にも、最後に描いた枠の位置を使う。
    pub fn frame_pose(&self) -> Option<Pose> {
        self.frame_view.as_ref().map(|view| view.shape.pose)
    }

    /// ミラーのコピー後にだけ、確定した枠を白く光らせる。
    pub fn flash_frame(&mut self) {
        if !animation::reduced()
            && self.framing.is_none()
            && let Some(view) = &mut self.frame_view
        {
            view.flash = true;
            view.sent = None;
            view.shown = Transition::rest(0.72);
        }
    }

    /// 今出している枠。
    pub fn framing(&self) -> Option<Framed> {
        self.framing
    }

    /// 前回から、手を放して決まった枠（古い順）。
    pub fn take_framed(&mut self) -> Vec<Framed> {
        std::mem::take(&mut self.framed)
    }

    /// 枠を出している間か（両手ともレーザーもパネルの操作もしない）。
    pub(crate) fn framing_hands(&self) -> bool {
        self.framing.is_some()
    }

    /// 両手の入力から枠を出す・動かす・決める（手ごとの入力より先に呼ぶ）。
    pub(crate) fn update_framing(&mut self, frame: &Frame, out: &mut Vec<UiEvent>) {
        let find = |hand| frame.controllers.iter().find(|c| c.hand == hand);
        let (Some(left), Some(right)) = (find(Hand::Left), find(Hand::Right)) else {
            // 手を見失ったら、枠は渡さずに消す。
            self.framing = None;
            return;
        };
        let shape = Framed::between(
            left.aim.position,
            right.aim.position,
            frame.hmd.position,
            frame.hmd.panel_up(),
        );
        if let Some(shown) = self.framing {
            if left.grab && right.grab {
                self.framing = Some(shape);
            } else {
                // どちらかを放した: 最後に見せた枠（前の tick の形）で決める。放す間に手が動いても、利用者が見た範囲の
                // 外は写し取らない。握ったままの手は、放すまで新しく掴まない（grab_held のまま）。枠の線を出せなかった
                // か、フェードインで見える不透明度になる前に放したなら、見えない範囲を写し取らないよう渡さない。
                if self.frame_view.as_ref().is_some_and(|v| v.seen) {
                    self.framed.push(shown);
                }
                self.framing = None;
            }
            return;
        }
        if !self.frame_gesture || self.frame_paused || !(left.grab && right.grab) {
            return;
        }
        // 両手とも、パネルを掴んでいない・角で大きさを変えていないときだけ（ほかの操作と重ねない）。今 tick に握り始めた
        // 手が無ければ（片手でパネルを掴んだまま、もう片手を握ったなど）、出さない。
        let state = |hand| self.hands.get(&hand);
        // トリガーを押してパネルを操作している手（押下をキャプチャしている手）も、離すまで出さない。
        let free = |hand| {
            state(hand).is_none_or(|st| st.dragging.is_none() && st.stretch.is_none() && !st.select)
        };
        let fresh = |hand| !state(hand).is_some_and(|st| st.grab_held);
        if !(free(Hand::Left) && free(Hand::Right) && (fresh(Hand::Left) || fresh(Hand::Right))) {
            return;
        }
        self.framing = Some(shape);
        // 前の枠の消えかけの表示を使い回すときも、この枠はまだ見せていない。
        if let Some(view) = &mut self.frame_view {
            view.seen = false;
            if view.flash {
                view.flash = false;
                view.sent = None;
            }
        }
        // 指していたパネルからは離れる。
        for hand in [Hand::Left, Hand::Right] {
            if let Some(st) = self.hands.get_mut(&hand)
                && let Some(panel) = st.hover.take()
            {
                out.push(UiEvent {
                    panel,
                    hand,
                    event: PointerEvent::Leave,
                });
            }
        }
    }

    /// 枠の線を置く。出すときはフェードインし、消すときは最後の形のままフェードアウトしてから隠す。
    pub(crate) fn place_frame(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        if let Some(shape) = self.framing
            && self.frame_view.is_none()
        {
            let key = format!("{}.frame", subsystems::os::app().id);
            match Surface::new(vr, &key, shape.size.x, shape.pose) {
                Ok(mut surface) => {
                    // パネルより手前、レーザーより奥に描く（描画順で重ねるランタイムでも、パネルに隠れない）。
                    surface.set_sort(vr, FRAME_SORT);
                    surface.set_height(vr, shape.size.y);
                    self.frame_view = Some(FrameView {
                        surface,
                        height: shape.size.y,
                        sent: None,
                        shown: Transition::rest(0.0),
                        shape,
                        seen: false,
                        flash: false,
                    });
                }
                Err(e) => {
                    logger::warn!("枠を作れない", error = ?e);
                    return;
                }
            }
        }
        let Some(view) = &mut self.frame_view else {
            return;
        };
        let (to, motion) = if self.framing.is_some() {
            (1.0, self.style.enter)
        } else {
            (0.0, self.style.exit)
        };
        view.shown.go(to, motion, now, !animation::reduced());
        if let Some(shape) = self.framing {
            view.shape = shape;
        }
        let alpha = view.shown.at(now).0;
        if alpha <= 0.0 && to == 0.0 {
            view.surface.show(vr, false, None, 0.0);
            return;
        }
        let shape = view.shape;
        // 線の太さ（m）が変わらないよう、枠の大きさに合わせた画素数で描き直す（変わったときだけ）。
        let (px, line) = raster(shape.size);
        // 画素数が同じでも、線の太さが変われば描き直す（上限にかかると、枠の大きさで 1m あたりの画素数が変わる）。
        let upload = view.sent != Some((px, line));
        if upload {
            let pixels = if view.flash {
                flash_pixels(px, line)
            } else {
                outline(px, line)
            };
            view.surface.store(px.0, px.1, &pixels);
            view.sent = Some((px, line));
        }
        view.surface
            .show(vr, true, Some(shape.size.x), shape.size.x);
        // 画素数に上限がかかっても、表示面は枠の実寸に合わせる。
        if view.height != shape.size.y {
            view.surface.set_height(vr, shape.size.y);
            view.height = shape.size.y;
        }
        view.surface.present(vr, alpha, 0.0, upload);
        if self.framing.is_some() && alpha > 0.0 {
            view.seen = true;
        }
        view.surface.place(vr, shape.pose, None);
    }
}

/// 枠の線の外側の縁まで白く塗る（線をちょうど覆う）。四隅は線の外側の丸みに合わせ、縁は線と同じく 1px でなめらかにする。
fn flash_pixels((w, h): (u32, u32), line: u32) -> Vec<u8> {
    let corner = Corner::new(w, h, line);
    let mut pixels = vec![255; (w * h * 4) as usize];
    // 四隅の丸み（左上へ折り返して、線の外側の縁の四分円からの距離で塗る）だけを塗り直す。
    let reach = (corner.center.ceil() as u32).min(w / 2).min(h / 2);
    for py in (0..reach).chain(h - reach..h) {
        for px in (0..reach).chain(w - reach..w) {
            let x = (px as f32 + 0.5).min(w as f32 - px as f32 - 0.5);
            let y = (py as f32 + 0.5).min(h as f32 - py as f32 - 0.5);
            let distance = (x - corner.center).hypot(y - corner.center);
            let coverage = if x < corner.center && y < corner.center {
                (corner.center - distance + 0.5).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let a = (255.0 * coverage).round() as u8;
            let i = ((py * w + px) * 4) as usize;
            pixels[i..i + 4].fill(a);
        }
    }
    pixels
}

/// 大きさ `size`（m）の枠を描く絵の画素数と線の太さ（px）。上限を超えるときは、縦横を同じ割合で縮める（縦横比を保つ）。
fn raster(size: Vec2) -> ((u32, u32), u32) {
    let per_m = FRAME_PX_PER_M.min(FRAME_MAX_PX as f32 / size.x.max(size.y));
    let line = ((FRAME_LINE_M * per_m).round() as u32).max(2);
    let px = (
        ((size.x * per_m) as u32).max(line * 3),
        ((size.y * per_m) as u32).max(line * 3),
    );
    (px, line)
}

/// 枠の四隅の L 字の線の形（画素の大きさ。四隅は同じ形なので、左上の隅で表す）。
struct Corner {
    half: f32,
    /// 辺に沿った線の中心（隅からの距離）。
    edge: f32,
    /// 角の丸みの中心（隅からの距離。縦横とも同じ）と半径。
    center: f32,
    radius: f32,
    /// 角の丸みの先の、直線の長さ。
    straight: f32,
    /// 腕の長さ（角の丸みを含む）。
    arm: f32,
}

impl Corner {
    /// `w`×`h` の絵に、太さ `line` で描く形。小さい枠でも、四隅の線どうしが重ならない。
    fn new(w: u32, h: u32, line: u32) -> Self {
        let half = line as f32 / 2.0;
        let short = w.min(h) as f32;
        let arm = (short * 0.22)
            .max(line as f32 * 2.0)
            .min(short / 2.0 - half);
        let radius = (line as f32 * 3.0).min(arm - half).max(0.0);
        Self {
            half,
            edge: half,
            center: half + radius,
            radius,
            straight: arm - radius,
            arm,
        }
    }

    /// 左上の隅へ折り返した点 (`x`, `y`) の塗り具合（0 から 1。縁は 1px でなめらかにする）。
    fn coverage(&self, x: f32, y: f32) -> f32 {
        let distance = if x <= self.center && y <= self.center {
            // 角の丸み（四分円）。
            ((x - self.center).hypot(y - self.center) - self.radius).abs()
        } else {
            // 上の辺と左の辺の直線（端は丸い）。
            let along = |t: f32| (t - self.center).clamp(0.0, self.straight);
            let top = (x - self.center - along(x)).hypot(y - self.edge);
            let left = (y - self.center - along(y)).hypot(x - self.edge);
            top.min(left)
        };
        (self.half - distance + 0.5).clamp(0.0, 1.0)
    }

    /// 辺に沿って、隅から線の届く範囲（画素数）: 腕の中心線の端（`arm + half`）に、端の丸みの半径（`half`）と、
    /// なめらかにする 1px を足す。
    fn reach(&self) -> u32 {
        (self.arm + 2.0 * self.half + 1.0).ceil() as u32
    }

    /// 辺から内側へ、線の届く幅（画素数）: 角の丸みの正方形か、辺に沿った線（太さとなめらかにする分）の広い方。
    fn band(&self) -> u32 {
        (self.center.max(self.edge + self.half + 0.5)).ceil() as u32 + 1
    }
}

/// 枠の四隅だけを、角を丸めた L 字の線で白く描いた絵（事前乗算アルファの RGBA。ほかは透明）。線の端は丸める。四隅は
/// 同じ形なので、画素を左上の隅へ折り返し、左上の L 字の中心線からの距離で塗る（[`Corner::coverage`]）。
/// 線の届かない所は透明のまま触らない（枠の大きさが変わるたびに描き直すので、辺に沿った細い帯だけを塗る。
/// 塗る画素の値は、全画素を調べたときと同じ）。
fn outline((w, h): (u32, u32), line: u32) -> Vec<u8> {
    let corner = Corner::new(w, h, line);
    let (reach, band) = (corner.reach(), corner.band());
    // 辺 `n` の両端から `k` 画素の範囲（両端の範囲が重なれば全部）。
    let near = |n: u32, k: u32| -> Vec<u32> {
        if k * 2 >= n {
            (0..n).collect()
        } else {
            (0..k).chain(n - k..n).collect()
        }
    };
    let in_band = |n: u32, i: u32| band * 2 >= n || i < band || i >= n - band;
    let mut out = vec![0; (w * h * 4) as usize];
    let mut paint = |px: u32, py: u32| {
        // 画素の中心を、左上の隅へ折り返す。
        let x = (px as f32 + 0.5).min(w as f32 - px as f32 - 0.5);
        let y = (py as f32 + 0.5).min(h as f32 - py as f32 - 0.5);
        let coverage = corner.coverage(x, y);
        if coverage > 0.0 {
            // 両 VR バックエンドは事前乗算アルファで合成するので、色にも不透明度を掛ける（掛けないと縁の
            // 半透明の画素が白く光り、線がギザギザに見える）。
            let a = (230.0 * coverage).round() as u8;
            let i = ((py * w + px) * 4) as usize;
            out[i..i + 4].copy_from_slice(&[a, a, a, a]);
        }
    };
    // 上下の辺に沿った帯（隅から `reach` まで）と、左右の辺に沿った帯（上下の帯と重なる所は除く）。
    let (xs, ys) = (near(w, reach), near(h, reach));
    let (xb, yb) = (near(w, band), near(h, band));
    for &py in &yb {
        for &px in &xs {
            paint(px, py);
        }
    }
    for &py in ys.iter().filter(|&&py| !in_band(h, py)) {
        for &px in &xb {
            paint(px, py);
        }
    }
    out
}

#[cfg(test)]
mod tests;
