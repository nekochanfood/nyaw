//! 両手のグリップで出す枠。両手を何も無い所で握ると、両手のあいだに枠が出て、手に合わせて位置と大きさが変わる。
//! どちらかを放すと、そのときの枠の中を写し取るよう、カーネルに要求する（[`kernel::overlay::Snapshot`]。プラグインの `nyaw.frame` が使う）。
//! 枠を出している間、その両手はレーザーもパネルの操作もしない。

use std::time::Instant;

use design::animation::{Motion, Transition, reduced};
use kernel::overlay::{Area, Frame, GESTURE_SORT, Gesture, Overlay, facing};
use kernel::rendering::Surface;
use kernel::vr::{Quat, Vec3};
use kernel::{Hand, Pose, Vec2, VrBackend};

/// 枠の辺の長さの下限（m。両手が近すぎても、枠が潰れないように）。
const FRAME_MIN: f32 = 0.05;
/// 枠の線の太さ（m）と、画像の 1m あたりのピクセル数・一辺の上限。枠は手元（頭から 0.5m ほど）に出るので、0.9m 先の
/// パネル（1200px/m）の倍ほどの密度で描く（粗いと線の縁がぼやける）。
const FRAME_LINE_M: f32 = 0.0075;
const FRAME_PX_PER_M: f32 = 2400.0;
const FRAME_MAX_PX: u32 = 2048;
/// 両手の位置 `a`、`b` を向かい合う角とし、頭 `eye` へ向けた枠。
fn between(a: Vec3, b: Vec3, eye: Vec3, up: Vec3) -> Area {
    let center = (a + b) / 2.0;
    let orientation = facing(center, eye, up).unwrap_or(Quat::IDENTITY);
    let pose = Pose::new(center, orientation);
    let local = pose.inverse().transform_point(a);
    let size = Vec2::new(
        (local.x.abs() * 2.0).max(FRAME_MIN),
        (local.y.abs() * 2.0).max(FRAME_MIN),
    );
    Area { pose, size }
}

/// 枠の表示（CPU で描画する線の画像と、最後に送った画像のピクセル数と線の太さ）。
#[derive(Debug)]
struct FrameView {
    surface: Surface,
    height: f32,
    /// 最後に送った画像のピクセル数と線の太さ（px）。
    sent: Option<((u32, u32), u32)>,
    /// 表示具合（枠を出すと1へ、消すと0へフェードする）。
    shown: Transition,
    /// 最後に置いた枠。消えきるまで、この形のまま薄くする。
    shape: Area,
    /// 今出している枠を、少しでも見える不透明度で送ったか（フェードインは0から始まるので、作った tick にはまだ
    /// 見えていない）。見せる前に放した枠は写し取らない。
    seen: bool,
    flash: bool,
}

/// 両手のグリップで枠を出す操作。既定では出せない（[`Self::set_enabled`]）。
#[derive(Debug, Default)]
pub struct TwoHandFrame {
    enabled: bool,
    framing: Option<Area>,
    view: Option<FrameView>,
}

