//! ボタンの滑り込み・滑り出し。ダッシュボードのバーと、その動きを試すテスト画面（`testing`）が共有する。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::{Div, ScrollHandle, SharedString, div, prelude::*, px};

use super::BUTTON_HEIGHT;
pub use crate::animation::Slide;
use crate::animation::{Motion, Pair};
use crate::{Theme, radius, spacing};

/// ボタンを 1 つずつ順に出すときの間隔。
pub const STAGGER: Duration = Duration::from_millis(30);
/// これだけ描かれなかったら、隠れていた（出し直した）とみなす。
const IDLE_GAP: Duration = Duration::from_secs(3);

/// ボタンの出方: 下から上へ滑り込む。ダッシュボードを出すときは、左のボタンから [`STAGGER`] ずつ遅れて順に。
/// ボタンが足されたときは、それに加えて幅が開いて隣を押し広げる（バーは中身の幅に収まるので、幅も滑らかに変わる）。
/// 消えるボタンは、下へ滑り出ながら幅を閉じて隣が詰まる（入りの逆）。どちらも少し行き過ぎてから収まる。
/// また足されたらもう一度滑り込む。
#[derive(Default)]
pub struct Entering {
    seen: HashSet<SharedString>,
    /// 動いているボタン: 出具合・始まる時刻（遅れて始めるものは未来）。
    running: HashMap<SharedString, (Pair, Instant)>,
    /// このフレームに描いたボタン。
    touched: HashSet<SharedString>,
    /// 消えていくボタン: 出具合（1 から 0 へ）と、前に進めた時刻。
    leaving: HashMap<SharedString, (Pair, Instant)>,
    /// 最後に描いた時刻と、隠れていたか。
    last: Option<Instant>,
    hid: bool,
    /// このフレームは、ダッシュボードを出した直後（全部のボタンが順に出る）。
    revealing: bool,
    /// このフレームに出ていたボタンのうち一番開いたものの出具合と、前のフレームの分（[`Entering::peak`]）。
    frame_max: f32,
    peak: f32,
    /// 足されたばかりのボタンが開き終わるまで、それを追いかけてスクロールするための印: そのボタンと、このフレームの位置。
    follow: Option<SharedString>,
    fresh: Option<usize>,
    /// スクロールの行き先（バーの子の番号）と、前に進めた時刻。
    scroll_to: Option<usize>,
    scroll_t: Option<Instant>,
    /// 動かさない（出きった状態で描く）。画面は [`crate::drive::driven`] でないとき（テスト）に指定し、動いている途中のボタンを
    /// 押さないようにする。
    off: bool,
    /// しばらく描かれなかったことを、隠れていたとみなさない（[`Entering::without_idle_replay`]）。
    no_idle: bool,
    /// 幅（高さ）の動き（[`Entering::with_grow`]。既定は入りが `Grow`、出が `Shrink`）。
    grow: Option<Motion>,
}

impl Entering {
    /// `off` なら動かさない（出きった状態で描く）。
    pub fn new(off: bool) -> Self {
        Self {
            off,
            ..Self::default()
        }
    }

    /// しばらく（[`IDLE_GAP`]）描かれなくても出し直さない。出たまま描き直さないことがあるもの（出し直すときは自分で
    /// [`Entering::replay`] か `begin` の `hidden` で知らせる）に。
    pub fn without_idle_replay(mut self) -> Self {
        self.no_idle = true;
        self
    }

    /// 幅（高さ）の動きを、入りも出も `grow` にする（積んだ通知のカードは ease-in-out で伸び縮みする）。
    pub fn with_grow(mut self, grow: Motion) -> Self {
        self.grow = Some(grow);
        self
    }

    /// 全部のボタンを、次のフレームから左のものから順に出し直す（ダッシュボードを出し直したときと同じ動き）。
    pub fn replay(&mut self) {
        self.hid = true;
    }

    /// フレームの初めに呼ぶ。隠れていた（または初めての）ダッシュボードが出たなら、全部のボタンを出し直す。
    pub fn begin(&mut self, hidden: bool, now: Instant) {
        if hidden {
            self.hid = true;
        } else if self.hid
            || self
                .last
                .is_none_or(|l| !self.no_idle && now.saturating_duration_since(l) > IDLE_GAP)
        {
            (self.hid, self.revealing) = (false, true);
            self.seen.clear();
            self.running.clear();
            self.leaving.clear();
        }
        self.last = Some(now);
    }

