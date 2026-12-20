//! キーの刻印の配置。描画から切り離した純粋な計算で、はみ出し・重なりを全配列で検証できるようにする。
//! 置き方は ui の AGENT.md の「キートップの刻印」を参照。
use kernel::subsystems::{
    ime::Mode,
    keyboard::{KeyIcon, Keyboard, Keycap, Latch, Legend},
};

use super::ime::Sign;

/// 刻印の主字の大きさ（キー実寸 [`super::view::KEY_UNIT`] 基準の px）。
pub const MAIN_SIZE: f32 = design::font_size::MD;
/// 補助の字の大きさ（同上）。
pub const SUB_SIZE: f32 = 12.;
/// 補助の字が読める最小の大きさ（同上）。これより縮めなければ収まらない場合は刻印しない
/// （マラヤーラム文字の幅の広い母音記号など）。
pub const SUB_MIN: f32 = 7.;
/// 主字が読める最小の大きさ（同上）。全配列の主字がこれ以上に収まることをテストで確かめる。
#[cfg(test)]
pub const MAIN_MIN: f32 = 9.;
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
    /// 角に寄せる名前（Esc・修飾キー・Num Lock）。
    Corner,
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
            Self::Corner => "corner",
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
    /// 実測の幅（キャレットは大きさと同じ）。
    pub width: f32,
    /// 移動の機能の矢印で、字ではなくキャレットのアイコン（[`caret`]）で描くか。字として入力する矢印は字で描く。
    pub caret: bool,
}

impl Glyph {
    #[cfg(test)]
    pub fn right(&self) -> f32 {
        self.left + self.width
    }
    pub fn bottom(&self) -> f32 {
        self.top + self.size
    }
}

/// 字の幅の測り方: `(字, 大きさ, 太字か) → 幅`。
pub type Measure<'a> = dyn FnMut(&str, f32, bool) -> f32 + 'a;

/// 矢印（←→↑↓）のキャレット（山型）のアイコン。移動の機能（矢印キーとテンキーの移動の機能）の矢印は、字ではなく
/// このアイコンで描き（[`Glyph::caret`]）、字の大きさの正方形として配置する。字として入力する矢印（de の `AD06` の
/// AltGr の `←` 等）は字のまま描く。
pub fn caret(text: &str) -> Option<&'static design::Icon> {
    Some(match text {
        "↑" => &design::icons::CARET_UP,
        "↓" => &design::icons::CARET_DOWN,
        "←" => &design::icons::CARET_LEFT,
        "→" => &design::icons::CARET_RIGHT,
        _ => return None,
    })
}

