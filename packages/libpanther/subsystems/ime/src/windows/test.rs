//! エンジンのテストが共用する部品と、プロセスの選び方のテスト。

use super::*;
use crate::keysym;

/// 学習した内容を置く一時ディレクトリー。日本語と空白を含む場所でも動くことを兼ねて確認する。
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new(name: &str) -> Self {
        let name = format!("変換 ime-{}-{name}", std::process::id());
        let dir = Self(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&dir.0);
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// テストの実行ファイルの親のどれかに置いた、エンジンの実行ファイル。
pub(super) fn program(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let found = exe.ancestors().map(|dir| dir.join(name));
    found.into_iter().find(|p| p.exists()).expect(name)
}

#[test]
fn a_huge_reply_is_an_error() {
    assert!(read(&mut &u32::MAX.to_le_bytes()[..]).is_err());
}

#[test]
fn only_the_bundled_engines_are_listed() {
    let dir = Dir::new("list");
    let mut engines = Engines::at(&dir.0, &dir.0, Arc::default());
    assert!(engines.engines().unwrap().is_empty());
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join(mozc::PROGRAM), "").unwrap();
    let listed = engines.engines().unwrap();
    assert_eq!(listed, [engine("mozc", "Mozc", "ja")]);
    // 起動できなければ、キー入力を使わずに、呼び出し側へ通知する。
    assert!(engines.begin("mozc").is_err());
    assert!(!engines.key(Key::default()).unwrap().used);
}

#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn every_engine_converts_and_the_input_moves_between_them() {
    let dir = Dir::new("engines");
    let mozc = program(mozc::PROGRAM);
    let mut e = Engines::at(mozc.parent().unwrap(), &dir.0, Arc::default());
    assert_eq!(e.engines().unwrap().len(), 1 + panther::ENGINES.len());
    for _ in 0..2 {
        for (engine, typed, shown) in [
            ("mozc", "nihongo", "にほんご"),
            ("rime:pinyin_simp", "nihao", "ni hao"),
            ("rime:bopomofo_tw", "su3", "ㄋㄧˇ"),
            ("rime:cangjie5", "onf", "onf（人弓火）"),
            ("hangul", "gks", "한"),
        ] {
            e.begin(engine).unwrap();
            let mut state = Default::default();
            for c in typed.chars() {
                let key = Key {
                    keysym: keysym::of_char(c),
                    ..Key::default()
                };
                let outcome = e.key(key).unwrap();
                assert!(outcome.used, "{engine}");
                state = outcome.state;
            }
            assert_eq!(state.text(), shown, "{engine}");
        }
    }
    e.begin("no-such-engine").unwrap();
    assert!(!e.key(Key::default()).unwrap().used);
    // 終了した後は、学習した内容を消せる。
    drop(e);
    std::fs::remove_dir_all(&dir.0).unwrap();
}