    /// このフレームの `key` のボタン（左から数えて `slot` 番目。バーの子の番号と同じ）の出具合。
    pub fn progress(&mut self, key: &SharedString, slot: usize, now: Instant) -> Slide {
        let s = self.step(key, slot, now);
        self.frame_max = self.frame_max.max(s.grow.clamp(0.0, 1.0));
        s
    }

    fn step(&mut self, key: &SharedString, slot: usize, now: Instant) -> Slide {
        self.touched.insert(key.clone());
        self.leaving.remove(key);
        let added = self.seen.insert(key.clone());
        if added && !self.revealing {
            self.follow = Some(key.clone());
        }
        if added && !self.off {
            let start = if self.revealing {
                now + crate::animation::scaled_duration(STAGGER) * slot as u32
            } else {
                now
            };
            self.running.insert(
                key.clone(),
                (
                    Pair::with_grow(
                        0.0,
                        1.0,
                        Motion::SlideIn,
                        self.grow.unwrap_or(Motion::Grow),
                        true,
                    ),
                    start,
                ),
            );
        }
        if self.follow.as_ref() == Some(key) {
            self.fresh = Some(slot);
        }
        let Some((anim, last)) = self.running.get_mut(key) else {
            // 足したフレームでは、まだ配置されていない。動かさないときも、次のフレームまで追いかける。
            if !added && self.follow.as_ref() == Some(key) {
                self.follow = None;
            }
            return Slide::SHOWN;
        };
        if now < *last {
            return Slide::GONE;
        }
        let t = anim.advance(now.duration_since(*last).as_secs_f32());
        *last = now;
        if anim.is_done() {
            self.running.remove(key);
        }
        t
    }

    /// 出ていた `key` のボタンが無くなった。消えていく間（まだ描き残すか）なら `true`。
    pub fn start_exit(&mut self, key: &SharedString, now: Instant) -> bool {
        if self.leaving.contains_key(key) {
            return true;
        }
        if !self.seen.remove(key) || self.off {
            return false;
        }
        self.running.remove(key);
        self.leaving.insert(
            key.clone(),
            (
                Pair::with_grow(
                    1.0,
                    0.0,
                    Motion::SlideOut,
                    self.grow.unwrap_or(Motion::Shrink),
                    false,
                ),
                now,
            ),
        );
        true
    }

    /// [`Entering::start_exit`] の、`delay` だけ遅れて滑り出す版。全部のボタンを 1 つずつ順に消すときに、順番に
    /// [`STAGGER`] の倍数を渡す（遅れの間は出きったまま）。
    pub fn start_exit_after(&mut self, key: &SharedString, delay: Duration, now: Instant) -> bool {
        let fresh = !self.leaving.contains_key(key);
        let leaving = self.start_exit(key, now);
        if fresh && let Some((_, at)) = self.leaving.get_mut(key) {
            *at = now + crate::animation::scaled_duration(delay);
        }
        leaving
    }

    /// 消えていくボタンの出具合（1 から 0 へ。終われば忘れる）。
    pub fn progress_out(&mut self, key: &SharedString, now: Instant) -> Slide {
        let s = self.step_out(key, now);
        self.frame_max = self.frame_max.max(s.grow.clamp(0.0, 1.0));
        s
    }

    fn step_out(&mut self, key: &SharedString, now: Instant) -> Slide {
        let Some((anim, last)) = self.leaving.get_mut(key) else {
            return Slide::GONE;
        };
        // 遅れて始めるもの（[`Entering::start_exit_after`]）は、始まるまで出きったまま。
        if now < *last {
            return Slide::SHOWN;
        }
        let t = anim.advance(now.saturating_duration_since(*last).as_secs_f32());
        *last = now;
        if anim.is_done() {
            self.leaving.remove(key);
        }
        t
    }