/// 幅 `room` と高さ `limit` に収まるまで縮めた大きさと、その実測の幅（キャレット `icon` は大きさと同じ幅）。
fn fit(
    text: &str,
    icon: bool,
    base: f32,
    bold: bool,
    room: f32,
    limit: f32,
    measure: &mut Measure,
) -> (f32, f32) {
    let mut measure = |text: &str, size: f32, bold: bool| {
        if icon {
            size
        } else {
            measure(text, size, bold)
        }
    };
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

/// 補助の字を [`fit`] で縮める。比例で縮める計算は字形によって行き過ぎることがある（Windows の書体のマラヤーラム文字の
/// 母音記号など）ので、読める大きさ `floor` で収まるならそれより小さくしない。逆に詰め切れずに幅を超えたまま終わった
/// ときも `floor` を試し、それでも収まらなければ大きさ 0（読める大きさ未満なので `arrange` が落とす）を返す。
fn fit_sub(
    text: &str,
    base: f32,
    floor: f32,
    room: f32,
    limit: f32,
    measure: &mut Measure,
) -> (f32, f32) {
    let (size, width) = fit(text, false, base, false, room, limit, measure);
    let overflows = width > room;
    if (size < floor || overflows) && floor <= limit {
        let at_floor = measure(text, floor, false);
        if at_floor <= room {
            return (floor, at_floor);
        }
    }
    if overflows && size >= floor {
        return (0., 0.);
    }
    (size, width)
}

/// `legend` の各字を `width`×`height` のキー（縮尺 `k`）に配置する。主字は中央、補助の字は空きに置く。
/// 角に寄せる名前（テンキーの移動の機能）は、`corner_left` なら左下、でなければ右下に置き、主字はその上に収める。
pub fn arrange(
    legend: &Legend,
    width: f32,
    height: f32,
    k: f32,
    corner_left: bool,
    measure: &mut Measure,
) -> Vec<Glyph> {
    let (pad_x, pad_y, gap) = (PAD_X * k, PAD_Y * k, GAP * k);
    let name = legend
        .corner
        .as_deref()
        .map(|text| corner(text, width, height, k, corner_left, measure));
    let (x0, x1, y0) = (pad_x, width - pad_x, pad_y);
    let y1 = name.as_ref().map_or(height - pad_y, |g| g.top - gap);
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
    // 残る補助の字か。読める大きさまで縮めても収まらず抜ける字の分は、ほかの字のために空けない。
    let kept = |g: &Glyph| !g.text.is_empty() && g.size >= SUB_MIN * k;
    let mut glyphs = Vec::new();

    // 右（主字の右）。主字の場所を残すため幅を制限してから置く。
    let side = side.map(|text| {
        let (size, w) = fit_sub(text, sub, SUB_MIN * k, inner * SIDE_SHARE, y1 - y0, measure);
        Glyph {
            role: side_role,
            text: text.into(),
            size,
            bold: false,
            left: x1 - w,
            top: center.1 - size / 2.,
            width: w,
            caret: false,
        }
    });
    // 主字: 中央に置き、左右対称に右の字の分を空ける。
    let reserve = side
        .as_ref()
        .filter(|g| kept(g))
        .map_or(0., |g| g.width + gap);
    let arrow = legend.moves && caret(&legend.main).is_some();
    let (size, w) = fit(
        &legend.main,
        arrow,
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
        // 角の名前の上に収まらなければ、その分だけ上げる。
        top: (center.1 - size / 2.).min(y1 - size).max(y0),
        width: w,
        caret: arrow,
    };
    // 右上（上の帯の右端）。上の字は左右対称にこの分を空ける。
    let corner = corner.map(|text| {
        let (size, w) = fit_sub(
            text,
            sub,
            SUB_MIN * k,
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
            caret: false,
        }
    });
    // 上の帯・下の帯の中央。帯の高さの中央に置く。
    let band = |text: &str, role, from: f32, to: f32, reserve: f32, measure: &mut Measure| {
        let (size, w) = fit_sub(
            text,
            sub,
            SUB_MIN * k,
            inner - 2. * reserve,
            to - from,
            measure,
        );
        Glyph {
            role,
            text: text.into(),
            size,
            bold: false,
            left: center.0 - w / 2.,
            top: (from + to) / 2. - size / 2.,
            width: w,
            caret: false,
        }
    };
    let corner_reserve = corner
        .as_ref()
        .filter(|g| kept(g))
        .map_or(0., |g| g.width + gap);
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
    glyphs.extend(name);
    glyphs.retain(|g| {
        !g.text.is_empty() && (matches!(g.role, Role::Main | Role::Corner) || g.size >= SUB_MIN * k)
    });
    glyphs
}

/// キーのアイコン（Tab・Shift 等）の大きさと、キーの縁からの余白（キー実寸基準の px）。
pub const ICON_SIZE: f32 = 20.;
pub const ICON_INSET: f32 = 8.;
/// 打った字を覚えない入力で、入力モードの字の右下に重ねる南京錠の大きさと、キーの端からの間隔。
const LOCK_SIZE: f32 = 14.;
const LOCK_INSET: f32 = 5.;
/// 固定（ロック）を示す点の直径と、キーの縁からの余白（同上）。
pub const DOT_SIZE: f32 = 6.;
pub const DOT_INSET: f32 = 8.;

/// 角に寄せる名前の字の大きさ（キー実寸基準の px）。
pub const CORNER_SIZE: f32 = 13.;

/// 名前 `text` を、アイコンと同じ下の角（`on_left` なら左下、でなければ右下）に置く。収まらなければ縮める。名前は
/// 字を入力しないので、矢印（テンキーの移動の機能）はキャレットで描く。
pub fn corner(
    text: &str,
    width: f32,
    height: f32,
    k: f32,
    on_left: bool,
    measure: &mut Measure,
) -> Glyph {
    let inset = ICON_INSET * k;
    let arrow = caret(text).is_some();
    let (size, w) = fit(
        text,
        arrow,
        CORNER_SIZE * k,
        false,
        width - inset * 2.,
        height - inset * 2.,
        measure,
    );
    Glyph {
        role: Role::Corner,
        text: text.to_string(),
        size,
        bold: false,
        left: side_left(on_left, inset, width, w),
        top: height - inset - size,
        width: w,
        caret: arrow,
    }
}

/// 名前 `text` を下の中央に置く（ファンクションキーと矢印キーの上の 9 キー）。字の色と大きさは角の名前と同じ。収まらなければ縮める。
pub fn bottom_center(text: &str, width: f32, height: f32, k: f32, measure: &mut Measure) -> Glyph {
    let mut glyph = corner(text, width, height, k, true, measure);
    glyph.left = (width - glyph.width) / 2.;
    glyph
}

/// 文字のキーの塊（Esc から右 Ctrl まで）の幅（キー単位）。移動キーとテンキーはこの右に並ぶ。
const MAIN_BLOCK_WIDTH: f32 = 15.;

/// アイコンを置く角。文字のキーの塊の左半分のキーは左下、右半分のキーと移動キー・テンキーは右下（キーの中心で判定）。
/// フルサイズでもスペースの右の Alt・AltGr が右下になるよう、キーボード全体ではなく文字のキーの塊で分ける。
pub fn icon_on_left(key_center_x: f32) -> bool {
    key_center_x < MAIN_BLOCK_WIDTH / 2.
}

/// 幅 `width` のキーの、縁から `inset` 離した左（`on_left`）か右の角に置く、幅 `size` のものの左端。
fn side_left(on_left: bool, inset: f32, width: f32, size: f32) -> f32 {
    if on_left { inset } else { width - inset - size }
}

/// キーに置く刻印の 1 つ。
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// 名前の代わりのアイコン（Tab・Shift 等）。`on` は効いている間（塗りにする）。
    Icon { icon: KeyIcon, on: bool },
    /// 字（矢印は [`caret`] のアイコン）。角の名前（`Role::Corner`）は、効いている間は濃くする（`on`）。
    Text { glyph: Glyph, on: bool },
    /// 固定を示す点。`lit` は固定している間（消灯中はキーより暗い点）。
    Dot { lit: bool },
    /// 入力モードの所に出す南京錠（[`Sign`]）。
    Lock,
}

