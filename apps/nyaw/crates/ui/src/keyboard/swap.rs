//! 刻印の字の入れ替えの動き。同じ字を元の場所から新しい場所へ動かし（[`Motion::Morph`]）、相手のない字はその場で
//! 縮めて消すか膨らませて出す（ui の AGENT.md の「入れ替えの動き」）。

use super::legend::{Mark, Placed, Role};
use design::animation::{Motion, Transition};
use std::time::Instant;

/// 描く 1 字の見た目（動きの途中を含む）。座標はキーの外接矩形の左上を原点とする px。
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub role: Role,
    pub text: String,
    pub left: f32,
    pub top: f32,
    /// 字の大きさ（行の高さも同じ）。
    pub size: f32,
    /// 字の幅（大きさに比例する。キャレットは大きさと同じ）。
    pub width: f32,
    /// キャレットのアイコンで描く移動の機能の矢印か（[`super::legend::Glyph::caret`]）。
    pub caret: bool,
    /// 太さ（400〜700）。
    pub weight: f32,
    /// 字の色の濃さ（0 で補助の字の色、1 で主字の色。入れ替えの途中は間）。色そのものは描くときにテーマから求めるので、
    /// 動いている途中にテーマが変わっても、ほかの字と同じ色に移る。
    pub tone: f32,
    /// 不透明度（出入りの途中は 1 未満）。
    pub opacity: f32,
}

/// 太字・通常の太さ。
const BOLD: f32 = 700.;
const NORMAL: f32 = 400.;
/// 出入りする字の、消えた・出る前の大きさの割合（中心を保って縮める）。
const VANISH_SCALE: f32 = 0.5;

impl Ink {
    /// 太字として描くか（キャレットのアイコンの線の太さの切り替えに使う）。
    pub fn bold(&self) -> bool {
        self.weight >= (BOLD + NORMAL) / 2.
    }

    /// 今のテーマの主字の色（`strong`）と補助の字の色（`weak`）で求めた、描く色（0xRRGGBBAA）。
    pub fn color(&self, strong: u32, weak: u32) -> u32 {
        let base = if self.tone >= 1. {
            strong
        } else if self.tone <= 0. {
            weak
        } else {
            design::components::mix(weak, strong, self.tone)
        };
        with_opacity(base, self.opacity)
    }

    /// 中心を保ったまま `scale` 倍にし、不透明度を `opacity` 倍にした字。横は字の幅、縦は字の大きさで中心を保つ。
    fn faded(&self, scale: f32, opacity: f32) -> Self {
        let (size, width) = (self.size * scale, self.width * scale);
        Self {
            left: self.left + (self.width - width) / 2.,
            top: self.top + (self.size - size) / 2.,
            size,
            width,
            opacity: self.opacity * opacity,
            ..self.clone()
        }
    }

    /// 動きの途中を除いた形（位置・大きさ・太さ・字）が同じか。色だけの変化（テーマの切り替え・修飾キーの点灯）は
    /// 入れ替えの動きにしない。
    fn same_shape(&self, other: &Self) -> bool {
        (
            self.role,
            &self.text,
            self.left,
            self.top,
            self.size,
            self.weight,
        ) == (
            other.role,
            &other.text,
            other.left,
            other.top,
            other.size,
            other.weight,
        )
    }
}

/// 置いた刻印のうち字（[`Mark::Text`]）を、描く見た目にする。主字（太字）と効いている間の角の名前は主字の色、
/// 補助の字と角の名前は補助の字の色（[`Ink::color`]）。
pub fn inks(marks: &[Placed]) -> Vec<Ink> {
    marks
        .iter()
        .filter_map(|placed| {
            let Mark::Text { glyph, on } = &placed.mark else {
                return None;
            };
            let dark = if glyph.role == Role::Corner {
                *on
            } else {
                glyph.bold
            };
            Some(Ink {
                role: glyph.role,
                text: glyph.text.clone(),
                left: glyph.left,
                top: glyph.top,
                size: glyph.size,
                width: glyph.width,
                caret: glyph.caret,
                weight: if glyph.bold { BOLD } else { NORMAL },
                tone: if dark { 1. } else { 0. },
                opacity: 1.,
            })
        })
        .collect()
}