    /// 足されたばかりのボタンまで、バーを時間をかけてスクロールする（`fit_bar` の `scroll`）。ボタンが開き終わるまで毎フレーム
    /// 行き先を取り直して追いかける（開く途中は幅が小さいので、行き先も動く）。まだ動いているなら `true`（次のフレームも描く）。
    pub fn follow_scroll(&mut self, scroll: &ScrollHandle, now: Instant) -> bool {
        if let Some(ix) = self.fresh.take() {
            self.scroll_to = Some(ix);
        }
        let dt = self.scroll_t.replace(now).map_or(1.0 / 60.0, |t| {
            now.saturating_duration_since(t).as_secs_f32().min(0.1)
        });
        let Some(ix) = self.scroll_to else {
            self.scroll_t = None;
            return false;
        };
        let Some(target) = scroll_target(scroll, ix) else {
            return true;
        };
        let cur = f32::from(scroll.offset().x);
        let next = if self.off || crate::animation::reduced() || (target - cur).abs() < 0.5 {
            self.scroll_to = None;
            target
        } else {
            cur + (target - cur) * (1.0 - (-dt / SCROLL_TAU).exp())
        };
        scroll.set_offset(gpui::point(px(next), scroll.offset().y));
        self.scroll_to.is_some() || self.follow.is_some()
    }

    /// 直前の [`Entering::finish`] までのフレームで、一番開いていたボタンの出具合（0 から 1）。
    /// ボタンが 1 つも開いていないうちは 0 で、カプセル自体も開かない（`fit_bar` の `grow`）。
    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// 1 フレーム描き終えた。描かなかったボタンは忘れる。動いているものがあるか（次のフレームも描くか）を返す。
    pub fn finish(&mut self) -> bool {
        self.peak = std::mem::take(&mut self.frame_max);
        let touched = std::mem::take(&mut self.touched);
        self.seen.retain(|k| touched.contains(k));
        self.running.retain(|k, _| touched.contains(k));
        self.follow.take_if(|k| !touched.contains(k));
        self.revealing = false;
        !self.running.is_empty() || !self.leaving.is_empty()
    }
}

/// `cur`（今ある一覧）に、前のフレームにあって無くなったもの（`prev`）を、前の場所に挟んで返す。
/// 挟んだもの（消えていく間のもの）には `true` が付く。
pub fn with_leaving<T: Clone>(
    cur: Vec<T>,
    prev: &[T],
    key: impl Fn(&T) -> SharedString,
    enter: &mut Entering,
    now: Instant,
) -> Vec<(T, bool)> {
    let keys: HashSet<_> = cur.iter().map(&key).collect();
    let mut out: Vec<_> = cur.into_iter().map(|t| (t, false)).collect();
    for (i, p) in prev.iter().enumerate() {
        if keys.contains(&key(p)) || !enter.start_exit(&key(p), now) {
            continue;
        }
        // 前の並びで手前にあったもののうち、今も並んでいる一番近いものの後ろ。
        let at = prev[..i]
            .iter()
            .rev()
            .find_map(|q| out.iter().position(|(o, _)| key(o) == key(q)))
            .map_or(0, |j| j + 1);
        out.insert(at, (p.clone(), true));
    }
    out
}

/// 縦に行き過ぎた分が切られないよう、箱の上下に取る余白（px。余白の分は負の余白で打ち消す）。
const OVERSHOOT_PAD: f32 = 8.0;

/// 出具合 `s` のボタン（自然な幅 `width` px）を、下から上へ滑り込ませる（`s.rise` が減れば逆に滑り出る。少し行き過ぎてもよい）。
/// 幅も `s.grow` に比例して開き（隣との隙間 [`spacing::SM`] も一緒に。隙間はボタンの右に付く余白で、バーの `gap` は使わない）、
/// バーの幅が滑らかに変わる。
/// 幅は行き過ぎさせない（行き過ぎると、バー全体が広がって縮み、ガクつく）。
pub fn slide_in(s: Slide, width: f32, child: impl IntoElement) -> Div {
    reveal(s, width, true, child)
}

/// [`slide_in`] の、滑らず透明度と幅だけが変わる版（区切り線など）。
pub fn fade_in(s: Slide, width: f32, child: impl IntoElement) -> Div {
    reveal(s, width, false, child)
}

