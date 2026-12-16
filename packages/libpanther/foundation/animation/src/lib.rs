//! アニメーション基盤。animato をラップし、呼び出し側は [`Motion`] と [`Animation`] のみを参照する。
//! 長さは `duration_ms`（durations.json 由来）、イージングは用途ごとに固定。

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use animato::{Easing, Tween, Update};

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
pub const PORTAL_MS: u64 = 250;

/// 非アクティブ要素のフェードアウトの長さ（ms）。知覚されにくい程度に緩やか。
// ponytail: 固定値。体感が合わなければここを調整する。
const FADE_MS: u64 = 1000;

/// 幅と中身の動きの時間差（表示時は幅が先行、非表示時は中身が先行）。動きを止めている間は [`lag`] が 0 を返す。
pub const LAG: Duration = Duration::from_millis(80);

thread_local! {
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// 動きを止める（このスレッドのみ）。真の間、すべての長さ（[`Motion::duration_ms`]、[`scaled`]）が 0 になり、
/// [`Animation`]・[`Transition`]・[`Pair`] は始めた時点で終わった状態になる。長さをこのクレートから受け取る動きは、
/// 呼び出し側が設定を見なくても止まる。フレームループのスレッドで、設定の値に合わせて呼ぶ。
pub fn set_reduced(on: bool) {
    REDUCED.set(on);
}

/// 動きを止めているか（[`set_reduced`]）。
pub fn reduced() -> bool {
    REDUCED.get()
}

/// 長さ `ms`（ミリ秒）を、動きを止めているなら 0 にして返す。[`Motion`] を通さない長さは、これを通す。
pub fn scaled(ms: u64) -> u64 {
    if reduced() { 0 } else { ms }
}

/// 開始から `elapsed` 経った時点の、長さ `ms`（ミリ秒）に対する進行度（0 以上。1 以上で終了）。動きを止めているなら、
/// 長さが 0 なので常に 1。長さを割る計算を自分で書かず、これを使う。
pub fn progress(elapsed: Duration, ms: u64) -> f32 {
    match scaled(ms) {
        0 => 1.0,
        ms => elapsed.as_secs_f32() * 1000.0 / ms as f32,
    }
}

/// 動きの間の待ち時間 `d`（段階的に出すときの間隔など）。動きを止めている間は 0。
pub fn scaled_duration(d: Duration) -> Duration {
    if reduced() { Duration::ZERO } else { d }
}

/// [`LAG`]。動きを止めている間は 0。
pub fn lag() -> Duration {
    if reduced() { Duration::ZERO } else { LAG }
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

/// 縦方向（オーバーシュートあり）と幅方向（オーバーシュートなし）のアニメーションの組。ボタンのスライドイン・スライドアウトに使用する。
pub struct Pair {
    rise: Animation,
    grow: Animation,
    /// 遅延側（表示時は `rise`、非表示時は `grow`）の残り待機時間（秒）。
    wait: f32,
    /// 待機中のフィールドが `rise` か（`false` なら `grow`）。
    rise_waits: bool,
}

impl Pair {
    /// `entering` が真の場合は幅が先に広がり、遅れて中身が表示される。偽の場合は中身が先に消え、遅れて幅が閉じる。
    pub fn new(from: f32, to: f32, rise: Motion, entering: bool) -> Self {
        let grow = if entering {
            Motion::Grow
        } else {
            Motion::Shrink
        };
        Self::with_grow(from, to, rise, grow, entering)
    }

    /// [`Self::new`] の幅方向の Motion を明示的に指定する変種。
    pub fn with_grow(from: f32, to: f32, rise: Motion, grow: Motion, entering: bool) -> Self {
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
    /// ページのプッシュ・ポップ・切り替え。緩急の強い ease-in-out（quint）。
    Page,
    /// 非アクティブ要素の緩やかなフェードアウト（ease-in-out。最長の duration）。
    Fade,
    /// ポータルで消える側。後ろへわずかに引いてから下へ抜ける（ease-in-back）。
    PortalOut,
    /// ポータルで現れる側。下から行き過ぎてから収まる（ease-out-back。PortalOut と同じ長さ）。
    PortalIn,
    /// 画面のドッキング・切り離し（磁石での吸着・離脱を含む）。即座に動き出し、わずかにオーバーシュートしてから収まる（ease-out-back）。
    Pop,
    /// イントロの背景の丸が、外から置き場所へ集まる（帯がロゴを横切るのと同じ circ の in-out に近い曲線）。
    /// ここから下の 4 つはウェブサイトのランディングページの演出（apps/web の bubbles.css、loadingTransition.ts、
    /// PageTransition.tsx）の写しで、長さと曲線をそろえる。
    Gather,
    /// イントロの背景の丸が、中央を軸に回り込む（行き過ぎない circ の out に近い曲線）。
    Orbit,
    /// イントロを終えたロゴが、置き場所へ移る。
    Settle,
    /// イントロの間に隠していた要素が、下から浮かび上がる。
    Rise,
}

impl Motion {
    /// この動きの長さ（ms）。動きを止めている間（[`set_reduced`]）は 0。
    pub fn duration_ms(self) -> u64 {
        scaled(self.nominal_ms())
    }

    /// 開始から `elapsed` 経った時点の進行度（[`progress`]）。
    pub fn progress(self, elapsed: Duration) -> f32 {
        progress(elapsed, self.nominal_ms())
    }

    /// 設定によらない、この動きの本来の長さ（ms）。
    pub const fn nominal_ms(self) -> u64 {
        match self {
            Motion::Return => duration_ms::QUICK,
            Motion::Enter | Motion::Exit | Motion::Move => duration_ms::NORMAL,
            Motion::SlideIn | Motion::SlideOut | Motion::Grow | Motion::Shrink => SLIDE_MS,
            Motion::Morph => duration_ms::SLOW,
            Motion::Page => PAGE_MS,
            Motion::Fade => FADE_MS,
            Motion::Hop | Motion::HopIn | Motion::Toggle => HOP_MS,
            Motion::Pop => POP_MS,
            Motion::PortalOut | Motion::PortalIn => PORTAL_MS,
            Motion::Gather => 1600,
            Motion::Orbit => 2250,
            Motion::Settle => 800,
            Motion::Rise => 400,
        }
    }

    /// 進行度 `p`（0..=1）にこの Motion のイージングを適用した値を返す。duration は呼び出し側が管理する（色の遷移や波紋など）。
    pub fn ease(self, p: f32) -> f32 {
        self.easing().apply(p)
    }

    fn easing(self) -> Easing {
        match self {
            Motion::Enter | Motion::Return | Motion::Grow | Motion::Hop | Motion::Toggle => {
                Easing::EaseOutCubic
            }
            Motion::Exit | Motion::Shrink => Easing::EaseInCubic,
            Motion::Move | Motion::Morph | Motion::HopIn | Motion::Fade => Easing::EaseInOutCubic,
            // 始点・終点ともに緩やかで、中間が速い強い緩急。
            Motion::Page => Easing::EaseInOutQuint,
            Motion::SlideIn | Motion::Pop | Motion::PortalIn => Easing::EaseOutBack,
            // SlideIn の逆再生（ease-in-back = 1 - ease-out-back(1 - t)）。
            Motion::SlideOut | Motion::PortalOut => Easing::EaseInBack,
            Motion::Gather => Easing::CubicBezier(0.85, 0.0, 0.15, 1.0),
            Motion::Orbit => Easing::CubicBezier(0.0, 0.55, 0.45, 1.0),
            Motion::Settle => Easing::EaseInOutCubic,
            Motion::Rise => Easing::EaseOutQuad,
        }
    }
}

/// `from` から `to` へ [`Motion`] の duration で遷移する値。毎フレーム [`Animation::advance`] に経過秒を渡す。
#[derive(Debug)]
pub struct Animation(Tween<f32>);

impl Animation {
    pub fn new(from: f32, to: f32, motion: Motion) -> Self {
        let ms = motion.duration_ms();
        let mut tween = Tween::new(from, to)
            .duration((ms as f32 / 1000.0).max(f32::EPSILON))
            .easing(motion.easing())
            .build();
        if ms == 0 {
            // 動きを止めているときは、始めた時点で終わらせる。
            tween.update(1.0);
        }
        Self(tween)
    }

    /// `dt` 秒分進め、現在の値を返す。
    pub fn advance(&mut self, dt: f32) -> f32 {
        self.0.update(dt);
        self.0.value()
    }

    pub fn value(&self) -> f32 {
        self.0.value()
    }

    pub fn is_done(&self) -> bool {
        self.0.is_complete()
    }
}

/// `Animation` と異なり毎フレームの `advance` が不要で、開始時刻と現在時刻から値を算出する。呼び出し側は `Instant::now()` を渡すだけでよい。
/// 遷移中（`at` の第 2 返り値が `true`）は毎フレームの再描画が必要。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    from: f32,
    to: f32,
    start: Option<(Instant, Motion)>,
}

impl Transition {
    pub const fn rest(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            start: None,
        }
    }

    /// 現在の値と、遷移中か否か。
    pub fn at(&self, now: Instant) -> (f32, bool) {
        let Some((start, motion)) = self.start else {
            return (self.to, false);
        };
        let p = motion.progress(now.saturating_duration_since(start));
        if p >= 1.0 {
            return (self.to, false);
        }
        (self.from + (self.to - self.from) * motion.ease(p), true)
    }

    /// 遷移先の値（遷移完了後は現在の値と一致する）。
    pub fn target(&self) -> f32 {
        self.to
    }

    /// 現在の値から `to` へ `motion` で遷移を開始する。遷移先が同一なら何もしない。`animated` が偽なら即座に完了する。
    pub fn go(&mut self, to: f32, motion: Motion, now: Instant, animated: bool) {
        if self.to == to {
            return;
        }
        let (cur, _) = self.at(now);
        *self = if animated && !reduced() && cur != to {
            Self {
                from: cur,
                to,
                start: Some((now, motion)),
            }
        } else {
            Self::rest(to)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_from_start_to_end() {
        let mut a = Animation::new(0.0, 1.0, Motion::Enter);
        assert_eq!(a.value(), 0.0);
        assert!(!a.is_done());
        let mid = a.advance(0.1);
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(a.advance(1.0), 1.0);
        assert!(a.is_done());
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

    #[test]
    fn transition_eases_and_snaps_without_motion() {
        use std::time::Duration;
        let now = Instant::now();
        let mut t = Transition::rest(1.0);
        t.go(0.0, Motion::Enter, now, true);
        let (v, moving) = t.at(now + Duration::from_millis(50));
        assert!(moving && v > 0.0 && v < 1.0, "{v}");
        assert_eq!(t.at(now + Duration::from_secs(1)), (0.0, false));
        t.go(1.0, Motion::Return, now, false);
        assert_eq!(t.at(now), (1.0, false));
    }

    /// 入りは幅が先に開いてから中身が出て、出は中身が先に消えてから幅が閉じる。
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

    /// 動きを止めると、長さを `animation` から受け取るものは、呼び出し側が何も知らなくても終わった状態になる。
    #[test]
    fn reduced_motion_ends_everything_that_takes_its_length_from_here() {
        assert_eq!(Motion::Enter.duration_ms(), duration_ms::NORMAL);
        set_reduced(true);
        assert_eq!(Motion::Enter.duration_ms(), 0);
        assert_eq!(Motion::Enter.nominal_ms(), duration_ms::NORMAL);
        assert_eq!((scaled(300), lag()), (0, Duration::ZERO));
        assert_eq!(scaled_duration(Duration::from_millis(30)), Duration::ZERO);
        assert_eq!(progress(Duration::ZERO, 300), 1.0);
        assert_eq!(Motion::Pop.progress(Duration::ZERO), 1.0);

        let a = Animation::new(0.0, 1.0, Motion::Morph);
        assert!(a.is_done() && a.value() == 1.0);
        let mut pair = Pair::new(0.0, 1.0, Motion::SlideIn, true);
        assert_eq!(pair.advance(0.0), Slide::SHOWN);
        assert!(pair.is_done());

        // `animated` が真でも、始まらない。動いている途中のものも、止めた時点で終わる。
        let now = Instant::now();
        let mut t = Transition::rest(0.0);
        t.go(1.0, Motion::Enter, now, true);
        assert_eq!(t.at(now), (1.0, false));
        set_reduced(false);
        t.go(0.0, Motion::Enter, now, true);
        assert!(t.at(now + Duration::from_millis(50)).1);
        set_reduced(true);
        assert_eq!(t.at(now + Duration::from_millis(50)), (0.0, false));

        // 解除すれば、また動く。
        set_reduced(false);
        let mut t = Transition::rest(0.0);
        t.go(1.0, Motion::Enter, now, true);
        assert!(t.at(now + Duration::from_millis(50)).1);
        assert!(progress(Duration::from_millis(150), 300) < 1.0);
    }
}