/// `from` から `to` へ `t`（0〜1。イージング済み）だけ進めた字。`t` が 1 なら `to` そのもの。
///
/// 動く字どうしがまっすぐ動くと途中で重なるとき（Shift で主字と補助の字が位置を交換する `1` と `!`）は、それぞれの字を
/// 進む向きを画面の上で時計回りに 90° 回した側へふくらませて動かし、重ならずにすれ違わせる。向きが逆の 2 字は反対側へ
/// ふくらむ。両端の位置と大きさは変えない。
pub fn blend(from: &[Ink], to: &[Ink], t: f32) -> Vec<Ink> {
    if t >= 1. {
        return to.to_vec();
    }
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let mut used = vec![false; from.len()];
    // 行き先の字ごとの、元の字（相手のない字は `None`）。
    let sources: Vec<Option<usize>> = to
        .iter()
        .map(|to| {
            let source = from
                .iter()
                .enumerate()
                .position(|(i, f)| !used[i] && f.text == to.text);
            if let Some(i) = source {
                used[i] = true;
            }
            source
        })
        .collect();
    let pairs: Vec<(usize, &Ink, &Ink)> = sources
        .iter()
        .enumerate()
        .filter_map(|(j, source)| Some((j, &from[(*source)?], &to[j])))
        .collect();
    let crossing: Vec<usize> = pairs
        .iter()
        .filter(|(j, a, b)| {
            pairs
                .iter()
                .any(|(k, c, d)| k != j && meets(&halfway(a, b), &halfway(c, d)))
        })
        .map(|(j, ..)| *j)
        .collect();
    let mut out: Vec<Ink> = to
        .iter()
        .zip(&sources)
        .enumerate()
        .map(|(j, (to, source))| match source {
            Some(i) => {
                let from = &from[*i];
                let mut ink = Ink {
                    role: to.role,
                    text: to.text.clone(),
                    left: lerp(from.left, to.left),
                    top: lerp(from.top, to.top),
                    size: lerp(from.size, to.size),
                    width: lerp(from.width, to.width),
                    caret: to.caret,
                    weight: lerp(from.weight, to.weight),
                    tone: lerp(from.tone, to.tone),
                    opacity: lerp(from.opacity, to.opacity),
                };
                if crossing.contains(&j) {
                    let (dx, dy) = (to.left - from.left, to.top - from.top);
                    let length = dx.hypot(dy);
                    if length > 0. {
                        // 真ん中で、すれ違う相手と重ならないだけ離れる量。
                        let mid = halfway(from, to);
                        let bulge =
                            mid.width.max(mid.size) * 0.75 * (std::f32::consts::PI * t).sin();
                        ink.left += -dy / length * bulge;
                        ink.top += dx / length * bulge;
                    }
                }
                ink
            }
            // 新しく出る字: 縮めて透明な状態から膨らませる。
            None => to.faded(lerp(VANISH_SCALE, 1.), t),
        })
        .collect();
    // 消える字: その場で縮めながら透明にする。
    out.extend(
        from.iter()
            .zip(used)
            .filter(|(_, used)| !used)
            .map(|(from, _)| from.faded(lerp(1., VANISH_SCALE), 1. - t)),
    );
    out
}

/// まっすぐ動かしたときの、真ん中の位置と大きさ。
fn halfway(from: &Ink, to: &Ink) -> Ink {
    let mid = |a: f32, b: f32| (a + b) / 2.;
    Ink {
        left: mid(from.left, to.left),
        top: mid(from.top, to.top),
        size: mid(from.size, to.size),
        width: mid(from.width, to.width),
        ..to.clone()
    }
}

/// 2 字の矩形（幅 × 大きさ）が重なるか。
fn meets(a: &Ink, b: &Ink) -> bool {
    a.left < b.left + b.width
        && b.left < a.left + a.width
        && a.top < b.top + b.size
        && b.top < a.top + a.size
}

/// 1 つのキーの字の入れ替えの状態。
#[derive(Clone, Debug)]
pub struct Swap {
    /// 動きの始まりの見た目と、行き先の見た目。
    from: Vec<Ink>,
    to: Vec<Ink>,
    /// 進み具合（0 → 1）。
    t: Transition,
    /// 置いたときのキーの大きさと縮尺。変わったら（キーボードの種類・大きさの変更）動かさずに置き直す。
    frame: (f32, f32, f32),
}

impl Swap {
    fn rest(to: Vec<Ink>, frame: (f32, f32, f32)) -> Self {
        Self {
            from: to.clone(),
            to,
            t: Transition::rest(1.),
            frame,
        }
    }

