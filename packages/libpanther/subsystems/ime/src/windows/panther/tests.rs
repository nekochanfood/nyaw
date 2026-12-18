use std::{path::Path, time::Instant};

use super::*;
use crate::{
    keysym,
    windows::test::{Dir, program},
};

#[test]
fn a_reply_becomes_an_outcome() {
    let reply = "used 1\ncommit 你 好\ntext 你\nfocused hao\ncandidate 好\ncandidate 号\nnote hào\nselected 1\nmore 1\n";
    let done = outcome(reply.as_bytes()).unwrap();
    assert!(done.used && done.state.more);
    assert_eq!(
        (done.commit.as_str(), done.state.text()),
        ("你 好", "你hao".into())
    );
    assert!(!done.state.preedit[0].focused && done.state.preedit[1].focused);
    assert_eq!(done.state.candidates, ["好", "号"]);
    // 説明は、直前の候補のもの。説明の無い候補は空。
    assert_eq!(done.state.notes, ["", "hào"]);
    assert_eq!(done.state.selected, Some(1));
    assert_eq!(outcome(b"").unwrap(), Outcome::default());
    for broken in [&b"used"[..], b"what 1", b"selected x", b"text \xff"] {
        assert!(outcome(broken).is_err(), "{broken:?}");
    }
}

fn panther(dir: &Dir, engine: &str) -> Panther {
    let mut panther = Panther::start(&program(PROGRAM), &dir.0, Arc::default()).unwrap();
    panther.begin(engine).unwrap();
    panther
}

fn tap(p: &mut Panther, keysym: u32) -> Outcome {
    let key = Key {
        keysym,
        ..Key::default()
    };
    p.key(key).unwrap()
}

/// 打った字と、最後の打鍵の結果。途中で確定した文字列は、最後の結果の前に付ける。
fn write(p: &mut Panther, text: &str) -> Outcome {
    let mut commit = String::new();
    let mut last = Outcome::default();
    for c in text.chars() {
        let key = Key {
            keysym: keysym::of_char(c),
            shift: c.is_ascii_uppercase(),
            ..Key::default()
        };
        last = p.key(key).unwrap();
        commit += &last.commit;
    }
    last.commit = commit;
    last
}

#[test]
#[ignore = "needs panther-ime.exe"]
fn rime_converts_chinese() {
    let dir = Dir::new("rime");
    let mut p = panther(&dir, "rime:pinyin_simp");
    let state = write(&mut p, "nihao").state;
    assert_eq!(
        (state.candidates[0].as_str(), state.selected),
        ("你好", Some(0))
    );
    let done = tap(&mut p, keysym::SPACE);
    assert_eq!(
        (done.commit.as_str(), done.state),
        ("你好", State::default())
    );
    // 変換していないときの Enter は、入力欄が使う。
    assert!(!tap(&mut p, keysym::RETURN).used);

    // 候補は続きを読み足せ、後のほうの候補も選べる。選んでいる候補は、読み足しても変わらない。
    let first = write(&mut p, "shi").state;
    assert!(first.more, "{first:?}");
    let next = p.more().unwrap().state;
    assert!(next.candidates.len() > first.candidates.len());
    assert!(next.candidates.starts_with(&first.candidates));
    assert_eq!((next.selected, next.text()), (first.selected, first.text()));
    let last = next.candidates.len() - 1;
    let chosen = p.select(last).unwrap();
    assert_eq!(
        (&chosen.commit, chosen.state),
        (&next.candidates[last], State::default())
    );

    // 途中までの候補を選ぶと、残りの変換を続ける。
    let state = write(&mut p, "nihao").state;
    let ni = state.candidates.iter().position(|c| c == "你").unwrap();
    let chosen = p.select(ni).unwrap();
    assert_eq!(
        (chosen.commit.as_str(), chosen.state.text()),
        ("", "你hao".into())
    );
    assert!(!chosen.state.preedit[0].focused && chosen.state.preedit[1].focused);
    p.begin("rime:pinyin_simp").unwrap();
    assert_eq!(write(&mut p, "wo").state.text(), "wo");

    p.begin("rime:bopomofo_tw").unwrap();
    write(&mut p, "su3cl3");
    assert_eq!(tap(&mut p, keysym::RETURN).commit, "你好");
    // 台湾の字体になる（OpenCC の辞書を使う）。
    let state = write(&mut p, "xu3").state;
    assert!(state.candidates.iter().any(|c| c == "裡"), "{state:?}");

    p.begin("rime:cangjie5").unwrap();
    assert_eq!(write(&mut p, "onf ").commit, "你");

    // 設定の無い入力方式は、始められない。始められなくても、ほかの入力方式は使える。
    assert!(p.begin("rime:nothing").is_err());
    p.begin("rime:pinyin_simp").unwrap();
    assert_eq!(write(&mut p, "wo").state.text(), "wo");
}