/// 置いた刻印と、その外接矩形（キーの外接矩形の左上を原点とする px）。
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub mark: Mark,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// 全角/半角のキーの刻印。今のモードの字を主字として中央に、もう一方を、ほかのキーの併記する字と同じく中央の下に置く。直接入力は
/// `A`。モードを切り替えると 2 つの字が上下に入れ替わり、[`super::swap`] がその間を動かす。
fn input_mode(mode: Mode, width: f32, height: f32, k: f32, measure: &mut Measure) -> Vec<Placed> {
    let (script, direct) = (mode.script.to_string(), "A".to_owned());
    let (now, other) = match mode.direct {
        true => (direct, script),
        false => (script, direct),
    };
    let legend = Legend {
        // 変換して半角の英字を入れるモードは、直接入力と同じ字になる。2 つ並べても見分けられないので、今のモードだけを出す。
        script: Some(other).filter(|other| *other != now),
        main: now,
        scripted: true,
        ..Legend::default()
    };
    let glyphs = arrange(&legend, width, height, k, false, measure);
    glyphs
        .into_iter()
        .map(|glyph| Placed {
            left: glyph.left,
            top: glyph.top,
            width: glyph.width,
            height: glyph.size,
            mark: Mark::Text { glyph, on: false },
        })
        .collect()
}

