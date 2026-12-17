use super::*;

fn fields(message: &[u8]) -> Result<Vec<(u64, Value<'_>)>> {
    Fields(message).collect()
}

#[test]
fn messages_are_read_back_and_broken_ones_are_errors() {
    let mut message = Vec::new();
    put(&mut message, 3, 1);
    put(&mut message, 1000, u64::MAX);
    put_bytes(&mut message, 4, "漢字".as_bytes());
    let expected = [
        (3, Value::Number(1)),
        (1000, Value::Number(u64::MAX)),
        (4, Value::Bytes("漢字".as_bytes())),
    ];
    assert_eq!(fields(&message).unwrap(), expected);
    // 途中で切れている、長さが残りより大きい、終わりの印だけがある、終わりの無いグループ。
    for broken in [
        &message[..message.len() - 1],
        b"\x22\xff\x01a",
        b"\x14",
        b"\x13\x08\x01",
    ] {
        assert!(fields(broken).is_err(), "{broken:?}");
    }
    assert!(read(&mut &u32::MAX.to_le_bytes()[..]).is_err());
}

/// 文節（`Preedit.Segment`）はグループで届く。値の無い項目と、知らない項目は読み飛ばす。
#[test]
fn an_output_becomes_an_outcome() {
    let mut preedit = Vec::new();
    put(&mut preedit, 1, 2);
    for (annotation, value) in [(1, "私の"), (2, "名前")] {
        preedit.push(2 << 3 | 3);
        put(&mut preedit, 3, annotation);
        put_bytes(&mut preedit, 4, value.as_bytes());
        preedit.push(2 << 3 | 4);
    }
    let mut list = Vec::new();
    put(&mut list, 1, 1);
    // 番号は負になることがある（かな、英字への変換）。
    for (id, value) in [(0, "名前"), (-3i64 as u64, "ナマエ")] {
        let mut candidate = Vec::new();
        put(&mut candidate, 1, id);
        put_bytes(&mut candidate, 4, value.as_bytes());
        put_bytes(&mut list, 2, &candidate);
    }
    let mut output = Vec::new();
    put(&mut output, 3, 1);
    put_bytes(&mut output, 5, &preedit);
    put_bytes(&mut output, 14, &list);
    put(&mut output, 99, 5);
    let (outcome, ids) = outcome(&output).unwrap();
    assert!(outcome.used && outcome.commit.is_empty());
    assert_eq!(outcome.state.text(), "私の名前");
    assert!(!outcome.state.preedit[0].focused && outcome.state.preedit[1].focused);
    assert_eq!(outcome.state.candidates, ["名前", "ナマエ"]);
    assert_eq!(outcome.state.selected, Some(1));
    assert_eq!(ids, [0, -3i64 as u64]);
}

/// テストの間だけ使う、学習を置くフォルダー。`Mozc` より先に宣言する（後にドロップされ、mozc が終了してから消える）。
struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    // 日本語と空白を含む場所でも動く。
    let name = format!("変換 ime-{}-{name}", std::process::id());
    let dir = Dir(std::env::temp_dir().join(name));
    let _ = std::fs::remove_dir_all(&dir.0);
    dir
}

/// `dir` に学習する mozc。`mozc/build.sh` で作った実行ファイルを、テストの実行ファイルの親のどれかに置く。
fn mozc(dir: &Dir) -> Mozc {
    let exe = std::env::current_exe().unwrap();
    let program = exe.ancestors().map(|dir| dir.join(PROGRAM));
    let program = program.into_iter().find(|p| p.exists()).expect(PROGRAM);
    let mut mozc = Mozc::spawn(&program, &dir.0, Arc::default()).unwrap();
    mozc.begin(ENGINE).unwrap();
    mozc
}

fn tap(mozc: &mut Mozc, keysym: u32) -> Outcome {
    let key = Key {
        keysym,
        ..Key::default()
    };
    mozc.key(key).unwrap()
}

fn write(mozc: &mut Mozc, text: &str) -> Outcome {
    let outcomes = text.chars().map(|c| tap(mozc, keysym::of_char(c)));
    outcomes.last().unwrap()
}

