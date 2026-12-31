//! 最初の画面のイントロの進み方。ウェブサイトのランディングページを最初に開いたとき（`apps/web/src/layout/Loading.tsx`）と
//! 同じ順で進める。
//!
//! 1. ロゴのイントロを画面の中央で再生する。ほかの要素は隠し、操作も受け付けない。
//! 2. ワイプの中間で丸が見えるように、背景の丸のイントロを始める。
//!    右耳が動く0.5秒前から、背景色が通常のテーマのカードの色から、中央から広がる円でブランド化されたテーマの色へ、円と同じイージングで1秒かけて
//!    塗り替わる（サイトの `apps/web/src/styles.css` の `.brand-wipe`。`wipe.rs`）。円は、ブランドの色になった側にだけ見える。
//! 3. 円が全部入ったら（ロゴの再生はそれより先に終わる）、ロゴを配置位置へ移しながら、ほかの要素を浮かび上がらせる。
//!    ロゴの下のメッセージは下から上へ、下の帯（電源、言語の選択、「次へ」）は上から下へ動いて入る。
//!
//! 隠すのは最初の1回だけ。ほかの画面から戻ったときは、サイトで別のページから戻ったときと同じく、ロゴと円だけが
//! 配置位置でイントロを再試行する。

use std::time::{Duration, Instant};

use design::animation::Motion;
use design::{IntroWatch, RIGHT_EAR_FRAME};

use crate::bubbles;

/// ロゴのイントロのフレームレート（`assets/animations/logo-full`）。
const LOGO_FRAME_RATE: f64 = 60.0;

/// 1回の描画の時点の進み具合。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// 背景の円のイントロを始める時刻。ロゴを読み込む間は `None`。
    pub bubbles: Option<Instant>,
    /// 背景色の塗り替えで広がった円の大きさ（0は通常のテーマのカードの色のまま、1は四隅まで届いて全部ブランドの色）。
    /// 円と一緒に0から1へ進む。イントロを始める前は0。最初のイントロを終えたあとは1。
    pub brand: f32,
    /// ロゴが画面の中央から配置位置へ移った割合（1が配置位置）。
    pub settle: f32,
    /// ほかの要素の現れ具合（1で現れ終えている）。
    pub reveal: f32,
    /// ほかの要素を隠している間。押させず、円も操作に応えさせない。
    pub hidden: bool,
    /// ロゴかほかの要素が動いている（毎フレーム再描画する）。
    pub moving: bool,
}

/// イントロの状態。
#[derive(Default)]
pub struct Intro {
    /// ロゴの部品が書く状況。
    pub logo: IntroWatch,
    /// 最初のイントロを終えた。
    shown: bool,
    /// ロゴを読み込めなかったときに、丸を始めてほかの要素を出した時刻。
    fallback: Option<Instant>,
}

/// ロゴを始めてから、丸を始めるまで。
fn sweep() -> Duration {
    Duration::from_secs_f64(RIGHT_EAR_FRAME / LOGO_FRAME_RATE)
        - Duration::from_millis(Motion::Gather.duration_ms()) / 2
        - Duration::from_millis(300)
}

impl Intro {
    /// `now` の進み具合。動きのないとき（`animated` が `false`。テスト）は、終えた状態。
    pub fn stage(&mut self, now: Instant, animated: bool) -> Stage {
        let status = self.logo.get();
        if status.failed {
            self.fallback.get_or_insert(now);
        }
        // ロゴを読み込めなければ、静止画のロゴのまま、丸とほかの要素をすぐに始める
        let bubbles = self
            .fallback
            .or_else(|| status.started.map(|at| at + sweep()));
        // 塗り替えを見せるのは最初のイントロだけ。ほかの画面から戻ったときは、はじめからブランドの色にする
        let brand = if animated && !self.shown {
            self.fallback
                .or_else(|| {
                    status.started.map(|at| {
                        at + Duration::from_secs_f64(RIGHT_EAR_FRAME / LOGO_FRAME_RATE)
                            - Duration::from_millis(500)
                    })
                })
                .and_then(|at| now.checked_duration_since(at))
                .map_or(0.0, design::intro_wipe)
        } else {
            1.0
        };
        self.shown |= !animated;
        let done = Stage {
            bubbles,
            brand,
            settle: 1.0,
            reveal: 1.0,
            hidden: false,
            moving: false,
        };
        if self.shown {
            return done;
        }
        let reveal_at = self
            .fallback
            .or_else(|| bubbles.map(|at| at + bubbles::entrance()));
        let Some(since) = reveal_at.and_then(|at| now.checked_duration_since(at)) else {
            return Stage {
                settle: 0.0,
                reveal: 0.0,
                hidden: true,
                // 始まる時刻を待つ間も、円が毎フレーム再描画する
                moving: false,
                ..done
            };
        };
        let progress = |motion: Motion| {
            let p = motion.progress(since);
            motion.ease(p.min(1.0))
        };
        let settled = since.as_millis() >= u128::from(Motion::Settle.duration_ms());
        self.shown = settled;
        Stage {
            // 静止画のロゴは、はじめから配置位置にある
            settle: if status.failed {
                1.0
            } else {
                progress(Motion::Settle)
            },
            reveal: progress(Motion::Rise),
            moving: !settled,
            ..done
        }
    }

