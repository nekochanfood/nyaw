//! アニメーション駆動。コンポーネントは `Instant::now()` を直接読まず、再描画も自ら要求せず、ここを経由する。
//!
//! アニメーションが参照する時計は [`now`] だけで、テストは [`advance`] で進める（実際の待機なし。[`hold`] で時計を
//! 止めると、進み方は [`advance`] だけになる）。再描画は、遷移の間は
//! [`keep_drawing`]、表示している間ずっと続く装飾の繰り返しは [`keep_drawing_decor`]（[`DECOR_INTERVAL`] 以上空ける）、
//! 繰り返しの合間は [`draw_at`]、描画の外（非同期処理の完了）からは [`redraw`] で要求する。
//!
//! 要求は [`Motion`] で VR のフレームループへ伝える。パネルのウィンドウはオフスクリーンウィンドウで GPUI の次フレーム通知が届かないため、
//! フレームループが駆動している間は通知を要求しない（要求すると、実行されないまま溜まる）。

use std::{cell::Cell, time::Duration, time::Instant};

use gpui::{App, EntityId, Window, WindowId};

/// 装飾の繰り返し（スピナー、波紋、案内のリング）を再描画する間隔の下限。フレーム単位に切り上がるため、表示周期72〜144Hz では
/// 30〜45Hz になる。90Hz の2フレーム（22.2ms）が少し短く揺れても3フレームに延びないよう、22.2ms より短くする。
pub const DECOR_INTERVAL: Duration = Duration::from_micros(21_700);

/// コンポーネントのトランジションを有効にする GPUI のグローバル（配置時のみ動作。テストは配置しないので即座に切り替わる）。
/// 再描画が必要なウィンドウと時刻を `animating` にエンキューする。フレームループは時刻の来たウィンドウを再描画する。
#[derive(Default)]
pub struct Motion {
    pub animating: std::collections::HashMap<WindowId, Instant>,
    /// 再描画を要求したビュー（ウィンドウごと）。`None` はビュー不明の要求（[`redraw`]）。フレームループは描画直前に
    /// これらだけを通知し（[`Motion::drawing`]）、GPUI は他のキャッシュ済みビューを再構築せずに再利用する。
    views: std::collections::HashMap<WindowId, Vec<Option<EntityId>>>,
    /// アニメーション用の再描画要求（[`keep_drawing`]・[`keep_drawing_decor`]・[`draw_at`]）の回数。アニメーション無効時は
    /// 増えないことをテストで確認する。
    pub asked: u32,
    /// フレームループが再描画を駆動している場合の、現在のフレーム時刻。
    frame: Option<Instant>,
}

impl gpui::Global for Motion {}

/// アニメーション無効化設定（`design.reduce_motion`）を反映する。実体は `animation` クレートのスレッド単位の値で、再生時間を
/// そこから受け取るアニメーションは呼び出し側が意識しなくても停止する。変更時は全ウィンドウを再描画し、`true` を返す。
pub fn set_reduced(on: bool, cx: &mut App) -> bool {
    if animation::reduced() == on {
        return false;
    }
    animation::set_reduced(on);
    cx.refresh_windows();
    true
}

/// 動きを止める設定が有効か。
pub fn reduced() -> bool {
    animation::reduced()
}

/// コンポーネントの遷移をアニメーションさせるか。[`Motion`] があり、無効化設定（[`set_reduced`]）が無効のときのみ動作する。
pub fn animated(cx: &App) -> bool {
    driven(cx) && !reduced()
}

/// 再描画の駆動元（[`Motion`]）があるか。テストには存在しない。無効化設定は含まないため、設定を自身で参照するコンポーネント
/// （`animation` クレートの再生時間を使うもの）が生成時に確認するために使う。その他は [`animated`] を使う。
pub fn driven(cx: &App) -> bool {
    cx.has_global::<Motion>()
}