#[test]
#[ignore = "needs panther-mozc.exe"]
fn mozc_converts_and_commits_the_chosen_candidate() {
    let dir = dir("convert");
    let mut m = mozc(&dir);
    assert_eq!(write(&mut m, "nihongo").state.text(), "にほんご");
    assert_eq!(tap(&mut m, keysym::SPACE).state.text(), "日本語");
    let done = tap(&mut m, keysym::RETURN);
    assert_eq!((done.commit.as_str(), done.used), ("日本語", true));
    assert_eq!(done.state, State::default());
    // 確定した字は入力欄にあり、mozc からは取り消せないので、取り消しのキーも入力欄が使う。
    let undo = Key {
        keysym: keysym::BACKSPACE,
        control: true,
        ..Key::default()
    };
    assert!(!m.key(undo).unwrap().used);
    // 変換していないときの Enter は、入力欄が使う。
    assert!(!tap(&mut m, keysym::RETURN).used);

    // 変換の候補は、初めからすべて届く。数字のキーは、候補を選ばずに字として入る。
    write(&mut m, "kanji");
    let state = tap(&mut m, keysym::SPACE).state;
    assert!(state.candidates.len() > 20 && !state.more, "{state:?}");
    assert_eq!(state.selected, Some(0));
    let word = state.candidates[11].clone();
    let chosen = m.select(11).unwrap();
    assert_eq!((chosen.commit, chosen.state), (word, State::default()));
    write(&mut m, "kanji");
    let shown = tap(&mut m, keysym::SPACE).state.text();
    let digit = write(&mut m, "3");
    assert_eq!((digit.commit, digit.state.text()), (shown, "３".to_owned()));
    m.begin(ENGINE).unwrap();

    // まだ選んでいない予測の候補も、選ぶと確定する。
    let typed = write(&mut m, "arigatou").state;
    assert!(
        typed.selected.is_none() && !typed.candidates.is_empty(),
        "{typed:?}"
    );
    let chosen = m.select(0).unwrap();
    assert_eq!(chosen.commit, typed.candidates[0]);

    // 文節が複数あれば、対象の文節だけを確定し、後ろの文節は変換を続けられる。
    write(&mut m, "watasinonamaehanakanodesu");
    let state = tap(&mut m, keysym::SPACE).state;
    assert!(
        state.preedit.len() > 1 && state.preedit[0].focused,
        "{state:?}"
    );
    let rest: String = state.preedit[1..].iter().map(|s| s.text.as_str()).collect();
    let chosen = m.select(0).unwrap();
    assert_eq!(chosen.commit, state.candidates[0]);
    assert_eq!(chosen.state.text(), rest);
}

#[test]
#[ignore = "needs panther-mozc.exe"]
fn every_input_starts_afresh_and_other_keys_come_back() {
    let dir = dir("keys");
    let mut m = mozc(&dir);
    let press = |m: &mut Mozc, key: Key| m.key(key).unwrap();
    // Shift で打った字は、ローマ字として読まずに入る。
    let shifted = Key {
        keysym: keysym::of_char('A'),
        shift: true,
        ..Key::default()
    };
    assert_eq!(press(&mut m, shifted).state.text(), "A");
    // 使わなかったキーは、変換中の文字列を変えない。
    let before = m.state.clone();
    for keysym in [0xff61, 0xffe1] {
        let outcome = tap(&mut m, keysym);
        assert_eq!((outcome.used, outcome.state), (false, before.clone()));
    }
    // 打ちかけの字も、無変換キーで替えた文字の種類も、次の入力には残らない。
    m.begin(ENGINE).unwrap();
    tap(&mut m, 0xff22);
    m.begin(ENGINE).unwrap();
    assert_eq!(write(&mut m, "ka").state.text(), "か");
    m.begin(ENGINE).unwrap();
    // 変換していないときの編集のキーと、ショートカットは、入力欄が使う。
    for keysym in [keysym::BACKSPACE, keysym::LEFT, keysym::ESCAPE, keysym::TAB] {
        assert!(!tap(&mut m, keysym).used, "{keysym:x}");
    }
    let copy = Key {
        keysym: keysym::of_char('c'),
        control: true,
        ..Key::default()
    };
    assert!(!press(&mut m, copy).used);
    // 配列にある、ローマ字でない字。
    for c in "éßあ".chars() {
        println!("{c}: {:?}", tap(&mut m, keysym::of_char(c)));
    }
    // 知らないエンジンは、打鍵を使わない。
    m.begin("no-such-engine").unwrap();
    assert!(!write(&mut m, "a").used);
    m.end().unwrap();
}

#[test]
#[ignore = "needs panther-mozc.exe"]
fn the_learned_words_are_kept_and_a_dead_engine_is_reported() {
    let dir = dir("learn");
    let mut m = mozc(&dir);
    write(&mut m, "kanji");
    let state = tap(&mut m, keysym::SPACE).state;
    let word = state.candidates[4].clone();
    m.select(4).unwrap();
    drop(m);
    // 選んだ候補が、次に起動したときに先頭になる。
    let mut m = mozc(&dir);
    write(&mut m, "kanji");
    assert_eq!(tap(&mut m, keysym::SPACE).state.text(), word);

    let start = Instant::now();
    let keys = 200;
    for _ in 0..keys {
        tap(&mut m, keysym::of_char('a'));
    }
    println!("{:?} per key", start.elapsed() / keys);
    m.child.kill().unwrap();
    let key = Key {
        keysym: keysym::of_char('a'),
        ..Key::default()
    };
    assert!(m.key(key).is_err());
}