fn reveal(s: Slide, width: f32, rise: bool, child: impl IntoElement) -> Div {
    let w = s.grow.clamp(0.0, 1.0);
    div()
        .flex_none()
        .overflow_hidden()
        .py(px(OVERSHOOT_PAD))
        .my(px(-OVERSHOOT_PAD))
        // 出きったら自然な幅に任せる（中身の幅が変わっても追従する）。
        .when(w < 1.0, |d| d.w(px((width + spacing::SM) * w)))
        .child(
            div()
                .relative()
                .flex_none()
                .w(px(width))
                // 隣との隙間。出きったら自然な幅の一部になり、開く間は枠が狭くて切られる。
                .mr(px(spacing::SM))
                .when(rise, |d| d.top(px(BUTTON_HEIGHT * (1.0 - s.rise))))
                // 中身ごと 1 枚にして薄くする（部品ごとに薄くすると、アイコンの下の地が透けて色が崩れる）。
                .opacity_group()
                // 透明度は縦のずれと同じ動き（入りは幅より [`crate::animation::LAG`] 遅れて、出は幅より [`crate::animation::LAG`] 先に）。
                // 枠がまだ狭いうちは、ボタンの地が細い四角（円の端の切れ端）に見えるので出さない。
                .opacity(s.rise.clamp(0.0, 1.0) * ((w - 0.4) / 0.6).clamp(0.0, 1.0))
                .child(child),
        )
}

/// スクロールが目的地に近づく速さの時定数（秒）。
const SCROLL_TAU: f32 = 0.09;

/// `fit_bar` の `ix` 番目のボタンが見えるスクロール量（左へ進むほど負）。先頭は左の余白まで、末尾は右の余白まで。
/// まだ配置が済んでいなければ `None`。
fn scroll_target(scroll: &ScrollHandle, ix: usize) -> Option<f32> {
    let cur = f32::from(scroll.offset().x);
    let count = scroll.children_count();
    if ix == 0 {
        return Some(0.0);
    }
    if ix + 1 >= count {
        return Some(-f32::from(scroll.max_offset().x));
    }
    let (view, item) = (scroll.bounds(), scroll.bounds_for_item(ix)?);
    let (left, right) = (
        f32::from(item.left() - view.left()),
        f32::from(item.right() - view.left()),
    );
    let width = f32::from(view.size.width);
    let next = if left < 0.0 {
        cur - left
    } else if right > width {
        cur - (right - width)
    } else {
        cur
    };
    Some(next.clamp(-f32::from(scroll.max_offset().x), 0.0))
}

