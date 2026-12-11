//! キーの刻印の配置。描画から切り離した純粋な計算で、はみ出し・重なりを全配列で検証できるようにする。
//!
//! 主字（打つ文字）は常にキーの中央。補助の字（Shift で打つ字・AltGr で打つ字・かな等の別の文字体系）は薄く小さく、
//! 主字の上下・右の空きに置く。配置は各配列の刻印の慣習に合わせる。
//!
//! - 別の文字体系が無い配列（ラテン文字の各配列）: Shift の字を主字の下、AltGr の字を主字の右（ISO の第 3 段の位置）。
//! - 別の文字体系がある配列（日本語のかな・非ラテン文字配列のラテン文字）: JIS の刻印と同じく Shift の字を上、
//!   別の文字体系の字を下、その Shift の字（小書きのかな等）を主字の右、AltGr の字を右上。
//!
//! 各字は割り当てた枠に収まるまで縮める（実測幅で判定する）。枠は互いに重ならないように切り出すため、縮めた字も重ならない。
use kernel::subsystems::keyboard::Legend;

/// 刻印の主字の大きさ（キー実寸 [`super::view::KEY_UNIT`] 基準の px）。
pub const MAIN_SIZE: f32 = design::font_size::MD;
/// 補助の字の大きさ（同上）。
pub const SUB_SIZE: f32 = 12.;
/// キーの縁から刻印までの余白（同上）。横は角丸に掛からないよう広めに取る。
const PAD_X: f32 = 6.;
const PAD_Y: f32 = 4.;
/// 字と字の間の最小の隙間（同上）。
const GAP: f32 = 2.;
/// 右の字が占めてよい幅の上限（内側の幅に対する割合）。主字の場所を残す。
const SIDE_SHARE: f32 = 0.3;

/// 刻印の字の役割。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 打つ文字。
    Main,
    /// Shift で打つ字。
    Shift,
    /// AltGr（第 3 段）で打つ字。
    AltGr,
    /// 別の文字体系の字（かな・ラテン文字）。
    Script,
    /// 別の文字体系で Shift を押して打つ字（小書きのかな・大文字）。
    ScriptShift,
}

impl Role {
    /// テストから字を探すための名前（`debug_selector` の接頭辞）。
    pub fn selector(self) -> &'static str {
        match self {
            Self::Main => "legend",
            Self::Shift => "shift",
            Self::AltGr => "altgr",
            Self::Script => "script",
            Self::ScriptShift => "script-shift",
        }
    }
}

/// 配置した 1 字。座標はキーの外接矩形の左上を原点とする px（大きさ・座標ともに縮尺済み）。
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub role: Role,
    pub text: String,
    /// 字の大きさ（行の高さも同じ）。
    pub size: f32,
    pub bold: bool,
    pub left: f32,
    pub top: f32,
    /// 実測の幅。
    pub width: f32,
}

impl Glyph {
    #[cfg(test)]
    pub fn right(&self) -> f32 {
        self.left + self.width
    }
    pub fn bottom(&self) -> f32 {
        self.top + self.size
    }
    /// 2 字の矩形が重なるか（接するだけなら重ならない）。
    #[cfg(test)]
    pub fn overlaps(&self, other: &Glyph) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.bottom()
            && other.top < self.bottom()
    }
}

/// 字の幅の測り方: `(字, 大きさ, 太字か) → 幅`。
pub type Measure<'a> = dyn FnMut(&str, f32, bool) -> f32 + 'a;

/// 幅 `room` と高さ `limit` に収まるまで縮めた大きさと、その実測の幅。
fn fit(
    text: &str,
    base: f32,
    bold: bool,
    room: f32,
    limit: f32,
    measure: &mut Measure,
) -> (f32, f32) {
    let mut size = base.min(limit).max(0.);
    let mut width = measure(text, size, bold);
    // 字の幅は大きさにほぼ比例するが、ヒンティング等で丸められるため数回詰める。
    for _ in 0..4 {
        if width <= room || width <= 0. {
            break;
        }
        size *= room.max(0.) / width * 0.999;
        width = measure(text, size, bold);
    }
    (size, width)
}

