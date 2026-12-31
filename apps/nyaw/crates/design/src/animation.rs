//! nyaw のアニメーション。用途ごとの再生時間とイージング（[`Motion`]）を定める。値を補間する仕組みは Panther の `animation` が持つ。
//! 再生時間は `duration_ms`（`durations.json` 由来）、イージングは用途ごとに定め、選択中のテーマで上書きできる。

use std::time::Duration;

pub use ::animation::{
    Animation, Curve, Ease, Transition, progress, reduced, scaled, scaled_duration, set_reduced,
};

include!(concat!(env!("OUT_DIR"), "/duration_ms.rs"));

/// ボタンのスライドイン・スライドアウトの長さ（ms）。
const SLIDE_MS: u64 = 350;

/// サイドバーのインジケーター表示・非表示の長さ（ms）。
const HOP_MS: u64 = 300;

/// ページ遷移（プッシュ・ポップ・切り替え）の長さ（ms）。
const PAGE_MS: u64 = 300;

/// 画面のドッキング・切り離し時の長さ（ms）。
const POP_MS: u64 = 300;
/// ポータル（手とダッシュボードの切り替え）の消える側・現れる側それぞれの長さ（ms）。合わせて 0.5 秒。
const PORTAL_MS: u64 = 250;

/// 非アクティブ要素のフェードアウトの長さ（ms）。知覚されにくい程度に緩やか。
// ponytail: 固定値。体感が合わなければここを調整する。
const FADE_MS: u64 = 1000;

/// 幅と子要素のアニメーションの時間差（表示時は幅が先行、非表示時は子要素が先行）。アニメーション無効時は [`lag`] が0を返す。
pub(crate) const LAG: Duration = Duration::from_millis(80);

/// `LAG`。アニメーション無効時は0。
pub fn lag() -> Duration {
    scaled_duration(LAG)
}

/// ボタンの表示度合い。`rise`（縦方向のオフセットと透明度。オーバーシュートあり）と `grow`（幅。オーバーシュートなし）が独立に遷移する。1.0 で完全表示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    pub rise: f32,
    pub grow: f32,
}

impl Slide {
    pub const GONE: Self = Self {
        rise: 0.0,
        grow: 0.0,
    };
    pub const SHOWN: Self = Self {
        rise: 1.0,
        grow: 1.0,
    };
}

/// 縦方向（オーバーシュートあり）と幅方向（オーバーシュートなし）のアニメーションのペア。ボタンのスライドイン・スライドアウトに使用する。
#[cfg(any(feature = "gpui", test))]
pub(crate) struct Pair {
    rise: Animation,
    grow: Animation,
    /// 遅延側（表示時は `rise`、非表示時は `grow`）の残り待機時間（秒）。
    wait: f32,
    /// 待機中のフィールドが `rise` か（`false` なら `grow`）。
    rise_waits: bool,
}

#[cfg(any(feature = "gpui", test))]
impl Pair {
    /// `entering` が `true` の場合は幅が先に広がり、遅れて子要素が表示される。`false` の場合は子要素が先に消え、遅れて幅が閉じる。
    #[cfg(test)]
    fn new(from: f32, to: f32, rise: Motion, entering: bool) -> Self {
        let grow = if entering {
            Motion::Grow
        } else {
            Motion::Shrink
        };
        Self::with_grow(from, to, rise, grow, entering)
    }

    /// `Self::new` の幅方向の Motion を明示的に指定する変種。
    pub(crate) fn with_grow(
        from: f32,
        to: f32,
        rise: Motion,
        grow: Motion,
        entering: bool,
    ) -> Self {
        Self {
            rise: Animation::new(from, to, rise),
            grow: Animation::new(from, to, grow),
            wait: lag().as_secs_f32(),
            rise_waits: entering,
        }
    }

    pub fn advance(&mut self, dt: f32) -> Slide {
        let late = dt.min(self.wait);
        self.wait -= late;
        let (rise_dt, grow_dt) = if self.rise_waits {
            (dt - late, dt)
        } else {
            (dt, dt - late)
        };
        Slide {
            rise: self.rise.advance(rise_dt),
            grow: self.grow.advance(grow_dt),
        }
    }

    pub fn is_done(&self) -> bool {
        self.rise.is_done() && self.grow.is_done()
    }
}