thread_local! {
    static SKEW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static HELD: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// アニメーション時計の現在時刻。
pub fn now() -> Instant {
    HELD.get().unwrap_or_else(Instant::now) + SKEW.get()
}

/// 時計を止める（このスレッドのみ）。以降の時計は [`advance`] だけで進む。テストが、描画の所要時間に左右されずに
/// 遷移の途中を確認するために使用する。
pub fn hold() {
    HELD.set(Some(Instant::now()));
}

/// 時計を `by` 進める（このスレッドのみ。テストが待機なしでアニメーションを完了させるために使用）。
pub fn advance(by: Duration) {
    SKEW.set(SKEW.get() + by);
}

/// 呼んだ時点から実時間で `wait` が過ぎるまで結果を返さないように `work` を包む。返す処理はバックグラウンドで実行する
/// （GPUI のタイマーは Windows では粗いので、std の sleep で待つ）。
pub fn not_before<T>(wait: Duration, work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let due = Instant::now() + wait;
    move || {
        let result = work();
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        result
    }
}

impl Motion {
    /// フレームループが再描画を駆動する場合の値。
    pub fn driven() -> Self {
        Self {
            frame: Some(now()),
            ..Default::default()
        }
    }

    /// フレームの始まりに、その時刻 `at` を渡して呼ぶ。要求の間隔の起点と、時刻が来たかの判定に使う。
    pub fn begin_frame(&mut self, at: Instant) {
        self.frame = Some(at);
    }

    /// `window` を再描画する時刻が来ていれば、要求を取り出して `true`。
    pub fn take_due(&mut self, window: WindowId) -> bool {
        let frame = self.frame();
        let due = self.animating.get(&window).is_some_and(|&at| at <= frame);
        if due {
            self.animating.remove(&window);
        }
        due
    }

    /// `window` を描画する直前に呼び、再描画を要求したビューを返す（呼び出し側が通知する。`None` はルートを通知する）。
    /// 残っている要求は破棄し、この描画で改めて要求してもらう（残すと、入力などで描画した分に古い要求の分が重なり、装飾の
    /// 頻度が上限を超える）。時刻未到達の要求のビューも返すのは、通知しないとキャッシュから描画されて再要求されず、
    /// アニメーションが停止するため。
    pub fn drawing(&mut self, window: WindowId) -> Vec<Option<EntityId>> {
        self.animating.remove(&window);
        self.views.remove(&window).unwrap_or_default()
    }

    /// 閉じた `window` への要求（時刻と要求元ビュー）を破棄する。閉じたウィンドウは以後描画されず、[`Motion::drawing`] で
    /// 取り出されないため、残すと開閉のたびに溜まる。
    pub fn forget(&mut self, window: WindowId) {
        self.animating.remove(&window);
        self.views.remove(&window);
    }

    fn frame(&self) -> Instant {
        self.frame.unwrap_or_else(now)
    }

    /// `window` を `at` に再描画する。複数の要求は早い方を採用する。`view` は要求元ビュー。
    fn wake(&mut self, window: WindowId, at: Instant, view: Option<EntityId>) {
        let views = self.views.entry(window).or_default();
        if !views.contains(&view) {
            views.push(view);
        }
        let due = self.animating.entry(window).or_insert(at);
        *due = at.min(*due);
    }
}

/// 遷移の間は次のフレームも描画する。
pub fn keep_drawing(window: &mut Window, cx: &mut App) {
    request(window, cx, |frame| frame);
}

/// 装飾の繰り返し（スピナーなど）の再描画。頻度に上限がある（[`DECOR_INTERVAL`]）。
pub fn keep_drawing_decor(window: &mut Window, cx: &mut App) {
    // アニメーション無効時は繰り返しの装飾を再描画しない（その場の見た目のまま停止する）。
    if reduced() {
        return;
    }
    request(window, cx, |frame| frame + DECOR_INTERVAL);
}

/// `at` まで再描画不要（アニメーションの合間）。
pub fn draw_at(at: Instant, window: &mut Window, cx: &mut App) {
    request(window, cx, |_| at);
}

/// 描画の外から `window` を次フレームで再描画する（バックグラウンドで生成した画像の差し替えなど）。ビューの `notify` と併せて呼ぶ。
pub fn redraw(window: WindowId, cx: &mut App) {
    if cx.has_global::<Motion>() {
        let motion = cx.global_mut::<Motion>();
        let at = motion.frame();
        motion.wake(window, at, None);
    }
}

fn request(window: &mut Window, cx: &mut App, due: impl FnOnce(Instant) -> Instant) {
    if cx.has_global::<Motion>() {
        let id = window.window_handle().window_id();
        let view = window.rendering_view();
        let motion = cx.global_mut::<Motion>();
        motion.asked += 1;
        let at = due(motion.frame());
        motion.wake(id, at, view);
        if motion.frame.is_some() {
            return;
        }
    }
    // フレームループのないウィンドウ（カタログ、テスト）は、GPUI の次フレームで再描画する。
    window.request_animation_frame();
}

#[cfg(test)]
mod tests {
    use gpui::{Context, IntoElement, Render, TestAppContext, canvas};

    use super::*;

    #[test]
    fn advance_moves_the_clock_forward() {
        let before = now();
        advance(Duration::from_secs(10));
        assert!(now() >= before + Duration::from_secs(10));
    }

    #[test]
    fn not_before_holds_the_result_until_the_time_has_passed() {
        let wait = Duration::from_millis(20);
        let start = Instant::now();
        let work = not_before(wait, || 7);
        assert_eq!(work(), 7);
        assert!(start.elapsed() >= wait);
    }

    /// 表示周期 `hz`（揺れ ±0.4ms）のフレームを10秒進め、要求を出し続けたウィンドウを描画した毎秒の回数。
    fn draws_per_second(hz: f64, interval: Duration) -> f64 {
        let window = WindowId::default();
        let start = Instant::now();
        let mut motion = Motion::driven();
        motion.wake(window, start, None);
        let frames = (hz * 10.0) as u32;
        let mut draws = 0;
        for n in 0..frames {
            let jitter = if n % 3 == 0 { 0.0004 } else { -0.0002 };
            let frame = start + Duration::from_secs_f64(f64::from(n) / hz + 0.0004 + jitter);
            motion.begin_frame(frame);
            if motion.take_due(window) {
                draws += 1;
                motion.drawing(window);
                motion.wake(window, frame + interval, None);
            }
        }
        f64::from(draws) / 10.0
    }

    #[test]
    fn decor_redraws_between_30_and_45_hz_on_every_headset_rate() {
        for hz in [72.0, 80.0, 90.0, 120.0, 144.0] {
            let rate = draws_per_second(hz, DECOR_INTERVAL);
            assert!((30.0..=45.5).contains(&rate), "{hz}Hz: {rate}");
        }
    }

    #[test]
    fn transitions_redraw_every_frame() {
        for hz in [72.0, 90.0, 144.0] {
            let rate = draws_per_second(hz, Duration::ZERO);
            assert!((rate - hz).abs() < 0.2, "{hz}Hz: {rate}");
        }
    }

    #[test]
    fn the_earliest_request_wins_and_waits_for_its_time() {
        let window = WindowId::default();
        let start = Instant::now();
        let mut motion = Motion::driven();
        motion.begin_frame(start);
        motion.wake(window, start + Duration::from_secs(2), None);
        motion.wake(window, start + Duration::from_secs(1), None);
        motion.wake(window, start + Duration::from_secs(3), None);
        motion.begin_frame(start + Duration::from_millis(999));
        assert!(!motion.take_due(window));
        motion.begin_frame(start + Duration::from_secs(1));
        assert!(motion.take_due(window));
        assert!(!motion.take_due(window), "taken once");
    }

    #[test]
    fn a_closed_window_leaves_no_requests_behind() {
        let window = WindowId::default();
        let start = Instant::now();
        let mut motion = Motion::driven();
        motion.begin_frame(start);
        motion.wake(window, start, None);
        // 時刻の来た要求を取り出したフレームでウィンドウが閉じても、要求元ビューの記録が残らない。
        assert!(motion.take_due(window));
        motion.forget(window);
        assert!(motion.animating.is_empty());
        assert!(motion.views.is_empty());
    }

    struct Decor;
    impl Render for Decor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    keep_drawing(window, cx);
                    keep_drawing_decor(window, cx);
                    draw_at(now() + Duration::from_secs(1), window, cx);
                },
            )
        }
    }

    /// 描画のあとに残っている、GPUI の次フレームの通知の数。
    fn next_frame_callbacks(motion: Motion, cx: &mut TestAppContext) -> usize {
        cx.update(|cx| cx.set_global(motion));
        let (_, cx) = cx.add_window_view(|_, _| Decor);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx)
        })
    }

    #[gpui::test]
    fn a_frame_loop_gets_no_next_frame_callbacks(cx: &mut TestAppContext) {
        assert_eq!(next_frame_callbacks(Motion::driven(), cx), 0);
    }

    #[gpui::test]
    fn without_a_frame_loop_gpui_draws_the_next_frame(cx: &mut TestAppContext) {
        assert!(next_frame_callbacks(Motion::default(), cx) > 0);
    }

    struct DecorOnly;
    impl Render for DecorOnly {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| keep_drawing_decor(window, cx),
            )
        }
    }

    /// `reduced` のもとで装飾の繰り返しを描画したあと、再描画の要求が登録されているか。
    fn decor_requests_a_redraw(reduced: bool, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| {
            cx.set_global(Motion::driven());
            set_reduced(reduced, cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| DecorOnly);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            !cx.global::<Motion>().animating.is_empty()
        })
    }

    #[gpui::test]
    fn reduced_motion_turns_transitions_off_and_is_reversible(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(!animated(cx), "Motion が無ければ動かさない");
            cx.set_global(Motion::default());
            assert!(animated(cx));
            assert!(set_reduced(true, cx));
            assert!(reduced() && !animated(cx));
            assert!(!set_reduced(true, cx), "変わらなければ false");
            assert!(set_reduced(false, cx));
            assert!(animated(cx));
        });
    }

    #[gpui::test]
    fn reduced_motion_stops_the_decor_loop(cx: &mut TestAppContext) {
        assert!(decor_requests_a_redraw(false, cx));
        assert!(!decor_requests_a_redraw(true, cx));
    }
}