impl TwoHandFrame {
    /// 枠を出せるようにする。出せなくしたら、出している枠は写し取らずに消し、写し取りの途中なら捨てる。
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.framing = None;
        }
    }

    /// 今出している枠。
    pub fn framing(&self) -> Option<Area> {
        self.framing
    }

    /// 最後に見せた枠の中心。放した直後のシャッター音も、ここから鳴らす。
    pub fn center(&self) -> Option<Vec3> {
        self.view.as_ref().map(|view| view.shape.pose.position)
    }

    /// 写し取った枠を黒くフラッシュさせる（白だとまぶしいため）。
    fn flash(&mut self) {
        if !reduced()
            && self.framing.is_none()
            && let Some(view) = &mut self.view
        {
            view.flash = true;
            view.sent = None;
            view.shown = Transition::rest(0.72);
        }
    }

    /// 左右のコントローラー入力から枠を出す・動かす・決める。決まったら、写し取る枠を返す。
    fn update(&mut self, overlay: &mut Overlay, frame: &Frame) -> Option<Area> {
        let find = |hand| frame.controllers.iter().find(|c| c.hand == hand);
        let (Some(left), Some(right)) = (find(Hand::Left), find(Hand::Right)) else {
            // 手を見失ったら、写し取らずに消す。
            self.framing = None;
            return None;
        };
        // 頭の追跡か、枠を握っている手のグリップ入力が途絶えたときも、放したのではないので写し取らない。
        if frame.hmd_lost || self.framing.is_some() && !(left.grab_active && right.grab_active) {
            self.framing = None;
            return None;
        }
        let shape = between(
            left.aim.position,
            right.aim.position,
            frame.hmd.position,
            frame.hmd.panel_up(),
        );
        if let Some(shown) = self.framing {
            if left.grab && right.grab {
                self.framing = Some(shape);
                return None;
            }
            // どちらかを放した: 最後に見せた枠（前の tick の形）で決める。放す間に手が動いても、ユーザーが見た範囲の
            // 外は写し取らない。握ったままの手は、放すまで新しく掴まない。枠の線を出せなかったか、フェードインで
            // 見える不透明度になる前に放したなら、見えない範囲を写し取らない。
            self.framing = None;
            return self.view.as_ref().is_some_and(|v| v.seen).then_some(shown);
        }
        if overlay.snapshot_mut().busy || !(left.grab && right.grab) {
            return None;
        }
        // 両手とも、パネルを操作していないときだけ（ほかの操作と重ねない）。今 tick に握り始めた手が無ければ
        // （片手でパネルを掴んだまま、もう片手を握ったなど）、出さない。
        let both = [Hand::Left, Hand::Right];
        if !both.iter().all(|&h| overlay.hand_free(h))
            || both.iter().all(|&h| overlay.was_gripping(h))
        {
            return None;
        }
        self.framing = Some(shape);
        // 前の枠の消えかけの表示を再利用するときも、この枠はまだ見せていない。
        if let Some(view) = &mut self.view {
            view.seen = false;
            if view.flash {
                view.flash = false;
                view.sent = None;
            }
        }
        None
    }
}

impl Gesture for TwoHandFrame {
    fn input(&mut self, overlay: &mut Overlay, frame: &Frame) {
        // 写し取れないランタイムでは、両手の操作を取らないように枠を出さない。
        let on = self.enabled && overlay.snapshot_mut().available;
        let area = if on {
            self.update(overlay, frame)
        } else {
            self.framing = None;
            None
        };
        if self.framing.is_some() {
            overlay.hold_hands();
        }
        let snapshot = overlay.snapshot_mut();
        snapshot.wanted = on;
        snapshot.prepare = self.framing.is_some();
        if area.is_some() {
            snapshot.area = area;
        }
    }