/// 動きの用途。長さとイージングが一意に定まる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// 出現。緩やかに着地する（ease-out）。
    Enter,
    /// 退出。Enter の逆再生（同じ長さで ease-in）。
    Exit,
    /// 復帰。Exit と同じ長さで、終端が緩やかに着地する（ease-out）。
    Return,
    /// 位置・明度など値の遷移（ease-in-out）。
    Move,
    /// 移動と寸法変化を伴う形状遷移（ease-in-out。段階が多いため最長の duration）。
    Morph,
    /// ボタンのスライドイン。わずかにオーバーシュートしてから収まる（ease-out-back）。
    SlideIn,
    /// ボタンのスライドアウト。SlideIn の逆動作で、わずかに引いてから退出する（ease-in-back。SlideIn と同じ長さ）。
    SlideOut,
    /// ボタンの幅の拡張。オーバーシュートなしで即座に動き出し、滑らかに停止する（ease-out。SlideIn と同じ長さ）。
    Grow,
    /// ボタンの幅の縮小。Grow の逆再生（ease-in。同じ長さ）。
    Shrink,
    /// 選択インジケーターの退出。即座に動き出し、オーバーシュートなしで停止する（ease-out）。
    Hop,
    /// 選択インジケーターの出現。緩やかに動き出し、オーバーシュートなしで停止する（ease-in-out。Hop と同じ長さ）。
    HopIn,
    /// トグルスイッチのノブ移動。オーバーシュートなしで滑らかに停止する（ease-out）。
    Toggle,
    /// ページのプッシュ・ポップ・切り替え。イージングの強い ease-in-out（quint）。
    Page,
    /// 非アクティブ要素の緩やかなフェードアウト（ease-in-out。最長の duration）。
    Fade,
    /// ポータルで消える側。後ろへわずかに引いてから下へ抜ける（ease-in-back）。
    PortalOut,
    /// ポータルで現れる側。下から行き過ぎてから収まる（ease-out-back。PortalOut と同じ長さ）。
    PortalIn,
    /// 画面のドッキング・切り離し（磁石での吸着・離脱を含む）。即座に動き出し、わずかにオーバーシュートしてから収まる（ease-out-back）。
    Pop,
    /// イントロの背景の円が、外から配置先へ集まる（帯がロゴを横切るのと同じ circ の in-out に近い曲線）。
    /// ここから下の4つはウェブサイトのランディングページの演出（`apps/web` の `bubbles.css`、`loadingTransition.ts`、
    /// `PageTransition.tsx`）の写しで、再生時間と曲線を統一する。
    Gather,
    /// イントロの背景の円が、中央を軸に回り込む（行き過ぎない circ の out に近い曲線）。
    Orbit,
    /// イントロを終えたロゴが、配置先へ移動する。
    Settle,
    /// イントロの間に隠していた要素が、下や上から動きながら浮かび上がる。
    Rise,
    Caret,
    Control,
    Ripple,
    Theme,
}

