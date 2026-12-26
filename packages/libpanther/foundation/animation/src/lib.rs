//! アニメーションの仕組み。`animato` をラップし、長さとイージングのペア（[`Curve`]）に沿って値を動かす。
//! 長さやイージングの値は持たない。どのアニメーションにどの値を使うかは、呼び出し側が決める。

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use animato::{Easing, Tween, Update};

thread_local! {
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

/// アニメーションを無効化する（このスレッドのみ）。`true` の間、すべての再生時間（[`Curve::duration_ms`]、[`scaled`]）が0になり、
/// [`Animation`]・[`Transition`] は開始時点で完了状態になる。再生時間をこのクレートから受け取るアニメーションは、
/// 呼び出し側が設定を参照しなくても停止する。フレームループのスレッドで、設定値に合わせて呼ぶ。
pub fn set_reduced(on: bool) {
    REDUCED.set(on);
}

/// 動きを止めているか（[`set_reduced`]）。
pub fn reduced() -> bool {
    REDUCED.get()
}

/// 再生時間 `ms`（ミリ秒）を、アニメーション無効時は0にして返す。[`Curve`] を通さない再生時間は、これを通す。
pub fn scaled(ms: u64) -> u64 {
    if reduced() { 0 } else { ms }
}

/// 開始から `elapsed` 経過時点の、再生時間 `ms`（ミリ秒）に対する進行度（0以上。1以上で完了）。アニメーション無効時は、
/// 再生時間が0なので常に1。除算を直接書かず、これを使う。
pub fn progress(elapsed: Duration, ms: u64) -> f32 {
    match scaled(ms) {
        0 => 1.0,
        ms => elapsed.as_secs_f32() * 1000.0 / ms as f32,
    }
}

/// アニメーション間の待機時間 `d`（段階的に表示する際の間隔など）。アニメーション無効時は0。
pub fn scaled_duration(d: Duration) -> Duration {
    if reduced() { Duration::ZERO } else { d }
}

/// イージング。名前の由来と形は https://easings.net を参照する。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ease {
    OutQuad,
    OutCubic,
    InCubic,
    #[default]
    InOutCubic,
    InOutQuint,
    /// わずかに行き過ぎてから収まる。
    OutBack,
    /// わずかに引いてから動き出す（[`Ease::OutBack`] の逆再生）。
    InBack,
    /// 3次ベジェ曲線（CSS の `cubic-bezier` と同じ4つの値）。
    Bezier(f32, f32, f32, f32),
}

impl From<Ease> for Easing {
    fn from(ease: Ease) -> Self {
        match ease {
            Ease::OutQuad => Easing::EaseOutQuad,
            Ease::OutCubic => Easing::EaseOutCubic,
            Ease::InCubic => Easing::EaseInCubic,
            Ease::InOutCubic => Easing::EaseInOutCubic,
            Ease::InOutQuint => Easing::EaseInOutQuint,
            Ease::OutBack => Easing::EaseOutBack,
            Ease::InBack => Easing::EaseInBack,
            Ease::Bezier(x1, y1, x2, y2) => Easing::CubicBezier(x1, y1, x2, y2),
        }
    }
}

/// 1つのアニメーションの再生時間とイージング。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    ms: u64,
    ease: Ease,
}

impl Curve {
    /// 再生時間 `ms`（ミリ秒）とイージング `ease` のアニメーション。
    pub const fn new(ms: u64, ease: Ease) -> Self {
        Self { ms, ease }
    }

    /// このアニメーションの再生時間（ms）。アニメーション無効時（[`set_reduced`]）は0。
    pub fn duration_ms(self) -> u64 {
        scaled(self.ms)
    }

    /// 設定によらない、この動きの本来の長さ（ms）。
    pub const fn nominal_ms(self) -> u64 {
        self.ms
    }

    /// 開始から `elapsed` 経った時点の進行度（[`progress`]）。
    pub fn progress(self, elapsed: Duration) -> f32 {
        progress(elapsed, self.ms)
    }

    /// 進行度 `p`（0..=1）にイージングを適用した値を返す。再生時間は呼び出し側が管理する（色の遷移や波紋など）。
    pub fn ease(self, p: f32) -> f32 {
        Easing::from(self.ease).apply(p)
    }
}

/// 特徴のない控えめな動き。
impl Default for Curve {
    fn default() -> Self {
        Self::new(200, Ease::default())
    }
}

/// `from` から `to` へ [`Curve`] に沿って遷移する値。毎フレーム [`Animation::advance`] に経過秒を渡す。
#[derive(Debug)]
pub struct Animation(Tween<f32>);

