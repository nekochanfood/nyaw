use super::{
    BALLOON, TAIL, balloon_outline,
    table::{Cell, Face, Script},
    turned,
    typist::{Act, Typist},
};
use kernel::subsystems::ime::{Engine, keysym};
use kernel::vr::{Quat, Vec3};

/// 向きはコントローラを回した方へ決まる。下を向けて構えても、寝て使っても、頭から見た上下左右で決まる。
#[test]
fn turning_the_controller_picks_the_direction() {
    for head in [0f32, 80.] {
        let head = Quat::from_rotation_x(head.to_radians());
        for pitch in [0f32, -45.] {
            let held = head * Quat::from_rotation_x(pitch.to_radians());
            let turn = |yaw: f32, pitch: f32| {
                let by = Quat::from_rotation_y(yaw.to_radians())
                    * Quat::from_rotation_x(pitch.to_radians());
                let aim = |q: Quat| q * Vec3::NEG_Z;
                turned(aim(held), aim(held * by), head * Vec3::Y)
            };
            assert_eq!(turn(2., 2.), 0);
            assert_eq!([turn(5., 0.), turn(0., 5.)], [1, 2]);
            assert_eq!([turn(-5., 0.), turn(0., -5.)], [3, 4]);
        }
    }
}

/// 吹き出しの三角は、どの向きでも押しているキーの側に出て、キーの中心を指す。
#[test]
fn the_tail_points_at_the_pressed_key() {
    let (middle, near, far) = (BALLOON / 2. + 5., -TAIL, BALLOON + TAIL);
    let tips = [(far, middle), (middle, far), (near, middle), (middle, near)];
    for (direction, tip) in (1..).zip(tips) {
        let outline = balloon_outline(direction, (middle, middle), 8.);
        let outside = |p: &&(f32, f32)| [p.0, p.1].iter().any(|v| *v < -0.1 || *v > BALLOON + 0.1);
        let found: Vec<_> = outline.iter().filter(outside).collect();
        assert_eq!(found, [&tip], "{direction}");
    }
}

/// 打った結果を文字列に反映する（見せているだけの字は、次に打つときに入れる）。
#[derive(Default)]
struct Page {
    typist: Typist,
    text: String,
    held: Option<char>,
}

impl Page {
    fn act(&mut self, act: Act) {
        match act {
            Act::Nothing => {}
            Act::Hold { c, replace } => {
                let held = self.held.replace(c);
                self.text.extend(held.filter(|_| !replace));
            }
            Act::Dots { .. } => self.text.extend(self.held.take()),
            Act::Type { erase, text } => {
                self.text.extend(self.held.take());
                for _ in 0..erase {
                    self.text.pop().unwrap();
                }
                self.text += &text;
            }
        }
    }
    /// `keys` は押すキーの位置。
    fn tap(&mut self, cells: &[Cell], keys: &[usize]) -> String {
        for &at in keys {
            let act = self.typist.press(at, &cells[at], 0, false);
            self.act(act);
        }
        self.text.clone() + &self.held.map(String::from).unwrap_or_default()
    }
}

const STAR: usize = 9;
const ZERO: usize = 10;

#[test]
fn repeated_taps_step_through_the_kana_and_the_small_key_changes_the_last_one() {
    let cells = Script::Kana.cells(Face::Main);
    let mut page = Page::default();
    // おはよう: あ×5、は、や×3、あ×3
    assert_eq!(
        page.tap(&cells, &[0, 0, 0, 0, 0, 5, 7, 7, 7, 0, 0, 0]),
        "おはよう"
    );
    // 一周すると最初の字に戻り、⟲ で前の字に戻る。決めた後は、同じキーでも次の字になる。
    let mut page = Page::default();
    assert_eq!(page.tap(&cells, &[8; 6]), "ら");
    let back = page.typist.back(&cells);
    page.act(back);
    assert_eq!(page.text, "ろ");
    page.typist.settle();
    assert_eq!(page.tap(&cells, &[8]), "ろら");

    let mut page = Page::default();
    for (n, shown) in ["は", "ば", "ぱ", "は"].into_iter().enumerate() {
        let key = if n == 0 { 5 } else { STAR };
        assert_eq!(page.tap(&cells, &[key]), shown);
    }
    let mut page = Page::default();
    assert_eq!(page.tap(&cells, &[3, 3, 3, STAR, 3]), "った");
    // 替えられない字には何もしない。
    assert_eq!(page.tap(&cells, &[6, STAR]), "ったま");
}