#[cfg(test)]
impl Placed {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }
    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }
    /// 2 つの矩形が重なるか（接するだけなら重ならない）。
    pub fn overlaps(&self, other: &Placed) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.bottom()
            && other.top < self.bottom()
    }
    /// 字なら、その字。
    pub fn glyph(&self) -> Option<&Glyph> {
        match &self.mark {
            Mark::Text { glyph, .. } => Some(glyph),
            _ => None,
        }
    }
}

/// キー `key`（見た目の大きさ `width`×`height`、縮尺 `k`）に置く刻印のすべて。描画（`keycap::key_legend`）はこのとおりに
/// 置き、配置の検証もこれを確かめる。アイコン・角の名前・下の中央の名前・字（[`arrange`]）・固定の点を返す。全角/半角の
/// キーには、`sign` があれば入力モードの字か南京錠を返す（置き方は ui の AGENT.md の「キートップの刻印」）。
pub fn decorate(
    keyboard: &Keyboard,
    key: &Keycap,
    sign: Option<Sign>,
    width: f32,
    height: f32,
    k: f32,
    measure: &mut Measure,
) -> Vec<Placed> {
    let code = key.code;
    let on = keyboard.latch(code) != Latch::Off;
    let on_left = icon_on_left(key.x + key.width / 2.);
    let text = |glyph: Glyph| {
        let on = on && glyph.role == Role::Corner;
        Placed {
            left: glyph.left,
            top: glyph.top,
            width: glyph.width,
            height: glyph.size,
            mark: Mark::Text { glyph, on },
        }
    };
    let icon = keyboard.icon(code);
    // 全角/半角のキーは、入力モードが分かればその字を出す（[`input_mode`]）。伏せる欄では南京錠だけを、打った字を覚えない欄では
    // 字の右下に小さな南京錠を出す。
    if let Some(sign) = sign.filter(|_| icon == Some(KeyIcon::ZenkakuHankaku)) {
        let lock = |size: f32, inset: f32, left: bool| Placed {
            mark: Mark::Lock,
            left: side_left(left, inset * k, width, size * k),
            top: height - (inset + size) * k,
            width: size * k,
            height: size * k,
        };
        return match sign {
            Sign::Mode(mode) => input_mode(mode, width, height, k, measure),
            Sign::Private(mode) => {
                let mut marks = input_mode(mode, width, height, k, measure);
                marks.push(lock(LOCK_SIZE, LOCK_INSET, false));
                marks
            }
            Sign::Secret => vec![lock(ICON_SIZE, ICON_INSET, on_left)],
        };
    }
    let mut marks = if let Some(icon) = icon {
        let (size, inset) = (ICON_SIZE * k, ICON_INSET * k);
        vec![Placed {
            mark: Mark::Icon { icon, on },
            left: side_left(on_left, inset, width, size),
            top: height - inset - size,
            width: size,
            height: size,
        }]
    } else if let Some(label) = keyboard.corner_label(code) {
        vec![text(corner(&label, width, height, k, on_left, measure))]
    } else if let Some(label) = keyboard.bottom_label(code) {
        vec![text(bottom_center(&label, width, height, k, measure))]
    } else {
        let legend = keyboard.legend(code);
        arrange(&legend, width, height, k, on_left, measure)
            .into_iter()
            .map(text)
            .collect()
    };
    if keyboard.has_lock_indicator(code) {
        let (size, inset) = (DOT_SIZE * k, DOT_INSET * k);
        marks.push(Placed {
            mark: Mark::Dot {
                lit: keyboard.latch(code) == Latch::Locked,
            },
            left: side_left(on_left, inset, width, size),
            top: inset,
            width: size,
            height: size,
        });
    }
    marks
}