impl Animation {
    pub fn new(from: f32, to: f32, curve: impl Into<Curve>) -> Self {
        let curve = curve.into();
        let ms = curve.duration_ms();
        let mut tween = Tween::new(from, to)
            .duration((ms as f32 / 1000.0).max(f32::EPSILON))
            .easing(Easing::from(curve.ease))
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
/// 遷移中（`at` の第2返り値が `true`）は毎フレームの再描画が必要。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    from: f32,
    to: f32,
    start: Option<(Instant, Curve)>,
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
        let Some((start, curve)) = self.start else {
            return (self.to, false);
        };
        let p = curve.progress(now.saturating_duration_since(start));
        if p >= 1.0 {
            return (self.to, false);
        }
        (self.from + (self.to - self.from) * curve.ease(p), true)
    }

    /// 遷移先の値（遷移完了後は現在の値と一致する）。
    pub fn target(&self) -> f32 {
        self.to
    }

    /// 現在の値から `to` へ `curve` で遷移を開始する。遷移先が同一なら何もしない。`animated` が `false` なら即座に完了する。
    pub fn go(&mut self, to: f32, curve: impl Into<Curve>, now: Instant, animated: bool) {
        if self.to == to {
            return;
        }
        let (cur, _) = self.at(now);
        *self = if animated && !reduced() && cur != to {
            Self {
                from: cur,
                to,
                start: Some((now, curve.into())),
            }
        } else {
            Self::rest(to)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: Curve = Curve::new(200, Ease::OutCubic);
    const SPRING: Curve = Curve::new(300, Ease::OutBack);

    #[test]
    fn runs_from_start_to_end() {
        let mut a = Animation::new(0.0, 1.0, OUT);
        assert_eq!(a.value(), 0.0);
        assert!(!a.is_done());
        let mid = a.advance(0.1);
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(a.advance(1.0), 1.0);
        assert!(a.is_done());
    }

    #[test]
    fn back_overshoots_and_settles() {
        let mut a = Animation::new(0.0, 1.0, SPRING);
        let max = (0..40).map(|_| a.advance(0.01)).fold(0.0, f32::max);
        assert!(max > 1.0, "{max}");
        assert_eq!(a.value(), 1.0);
    }

    #[test]
    fn transition_eases_and_snaps_without_motion() {
        use std::time::Duration;
        let now = Instant::now();
        let mut t = Transition::rest(1.0);
        t.go(0.0, OUT, now, true);
        let (v, moving) = t.at(now + Duration::from_millis(50));
        assert!(moving && v > 0.0 && v < 1.0, "{v}");
        assert_eq!(t.at(now + Duration::from_secs(1)), (0.0, false));
        t.go(1.0, OUT, now, false);
        assert_eq!(t.at(now), (1.0, false));
    }

    /// 動きを止めると、長さを `animation` から受け取るものは、呼び出し側が何も知らなくても終わった状態になる。
    #[test]
    fn reduced_motion_ends_everything_that_takes_its_length_from_here() {
        assert_eq!(OUT.duration_ms(), 200);
        set_reduced(true);
        assert_eq!(OUT.duration_ms(), 0);
        assert_eq!(OUT.nominal_ms(), 200);
        assert_eq!(scaled(300), 0);
        assert_eq!(scaled_duration(Duration::from_millis(30)), Duration::ZERO);
        assert_eq!(progress(Duration::ZERO, 300), 1.0);
        assert_eq!(SPRING.progress(Duration::ZERO), 1.0);

        let a = Animation::new(0.0, 1.0, SPRING);
        assert!(a.is_done() && a.value() == 1.0);

        // `animated` が `true` でも開始しない。遷移途中のものも、無効化した時点で完了する。
        let now = Instant::now();
        let mut t = Transition::rest(0.0);
        t.go(1.0, OUT, now, true);
        assert_eq!(t.at(now), (1.0, false));
        set_reduced(false);
        t.go(0.0, OUT, now, true);
        assert!(t.at(now + Duration::from_millis(50)).1);
        set_reduced(true);
        assert_eq!(t.at(now + Duration::from_millis(50)), (0.0, false));

        // 解除すれば、また動く。
        set_reduced(false);
        let mut t = Transition::rest(0.0);
        t.go(1.0, OUT, now, true);
        assert!(t.at(now + Duration::from_millis(50)).1);
        assert!(progress(Duration::from_millis(150), 300) < 1.0);
    }
}