/// 変換していないときの、文字を打つ以外の操作（ショートカット、編集と移動のキー、ファンクションキー、修飾キー）は、どのエンジンも
/// 使わず、何も確定しない。呼び出し側が、そのままアプリへ送れる。
#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn no_engine_takes_the_shortcuts_and_editing_keys() {
    const NONE: [bool; 4] = [false; 4];
    const SHIFT: [bool; 4] = [true, false, false, false];
    const CONTROL: [bool; 4] = [false, true, false, false];
    const CONTROL_SHIFT: [bool; 4] = [true, true, false, false];
    const ALT: [bool; 4] = [false, false, true, false];
    const SUPER: [bool; 4] = [false, false, false, true];
    // Back Space、Tab、Enter、Esc、Home から End、Print Screen、Insert、メニュー、テンキーの Enter、Delete。
    let editing = [
        0xff08, 0xff09, 0xff0d, 0xff1b, 0xff61, 0xff63, 0xff67, 0xff8d, 0xffff,
    ];
    let editing = || editing.into_iter().chain(0xff50..=0xff57);
    let functions = || 0xffbe..=0xffc9;
    // 左右の Shift、Ctrl、Alt、Windows キー。
    let modifiers = [
        0xffe1, 0xffe2, 0xffe3, 0xffe4, 0xffe9, 0xffea, 0xffeb, 0xffec,
    ];
    let letters = || ('a'..='z').chain('0'..='9').chain("-=[];',./".chars());
    let letters = || letters().map(keysym::of_char);
    let mut keys: Vec<(u32, [bool; 4])> = Vec::new();
    keys.extend(editing().chain(functions()).map(|k| (k, NONE)));
    keys.extend(modifiers.map(|k| (k, NONE)));
    for with in [SHIFT, CONTROL, CONTROL_SHIFT, ALT, SUPER] {
        keys.extend(editing().chain(functions()).map(|k| (k, with)));
    }
    for with in [CONTROL, CONTROL_SHIFT, ALT, SUPER] {
        keys.extend(letters().chain([keysym::SPACE]).map(|k| (k, with)));
    }

    let dir = Dir::new("shortcuts");
    let mozc = program(mozc::PROGRAM);
    let mut e = Engines::at(mozc.parent().unwrap(), &dir.0, Arc::default());
    let mut taken = Vec::new();
    for engine in std::iter::once("mozc").chain(panther::ENGINES.iter().map(|e| e.id)) {
        e.begin(engine).unwrap();
        for &(keysym, with) in &keys {
            let [shift, control, alt, super_key] = with;
            let key = Key {
                keysym,
                shift,
                control,
                alt,
                super_key,
                ..Key::default()
            };
            let o = e.key(key).unwrap();
            if !o.used && o.commit.is_empty() && o.state == crate::State::default() {
                continue;
            }
            e.begin(engine).unwrap();
            // エンジンが自分の操作に使うキー。Mozc は全角と半角を替えた空白を入れ、Rime は入力方式を切り替える。
            let own = match engine.starts_with("rime:") {
                true => {
                    (keysym, with) == (0xffc1, NONE)
                        || ("12345".chars().map(keysym::of_char).any(|k| k == keysym)
                            && with == CONTROL_SHIFT)
                }
                false => engine == "mozc" && (keysym, with) == (keysym::SPACE, CONTROL_SHIFT),
            };
            if !own {
                taken.push(format!("{engine} {keysym:x} {with:?}: {o:?}"));
            }
        }
    }
    assert!(taken.is_empty(), "{}", taken.join("\n"));

    // 直接入力の間は、文字のキーも使わない（ゲームの操作などに、そのまま使える）。
    e.begin("mozc").unwrap();
    for (keysym, used) in [
        (0xff2a, true), // 半角/全角
        (keysym::of_char('w'), false),
        (keysym::SPACE, false),
    ] {
        let key = Key {
            keysym,
            ..Key::default()
        };
        let o = e.key(key).unwrap();
        assert_eq!((o.used, o.commit.as_str()), (used, ""), "{keysym:x}");
    }
}

/// `engine` で `typed` を打った後の状態。
/// キーに併記する字母の表が、エンジンが実際に受け取る字母と一致する。
#[test]
#[ignore = "needs panther-ime.exe"]
fn the_letters_match_the_engines() {
    let dir = Dir::new("letters");
    let exe = program(mozc::PROGRAM);
    let mut e = Engines::at(exe.parent().unwrap(), &dir.0, Arc::default());
    let layouts = ["2", "3f", "39", "3s", "32", "ahn"].map(|l| ("hangul", Some(l)));
    let rime = [("rime:bopomofo_tw", None), ("rime:cangjie5", None)];
    for (engine, layout) in layouts.into_iter().chain(rime) {
        if let Some(layout) = layout {
            e.set(engine, "layout", layout).unwrap();
        }
        let listed = e.engines().unwrap();
        let letters = listed.iter().find(|e| e.id == engine).unwrap().letters;
        assert!(!letters.is_empty(), "{engine}");
        for letter in letters.split(' ') {
            let key = letter.chars().next().unwrap();
            let letter = &letter[2..];
            // 声調は、音節の後にだけ入る。
            let after = if "ˇˋˊ˙".contains(letter) {
                "a8"
            } else {
                ""
            };
            e.begin(engine).unwrap();
            let mut typed = String::new();
            for c in after.chars().chain([key]) {
                let o = e.key(Key {
                    keysym: keysym::of_char(c),
                    shift: c.is_ascii_uppercase(),
                    ..Key::default()
                });
                let o = o.unwrap();
                typed = o.commit + &o.state.text();
            }
            assert!(typed.contains(letter), "{engine} {layout:?} {key}: {typed}");
        }
    }
}