    /// 枠の線を置く。出すときはフェードインし、消すときは最後の形のままフェードアウトしてから隠す。
    fn place(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, now: Instant) {
        if std::mem::take(&mut overlay.snapshot_mut().taken) {
            self.flash();
        }
        if let Some(shape) = self.framing
            && self.view.is_none()
        {
            let key = format!("{}.frame", kernel::subsystems::os::app().id);
            match Surface::new(vr, &key, shape.size.x, shape.pose) {
                Ok(mut surface) => {
                    // パネルより手前、レーザーより奥に描く（描画順で重ねるランタイムでも、パネルに隠れない）。
                    surface.set_sort(vr, GESTURE_SORT);
                    surface.set_height(vr, shape.size.y);
                    self.view = Some(FrameView {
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
        let Some(view) = &mut self.view else {
            return;
        };
        let (to, motion) = if self.framing.is_some() {
            (1.0, Motion::Enter)
        } else {
            (0.0, Motion::Exit)
        };
        view.shown.go(to, motion, now, !reduced());
        if let Some(shape) = self.framing {
            view.shape = shape;
        }
        let alpha = view.shown.at(now).0;
        if alpha <= 0.0 && to == 0.0 {
            view.surface.show(vr, false, None, 0.0);
            return;
        }
        let shape = view.shape;
        // 線の太さ（m）が変わらないよう、枠の大きさに合わせたピクセル数で再描画する（変わったときだけ）。
        let (px, line) = raster(shape.size);
        // ピクセル数が同じでも、線の太さが変われば再描画する（上限にかかると、枠の大きさで 1m あたりのピクセル数が変わる）。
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
        // ピクセル数に上限がかかっても、表示面は枠の実寸に合わせる。
        if view.height != shape.size.y {
            view.surface.set_height(vr, shape.size.y);
            view.height = shape.size.y;
        }
        view.surface.present(vr, alpha, 0.0, upload);
        // 表示か送信に失敗していれば、枠は見えていない。
        if self.framing.is_some() && alpha > 0.0 && view.surface.accepted() {
            view.seen = true;
        }
        view.surface.place(vr, shape.pose, None);
    }
}

/// 枠の線の外側の縁まで黒く塗る（線をちょうど覆う。白だとまぶしいため黒にする）。四隅は線の外側の丸みに合わせ、縁は線と同じく 1px でなめらかにする。
fn flash_pixels((w, h): (u32, u32), line: u32) -> Vec<u8> {
    let corner = Corner::new(w, h, line);
    let mut pixels = [0u8, 0, 0, 255].repeat((w * h) as usize);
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
            pixels[i + 3] = a;
        }
    }
    pixels
}

/// 大きさ `size`（m）の枠を描画する画像のピクセル数と線の太さ（px）。上限を超えるときは、縦横を同じ割合で縮める（縦横比を保つ）。
fn raster(size: Vec2) -> ((u32, u32), u32) {
    let per_m = FRAME_PX_PER_M.min(FRAME_MAX_PX as f32 / size.x.max(size.y));
    let line = ((FRAME_LINE_M * per_m).round() as u32).max(2);
    let px = (
        ((size.x * per_m) as u32).max(line * 3),
        ((size.y * per_m) as u32).max(line * 3),
    );
    (px, line)
}

/// 枠の四隅の L 字の線の形（ピクセルの大きさ。四隅は同じ形なので、左上の隅で表す）。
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
    /// `w`×`h` の画像に、太さ `line` で描画する形。小さい枠でも、四隅の線どうしが重ならない。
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

    /// 左上の隅へ折り返した点 (`x`, `y`) の塗り具合（0から1。縁は 1px でなめらかにする）。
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

    /// 辺に沿って、隅から線の届く範囲（ピクセル数）: 腕の中心線の端（`arm + half`）に、端の丸みの半径（`half`）と、
    /// なめらかにする 1px を足す。
    fn reach(&self) -> u32 {
        (self.arm + 2.0 * self.half + 1.0).ceil() as u32
    }

    /// 辺から内側へ、線の届く幅（ピクセル数）: 角の丸みの正方形か、辺に沿った線（太さとなめらかにする分）の広い方。
    fn band(&self) -> u32 {
        (self.center.max(self.edge + self.half + 0.5)).ceil() as u32 + 1
    }
}

/// 枠の四隅だけを、角を丸めた L 字の線で白く描いた画像（事前乗算アルファの RGBA。ほかは透明）。線の端は丸める。四隅は
/// 同じ形なので、ピクセルを左上の隅へ折り返し、左上の L 字の中心線からの距離で塗る（[`Corner::coverage`]）。
/// 線の届かない所は透明のまま触らない（枠の大きさが変わるたびに再描画するので、辺に沿った細い帯だけを塗る。
/// 塗るピクセルの値は、全ピクセルを調べたときと同じ）。
fn outline((w, h): (u32, u32), line: u32) -> Vec<u8> {
    let corner = Corner::new(w, h, line);
    let (reach, band) = (corner.reach(), corner.band());
    // 辺 `n` の両端から `k` ピクセルの範囲（両端の範囲が重なれば全部）。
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
        // ピクセルの中心を、左上の隅へ折り返す。
        let x = (px as f32 + 0.5).min(w as f32 - px as f32 - 0.5);
        let y = (py as f32 + 0.5).min(h as f32 - py as f32 - 0.5);
        let coverage = corner.coverage(x, y);
        if coverage > 0.0 {
            // 両 VR バックエンドは事前乗算アルファで合成するので、色にも不透明度を掛ける（掛けないと縁の
            // 半透明のピクセルが白く光り、線がギザギザに見える）。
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