/// `legend` の各字を `width`×`height` のキー（縮尺 `k`）に配置する。主字は中央、補助の字は空きに置く。
pub fn arrange(
    legend: &Legend,
    width: f32,
    height: f32,
    k: f32,
    measure: &mut Measure,
) -> Vec<Glyph> {
    let (pad_x, pad_y, gap) = (PAD_X * k, PAD_Y * k, GAP * k);
    let (x0, x1, y0, y1) = (pad_x, width - pad_x, pad_y, height - pad_y);
    let inner = (x1 - x0).max(0.);
    let center = (width / 2., height / 2.);
    // 併記する字の無いキーも、キーボードが併記するなら同じ配置にする（`Legend::scripted`）。
    let scripted = legend.scripted || legend.script.is_some() || legend.script_shift.is_some();
    // 役割ごとの置き場（上・下・右・右上）。
    let (top, bottom, side, corner) = if scripted {
        (
            legend.shift.as_deref(),
            legend.script.as_deref(),
            legend.script_shift.as_deref(),
            legend.alt_gr.as_deref(),
        )
    } else {
        (
            None,
            legend.shift.as_deref(),
            legend.alt_gr.as_deref(),
            None,
        )
    };
    let (top_role, bottom_role, side_role) = if scripted {
        (Role::Shift, Role::Script, Role::ScriptShift)
    } else {
        (Role::Shift, Role::Shift, Role::AltGr)
    };
    let sub = SUB_SIZE * k;
    let mut glyphs = Vec::new();

    // 右（主字の右）。主字の場所を残すため幅を制限してから置く。
    let side = side.map(|text| {
        let (size, w) = fit(text, sub, false, inner * SIDE_SHARE, y1 - y0, measure);
        Glyph {
            role: side_role,
            text: text.into(),
            size,
            bold: false,
            left: x1 - w,
            top: center.1 - size / 2.,
            width: w,
        }
    });
    // 主字: 中央に置き、左右対称に右の字の分を空ける。
    let reserve = side.as_ref().map_or(0., |g| g.width + gap);
    let (size, w) = fit(
        &legend.main,
        MAIN_SIZE * k,
        true,
        inner - 2. * reserve,
        y1 - y0,
        measure,
    );
    let main = Glyph {
        role: Role::Main,
        text: legend.main.clone(),
        size,
        bold: true,
        left: center.0 - w / 2.,
        top: center.1 - size / 2.,
        width: w,
    };
    // 右上（上の帯の右端）。上の字は左右対称にこの分を空ける。
    let corner = corner.map(|text| {
        let (size, w) = fit(
            text,
            sub,
            false,
            inner * SIDE_SHARE,
            main.top - gap - y0,
            measure,
        );
        Glyph {
            role: Role::AltGr,
            text: text.into(),
            size,
            bold: false,
            left: x1 - w,
            top: y0,
            width: w,
        }
    });
    // 上の帯・下の帯の中央。帯の高さの中央に置く。
    let band = |text: &str, role, from: f32, to: f32, reserve: f32, measure: &mut Measure| {
        let (size, w) = fit(text, sub, false, inner - 2. * reserve, to - from, measure);
        Glyph {
            role,
            text: text.into(),
            size,
            bold: false,
            left: center.0 - w / 2.,
            top: (from + to) / 2. - size / 2.,
            width: w,
        }
    };
    let corner_reserve = corner.as_ref().map_or(0., |g| g.width + gap);
    if let Some(text) = top {
        glyphs.push(band(
            text,
            top_role,
            y0,
            main.top - gap,
            corner_reserve,
            measure,
        ));
    }
    if let Some(text) = bottom {
        glyphs.push(band(
            text,
            bottom_role,
            main.bottom() + gap,
            y1,
            0.,
            measure,
        ));
    }
    glyphs.push(main);
    glyphs.extend(side);
    glyphs.extend(corner);
    glyphs.retain(|g| !g.text.is_empty());
    glyphs
}

/// キーのアイコン（Tab・Shift 等）の大きさと、キーの縁からの余白（キー実寸基準の px）。
pub const ICON_SIZE: f32 = 20.;
pub const ICON_INSET: f32 = 8.;
/// 固定（ロック）を示す点の直径と、キーの縁からの余白（同上）。
pub const DOT_SIZE: f32 = 6.;
pub const DOT_INSET: f32 = 8.;

/// アイコンを置く角。キーボードの左半分のキーは左下、右半分のキーは右下（キーの中心で判定）。
pub fn icon_on_left(key_center_x: f32, keyboard_width: f32) -> bool {
    key_center_x < keyboard_width / 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 字を大きさの 0.6 倍の幅とみなす（太字は 0.65 倍）。
    fn approx(text: &str, size: f32, bold: bool) -> f32 {
        text.chars().count() as f32 * size * if bold { 0.65 } else { 0.6 }
    }

    fn legend(main: &str) -> Legend {
        Legend {
            main: main.into(),
            ..Legend::default()
        }
    }

    #[test]
    fn main_glyph_stays_centered_with_shift_below_and_alt_gr_right() {
        let mut l = legend("q");
        l.shift = Some("Q".into());
        l.alt_gr = Some("@".into());
        let g = arrange(&l, 60., 60., 1., &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        assert!((main.left + main.width / 2. - 30.).abs() < 1e-3);
        assert!((main.top + main.size / 2. - 30.).abs() < 1e-3);
        let shift = g.iter().find(|g| g.role == Role::Shift).unwrap();
        assert!(shift.top >= main.bottom());
        let alt = g.iter().find(|g| g.role == Role::AltGr).unwrap();
        assert!(alt.left >= main.right());
    }

    #[test]
    fn script_layout_puts_shift_on_top_and_kana_at_bottom() {
        let mut l = legend("1");
        l.shift = Some("!".into());
        l.script = Some("ぬ".into());
        let g = arrange(&l, 60., 60., 1., &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        let shift = g.iter().find(|g| g.role == Role::Shift).unwrap();
        let kana = g.iter().find(|g| g.role == Role::Script).unwrap();
        assert!(shift.bottom() <= main.top);
        assert!(kana.top >= main.bottom());
    }

    #[test]
    fn a_scripted_keyboard_puts_shift_on_top_even_without_a_script_character() {
        let mut l = legend("1");
        l.shift = Some("!".into());
        l.scripted = true;
        let g = arrange(&l, 60., 60., 1., &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        let shift = g.iter().find(|g| g.role == Role::Shift).unwrap();
        assert!(shift.bottom() <= main.top);
    }

    #[test]
    fn long_text_shrinks_to_fit() {
        let g = arrange(&legend("PrtSc SysRq"), 60., 60., 1., &mut approx);
        assert!(g[0].left >= PAD_X && g[0].right() <= 60. - PAD_X);
        assert!(g[0].size < MAIN_SIZE);
    }
}