thread_local! {
    static TOOLTIP_FRAMES: std::cell::RefCell<Vec<[f32;3]>> = const { std::cell::RefCell::new(Vec::new()) };
    static OVERRIDES: std::cell::RefCell<Vec<(Motion, Curve)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 軽減設定と同じく UI スレッドに適用。テーマを外すときは空にする。
pub fn set_curves(curves: &[(Motion, Curve)], frames: &[[f32; 3]]) {
    TOOLTIP_FRAMES.with_borrow_mut(|active| {
        active.clear();
        active.extend_from_slice(frames);
    });
    OVERRIDES.with_borrow_mut(|active| {
        active.clear();
        active.extend_from_slice(curves);
    });
}

/// 等間隔のサンプルを描画時の進行度で補間する（幅、高さ、不透明度）。
pub fn tooltip_frame(progress: f32) -> Option<[f32; 3]> {
    TOOLTIP_FRAMES.with_borrow(|frames| {
        let last = frames.len().checked_sub(1)?;
        let at = progress.clamp(0., 1.) * last as f32;
        let i = at as usize;
        let (a, b) = (frames[i], frames[(i + 1).min(last)]);
        Some(std::array::from_fn(|j| a[j] + (b[j] - a[j]) * at.fract()))
    })
}

impl Motion {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Enter" => Self::Enter,
            "Exit" => Self::Exit,
            "Return" => Self::Return,
            "Move" => Self::Move,
            "Morph" => Self::Morph,
            "SlideIn" => Self::SlideIn,
            "SlideOut" => Self::SlideOut,
            "Grow" => Self::Grow,
            "Shrink" => Self::Shrink,
            "Hop" => Self::Hop,
            "HopIn" => Self::HopIn,
            "Toggle" => Self::Toggle,
            "Page" => Self::Page,
            "Fade" => Self::Fade,
            "PortalOut" => Self::PortalOut,
            "PortalIn" => Self::PortalIn,
            "Pop" => Self::Pop,
            "Gather" => Self::Gather,
            "Orbit" => Self::Orbit,
            "Settle" => Self::Settle,
            "Rise" => Self::Rise,
            "Caret" => Self::Caret,
            "Control" => Self::Control,
            "Ripple" => Self::Ripple,
            "Theme" => Self::Theme,
            _ => return None,
        })
    }

    /// 再生時間とイージング。
    pub fn curve(self) -> Curve {
        if let Some(curve) =
            OVERRIDES.with_borrow(|list| list.iter().find(|(m, _)| *m == self).map(|(_, c)| *c))
        {
            return curve;
        }
        let ms = match self {
            Motion::Caret | Motion::Return => duration_ms::QUICK,
            Motion::Control | Motion::Enter | Motion::Exit | Motion::Move => duration_ms::NORMAL,
            Motion::SlideIn | Motion::SlideOut | Motion::Grow | Motion::Shrink => SLIDE_MS,
            Motion::Theme | Motion::Ripple | Motion::Morph => duration_ms::SLOW,
            Motion::Page => PAGE_MS,
            Motion::Fade => FADE_MS,
            Motion::Hop | Motion::HopIn | Motion::Toggle => HOP_MS,
            Motion::Pop => POP_MS,
            Motion::PortalOut | Motion::PortalIn => PORTAL_MS,
            Motion::Gather => 1600,
            Motion::Orbit => 2250,
            Motion::Settle => 800,
            Motion::Rise => 400,
        };
        let ease = match self {
            Motion::Control
            | Motion::Ripple
            | Motion::Theme
            | Motion::Enter
            | Motion::Return
            | Motion::Grow
            | Motion::Hop
            | Motion::Toggle => Ease::OutCubic,
            Motion::Exit | Motion::Shrink => Ease::InCubic,
            Motion::Caret
            | Motion::Move
            | Motion::Morph
            | Motion::HopIn
            | Motion::Fade
            | Motion::Settle => Ease::InOutCubic,
            // 始点・終点ともに緩やかで、中間が速い強いイージング。
            Motion::Page => Ease::InOutQuint,
            Motion::SlideIn | Motion::Pop | Motion::PortalIn => Ease::OutBack,
            // SlideIn の逆再生（ease-in-back = 1 - ease-out-back(1 - t)）。
            Motion::SlideOut | Motion::PortalOut => Ease::InBack,
            Motion::Gather => Ease::Bezier(0.85, 0.0, 0.15, 1.0),
            Motion::Orbit => Ease::Bezier(0.0, 0.55, 0.45, 1.0),
            Motion::Rise => Ease::OutQuad,
        };
        Curve::new(ms, ease)
    }

    /// このアニメーションの再生時間（ms）。アニメーション無効時（[`set_reduced`]）は0。
    pub fn duration_ms(self) -> u64 {
        self.curve().duration_ms()
    }

    /// 開始から `elapsed` 経った時点の進行度（[`progress`]）。
    pub fn progress(self, elapsed: Duration) -> f32 {
        self.curve().progress(elapsed)
    }

    /// 進行度 `p`（0..=1）にイージングを適用した値を返す。再生時間は呼び出し側が管理する（色の遷移や波紋など）。
    pub fn ease(self, p: f32) -> f32 {
        self.curve().ease(p)
    }
}