    /// 最初の画面を置き直す前に呼ぶ。ロゴと円は、読み込みからイントロを再実行する。
    pub fn replay(&mut self) {
        self.logo.set(Default::default());
        self.fallback = None;
    }
}

#[cfg(test)]
mod tests {
    use design::IntroStatus;

    use super::*;

    fn started(intro: &Intro, at: Instant) {
        intro.logo.set(IntroStatus {
            started: Some(at),
            ..Default::default()
        });
    }

    #[test]
    fn the_rest_waits_for_the_logo_and_the_bubbles() {
        let t0 = Instant::now();
        let mut intro = Intro::default();
        let loading = intro.stage(t0, true);
        assert!(loading.hidden && loading.bubbles.is_none() && loading.reveal == 0.0);

        started(&intro, t0);
        let bubbles = t0 + sweep();
        let end = bubbles + bubbles::entrance();
        // ロゴのイントロ（3秒）が終わっても、円が入り終えるまでは隠したまま
        assert!(end > t0 + Duration::from_secs(3));
        let waiting = intro.stage(end - Duration::from_millis(1), true);
        assert_eq!(waiting.bubbles, Some(bubbles));
        assert!(waiting.hidden && waiting.settle == 0.0);

        let rising = intro.stage(end + Duration::from_millis(200), true);
        assert!(!rising.hidden && rising.moving);
        assert!(rising.reveal > 0.0 && rising.reveal < 1.0);
        assert!(rising.settle > 0.0 && rising.settle < 1.0);

        let done = intro.stage(end + Duration::from_secs(1), true);
        assert!(!done.hidden && !done.moving);
        assert_eq!((done.settle, done.reveal), (1.0, 1.0));
    }

    #[test]
    fn the_brand_wipe_is_halfway_at_the_right_ear_twitch() {
        let t0 = Instant::now();
        let mut intro = Intro::default();
        assert_eq!(intro.stage(t0, true).brand, 0.0);
        started(&intro, t0);
        let sweep_at = t0 + Duration::from_millis(900);
        assert_eq!(intro.stage(t0, true).bubbles, Some(sweep_at));
        assert_eq!(
            intro.stage(t0 + Duration::from_millis(1500), true).brand,
            0.0
        );
        let mid = intro.stage(t0 + Duration::from_secs(2), true).brand;
        assert!((mid - 0.5).abs() < 0.001);
        let end = t0 + Duration::from_millis(2500);
        assert!(intro.stage(t0 + Duration::from_millis(2400), true).brand < 1.0);
        assert_eq!(intro.stage(end, true).brand, 1.0);
        // 動きのないときは、はじめからブランド化されたテーマ
        assert_eq!(Intro::default().stage(t0, false).brand, 1.0);
    }

    /// 塗り替えを見せるのは最初のイントロだけ。戻ったときは、はじめからブランドの色。
    #[test]
    fn coming_back_does_not_wipe_again() {
        let t0 = Instant::now();
        let mut intro = Intro::default();
        started(&intro, t0);
        intro.stage(t0 + Duration::from_secs(10), true);
        intro.replay();
        assert_eq!(intro.stage(t0 + Duration::from_secs(20), true).brand, 1.0);
        started(&intro, t0 + Duration::from_secs(20));
        assert_eq!(intro.stage(t0 + Duration::from_secs(21), true).brand, 1.0);
    }

    #[test]
    fn coming_back_replays_without_hiding_the_rest() {
        let t0 = Instant::now();
        let mut intro = Intro::default();
        started(&intro, t0);
        intro.stage(t0 + Duration::from_secs(10), true);
        intro.replay();
        let again = intro.stage(t0 + Duration::from_secs(20), true);
        assert!(!again.hidden && again.bubbles.is_none());
        assert_eq!((again.settle, again.reveal), (1.0, 1.0));
        started(&intro, t0 + Duration::from_secs(20));
        let playing = intro.stage(t0 + Duration::from_secs(21), true);
        assert_eq!(
            playing.bubbles,
            Some(t0 + Duration::from_secs(20) + sweep())
        );
    }

    #[test]
    fn a_logo_that_cannot_load_does_not_keep_the_rest_hidden() {
        let t0 = Instant::now();
        let mut intro = Intro::default();
        intro.logo.set(IntroStatus {
            failed: true,
            ..Default::default()
        });
        let first = intro.stage(t0, true);
        assert!(!first.hidden && first.bubbles == Some(t0) && first.settle == 1.0);
        assert_eq!(intro.stage(t0 + Duration::from_secs(1), true).reveal, 1.0);
    }

    #[test]
    fn without_motion_it_is_already_done() {
        let stage = Intro::default().stage(Instant::now(), false);
        assert!(!stage.hidden);
        assert_eq!((stage.settle, stage.reveal), (1.0, 1.0));
    }
}