/// `from` の中身を、`to` へそのまま写す。
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, target).unwrap();
        }
    }
}

#[test]
#[ignore = "needs panther-ime.exe"]
fn rime_cannot_begin_without_its_bundled_schema() {
    // 同梱の配置を写し、拼音のスキーマだけを除く。新しいプロセスと空の学習先で比べる。
    let program = program(PROGRAM);
    let bundle = Dir::new("rime-bundle");
    copy(program.parent().unwrap(), &bundle.0);
    std::fs::remove_file(bundle.0.join("rime/build/pinyin_simp.schema.yaml")).unwrap();
    let dir = Dir::new("rime-missing");
    let exe = bundle.0.join(program.file_name().unwrap());
    let mut p = Panther::start(&exe, &dir.0, Arc::default()).unwrap();
    assert!(p.begin("rime:pinyin_simp").is_err());
    // ほかのスキーマは、同じ配置で始められる。
    p.begin("rime:bopomofo_tw").unwrap();
    write(&mut p, "su3cl3");
    assert_eq!(tap(&mut p, keysym::RETURN).commit, "你好");
    // 学習先や実行ファイルを消す前に、エンジンを終える。
    drop(p);
}

#[test]
#[ignore = "needs panther-ime.exe"]
fn hangul_composes_syllables_and_converts_them_to_hanja() {
    let dir = Dir::new("hangul");
    let mut p = panther(&dir, "hangul");
    // 次の音節へ進むと、前の音節を確定する。
    let typed = write(&mut p, "gksrmf");
    assert_eq!(
        (typed.commit.as_str(), typed.state.text()),
        ("한", "글".into())
    );
    assert_eq!(tap(&mut p, keysym::BACKSPACE).state.text(), "그");
    // 確定と、使わなかった打鍵が一緒に届く。
    let done = tap(&mut p, keysym::RETURN);
    assert_eq!((done.commit.as_str(), done.used), ("그", false));
    assert!(!tap(&mut p, keysym::BACKSPACE).used);
    let digit = write(&mut p, "rk1");
    assert_eq!((digit.commit.as_str(), digit.used), ("가", false));
    // Shift で打つ字。Caps Lock の大文字は、Shift で打った字にならない。
    assert_eq!(write(&mut p, "Rk").state.text(), "까");
    p.begin("hangul").unwrap();
    assert_eq!(tap(&mut p, keysym::of_char('R')).state.text(), "ㄱ");
    p.begin("hangul").unwrap();
    // 修飾キーだけを押しても、組み立て中の音節は変わらない。ショートカットは、確定してから入力欄が使う。
    write(&mut p, "gk");
    let shift = tap(&mut p, 0xffe1);
    assert_eq!((shift.used, shift.state.text()), (false, "하".into()));
    let copy = Key {
        keysym: keysym::of_char('c'),
        control: true,
        ..Key::default()
    };
    let copy = p.key(copy).unwrap();
    assert_eq!((copy.commit.as_str(), copy.used), ("하", false));

    // 漢字キーで漢字の候補を出す。
    write(&mut p, "gks");
    let state = tap(&mut p, 0xff34).state;
    assert_eq!(state.selected, Some(0));
    assert_eq!(
        tap(&mut p, keysym::UP).state.selected,
        Some(state.candidates.len() - 1)
    );
    assert_eq!(tap(&mut p, keysym::DOWN).state.selected, Some(0));
    // 取り消すと、音節の組み立てに戻る。
    let closed = tap(&mut p, keysym::ESCAPE);
    assert_eq!((closed.used, closed.state.text()), (true, "한".into()));
    assert!(closed.state.candidates.is_empty());
    // ショートカットは候補を操作せず、音節を確定してから入力欄が使う。
    tap(&mut p, 0xff34);
    let enter = Key {
        keysym: keysym::RETURN,
        control: true,
        ..Key::default()
    };
    let enter = p.key(enter).unwrap();
    assert_eq!(
        (enter.commit.as_str(), enter.used, enter.state),
        ("한", false, State::default())
    );
    write(&mut p, "gks");
    tap(&mut p, 0xff34);
    let han = state.candidates.iter().position(|c| c == "韓").unwrap();
    // 漢字の候補には、意味と読みの説明が付く。
    assert!(
        state.notes[han].contains('한'),
        "{:?}",
        state.notes.get(han)
    );
    let chosen = p.select(han).unwrap();
    assert_eq!(
        (chosen.commit.as_str(), chosen.state),
        ("韓", State::default())
    );
    // 漢字の無い字では、候補を出さない。
    write(&mut p, "r");
    assert!(tap(&mut p, 0xff34).state.candidates.is_empty());
}