/// 半角/全角やカタカナのキーで替えた入力モードが分かる。入力を始めなおすとひらがなに戻り、モードの無いエンジンでは無い。
#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn the_input_mode_follows_the_keys() {
    let dir = Dir::new("mode");
    let mozc = program(mozc::PROGRAM);
    let mut e = Engines::at(mozc.parent().unwrap(), &dir.0, Arc::default());
    let mode = |script, direct| Some(Mode { script, direct });
    e.begin("mozc").unwrap();
    assert_eq!(e.mode(), mode('あ', false));
    for (keysym, after) in [
        (0xff2a, mode('あ', true)),
        (0xff2a, mode('あ', false)),
        (0xff26, mode('ア', false)),
        (0xff2a, mode('ア', true)),
        (0xff2a, mode('ア', false)),
        (0xff25, mode('あ', false)),
        (0xff30, mode('A', false)),
    ] {
        let key = Key {
            keysym,
            ..Key::default()
        };
        assert!(e.key(key).unwrap().used);
        assert_eq!(e.mode(), after, "{keysym:x}");
    }
    e.begin("hangul").unwrap();
    assert_eq!(e.mode(), None);
    e.begin("mozc").unwrap();
    assert_eq!(e.mode(), mode('あ', false));
}

fn typed(e: &mut Engines, engine: &str, typed: &str) -> crate::State {
    e.begin(engine).unwrap();
    let mut state = Default::default();
    for c in typed.chars() {
        let key = Key {
            keysym: keysym::of_char(c),
            ..Key::default()
        };
        state = e.key(key).unwrap().state;
    }
    state
}

/// 記録しない入力で選んだ候補は、次の候補の順に影響しない。記録する入力に戻すと影響する。
#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn private_inputs_are_not_learned() {
    let dir = Dir::new("private");
    let mozc = program(mozc::PROGRAM);
    let mut e = Engines::at(mozc.parent().unwrap(), &dir.0, Arc::default());
    for (engine, keys) in [
        ("mozc", "kinou "),
        ("rime:pinyin_simp", "ni"),
        ("rime:bopomofo_tw", "su3"),
    ] {
        let before = typed(&mut e, engine, keys).candidates;
        for private in [true, false] {
            e.set_private(private);
            assert_eq!(typed(&mut e, engine, keys).candidates, before, "{engine}");
            e.select(2).unwrap();
            e.key(Key {
                keysym: keysym::RETURN,
                ..Key::default()
            })
            .unwrap();
            e.set_private(false);
            let after = typed(&mut e, engine, keys).candidates;
            assert_eq!(after == before, private, "{engine} {private}: {after:?}");
        }
    }
}