/// [`arrange`] が置いた `glyphs` から抜けた補助の字のうち、置き場に読める大きさ（[`SUB_MIN`]）で収まるはずのもの。
/// 置き場の広さは、置かれた主字・右上の字・角の名前から求める。縮めても収まらない字は抜けてよい。
#[cfg(test)]
pub fn readable_subs_left_out(
    legend: &Legend,
    glyphs: &[&Glyph],
    width: f32,
    height: f32,
    k: f32,
    measure: &mut Measure,
) -> Vec<String> {
    let (pad_x, pad_y, gap) = (PAD_X * k, PAD_Y * k, GAP * k);
    let placed = |role: Role| glyphs.iter().find(|g| g.role == role);
    let (x0, x1, y0) = (pad_x, width - pad_x, pad_y);
    let y1 = placed(Role::Corner).map_or(height - pad_y, |g| g.top - gap);
    let inner = (x1 - x0).max(0.);
    // 主字が空のキー（`af` の `TLDE` など）は主字が残らないが、`arrange` は幅 0 の主字を同じ高さに置いて上下の帯を
    // 決めるので、その位置で確かめる。
    let (main_top, main_bottom) = placed(Role::Main).map_or_else(
        || {
            let size = (MAIN_SIZE * k).min(y1 - y0).max(0.);
            let top = (height / 2. - size / 2.).min(y1 - size).max(y0);
            (top, top + size)
        },
        |g| (g.top, g.bottom()),
    );
    let (above, below) = (main_top - gap - y0, y1 - (main_bottom + gap));
    let scripted = legend.scripted || legend.script.is_some() || legend.script_shift.is_some();
    // （字, 役割, 置き場の幅, 置き場の高さ）。
    let slots = if scripted {
        // 上の字は、置かれた右上の字の分を左右対称に空ける（抜けた右上の字の分は空けない）。
        let reserve = placed(Role::AltGr).map_or(0., |g| g.width + gap);
        vec![
            (&legend.shift, Role::Shift, inner - 2. * reserve, above),
            (&legend.script, Role::Script, inner, below),
            (
                &legend.script_shift,
                Role::ScriptShift,
                inner * SIDE_SHARE,
                y1 - y0,
            ),
            (&legend.alt_gr, Role::AltGr, inner * SIDE_SHARE, above),
        ]
    } else {
        vec![
            (&legend.shift, Role::Shift, inner, below),
            (&legend.alt_gr, Role::AltGr, inner * SIDE_SHARE, y1 - y0),
        ]
    };
    // `arrange` は、読める大きさ（`SUB_MIN`）で置き場に収まる補助の字を、それより小さくしない（`fit_sub`）。
    let readable = SUB_MIN * k;
    slots
        .into_iter()
        .filter_map(|(text, role, room, tall)| {
            let text = text.as_deref().filter(|t| !t.is_empty())?;
            let shown = glyphs.iter().any(|g| g.role == role && g.text == text);
            (!shown && tall >= readable && measure(text, readable, false) <= room)
                .then(|| format!("{role:?} {text:?} fits but is left out"))
        })
        .collect()
}

