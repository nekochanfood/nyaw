//! 12 キーの打ち方。続けて押したキー、フリック、直前の字の変更から、打つ字と消す字の数を決める（画面とエンジンを知らない）。
use super::table::{Cell, Role, voiced, vowel};

/// キーを打った結果。
#[derive(Debug, PartialEq)]
pub(super) enum Act {
    Nothing,
    /// 直前の `erase` 字を消し、`text` を 1 字ずつ打つ。
    Type {
        erase: usize,
        text: String,
    },
    /// まだ打たずに、字だけを見せる（[`Role::Hold`]）。`replace` なら、見せている字と入れ替える。
    Hold {
        c: char,
        replace: bool,
    },
    /// 続きを待つ天地人の ㆍ の数。
    Dots {
        count: usize,
    },
}

#[derive(Default)]
pub(super) struct Typist {
    /// 直前に打った字。小゛゜が替える。
    last: Option<char>,
    /// 続けて押しているキーと、出している字の [`Cell::cycle`] での位置。
    cycle: Option<(usize, usize)>,
    /// 見せているだけで、まだ打っていない子音がある。
    holding: bool,
    /// 今の母音のために押した部品（[`vowel`]）。
    strokes: String,
}

impl Typist {
    /// 位置 `at` のキー `cell` を、向き `direction`（0 は中央）で押した。`flick` なら、続けて押しても次の字に替えない。
    pub(super) fn press(&mut self, at: usize, cell: &Cell, direction: usize, flick: bool) -> Act {
        match cell.role {
            Role::Vowel(stroke) => return self.vowel(stroke),
            Role::Voice => return self.change(),
            Role::Type | Role::Hold => {}
        }
        self.strokes.clear();
        let cycles = direction == 0 && !flick && cell.cycle.len() > 1;
        let before = self.cycle.take().filter(|(key, _)| cycles && *key == at);
        let c = match direction {
            0 => {
                let n = before.map_or(0, |(_, n)| (n + 1) % cell.cycle.len());
                self.cycle = cycles.then_some((at, n));
                cell.cycle.get(n).copied()
            }
            _ => cell.flick[direction],
        };
        let Some(c) = c else {
            return Act::Nothing;
        };
        self.show(c, cell, before.is_some())
    }

    /// 続けて押しているキー `cells` の字を、1 つ前に戻す。
    pub(super) fn back(&mut self, cells: &[Cell]) -> Act {
        let Some((at, n)) = &mut self.cycle else {
            return Act::Nothing;
        };
        let cell = &cells[*at];
        let count = cell.cycle.len();
        *n = (*n + count - 1) % count;
        let c = cell.cycle[*n];
        self.show(c, cell, true)
    }

    fn show(&mut self, c: char, cell: &Cell, replace: bool) -> Act {
        self.last = Some(c);
        self.holding = cell.role == Role::Hold && self.cycle.is_some();
        match self.holding {
            true => Act::Hold { c, replace },
            false => Act::Type {
                erase: usize::from(replace),
                text: c.into(),
            },
        }
    }

    fn vowel(&mut self, stroke: char) -> Act {
        (self.last, self.cycle, self.holding) = (None, None, false);
        let mut strokes = format!("{}{stroke}", self.strokes);
        let mut typed = vowel(&self.strokes).unwrap_or_default();
        // 今の母音に続かなければ、次の母音を始める。
        if vowel(&strokes).is_none() {
            (strokes, typed) = (stroke.into(), "");
        }
        self.strokes = strokes;
        let next = vowel(&self.strokes).unwrap_or_default();
        if next.is_empty() {
            let count = self.strokes.len();
            return Act::Dots { count };
        }
        let same = typed.chars().zip(next.chars());
        let same = same.take_while(|(a, b)| a == b).count();
        Act::Type {
            erase: typed.chars().count() - same,
            text: next.chars().skip(same).collect(),
        }
    }

    fn change(&mut self) -> Act {
        let Some(c) = self.last.and_then(voiced) else {
            return Act::Nothing;
        };
        self.cycle = None;
        self.last = Some(c);
        Act::Type {
            erase: 1,
            text: c.into(),
        }
    }

    /// 直前の字が分からないときに、入力欄の変換中の最後の字を使う。
    pub(super) fn recall(&mut self, last: Option<char>) {
        self.last = self.last.or(last);
    }

    /// 同じキーを続けて押している途中か。
    pub(super) fn cycling(&self) -> bool {
        self.cycle.is_some()
    }

    /// 続けて押すのをやめ、今の字に決める。
    pub(super) fn settle(&mut self) {
        (self.cycle, self.holding) = (None, false);
    }

    /// 1 字消す。まだ打っていない字が残っていれば、それだけを消して、残る ㆍ の数を返す。`None` なら、入力欄の字を消す。
    pub(super) fn erase(&mut self) -> Option<usize> {
        let waiting = !self.strokes.is_empty() && vowel(&self.strokes) == Some("");
        let left = match (self.holding, waiting) {
            (true, _) => Some(0),
            (_, true) => Some(self.strokes.len() - 1),
            _ => None,
        };
        let strokes = "D".repeat(left.unwrap_or_default());
        *self = Self {
            strokes,
            ..Self::default()
        };
        left
    }
}