impl From<Motion> for Curve {
    fn from(motion: Motion) -> Self {
        motion.curve()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_motion_respects_reduced_motion_and_resets() {
        let old = Motion::Enter.curve();
        set_curves(
            &[(Motion::Enter, Curve::new(333, Ease::OutQuad))],
            &[[0.9, 0.9, 0.0], [1., 1., 1.]],
        );
        assert_eq!(Motion::Enter.duration_ms(), 333);
        assert_eq!(tooltip_frame(0.5), Some([0.95, 0.95, 0.5]));
        set_reduced(true);
        assert_eq!(Motion::Enter.duration_ms(), 0);
        set_reduced(false);
        set_curves(&[], &[]);
        assert_eq!(Motion::Enter.curve(), old);
        assert_eq!(tooltip_frame(0.5), None);
    }

    #[test]
    fn slide_overshoots_both_ways_and_settles() {
        let (mut i, mut o) = (
            Animation::new(0.0, 1.0, Motion::SlideIn),
            Animation::new(1.0, 0.0, Motion::SlideOut),
        );
        let (mut max_in, mut max_out) = (0.0f32, 0.0f32);
        for _ in 0..100 {
            max_in = max_in.max(i.advance(0.01));
            max_out = max_out.max(o.advance(0.01));
        }
        assert!(max_in > 1.0, "入りは行き過ぎる: {max_in}");
        assert!(max_out > 1.0, "出は一度引く: {max_out}");
        assert_eq!((i.value(), o.value()), (1.0, 0.0));
    }

    #[test]
    fn hop_settles_without_overshoot() {
        let mut a = Animation::new(0.0, 1.0, Motion::Hop);
        let mut max = 0.0f32;
        for _ in 0..100 {
            max = max.max(a.advance(0.01));
        }
        assert!(max <= 1.0, "行き過ぎない: {max}");
        assert_eq!(a.value(), 1.0);
        assert_eq!(Motion::Hop.duration_ms(), 300);
        let mut a = Animation::new(0.0, 1.0, Motion::HopIn);
        let mut max = 0.0f32;
        for _ in 0..100 {
            max = max.max(a.advance(0.01));
        }
        assert!(max <= 1.0, "出るときも行き過ぎない: {max}");
        assert_eq!(a.value(), 1.0);
    }

    #[test]
    fn toggle_never_overshoots() {
        let mut a = Animation::new(0.0, 1.0, Motion::Toggle);
        let mut max = 0.0f32;
        for _ in 0..100 {
            max = max.max(a.advance(0.01));
        }
        assert!(max <= 1.0, "{max}");
    }

    #[test]
    fn grow_never_overshoots() {
        let (mut i, mut o) = (
            Animation::new(0.0, 1.0, Motion::Grow),
            Animation::new(1.0, 0.0, Motion::Shrink),
        );
        for _ in 0..100 {
            let (a, b) = (i.advance(0.005), o.advance(0.005));
            assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b));
        }
        assert_eq!((i.value(), o.value()), (1.0, 0.0));
    }

    #[test]
    fn pop_overshoots_and_settles() {
        let mut a = Animation::new(0.0, 1.0, Motion::Pop);
        let max = (0..40).map(|_| a.advance(0.01)).fold(0.0, f32::max);
        assert!(max > 1.0, "{max}");
        assert_eq!(a.value(), 1.0);
    }

    #[test]
    fn slide_takes_350_ms() {
        assert_eq!(Motion::SlideIn.duration_ms(), 350);
        assert_eq!(Motion::SlideOut.duration_ms(), 350);
        assert_eq!(Motion::Grow.duration_ms(), 350);
    }

    /// 出は入りの逆再生: 同じ長さで、時間を裏返した値になる。
    #[test]
    fn out_is_in_played_backwards() {
        for (i, o) in [
            (Motion::Enter, Motion::Exit),
            (Motion::SlideIn, Motion::SlideOut),
            (Motion::Grow, Motion::Shrink),
        ] {
            assert_eq!(i.duration_ms(), o.duration_ms());
            for k in 0..=10 {
                let t = k as f32 / 10.0;
                assert!(
                    (o.ease(t) - (1.0 - i.ease(1.0 - t))).abs() < 1e-5,
                    "{i:?} {t}"
                );
            }
        }
    }

    /// 表示時は幅が先に開いてから子要素が出現し、非表示時は子要素が先に消えてから幅が閉じる。
    #[test]
    fn width_leads_when_entering_and_trails_when_leaving() {
        let early = LAG.as_secs_f32() / 2.0;
        let mut enter = Pair::new(0.0, 1.0, Motion::SlideIn, true);
        let s = enter.advance(early);
        assert!(s.grow > 0.0 && s.rise == 0.0, "{s:?}");
        let mut leave = Pair::new(1.0, 0.0, Motion::SlideOut, false);
        let s = leave.advance(early);
        assert!(s.grow == 1.0 && s.rise != 1.0, "{s:?}");
    }

    #[test]
    fn reduced_motion_ends_a_pair_at_once() {
        set_reduced(true);
        assert_eq!((Motion::Enter.duration_ms(), lag()), (0, Duration::ZERO));
        let mut pair = Pair::new(0.0, 1.0, Motion::SlideIn, true);
        assert_eq!(pair.advance(0.0), Slide::SHOWN);
        assert!(pair.is_done());
        set_reduced(false);
        assert_eq!(Motion::Enter.duration_ms(), duration_ms::NORMAL);
    }
}