/// 登録した単語と好みの設定は変換に反映し、学習した内容を消しても残る。
#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn the_settings_reach_the_engines_and_outlive_the_learned_words() {
    use crate::{Edit, Learning, Word, change};
    let dir = Dir::new("settings");
    let programs = program(mozc::PROGRAM).parent().unwrap().to_owned();
    let start = || Engines::at(&programs, &dir.0, Arc::default());
    let word = |text: &str, reading: &str, kind: &str| Word {
        text: text.into(),
        reading: reading.into(),
        kind: kind.into(),
    };
    let words = [
        (
            "mozc",
            "nekochan ",
            word("猫缶🐈", "ねこちゃん", "proper-noun"),
        ),
        ("rime:pinyin_simp", "maomao", word("猫罐头", "maomao", "")),
        ("rime:bopomofo_tw", "al6al6", word("貓罐頭", "al6al6", "")),
        ("rime:cangjie5", "qqqq", word("貓罐頭", "QQQQ", "")),
    ];
    for (engine, _, word) in &words {
        change(&dir.0, Some(engine), &Edit::Add(word.clone())).unwrap();
    }
    let none = word("가", "가", "");
    assert!(change(&dir.0, Some("hangul"), &Edit::Add(none)).is_err());
    let shown = |e: &mut Engines| {
        for (engine, keys, word) in &words {
            let state = typed(e, engine, keys);
            assert!(
                state.candidates.iter().take(3).any(|c| *c == word.text),
                "{engine} {state:?}"
            );
        }
    };
    let mut e = start();
    shown(&mut e);
    let settings = e.settings("mozc").unwrap();
    let dictionary = settings.dictionary.unwrap();
    assert_eq!(dictionary.words, [words[0].2.clone()]);
    assert_eq!(dictionary.kinds.len(), 13);
    assert_eq!(settings.learning, Learning::Own);
    let hangul = e.settings("hangul").unwrap();
    assert_eq!(
        (hangul.dictionary, hangul.learning),
        (None, Learning::Unknown)
    );

    // 好みの設定。既定の値と、変えた後の結果。
    let first = |e: &mut Engines, engine, keys| {
        let state = typed(e, engine, keys);
        state.candidates.first().cloned().unwrap_or(state.text())
    };
    assert_eq!(typed(&mut e, "mozc", "a,").text(), "あ、");
    assert_eq!(first(&mut e, "rime:bopomofo_tw", "xu3"), "裡");
    assert_eq!(typed(&mut e, "hangul", "k").text(), "ㅏ");
    let fuzzy = |e: &mut Engines| {
        let found = typed(e, "rime:pinyin_simp", "zongguo").candidates;
        found.iter().any(|c| c == "中国")
    };
    assert!(!fuzzy(&mut e));
    for (engine, id, value) in [
        ("mozc", "punctuation", "latin"),
        ("rime:bopomofo_tw", "charset", "zh_hans"),
        ("rime:pinyin_simp", "fuzzy", ON),
        ("hangul", "layout", "39"),
    ] {
        // 好みを変えたエンジンのプロセスだけを終了させ、もう一方のプロセスは使い続ける。
        let running = |e: &Engines| (e.mozc.is_some(), e.panther.is_some());
        let (mozc, panther) = running(&e);
        e.set(engine, id, value).unwrap();
        let kept = match engine {
            "mozc" => (false, panther),
            _ => (mozc, false),
        };
        assert_eq!(running(&e), kept);
        let options = e.settings(engine).unwrap().options;
        assert!(options.iter().any(|o| o.id == id && o.value == value));
        assert!(e.set(engine, id, "no such value").is_err());
    }
    let changed = |e: &mut Engines| {
        assert_eq!(typed(e, "mozc", "a,").text(), "あ，");
        assert_eq!(first(e, "rime:bopomofo_tw", "xu3"), "里");
        assert_eq!(typed(e, "hangul", "k").text(), "ㄱ");
        assert!(fuzzy(e));
    };
    changed(&mut e);

    // 拼音の候補を何度か選ぶと上に来る。消すと元の順に戻る。
    let engine = "rime:pinyin_simp";
    let before = typed(&mut e, engine, "shi").candidates;
    for _ in 0..3 {
        let now = typed(&mut e, engine, "shi").candidates;
        let at = now.iter().position(|c| *c == before[8]).unwrap();
        e.select(at).unwrap();
    }
    assert_eq!(typed(&mut e, engine, "shi").candidates[0], before[8]);
    drop(e);
    assert!(
        learned(&dir.0, Some(engine))
            .unwrap()
            .iter()
            .all(|l| l.exists())
    );
    change(&dir.0, Some(engine), &Edit::Forget).unwrap();
    let mut e = start();
    assert_eq!(typed(&mut e, engine, "shi").candidates[..9], before[..9]);
    drop(e);
    change(&dir.0, None, &Edit::Forget).unwrap();
    let mut e = start();
    changed(&mut e);
    // 登録した単語も、選んだ字形に直る。
    e.set("rime:bopomofo_tw", "charset", "zh_hant_tw").unwrap();
    shown(&mut e);

    drop(e);
    change(&dir.0, Some("mozc"), &Edit::Remove(words[0].2.clone())).unwrap();
    let state = typed(&mut start(), "mozc", "nekochan ");
    assert!(!state.candidates.contains(&words[0].2.text), "{state:?}");
}

/// 設定を読めないときは、学習を止めていたかもしれないので、Mozc に学習させない。
#[test]
fn unreadable_settings_turn_the_learning_off() {
    let dir = Dir::new("unreadable");
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join("settings.json"), "{").unwrap();
    let mut engines = Engines::at(&dir.0, &dir.0, Arc::default());
    let settings = engines.settings(mozc::ENGINE).unwrap();
    let learning = settings.options.iter().find(|o| o.id == mozc::LEARNING);
    let learning = learning.map(|o| o.value.as_str());
    assert_eq!((learning, settings.failed), (Some("off"), true));
}