#[cfg(test)]
/// `mark` が、キー（見た目の大きさ `width`×`height`、縮尺 `k`、隙間 `gap`）の輪郭の内側にあるか。6 角形の Enter は、
/// 下の段の左の切り欠きに掛からない。
pub fn inside(key: &Keycap, mark: &Placed, width: f32, height: f32, k: f32, gap: f32) -> bool {
    let unit = super::view::KEY_UNIT * k;
    let within =
        mark.left >= 0. && mark.top >= 0. && mark.right() <= width && mark.bottom() <= height;
    let notch = key.shape == kernel::subsystems::keyboard::KeyShape::SteppedEnter
        && mark.bottom() > unit - gap
        && mark.left < unit * 0.25;
    within && !notch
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

    /// 入力モードの 2 つの字は、どのモードでも中央と中央の下にあってキーに収まり、切り替えると場所が入れ替わる。
    #[test]
    fn the_input_mode_swaps_its_two_letters() {
        let marks = |script, direct| {
            input_mode(Mode { script, direct }, 60., 60., 1., &mut |_, size, _| {
                size
            })
        };
        // 上から順の、字と太字か。
        let shown = |marks: &[Placed]| {
            let mut marks: Vec<_> = marks.iter().collect();
            marks.sort_by(|a, b| a.top.total_cmp(&b.top));
            let text = marks.into_iter().map(|placed| match &placed.mark {
                Mark::Text { glyph, .. } => (glyph.text.clone(), glyph.bold),
                mark => panic!("{mark:?}"),
            });
            text.collect::<Vec<_>>()
        };
        for script in ['あ', 'ア', 'ｱ', 'Ａ'] {
            let (kana, direct) = (marks(script, false), marks(script, true));
            let name = script.to_string();
            assert_eq!(shown(&kana), [(name.clone(), true), ("A".into(), false)]);
            assert_eq!(shown(&direct), [("A".into(), true), (name, false)]);
            for mark in &kana {
                assert!((mark.left + mark.width / 2. - 30.).abs() < 0.1);
                assert!(mark.top >= 0. && mark.top + mark.height <= 60.);
            }
        }
        // 半角の英字を変換するモードは、直接入力と字が同じなので 1 つだけ出す。
        assert_eq!(marks('A', false).len(), 1);
    }

    #[test]
    fn main_glyph_stays_centered_with_shift_below_and_alt_gr_right() {
        let mut l = legend("q");
        l.shift = Some("Q".into());
        l.alt_gr = Some("@".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        assert!((main.left + main.width / 2. - 30.).abs() < 1e-3);
        assert!((main.top + main.size / 2. - 30.).abs() < 1e-3);
        let shift = g.iter().find(|g| g.role == Role::Shift).unwrap();
        assert!(shift.top >= main.bottom());
        let alt = g.iter().find(|g| g.role == Role::AltGr).unwrap();
        assert!(alt.left >= main.right());
    }

    #[test]
    fn keypad_digit_stays_above_the_navigation_name_in_the_corner() {
        let mut l = legend("7");
        l.corner = Some("Home".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        let name = g.iter().find(|g| g.role == Role::Corner).unwrap();
        assert!((main.left + main.width / 2. - 30.).abs() < 1e-3);
        assert!(main.bottom() <= name.top);
        assert!((name.right() - (60. - ICON_INSET)).abs() < 1e-3);
    }

    #[test]
    fn sub_glyphs_too_wide_to_read_are_left_out() {
        let mut l = legend("q");
        l.shift = Some("WWWWWWWWWWWW".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        assert!(g.iter().all(|g| g.role == Role::Main), "{g:?}");
    }

    #[test]
    fn corner_names_sit_in_the_bottom_corner_like_icons() {
        let left = corner("Ctrl", 92., 60., 1., true, &mut approx);
        assert_eq!(left.left, ICON_INSET);
        assert_eq!(left.bottom(), 60. - ICON_INSET);
        assert_eq!(left.size, CORNER_SIZE);
        let right = corner("NumLk", 60., 60., 1., false, &mut approx);
        assert!((right.right() - (60. - ICON_INSET)).abs() < 1e-3);
        // 固定を示す右上の点とは重ならない。
        assert!(right.top >= DOT_INSET + DOT_SIZE);
        let narrow = corner("Super", 30., 60., 1., true, &mut approx);
        assert!(narrow.right() <= 30. - ICON_INSET + 1e-3);
        assert!(narrow.size < CORNER_SIZE);
    }

    #[test]
    fn script_layout_puts_shift_on_top_and_kana_at_bottom() {
        let mut l = legend("1");
        l.shift = Some("!".into());
        l.script = Some("ぬ".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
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
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        let main = g.iter().find(|g| g.role == Role::Main).unwrap();
        let shift = g.iter().find(|g| g.role == Role::Shift).unwrap();
        assert!(shift.bottom() <= main.top);
    }

    #[test]
    fn a_sub_glyph_left_out_of_a_key_without_a_main_glyph_is_found() {
        // `af` の `TLDE` のように主字が空で、Shift の字だけがあるキー。
        let mut l = legend("");
        l.shift = Some("÷".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        assert!(g.iter().all(|g| g.role != Role::Main), "{g:?}");
        let refs: Vec<_> = g.iter().collect();
        let found = readable_subs_left_out(&l, &refs, 60., 60., 1., &mut approx);
        assert!(found.is_empty(), "{found:?}");
        let without: Vec<_> = g.iter().filter(|g| g.role != Role::Shift).collect();
        let found = readable_subs_left_out(&l, &without, 60., 60., 1., &mut approx);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn a_sub_glyph_that_fits_at_the_readable_size_is_not_shrunk_below_it() {
        // 大きさに比例しない字形の幅で、比例で縮める計算が読める大きさより下まで行き過ぎる場合。
        let mut squared = |_: &str, size: f32, _: bool| size * size / 4.;
        assert!(fit("x", false, 12., false, 13., 60., &mut squared).0 < 7.);
        assert_eq!(fit_sub("x", 12., 7., 13., 60., &mut squared), (7., 12.25));
        // 読める大きさでも収まらないなら、従来どおり縮めて落とす。
        assert!(fit_sub("x", 12., 7., 10., 60., &mut squared).0 < 7.);
    }

    #[test]
    fn a_sub_glyph_still_too_wide_after_shrinking_tries_the_readable_size_or_is_left_out() {
        // 7px で幅 13、それより大きいと幅 14 になる字形（縮めても幅が変わらず、詰め切れない）。
        let mut stepped = |_: &str, size: f32, _: bool| if size <= 7. { 13. } else { 14. };
        assert!(fit("x", false, 12., false, 13.2, 60., &mut stepped).1 > 13.2);
        assert_eq!(fit_sub("x", 12., 7., 13.2, 60., &mut stepped), (7., 13.));
        // 読める大きさでもはみ出すなら、読める大きさ未満を返して落とさせる。
        assert!(fit_sub("x", 12., 7., 12.5, 60., &mut stepped).0 < 7.);
        // 最初から収まる字はそのまま。
        assert_eq!(fit_sub("x", 12., 7., 14.4, 60., &mut stepped), (12., 14.));
    }

    #[test]
    fn a_left_out_corner_glyph_leaves_its_room_to_the_shift_glyph() {
        // 右上の字が読める大きさでも収まらず抜けるなら、上の字のためにその分を空けない。
        let mut l = legend("a");
        l.scripted = true;
        l.shift = Some("xxxxxxx".into());
        l.alt_gr = Some("@@@@".into());
        let g = arrange(&l, 60., 60., 1., false, &mut approx);
        assert!(g.iter().all(|g| g.role != Role::AltGr), "{g:?}");
        let shift = g.iter().find(|g| g.role == Role::Shift).expect("Shift");
        assert!(shift.width > 20., "{shift:?}");
        let refs: Vec<_> = g.iter().collect();
        let found = readable_subs_left_out(&l, &refs, 60., 60., 1., &mut approx);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_sub_glyph_that_fits_just_at_the_readable_size_is_checked_at_that_size() {
        // 幅 56 のキーの右の置き場は 13.2。字幅が大きさの 2 乗に比例する字は、7 で 12.25 なので収まる。
        let mut squared = |_: &str, size: f32, _: bool| size * size / 4.;
        let mut l = legend("a");
        l.alt_gr = Some("x".into());
        let g = arrange(&l, 56., 60., 1., false, &mut squared);
        let side = g.iter().find(|g| g.role == Role::AltGr).unwrap();
        assert_eq!(side.size, SUB_MIN);
        let refs: Vec<_> = g.iter().collect();
        let found = readable_subs_left_out(&l, &refs, 56., 60., 1., &mut squared);
        assert!(found.is_empty(), "{found:?}");
        let without: Vec<_> = g.iter().filter(|g| g.role != Role::AltGr).collect();
        let found = readable_subs_left_out(&l, &without, 56., 60., 1., &mut squared);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn long_text_shrinks_to_fit() {
        let g = arrange(&legend("PrtSc SysRq"), 60., 60., 1., false, &mut approx);
        assert!(g[0].left >= PAD_X && g[0].right() <= 60. - PAD_X);
        assert!(g[0].size < MAIN_SIZE);
    }
}