/// 12 キーでは、拼音を数字で打てる。ハングルは、打ち方の設定によらず 2 ボル式のキーで打てる。
#[test]
#[ignore = "needs panther-ime.exe"]
fn a_twelve_key_pad_types_pinyin_in_digits_and_hangul_in_dubeolsik() {
    let dir = Dir::new("pad");
    let mut p = panther(&dir, PINYIN);
    Store::set(&dir.0, "hangul", LAYOUT, "3f").unwrap();
    for fuzzy in [ON, crate::OFF] {
        Store::set(&dir.0, PINYIN, FUZZY, fuzzy).unwrap();
        p.store = Store::load(&dir.0).unwrap();
        p.set_pad(true);
        p.begin(PINYIN).unwrap();
        let state = write(&mut p, "64426").state;
        let at = state.candidates.iter().position(|c| c == "你好");
        assert_eq!(at, Some(0), "{state:?}");
        assert!(state.notes[0].contains("ni"), "{state:?}");
        assert_eq!(tap(&mut p, keysym::BACKSPACE).state.text().len(), 5);
        write(&mut p, "6");
        assert_eq!(write(&mut p, ",").commit, "你好，");
    }
    p.begin("hangul").unwrap();
    assert_eq!(write(&mut p, "gks").state.text(), "한");
    // 合わさった母音は、打ったキーの数だけ消せる。
    p.begin("hangul").unwrap();
    assert_eq!(write(&mut p, "rhk").state.text(), "과");
    assert_eq!(tap(&mut p, keysym::BACKSPACE).state.text(), "고");
    assert_eq!(write(&mut p, "o").state.text(), "괘");
    p.set_pad(false);
    p.begin("hangul").unwrap();
    assert_ne!(write(&mut p, "gks").state.text(), "한");
}

#[test]
#[ignore = "needs panther-ime.exe"]
fn the_learned_words_are_kept_and_a_dead_engine_is_reported() {
    let dir = Dir::new("rime-learn");
    let engine = "rime:pinyin_simp";
    let start = Instant::now();
    let mut p = panther(&dir, engine);
    println!("{:?} to start", start.elapsed());
    let state = write(&mut p, "shi").state;
    let word = state.candidates[6].clone();
    p.select(6).unwrap();
    let start = Instant::now();
    drop(p);
    println!("{:?} to stop", start.elapsed());
    let mut p = panther(&dir, engine);
    let learned = write(&mut p, "shi").state.candidates;
    assert!(
        learned
            .iter()
            .position(|c| *c == word)
            .is_some_and(|i| i < 6),
        "{word} {learned:?}"
    );

    p.begin(engine).unwrap();
    let start = Instant::now();
    let keys = 200;
    for _ in 0..keys / 2 {
        tap(&mut p, keysym::of_char('a'));
        tap(&mut p, keysym::BACKSPACE);
    }
    println!("{:?} per key", start.elapsed() / keys);
    p.program.child.kill().unwrap();
    assert!(p.key(Key::default()).is_err());
}
