//! 1フレームで再描画するパネルの上限（[`DrawBudget`]）。

use std::{collections::HashMap, time::Duration};

use kernel::PanelId;

/// 表示周期のうち、パネルの再描画に使う割合。残りは、姿勢の更新、周期の待ちの揺れ、見積もりの誤差のために空けておく。
const SHARE: f32 = 0.7;
/// 表示周期が分からないランタイムで仮定する周期（90Hz）。
const PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 90);

/// 1フレームで再描画するパネルを、時間で制限する。アニメーション中のパネルが同じフレームに重なっても表示周期を超えないように、収まらない
/// パネルは次のフレームへ回す。アニメーションは時刻で進むため、回したパネルは描画回数だけが減り、速度は変わらない。
///
/// 再描画に掛かる時間は、そのパネルの前回の時間で見積もる（まだ描画していなければ、最も重いパネルと同じとみなす）。
/// 待っているパネルのうち最も長く待ったものは次のフレームで必ず描画するため、重いパネルが並んでも、待つフレーム数は
/// 待っているパネルの数を超えない。
#[derive(Default)]
pub(crate) struct DrawBudget {
    limit: Duration,
    frame: u64,
    /// 次へ回したパネルと、最初に回したフレーム。
    waiting: HashMap<PanelId, u64>,
    /// このフレームで必ず描画するパネル。順番が来るまでは、その時間を空けておく。
    next: Option<PanelId>,
    /// いま処理しているパネルが、必ず描画するパネルか。
    turn: bool,
    /// 前回の再描画に掛かった時間。
    cost: HashMap<PanelId, Duration>,
    /// このフレームで描いたか。
    drew: bool,
}

impl DrawBudget {
    /// フレームの始めに呼ぶ。`period` は表示周期、`used` は同じスレッドで先に使った時間（オーバーレイ層と合成）。
    /// `ready` は、このフレームで再描画できるパネルか（間引き中のパネルを待って、ほかのパネルを止めない）。
    pub(crate) fn begin(
        &mut self,
        period: Option<Duration>,
        used: Duration,
        ready: impl Fn(PanelId) -> bool,
    ) {
        self.limit = period.unwrap_or(PERIOD).saturating_sub(used).mul_f32(SHARE);
        self.frame += 1;
        self.drew = false;
        self.next = self
            .waiting
            .iter()
            .filter(|&(&panel, _)| ready(panel))
            .min_by_key(|&(&panel, &since)| (since, panel))
            .map(|(&panel, _)| panel);
    }

    /// `panel` の処理の始めに呼ぶ。順番がここで終わるので、描かずに抜けても（閉じた、ミラーリング中など）ほかのパネルを止めない。
    pub(crate) fn enter(&mut self, panel: PanelId) {
        self.turn = self.next == Some(panel);
        if self.turn {
            self.next = None;
        }
    }

    /// 再描画を要求された（`asked`）`panel` を、このフレームで描画してよいか。`spent` は、このフレームでパネルの処理に使った時間。
    /// `urgent`（操作しているパネルなど）は、上限によらず描画する。要求されたのに `false` なら、呼び出し側が次のフレームで改めて要求する。
    /// 要求されていないパネルも渡す（待つ理由のなくなったパネルに、次の順番を回さないようにする）。
    pub(crate) fn allows(
        &mut self,
        panel: PanelId,
        asked: bool,
        urgent: bool,
        spent: Duration,
    ) -> bool {
        if !asked {
            self.waiting.remove(&panel);
            return false;
        }
        let heaviest = self.cost.values().max().copied().unwrap_or_default();
        let expected = |p| self.cost.get(&p).copied().unwrap_or(heaviest);
        let reserved = self.next.map_or(Duration::ZERO, expected);
        let first = !self.drew && self.next.is_none();
        let allowed =
            urgent || self.turn || first || spent + reserved + expected(panel) <= self.limit;
        if allowed {
            self.waiting.remove(&panel);
        } else {
            self.waiting.entry(panel).or_insert(self.frame);
        }
        allowed
    }

    /// `panel` の再描画に `took` 掛かった。
    pub(crate) fn drew(&mut self, panel: PanelId, took: Duration) {
        self.drew = true;
        self.cost.insert(panel, took);
    }