/// 中身の幅に収まるカプセルのバー。`grow` はボタンの開き具合（[`Entering::peak`]。開ききったら 1）で、開く前は小さく始まる。中身が `max_width`（px。任意だが、ほぼ指定する）を超えそうなら、そこで頭打ちにして
/// 横にスクロールでき、スクロールバーが出る。`id` はスクロール要素の id（棒は `{id}-bars-h`）。
/// 置き場所（中央寄せなど）は呼ぶ側が決める。
pub fn fit_bar(
    theme: &Theme,
    id: &'static str,
    scroll: &ScrollHandle,
    grow: f32,
    max_width: Option<f32>,
    children: impl IntoIterator<Item = impl IntoElement>,
) -> Div {
    // 縦に行き過ぎた分が切られないよう、スクロールの箱も上下に余白を取る。
    let body = div()
        .id(id)
        .track_scroll(scroll)
        .min_w_0()
        .flex()
        .items_center()
        // 左の余白（右の余白は、末尾のボタンの右の隙間）。棒の長さの基準になる箱の中に取る。
        .pl(px(spacing::SM * grow))
        // ボタンの枠（上下に余白つき）がちょうど収まる高さ。縦にはあふれない（縦の棒の分を横の棒が譲らない）。
        .h(px(BUTTON_HEIGHT + 2.0 * OVERSHOOT_PAD))
        .my(px(-OVERSHOOT_PAD))
        .overflow_x_scroll()
        .children(children);
    let bar = super::card_panel_fit(theme)
        .rounded(px(radius::FULL))
        .relative()
        .flex()
        .items_center()
        // ナビゲーションバーと同じ高さ（ボタンの上下に余白）にする。
        .py(px((super::NAV_BAR_HEIGHT - BUTTON_HEIGHT) / 2.0))
        // ボタンが開ききる前（`grow` < 1）は、カプセルも中身に合わせて低く、狭く始まる。
        .self_center()
        .overflow_hidden()
        // カプセルの丸い端で中身を切る（gpui の改造: vendor/gpui）。
        .clip_rounded();
    let bar = if grow < 1.0 {
        bar.h(px(super::NAV_BAR_HEIGHT * grow.max(0.0)))
    } else {
        bar
    };
    let bar = match max_width {
        Some(w) => bar.max_w(px(w)),
        None => bar.max_w_full(),
    };
    bar.child(body).child(
        super::scrollbars(theme, format!("{id}-bars"), scroll)
            .corner_radius(super::NAV_BAR_HEIGHT / 2.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> SharedString {
        s.to_owned().into()
    }

    /// 出したときは左のボタンから順に滑り込み、全部出きったら止まる。
    #[test]
    fn buttons_slide_in_from_the_left_when_shown() {
        let (mut e, t0) = (Entering::default(), Instant::now());
        e.begin(false, t0);
        let (a, b) = (key("a"), key("b"));
        assert_eq!(e.progress(&a, 0, t0).rise, 0.0);
        assert_eq!(e.progress(&b, 3, t0).rise, 0.0);
        assert!(e.finish());
        // 左（slot 0）は LAG の待ちを抜けたところ、右（slot 3）はまだ遅れの中。
        let later = t0 + crate::animation::LAG + STAGGER;
        e.begin(false, later);
        let (ta, tb) = (e.progress(&a, 0, later).rise, e.progress(&b, 3, later).rise);
        assert!(ta > 0.0 && tb == 0.0, "左が先: {ta} / {tb}");
        e.finish();
        let end = t0 + Duration::from_secs(2);
        e.begin(false, end);
        assert_eq!(e.progress(&a, 0, end).rise, 1.0);
        assert_eq!(e.progress(&b, 3, end).rise, 1.0);
        assert!(!e.finish(), "出きったら次のフレームは要らない");
    }

    /// 動きを止めている間は、出した瞬間に全部のボタンが出きる（段階的な遅れも付けない）。
    #[test]
    fn reduced_motion_shows_every_button_at_once() {
        crate::animation::set_reduced(true);
        let (mut e, t0) = (Entering::default(), Instant::now());
        e.begin(false, t0);
        for (slot, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
            assert_eq!(e.progress(&key(name), slot, t0).rise, 1.0, "{name}");
        }
        assert!(!e.finish());
    }

    /// 動かさないときも、足されたボタンは配置が済む次のフレームまで追いかける。消えるボタンは、すぐに消える。
    #[test]
    fn an_added_button_is_scrolled_to_without_motion() {
        let (mut e, now) = (Entering::new(true), Instant::now());
        let scroll = ScrollHandle::new();
        let mut frame = |keys: &[&str]| {
            e.begin(false, now);
            for (slot, name) in keys.iter().enumerate() {
                assert_eq!(e.progress(&key(name), slot, now).rise, 1.0);
            }
            let fresh = e.fresh;
            let again = e.follow_scroll(&scroll, now);
            assert!(!e.finish());
            (fresh, again)
        };
        assert_eq!(frame(&["a"]), (None, false));
        assert_eq!(frame(&["a", "b"]), (Some(1), true));
        assert_eq!(frame(&["a", "b"]), (Some(1), false));
        assert_eq!(frame(&["a", "b"]), (None, false));
        assert!(!e.start_exit(&key("b"), now));
    }

    /// 足されたボタンだけが滑り込む。消えて戻ってくればもう一度。
    #[test]
    fn added_button_grows_while_the_others_stay() {
        let (mut e, t0) = (Entering::default(), Instant::now());
        let done = t0 + Duration::from_secs(2);
        e.begin(false, t0);
        e.progress(&key("a"), 0, t0);
        e.finish();
        e.begin(false, done);
        e.progress(&key("a"), 0, done);
        e.finish();
        e.begin(false, done);
        assert_eq!(e.progress(&key("a"), 0, done).rise, 1.0);
        assert_eq!(e.progress(&key("b"), 1, done).rise, 0.0);
        e.finish();
        let mid = done + Duration::from_millis(100);
        e.begin(false, mid);
        let t = e.progress(&key("b"), 1, mid).rise;
        assert!(t > 0.0 && t < 1.0, "途中: {t}");
        e.finish();
        // 消えて、また足された。
        e.begin(false, mid);
        e.progress(&key("a"), 0, mid);
        e.finish();
        e.begin(false, mid);
        assert_eq!(e.progress(&key("b"), 1, mid).rise, 0.0);
    }

    /// 出し直しを自分で知らせるものは、しばらく描かれなくても出し直さない（消えていく途中のものも続く）。
    #[test]
    fn without_idle_replay_a_long_pause_keeps_the_stack() {
        let (mut e, t0) = (Entering::new(false).without_idle_replay(), Instant::now());
        let done = t0 + Duration::from_secs(2);
        for now in [t0, done] {
            e.begin(false, now);
            e.progress(&key("a"), 0, now);
            e.finish();
        }
        let later = done + IDLE_GAP * 2;
        e.begin(false, later);
        assert_eq!(e.progress(&key("a"), 0, later).rise, 1.0, "出し直さない");
        assert!(!e.finish());
    }

    /// 隠れていたダッシュボードを出し直すと、出ていたボタンも順に出し直す。
    #[test]
    fn showing_again_replays_the_slide() {
        let (mut e, t0) = (Entering::default(), Instant::now());
        let done = t0 + Duration::from_secs(2);
        e.begin(false, t0);
        e.progress(&key("a"), 0, t0);
        e.finish();
        e.begin(false, done);
        assert_eq!(e.progress(&key("a"), 0, done).rise, 1.0);
        e.finish();
        e.begin(true, done);
        e.progress(&key("a"), 0, done);
        e.finish();
        e.begin(false, done);
        assert_eq!(e.progress(&key("a"), 0, done).rise, 0.0);
    }

    /// 遅れて滑り出すボタンは、遅れの間は出きったまま。
    #[test]
    fn a_delayed_exit_waits_shown() {
        let (mut e, t0) = (Entering::default(), Instant::now());
        let done = t0 + Duration::from_secs(2);
        for now in [t0, done] {
            e.begin(false, now);
            e.progress(&key("a"), 0, now);
            e.finish();
        }
        assert!(e.start_exit_after(&key("a"), STAGGER * 4, done));
        let wait = done + STAGGER;
        assert_eq!(e.progress_out(&key("a"), wait).rise, 1.0);
        let end = done + Duration::from_secs(2);
        assert_eq!(e.progress_out(&key("a"), end).rise, 0.0);
    }

    /// 消えるボタンは、下へ滑り出ながら（幅も閉じて）終われば忘れる。前の場所に描き残す。
    #[test]
    fn removed_button_slides_out_in_its_old_place() {
        let (mut e, t0) = (Entering::default(), Instant::now());
        let done = t0 + Duration::from_secs(2);
        let keys = [key("a"), key("b"), key("c")];
        for now in [t0, done] {
            e.begin(false, now);
            for (i, k) in keys.iter().enumerate() {
                e.progress(k, i, now);
            }
            e.finish();
        }
        // 真ん中の b が消えた: 前の場所に、消えていくものとして残る。
        let (cur, prev) = (vec!["a", "c"], vec!["a", "b", "c"]);
        let items = with_leaving(cur, &prev, |k| key(k), &mut e, done);
        assert_eq!(items, [("a", false), ("b", true), ("c", false)]);
        let mid = done + Duration::from_millis(100);
        let out = e.progress_out(&key("b"), mid).rise;
        assert!(out > 0.0, "途中: {out}");
        e.begin(false, mid);
        e.progress(&key("a"), 0, mid);
        e.progress(&key("c"), 2, mid);
        assert!(e.finish(), "消えている間は次のフレームも描く");
        // 終われば、並びから外れる。
        let end = done + Duration::from_secs(2);
        assert_eq!(e.progress_out(&key("b"), end).rise, 0.0);
        e.begin(false, end);
        let items = with_leaving(vec!["a", "c"], &prev, |k| key(k), &mut e, end);
        assert_eq!(items, [("a", false), ("c", false)]);
        assert!(!e.finish());
    }
}