    /// 行き先を `to` にして、今の見た目と動いている途中か（次のフレームも描くか）を返す。字の形が変わったときだけ、
    /// 今の見た目から動き出す（動いている途中に変わっても、その場から向きを変える）。
    pub fn show(
        this: &mut Option<Self>,
        to: Vec<Ink>,
        frame: (f32, f32, f32),
        now: Instant,
        animated: bool,
    ) -> (Vec<Ink>, bool) {
        let swap = match this {
            Some(swap) if swap.frame == frame => swap,
            _ => this.insert(Self::rest(to.clone(), frame)),
        };
        let reshaped =
            swap.to.len() != to.len() || swap.to.iter().zip(&to).any(|(a, b)| !a.same_shape(b));
        if reshaped {
            let (p, _) = swap.t.at(now);
            swap.from = blend(&swap.from, &swap.to, p);
            swap.t = Transition::rest(0.);
            swap.t.go(1., Motion::Morph, now, animated);
        } else if !swap.t.at(now).1 {
            // 色だけの変化と、動き終えた後（始まりの見た目は要らない）。
            swap.from.clone_from(&to);
        }
        swap.to = to;
        let (p, moving) = swap.t.at(now);
        (blend(&swap.from, &swap.to, p), moving)
    }
}

/// 0xRRGGBBAA のアルファ値に `opacity`（0..=1）を掛ける。
fn with_opacity(color: u32, opacity: f32) -> u32 {
    let alpha = ((color & 0xff) as f32 * opacity.clamp(0., 1.)).round() as u32;
    color & !0xff | alpha
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRONG: u32 = 0x202020ff;
    const WEAK: u32 = 0x808080ff;

    fn ink(role: Role, text: &str, left: f32, top: f32, size: f32, bold: bool) -> Ink {
        Ink {
            role,
            text: text.into(),
            left,
            top,
            size,
            width: size,
            caret: false,
            weight: if bold { BOLD } else { NORMAL },
            tone: if bold { 1. } else { 0. },
            opacity: 1.,
        }
    }

    /// Shift を押す前と後の `1` のキー（主字 `1`・補助の字 `!` が入れ替わる）。
    fn plain() -> Vec<Ink> {
        vec![
            ink(Role::Main, "1", 20., 16., 22., true),
            ink(Role::Shift, "!", 26., 40., 11., false),
        ]
    }
    fn shifted() -> Vec<Ink> {
        vec![
            ink(Role::Main, "!", 22., 16., 22., true),
            ink(Role::Shift, "1", 26., 40., 11., false),
        ]
    }

    fn find<'a>(inks: &'a [Ink], text: &str) -> &'a Ink {
        inks.iter().find(|i| i.text == text).unwrap()
    }

    #[test]
    fn the_ends_are_the_two_states() {
        assert_eq!(blend(&plain(), &shifted(), 1.), shifted());
        let (start, before) = (blend(&plain(), &shifted(), 0.), plain());
        for text in ["1", "!"] {
            let (a, b) = (find(&start, text), find(&before, text));
            assert_eq!(
                (a.left, a.top, a.size, a.weight, a.tone, a.opacity),
                (b.left, b.top, b.size, b.weight, b.tone, b.opacity)
            );
        }
    }

    /// 途中では、大きさ・太さ・色がどれも両端の間にある。位置を交換する 2 字は、重ならずにすれ違う。
    #[test]
    fn halfway_each_glyph_is_between_its_two_places() {
        let mid = blend(&plain(), &shifted(), 0.5);
        assert_eq!(mid.len(), 2, "対応する字どうしが 1 つの字として動く");
        let one = find(&mid, "1");
        assert_eq!(one.size, 16.5);
        assert_eq!(one.weight, 550.);
        let color = one.color(STRONG, WEAK);
        assert!(color != STRONG && color != WEAK);
        let bang = find(&mid, "!");
        assert_eq!(bang.size, 16.5);
        assert_eq!(bang.role, Role::Main, "行き先の役割で呼ぶ");
        // 下へ動く `1` は左へ、上へ動く `!` は右へふくらむ。
        assert!(bang.left > one.left + one.width, "{one:?} {bang:?}");
        // まっすぐ動くと重なる、動きの中ほどで重ならない。両端の近くでは、置いた位置と同じくらい離れている。
        let center = |i: &Ink| (i.left + i.width / 2., i.top + i.size / 2.);
        let apart = |inks: &[Ink]| {
            let ((ax, ay), (bx, by)) = (center(find(inks, "1")), center(find(inks, "!")));
            (ax - bx).hypot(ay - by)
        };
        let start = apart(&plain());
        for t in (1..20).map(|i| i as f32 / 20.) {
            let inks = blend(&plain(), &shifted(), t);
            if (0.25..=0.75).contains(&t) {
                assert!(!meets(find(&inks, "1"), find(&inks, "!")), "{t}: {inks:?}");
            }
            assert!(apart(&inks) > start * 0.7, "{t}: {inks:?}");
        }
        // すれ違わない字は、まっすぐ動く。
        let alone = [ink(Role::Main, "a", 20., 16., 22., true)];
        let moved = [ink(Role::Main, "a", 20., 40., 22., true)];
        let half = blend(&alone, &moved, 0.5);
        assert_eq!((half[0].left, half[0].top), (20., 28.));
    }

    /// 片方にしかない字（かなの小書き等）は、その場で縮めながら透明にし、または膨らませながら出す。
    #[test]
    fn a_glyph_without_a_partner_fades_in_place() {
        let from = vec![
            ink(Role::Main, "い", 20., 16., 20., true),
            ink(Role::Script, "e", 40., 40., 10., false),
        ];
        let to = vec![
            ink(Role::Main, "ぃ", 20., 16., 20., true),
            ink(Role::Shift, "い", 40., 4., 10., false),
            ink(Role::Script, "E", 40., 40., 10., false),
        ];
        let mid = blend(&from, &to, 0.5);
        assert_eq!(mid.len(), 4, "3 字が出て、1 字が消えていく途中: {mid:?}");
        let small = find(&mid, "ぃ");
        assert_eq!(small.size, 15.);
        assert_eq!((small.left, small.top), (22.5, 18.5), "中心を保って縮める");
        assert_eq!(small.color(STRONG, WEAK) & 0xff, 0x80);
        let gone = find(&mid, "e");
        assert_eq!(gone.color(STRONG, WEAK) & 0xff, 0x80);
        // 字の幅が大きさと違う字も、横の中心を字の幅で保つ。
        let wide = Ink {
            width: 6.,
            ..ink(Role::Script, "e", 40., 40., 10., false)
        };
        let half = blend(std::slice::from_ref(&wide), &[], 0.5);
        assert_eq!((half[0].left, half[0].width), (40.75, 4.5));
        assert_eq!((half[0].top, half[0].size), (41.25, 7.5));
        assert_eq!(blend(&from, &to, 1.), to, "動き終えると消える字は残らない");
    }

    /// 形が変わったときだけ動き、動いている途中に戻されたら、その場から向きを変える。
    #[test]
    fn a_swap_starts_only_on_a_new_shape_and_turns_back_from_where_it_is() {
        let frame = (60., 60., 1.);
        let start = Instant::now();
        let mut swap = None;
        let (shown, moving) = Swap::show(&mut swap, plain(), frame, start, true);
        assert_eq!(
            (shown, moving),
            (plain(), false),
            "初めて置くときは動かさない"
        );
        // 色だけ変わっても（効いている間の角の名前の点灯など）動かさない。
        let recolored: Vec<_> = plain()
            .into_iter()
            .map(|i| Ink {
                tone: 1. - i.tone,
                ..i
            })
            .collect();
        let (shown, moving) = Swap::show(&mut swap, recolored.clone(), frame, start, true);
        assert_eq!((shown, moving), (recolored, false));
        // Shift: 動き出す。
        let (shown, moving) = Swap::show(&mut swap, shifted(), frame, start, true);
        assert!(moving);
        assert_eq!(find(&shown, "1").size, 22., "動き出しは元の見た目");
        let later = start + std::time::Duration::from_millis(Motion::Morph.duration_ms() / 2);
        let (mid, _) = Swap::show(&mut swap, shifted(), frame, later, true);
        let size = find(&mid, "1").size;
        assert!(11. < size && size < 22., "{size}");
        // 動いている途中も、色は描くときのテーマの色から求める（途中でテーマが変わっても古い色が混ざらない）。
        let theme = 0x445566ff;
        assert_eq!(find(&mid, "1").color(theme, theme), theme);
        // 途中で Shift を離す: 今の大きさから戻り始める。
        let (back, moving) = Swap::show(&mut swap, plain(), frame, later, true);
        assert!(moving);
        assert_eq!(find(&back, "1").size, size);
        let end = later + std::time::Duration::from_millis(Motion::Morph.duration_ms() + 1);
        assert_eq!(
            Swap::show(&mut swap, plain(), frame, end, true),
            (plain(), false)
        );
        // 大きさが変わったら（キーボードの種類の変更）動かさずに置き直す。
        let (shown, moving) = Swap::show(&mut swap, shifted(), (70., 70., 1.1), end, true);
        assert_eq!((shown, moving), (shifted(), false));
        // 動かさない設定（`animated` が偽）なら、すぐに行き先になる。
        let (shown, moving) = Swap::show(&mut swap, plain(), (70., 70., 1.1), end, false);
        assert_eq!((shown, moving), (plain(), false));
    }
}