    /// 閉じたパネルを忘れる。
    pub(crate) fn retain(&mut self, open: impl Fn(PanelId) -> bool) {
        self.waiting.retain(|&p, _| open(p));
        self.cost.retain(|&p, _| open(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    /// 上限が 7ms になる周期。
    const PERIOD_10MS: Option<Duration> = Some(Duration::from_millis(10));

    /// 毎フレーム再描画を要求する `panels`（ID、再描画の時間、操作中か）を `frames` フレーム進め、フレームごとに描画した ID を返す。
    fn run(
        budget: &mut DrawBudget,
        panels: &[(PanelId, Duration, bool)],
        frames: usize,
        ready: impl Fn(usize, PanelId) -> bool,
    ) -> Vec<Vec<PanelId>> {
        (0..frames)
            .map(|frame| {
                budget.begin(PERIOD_10MS, Duration::ZERO, |p| ready(frame, p));
                let mut spent = Duration::ZERO;
                let mut drawn = Vec::new();
                for &(panel, cost, urgent) in panels {
                    budget.enter(panel);
                    if ready(frame, panel) && budget.allows(panel, true, urgent, spent) {
                        budget.drew(panel, cost);
                        spent += cost;
                        drawn.push(panel);
                    }
                }
                drawn
            })
            .collect()
    }

    /// `panel` を描かなかったフレームが続いた最大の数。
    fn longest_gap(frames: &[Vec<PanelId>], panel: PanelId) -> usize {
        frames
            .split(|drawn| drawn.contains(&panel))
            .map(<[_]>::len)
            .max()
            .unwrap_or_default()
    }

    #[test]
    fn panels_that_fit_are_all_drawn_every_frame() {
        let panels = [(0, 2 * MS, false), (1, 2 * MS, false), (2, 3 * MS, false)];
        for drawn in run(&mut DrawBudget::default(), &panels, 20, |_, _| true) {
            assert_eq!(drawn, [0, 1, 2]);
        }
    }

    #[test]
    fn a_frame_stays_within_the_limit_and_nobody_starves() {
        let panels: Vec<_> = (0..5).map(|id| (id, 3 * MS, false)).collect();
        let frames = run(&mut DrawBudget::default(), &panels, 60, |_, _| true);
        for drawn in &frames {
            assert_eq!(drawn.len(), 2, "two 3ms panels fit in 7ms: {drawn:?}");
        }
        for (id, ..) in panels {
            assert!(longest_gap(&frames, id) <= 5, "panel {id}: {frames:?}");
        }
    }

    #[test]
    fn a_panel_heavier_than_the_limit_is_still_drawn() {
        let alone = run(
            &mut DrawBudget::default(),
            &[(0, 20 * MS, false)],
            10,
            |_, _| true,
        );
        assert!(alone.iter().all(|drawn| drawn == &[0]));
        let panels = [(0, MS, false), (1, 20 * MS, false), (2, 20 * MS, false)];
        let frames = run(&mut DrawBudget::default(), &panels, 40, |_, _| true);
        for (id, ..) in panels {
            assert!(longest_gap(&frames, id) <= 3, "panel {id}: {frames:?}");
        }
        for drawn in &frames[1..] {
            assert!(
                !(drawn.contains(&1) && drawn.contains(&2)),
                "two heavy panels share a frame: {drawn:?}"
            );
        }
    }

    #[test]
    fn the_operated_panel_is_drawn_every_frame() {
        let panels = [(0, 4 * MS, false), (1, 4 * MS, false), (2, 4 * MS, true)];
        let frames = run(&mut DrawBudget::default(), &panels, 40, |_, _| true);
        assert_eq!(longest_gap(&frames, 2), 0);
        for id in [0, 1] {
            assert!(longest_gap(&frames, id) <= 2, "panel {id}: {frames:?}");
        }
    }

    #[test]
    fn a_thinned_panel_does_not_hold_the_others_back() {
        // パネル0は4フレームに1回だけ描画できる（遠いパネルの間引き）。
        let ready = |frame: usize, panel| panel != 0 || frame.is_multiple_of(4);
        let panels = [(0, 6 * MS, false), (1, 6 * MS, false), (2, 6 * MS, false)];
        let frames = run(&mut DrawBudget::default(), &panels, 80, ready);
        assert!(frames.iter().all(|drawn| !drawn.is_empty()), "{frames:?}");
        for id in [1, 2] {
            assert!(longest_gap(&frames, id) <= 3, "panel {id}: {frames:?}");
        }
        assert!(longest_gap(&frames, 0) <= 8, "{frames:?}");
    }

    #[test]
    fn time_spent_before_the_panels_shrinks_the_limit() {
        let mut budget = DrawBudget::default();
        budget.drew(0, 3 * MS);
        budget.drew(1, 3 * MS);
        budget.begin(PERIOD_10MS, 5 * MS, |_| true);
        assert!(budget.allows(0, true, false, Duration::ZERO));
        budget.drew(0, 3 * MS);
        assert!(
            !budget.allows(1, true, false, 3 * MS),
            "3.5ms are left for both"
        );
    }

    #[test]
    fn a_waiting_panel_that_stops_asking_does_not_hold_the_others_back() {
        let mut budget = DrawBudget::default();
        let panels = [(0, 6 * MS, false), (1, 6 * MS, false), (2, 6 * MS, false)];
        run(&mut budget, &panels, 3, |_, _| true);
        assert!(!budget.waiting.is_empty());
        // 以後はパネル0だけが要求する。
        for frame in 0..10 {
            budget.begin(PERIOD_10MS, Duration::ZERO, |_| true);
            budget.enter(0);
            let drawn = budget.allows(0, true, false, Duration::ZERO);
            for panel in [1, 2] {
                budget.enter(panel);
                assert!(!budget.allows(panel, false, false, Duration::ZERO));
            }
            assert!(drawn || frame == 0, "frame {frame}");
        }
    }

    #[test]
    fn a_panel_that_leaves_on_its_turn_does_not_hold_the_others_back() {
        let mut budget = DrawBudget::default();
        let panels = [(0, 6 * MS, false), (1, 6 * MS, false)];
        run(&mut budget, &panels, 1, |_, _| true);
        budget.begin(PERIOD_10MS, Duration::ZERO, |_| true);
        assert_eq!(budget.next, Some(1));
        // パネル1は、描画するか確認せずに抜ける（処理の途中で閉じた）。
        budget.enter(1);
        budget.enter(0);
        assert!(budget.allows(0, true, false, Duration::ZERO));
    }

    #[test]
    fn a_closed_panel_is_forgotten() {
        let mut budget = DrawBudget::default();
        let panels = [(0, 6 * MS, false), (1, 6 * MS, false)];
        run(&mut budget, &panels, 3, |_, _| true);
        budget.retain(|_| false);
        assert!(budget.waiting.is_empty() && budget.cost.is_empty());
    }
}