#[test]
fn flicks_pick_the_letter_at_once_and_taps_do_not_cycle() {
    let cells = Script::Kana.cells(Face::Main);
    let mut page = Page::default();
    for (at, direction) in [(0, 0), (0, 0), (2, 1), (7, 4), (ZERO, 2)] {
        let act = page.typist.press(at, &cells[at], direction, true);
        page.act(act);
    }
    assert_eq!(page.text, "ああしよん");
    // 字の無い向きでは打たない。
    assert_eq!(page.typist.press(11, &cells[11], 4, true), Act::Nothing);
}

/// 部品の並びと、2 ボル式で打つ字。
#[test]
fn cheonjiin_builds_vowels_from_three_strokes() {
    let cells = Script::Hangul.cells(Face::Main);
    let typed = |keys: &[usize]| Page::default().tap(&cells, keys);
    // 많다: ㅁ ㅣㆍ ㄴ ㅅㅎ ㄷ ㅣㆍ。ㅎ は、決まるまで打たない。
    let mut page = Page::default();
    let keys = [ZERO, ZERO, 0, 1, 4, 7, 7];
    assert_eq!(page.tap(&cells, &keys), "ㅁㅏㄴㅎ");
    assert_eq!((page.text.as_str(), page.held), ("ㅁㅏㄴ", Some('ㅎ')));
    // ㅘ = ㅗ + ㅏ、ㅙ、ㅞ、ㅖ、ㅢ
    assert_eq!(typed(&[1, 2, 0, 1]), "ㅗㅏ");
    assert_eq!(typed(&[1, 2, 0, 1, 0]), "ㅗㅐ");
    assert_eq!(typed(&[2, 1, 1, 0, 0]), "ㅜㅔ");
    assert_eq!(typed(&[1, 1, 0, 0]), "ㅖ");
    assert_eq!(typed(&[2, 0]), "ㅡㅣ");
    // 消すと、まだ打っていない子音か ㆍ だけが消える。
    let mut typist = Typist::default();
    typist.press(1, &cells[1], 0, false);
    typist.press(1, &cells[1], 0, false);
    assert_eq!(
        (typist.erase(), typist.erase(), typist.erase()),
        (Some(1), Some(0), None)
    );
    typist.press(3, &cells[3], 0, false);
    assert_eq!((typist.erase(), typist.erase()), (Some(0), None));
}

/// どの字も、エンジンが受け取る打鍵になる。
#[test]
fn every_letter_has_engine_keys() {
    for script in [Script::Kana, Script::Hangul, Script::Pinyin] {
        for cell in script.cells(Face::Main) {
            let letters = cell.cycle.iter().chain(cell.flick.iter().flatten());
            for &c in letters.filter(|c| !c.is_ascii()) {
                assert!(!script.engine_keys(c).is_empty(), "{script:?} {c}");
                let changed =
                    std::iter::successors(super::table::voiced(c), |c| super::table::voiced(*c));
                for c in changed.take(3) {
                    assert!(!script.engine_keys(c).is_empty(), "{script:?} {c}");
                }
            }
        }
    }
    let keys = |text: &str| text.chars().map(keysym::of_char).collect::<Vec<_>>();
    assert_eq!(Script::Kana.engine_keys('っ'), keys("xtu"));
    assert_eq!(Script::Hangul.engine_keys('ㄲ'), keys("R"));
}

/// 12 キーで打つ言語とエンジンだけに出す。
#[test]
fn only_languages_typed_on_phones_have_twelve_keys() {
    let engine = |id: &str| Engine {
        id: id.into(),
        name: String::new(),
        language: String::new(),
        letters: "",
    };
    assert_eq!(Script::of("ja", None), Some(Script::Kana));
    assert_eq!(Script::of("ja", Some(&engine("mozc"))), Some(Script::Kana));
    for (language, id) in [
        ("en", None),
        ("ko", None),
        ("zh-Hant", Some("rime:cangjie5")),
    ] {
        assert_eq!(Script::of(language, id.map(engine).as_ref()), None);
    }
}
