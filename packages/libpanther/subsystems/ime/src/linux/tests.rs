use super::*;
use std::io::Read;

/// 候補の字と説明は、アドオンが通知した字と説明をつなぐと届いた文字列になるときだけ分ける。
#[test]
fn notes_come_from_the_addon_only_when_they_match() {
    let panel = |shown: &[&str]| {
        let mut panel = Panel::default();
        panel.4 = shown
            .iter()
            .map(|s| (String::new(), (*s).to_owned()))
            .collect();
        panel
    };
    let word = |text: &str, note: &str, space| (text.to_owned(), note.to_owned(), space);
    let pair = |text: &str, note: &str| (text.to_owned(), note.to_owned());
    // 説明の中の角かっこ（Mozc の `[全]`）も、字の中の空白も、そのまま分けられる。Mozc の包みは外す。
    let shown = panel(&["ア [[全]カタカナ]", "hello world", "橋\nはし [用例] [人名]"]);
    let words = [
        word("ア", "[[全]カタカナ]", true),
        word("hello world", "", true),
        word("橋\nはし", "[用例] [人名]", true),
    ];
    assert_eq!(
        candidates("mozc", &shown, &words),
        [
            pair("ア", "[全]カタカナ"),
            pair("hello world", ""),
            pair("橋", "用例 人名")
        ]
    );
    // 空白を挟まないエンジンもある。ほかのエンジンの説明は、そのまま出す。
    let shown = panel(&["韓나라 이름 한"]);
    assert_eq!(
        candidates("hangul", &shown, &[word("韓", "나라 이름 한", false)]),
        [pair("韓", "나라 이름 한")]
    );
    // アドオンが無いか、知らせが別の更新のものなら、分けずに字として出す。
    let shown = panel(&["今日 [今日の日付]", "明日"]);
    assert_eq!(
        candidates("mozc", &shown, &[word("昨日", "", true)]),
        [pair("今日 [今日の日付]", ""), pair("明日", "")]
    );
}

#[test]
fn fcitx_languages_become_the_codes_of_the_screens() {
    for (code, expected) in [
        ("ja", Some("ja")),
        ("zh_CN", Some("zh-Hans")),
        ("zh_HK", Some("zh-Hant")),
        ("pt_BR", Some("pt")),
        ("", None),
        ("*", None),
    ] {
        assert_eq!(language(code).as_deref(), expected, "{code}");
    }
}

#[test]
fn words_keep_their_text_in_the_fcitx_dictionary() {
    let word = |text: &str| Word {
        text: text.into(),
        reading: "mao".into(),
        kind: String::new(),
    };
    let line = |text: &str| custom_phrase(&word(text));
    assert_eq!(line("猫").as_deref(), Some("mao,1=\"猫\"\n"));
    assert_eq!(line(r#"a"\b"#).as_deref(), Some("mao,1=\"a\\\"\\\\b\"\n"));
    // fcitx5 が `#` を1つ外すので、2つにする。
    assert_eq!(line("#猫").as_deref(), Some("mao,1=\"##猫\"\n"));
    assert_eq!(line("#$猫"), None);
    assert_eq!(line("$猫").as_deref(), Some("mao,1=\"$猫\"\n"));
    // 書けない単語は、登録するときに断る。
    assert!(!writable("pinyin", &word("#$猫")));
    assert!(writable("pinyin", &word("#猫")));
    // 双拼の学習を消すと、拼音の学習も消える。
    assert!(
        learned_together("shuangpin") && learned_together("pinyin") && !learned_together("rime")
    );
}

#[test]
fn only_engine_names_choose_what_forgetting_removes() {
    let dir = Path::new("/app");
    let data = dir.join(DATA);
    // 保存先の外や、ほかのエンジンの置き場を指す名前は断る（何も消さない）。
    for engine in ["", "..", "../..", "a/b", "/etc", "table", "pinyin/../.."] {
        assert!(learned(dir, Some(engine)).is_err(), "{engine:?}");
        assert_eq!(learning(dir, engine), Learning::Unknown, "{engine:?}");
    }
    assert_eq!(
        learned(dir, Some("wbx")).unwrap(),
        [
            data.join("table/wbx.history"),
            data.join("table/wbx.user.dict"),
        ]
    );
    assert_eq!(learned(dir, Some("kkc")).unwrap(), [data.join("kkc")]);
    assert_eq!(
        learned(dir, Some("shuangpin")).unwrap(),
        [data.join("pinyin")]
    );
}

/// テストの間だけ使うフォルダー。fcitx5 より先に宣言する（後にドロップされ、fcitx5 が終了してから消える）。
struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start(name: &str) -> (Dir, Fcitx) {
    start_with(name, Arc::new(AtomicBool::new(false)))
}

/// 新しく作ったテスト用のフォルダー。
fn fresh(name: &str) -> Dir {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("ime-test-{}-{nanos}-{name}", std::process::id());
    let path = std::env::temp_dir().join(name);
    // 共有の一時フォルダーに、ほかのユーザーが先に置いたもの（リンクなど）を使わないよう、新しく作れたときだけ使う。
    std::fs::create_dir(&path).unwrap();
    Dir(path)
}

fn start_with(name: &str, stop: Arc<AtomicBool>) -> (Dir, Fcitx) {
    let dir = fresh(name);
    let fcitx = Fcitx::start(&dir.0, stop, None).unwrap();
    (dir, fcitx)
}

/// 専用の fcitx5 で `engine` を使う。実際の fcitx5 とエンジンが要るので、ふだんは実行しない。
fn fcitx(name: &str, engine: &str) -> (Dir, Fcitx) {
    let (dir, mut fcitx) = start(name);
    fcitx.begin(engine).unwrap();
    assert_eq!(fcitx.engine, engine);
    (dir, fcitx)
}

/// エンジンが、Ubuntu 26.04 の古いバージョンか（`fcitx/test.sh` が設定する）。Mozc（2.29）は候補の説明を字に含めて返し、拼音（5.1.12）には
/// 学習を止める設定がない。
fn old_engines() -> bool {
    std::env::var_os("PANTHER_OLD_ENGINES").is_some()
}

fn tap(fcitx: &mut Fcitx, keysym: u32) -> Outcome {
    let key = Key {
        keysym,
        ..Key::default()
    };
    fcitx.key(key).unwrap()
}

fn write(fcitx: &mut Fcitx, text: &str) -> Outcome {
    let outcomes = text.chars().map(|c| tap(fcitx, keysym::of_char(c)));
    outcomes.last().unwrap()
}

/// 入力を始める前に候補を選ばれても止まらず、一覧を何度調べても、受信のキューがあふれて応答が止まることはない。
#[test]
#[ignore = "needs fcitx5"]
fn a_fresh_engine_survives_stale_picks_and_repeated_listing() {
    let (_dir, mut f) = start("fresh");
    assert_eq!(f.select(0).unwrap().state, State::default());
    for _ in 0..1100 {
        f.engines().unwrap();
    }
}

#[test]
#[ignore = "needs fcitx5 with mozc"]
fn mozc_converts_and_pages_through_the_candidates() {
    let (_dir, mut f) = fcitx("mozc", "mozc");
    assert!(f.engines().unwrap().iter().any(|e| e.language == "ja"));
    assert_eq!(write(&mut f, "nihongo").state.text(), "にほんご");
    assert_eq!(tap(&mut f, keysym::SPACE).state.text(), "日本語");
    let done = tap(&mut f, keysym::RETURN);
    assert_eq!((done.commit.as_str(), done.used), ("日本語", true));
    assert_eq!(done.state, State::default());
    // 変換していないときの Enter は、入力欄が使う。
    assert!(!tap(&mut f, keysym::RETURN).used);

    // Space で次のページの候補へ進んでも、前のページの候補は一覧に残り、選べる。
    write(&mut f, "kanji");
    let first = tap(&mut f, keysym::SPACE);
    let first = match first.state.candidates.is_empty() {
        true => tap(&mut f, keysym::SPACE).state,
        false => first.state,
    };
    let page = first.candidates.len();
    let mut state = first.clone();
    for _ in 0..page * 2 {
        let before = state.selected.unwrap();
        state = tap(&mut f, keysym::SPACE).state;
        assert_eq!(state.selected, Some(before + 1));
        assert_eq!(state.candidates[..page], first.candidates);
    }
    for _ in 0..page {
        let before = state.selected.unwrap();
        state = tap(&mut f, keysym::UP).state;
        assert_eq!(state.selected, Some(before - 1));
    }
    let chosen = f.select(0).unwrap();
    assert!(first.candidates[0].starts_with(&chosen.commit) && !chosen.commit.is_empty());

    // 候補を最後まで読み足し、初めのページの候補と、後のページの候補を選ぶ。
    for wanted in [2, 11] {
        write(&mut f, "kanji");
        tap(&mut f, keysym::SPACE);
        let mut state = tap(&mut f, keysym::SPACE).state;
        assert!(state.more && state.selected.is_some(), "{state:?}");
        // 読み足しても、選んでいる候補と変換中の文字列は変わらない。
        let chosen = (state.selected, state.text());
        while state.more {
            let before = state.candidates.len();
            state = f.more().unwrap().state;
            assert!(state.candidates.len() > before);
            assert_eq!((state.selected, state.text()), chosen);
        }
        assert!(state.candidates.len() > 20, "{state:?}");
        // 説明は、アドオンから字と分けて受け取る（`[全]` のような角かっこを含む説明も分かれる）。
        if old_engines() {
            let joined = state.candidates.iter().any(|c| c.ends_with(" [カタカナ]"));
            assert!(
                joined && state.notes.iter().all(String::is_empty),
                "{state:?}"
            );
        } else {
            let katakana = state.candidates.iter().zip(&state.notes);
            let katakana: Vec<_> = katakana.filter(|(_, n)| n.contains("カタカナ")).collect();
            assert!(
                !katakana.is_empty() && katakana.iter().all(|(c, _)| !c.contains(['[', ' '])),
                "{state:?}"
            );
        }
        let word = state.candidates[wanted].clone();
        let chosen = f.select(wanted).unwrap();
        // 候補には `[半角]` のような注記が付くことがある。
        assert!(
            !chosen.commit.is_empty() && word.starts_with(&chosen.commit),
            "{word} {chosen:?}"
        );
        assert_eq!(chosen.state, State::default());
    }

    // まだ選んでいない予測の候補も、選ぶと確定する。
    let typed = write(&mut f, "arigatou").state;
    assert!(
        typed.selected.is_none() && !typed.candidates.is_empty(),
        "{typed:?}"
    );
    while f.more {
        f.more().unwrap();
        assert_eq!(f.state().text(), "ありがとう");
    }
    let chosen = f.select(0).unwrap();
    assert!(!chosen.commit.is_empty(), "{chosen:?}");
    assert_eq!(chosen.state, State::default());

    // 入力を終えると、変換中の文字列は残らない。
    write(&mut f, "ab");
    f.end().unwrap();
    assert_eq!(write(&mut f, "ka").state.text(), "か");
    // Ctrl+Space は fcitx5 の切り替えにならない。
    tap(&mut f, keysym::ESCAPE);
    f.key(Key {
        keysym: keysym::SPACE,
        control: true,
        ..Key::default()
    })
    .unwrap();
    assert_eq!(write(&mut f, "ki").state.text(), "き");
}

#[test]
#[ignore = "needs fcitx5 with pinyin, chewing, hangul and mozc"]
fn the_other_engines_convert_and_unknown_ones_pass_the_keys() {
    let (_dir, mut f) = fcitx("others", "pinyin");
    let typed = write(&mut f, "nihao").state;
    assert!(typed.candidates.iter().any(|c| c == "你好"), "{typed:?}");
    assert_eq!(f.select(0).unwrap().commit, "你好");
    // 2番目の候補を選んでから読み足しても、選んでいる候補は変わらない（拼音はページを送ると先頭を選ぶ）。
    let typed = write(&mut f, "shi").state;
    assert!(typed.more, "{typed:?}");
    let chosen = tap(&mut f, keysym::TAB).state;
    assert_eq!(chosen.selected, Some(1), "{chosen:?}");
    let more = f.more().unwrap().state;
    assert!(more.candidates.len() > chosen.candidates.len(), "{more:?}");
    assert_eq!(more.selected, Some(1), "{more:?}");
    assert_eq!(f.select(1).unwrap().commit, chosen.candidates[1]);

    f.begin("hangul").unwrap();
    assert_eq!(write(&mut f, "gks").state.text(), "한");
    // 確定と、使わなかったキー入力が一緒に届く。
    let done = tap(&mut f, keysym::RETURN);
    assert_eq!((done.commit.as_str(), done.used), ("한", false));

    f.begin("chewing").unwrap();
    assert!(write(&mut f, "su3").state.text().contains('你'));

    f.begin("no-such-engine").unwrap();
    assert!(!tap(&mut f, keysym::of_char('a')).used);
    f.begin("mozc").unwrap();
    assert_eq!(write(&mut f, "a").state.text(), "あ");
}

/// キー入力を続けても、候補が前のキー入力のものとずれない。
#[test]
fn the_registered_inputs_are_read_from_the_profile() {
    let profile = "[Groups/0]
# Group Name
Name=Default
# Layout
Default Layout=jp
# Default Input Method
DefaultIM=mozc

[Groups/0/Items/0]
# Name
Name=keyboard-us-intl
# Layout
Layout=

[Groups/0/Items/1]
Name=mozc
# Layout
# Layout=

[Groups/1]
Name=Other
Default Layout=us

[Groups/1/Items/0]
Name=hangul
Layout=kr

[Groups/1/Items/1]
Name=keyboard-us-intl
Layout=

[GroupOrder]
0=Default
1=Other
";
    let item = |engine: Option<&str>, layout: &str, variant: &str| Registered {
        engine: engine.map(Into::into),
        layout: (layout.into(), variant.into()),
    };
    assert_eq!(
        read_profile(profile),
        [
            item(None, "us", "intl"),
            item(Some("mozc"), "jp", ""),
            item(Some("hangul"), "kr", ""),
        ]
    );
    assert_eq!(read_profile("broken"), []);
}

/// キーに併記する字母の表が、エンジンが実際に受け取る字母と一致する。倉頡は、変換中の字が英字のままなので確認できない。
#[test]
#[ignore = "needs fcitx5 with hangul and chewing"]
fn the_letters_match_the_engines() {
    let (_dir, mut f) = start("letters");
    let listed = f.engines().unwrap();
    for id in ["hangul", "chewing"] {
        let engine = listed.iter().find(|e| e.id == id).expect(id);
        for letter in engine.letters.split(' ') {
            let (key, letter) = letter.split_once('=').unwrap();
            // 声調は、音節の後にだけ入る。
            if "ˇˋˊ˙".contains(letter) {
                continue;
            }
            f.begin(id).unwrap();
            let typed = write(&mut f, key);
            let typed = typed.commit + &typed.state.text();
            assert!(typed.contains(letter), "{id} {key}: {typed}");
        }
    }
}

/// 変換の対象の先頭は候補のウィンドウの位置なので、字の入る位置にはしない。
#[test]
fn the_start_of_the_target_is_not_the_caret() {
    let text = |parts: &[(&str, i32)]| parts.iter().map(|(t, f)| ((*t).into(), *f)).collect();
    let kana: Text = text(&[("きょう", 8)]);
    assert_eq!(caret(&kana, 3), Some(3));
    assert_eq!(caret(&kana, 0), Some(0));
    let converting: Text = text(&[("今日は", 8), ("良い", 8 | HIGHLIGHT)]);
    assert_eq!(caret(&converting, 9), None);
    assert_eq!(caret(&converting, -1), None);
    assert_eq!(caret(&Text::new(), 0), None);
}

/// 半角/全角やカタカナのキーで替えた入力モードが、そのキー入力の結果と一緒に分かる。モードの無いエンジンに替えると無くなる。
#[test]
#[ignore = "needs fcitx5 with mozc and hangul"]
fn the_input_mode_follows_the_keys() {
    let (_dir, mut fcitx) = fcitx("mode", "mozc");
    let mode = |script, direct| Some(Mode { script, direct });
    // Mozc のモードは fcitx5 が保存しないが、前の操作によらないように、ひらがなにしてから始める。
    tap(&mut fcitx, 0xff25);
    for (key, after) in [
        (0xff2a, mode('あ', true)),
        (0xff2a, mode('あ', false)),
        (0xff26, mode('ア', false)),
        (0xff2a, mode('ア', true)),
        (0xff2a, mode('ア', false)),
        (0xff25, mode('あ', false)),
    ] {
        assert!(tap(&mut fcitx, key).used);
        assert_eq!(fcitx.mode(), after, "{key:x}");
    }
    fcitx.begin("hangul").unwrap();
    assert_eq!(fcitx.mode(), None);
    fcitx.begin("mozc").unwrap();
    assert_eq!(fcitx.mode(), mode('あ', false));
}

#[test]
#[ignore = "needs fcitx5 with mozc"]
fn results_belong_to_their_key() {
    let (_dir, mut f) = fcitx("order", "mozc");
    let start = Instant::now();
    for round in 0..40 {
        for (key, shown) in [('k', "ｋ"), ('a', "か"), ('n', "かｎ"), ('a', "かな")] {
            let state = tap(&mut f, keysym::of_char(key)).state;
            assert_eq!(state.text(), shown, "round {round}");
        }
        let state = tap(&mut f, keysym::SPACE).state;
        assert!(state.preedit.iter().any(|s| s.focused), "round {round}");
        tap(&mut f, keysym::ESCAPE);
        tap(&mut f, keysym::ESCAPE);
        let empty = f.end().map(|()| f.state()).unwrap();
        assert_eq!(empty, State::default());
    }
    println!("{:?} per key", start.elapsed() / (40 * 7));
}

/// fcitx5 が落ちると、呼び出しは `Err` になって戻る。
#[test]
#[ignore = "needs fcitx5 with mozc"]
fn a_dead_fcitx_is_reported() {
    let (_dir, mut f) = fcitx("dead", "mozc");
    write(&mut f, "a");
    let mut child = f._fcitx.child();
    child.kill().unwrap();
    child.wait().unwrap();
    drop(child);
    let start = Instant::now();
    assert!(f.key(Key::default()).is_err());
    assert!(start.elapsed() < CALL_TIMEOUT + Duration::from_secs(1));
}

/// どの言語のエンジンでも、打って、候補か変換の結果を確定できる。入っていないエンジンは飛ばす。
#[test]
#[ignore = "needs fcitx5 and engines of several languages"]
fn engines_of_many_languages_convert() {
    /// 打つ字、確定するキー（0なら候補を選ぶ）、確定する文字列。
    const CASES: [(&str, &str, u32, &str); 23] = [
        ("pinyin", "nihao", 0, "你好"),
        ("shuangpin", "nihk", 0, "你好"),
        ("rime", "nihao", 0, "你好"),
        ("wbx", "wqvb", 0, "你好"),
        ("wubi98", "wqvb", 0, "你好"),
        ("cangjie5", "onf", 0, "你"),
        ("array30", "a", 0, "一"),
        ("boshiamy", "a", 0, "對"),
        ("jyutping-table", "nei", keysym::SPACE, "㛅"),
        ("chewing", "su3cl3", keysym::RETURN, "你好"),
        ("hangul", "gksrmf", keysym::RETURN, "한글"),
        ("mozc", "nihongo ", keysym::RETURN, "日本語"),
        ("anthy", "nihongo  ", 0, "日本語"),
        ("kkc", "nihongo ", keysym::RETURN, "日本語"),
        // 変換した後の Enter は、改行としても使う。
        ("skk", "Nihongo ", 0x006a, "日本語"),
        ("unikey", "vieejt", keysym::RETURN, "việt"),
        ("m17n_vi_telex", "vieetj", keysym::RETURN, "việt"),
        ("m17n_hi_itrans", "namaste", keysym::RETURN, "नमस्ते"),
        ("m17n_ta_phonetic", "vaNakkam", keysym::RETURN, "வணக்கம்"),
        ("sayura", "ka", keysym::RETURN, "කා"),
        (
            "meltype",
            "kyouhagoogledekensaku",
            keysym::RETURN,
            "今日はgoogleで検索",
        ),
        ("meltype", "nihongo ", 0, "日本語"),
        ("meltype", "hello", keysym::RETURN, "hello"),
    ];
    let (_dir, mut f) = start("many");
    let installed = f.engines().unwrap();
    for (engine, typed, key, expected) in CASES {
        if !installed.iter().any(|e| e.id == engine) {
            println!("{engine}: not installed");
            continue;
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut commit = String::new();
        // Rime は、初めて使うときに辞書を作り終えるまで、キー入力を使わない。
        while {
            f.begin(engine).unwrap();
            !tap(&mut f, keysym::of_char(typed.chars().next().unwrap())).used
        } {
            assert!(Instant::now() < deadline, "{engine} does not use the keys");
            thread::sleep(Duration::from_millis(200));
        }
        f.begin(engine).unwrap();
        for c in typed.chars() {
            commit += &tap(&mut f, keysym::of_char(c)).commit;
        }
        // Meltype は、打った後も変換を進める。
        let found = |f: &Fcitx| {
            f.state()
                .candidates
                .iter()
                .position(|c| c.starts_with(expected))
        };
        while !(commit.clone() + &f.state().text()).contains(expected) && found(&f).is_none() {
            assert!(
                Instant::now() < deadline,
                "{engine}: {commit:?} {:?}",
                f.state()
            );
            thread::sleep(Duration::from_millis(50));
            commit += &f.poll().unwrap().unwrap_or_default().commit;
        }
        if key == 0 {
            let at = found(&f).unwrap_or_else(|| panic!("{engine}: {:?}", f.state()));
            commit += &f.select(at).unwrap().commit;
        }
        // 候補を選んでも、確定しないエンジンもある。
        if !f.state().preedit.is_empty() {
            commit += &tap(&mut f, if key == 0 { keysym::RETURN } else { key }).commit;
        }
        assert_eq!(commit, expected, "{engine}");
        println!("{engine}: {commit}");
    }
}

/// `Ime` をドロップしたら（`stop` が立ったら）、呼び出しを待っている途中でも fcitx5 は終了し、呼び出しは `Err` で戻る。
#[test]
#[ignore = "needs fcitx5"]
fn a_stop_ends_fcitx_even_while_waiting() {
    let stop = Arc::new(AtomicBool::new(false));
    let (_dir, mut f) = start_with("stop", stop.clone());
    stop.store(true, Ordering::Relaxed);
    let start = Instant::now();
    while f._fcitx.running() {
        assert!(start.elapsed() < STOP_TIMEOUT, "fcitx5 is still running");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(f.end().is_err());
}

/// 入っているエンジンの好みの項目を変えられ、登録した単語と学習した内容は別々に残る。
#[test]
#[ignore = "needs fcitx5 with mozc, chinese-addons and hangul"]
fn the_settings_reach_the_engines_and_outlive_the_learned_words() {
    use crate::{Edit, Word, change};
    let word = Word {
        text: "猫\"罐\\头".into(),
        reading: "maomao".into(),
        kind: String::new(),
    };
    let (dir, f) = start("settings");
    drop(f);
    change(&dir.0, Some("pinyin"), &Edit::Add(word.clone())).unwrap();
    for engine in ["mozc", "hangul"] {
        assert!(change(&dir.0, Some(engine), &Edit::Add(word.clone())).is_err());
    }
    let restart = || Fcitx::start(&dir.0, Arc::default(), None).unwrap();
    let typed = |f: &mut Fcitx, engine: &str, text: &str| {
        f.begin(engine).unwrap();
        write(f, text).state
    };
    let shown = |f: &mut Fcitx| {
        let state = typed(f, "pinyin", "maomao");
        let found = state.candidates.iter().take(3).any(|c| *c == word.text);
        assert!(found, "{state:?}");
    };
    let mut f = restart();
    shown(&mut f);
    let settings = f.settings("pinyin").unwrap();
    assert_eq!(
        settings.dictionary.unwrap().words,
        std::slice::from_ref(&word)
    );
    assert_eq!(settings.learning, Learning::Own);
    assert_eq!(f.settings("mozc").unwrap().learning, Learning::Shared);
    assert!(f.settings("no-such-engine").unwrap().options.is_empty());

    // 配列を変えると、次の入力から変わる。再起動しても、fcitx5 が保存できなくても、学習した内容を消しても残る。
    assert_eq!(typed(&mut f, "hangul", "k").text(), "ㅏ");
    f.set("hangul", "Keyboard", "Sebeolsik 390").unwrap();
    assert!(f.set("hangul", "Keyboard", "no such layout").is_err());
    assert!(f.set("hangul", "no such option", ON).is_err());
    assert_eq!(typed(&mut f, "hangul", "k").text(), "ㄱ");
    assert_eq!(f.set("pinyin", "Learning", OFF).is_err(), old_engines());
    drop(f);
    // fcitx5 が保存できなかったとき（保存先のファイルが無いのと同じ）も、再起動すると残る。
    std::fs::remove_file(dir.0.join("fcitx5/config/conf/hangul.conf")).unwrap();
    for engine in [Some("pinyin"), None] {
        change(&dir.0, engine, &Edit::Forget).unwrap();
        assert!(learned(&dir.0, engine).unwrap().iter().all(|p| !p.exists()));
        let mut f = restart();
        shown(&mut f);
        assert_eq!(typed(&mut f, "hangul", "k").text(), "ㄱ");
        let options = f.settings("pinyin").unwrap().options;
        let learning = options.iter().find(|o| o.id == "Learning");
        let learning = learning.map(|o| o.value.as_str());
        assert_eq!(learning, (!old_engines()).then_some(OFF));
    }

    // どのエンジンの項目も読める。一覧は目で確認する。
    let mut f = restart();
    for engine in f.engines().unwrap() {
        let settings = f.settings(&engine.id).unwrap();
        println!("{} {:?}", engine.id, settings.learning);
        if engine.id == "wbx" {
            assert_eq!(settings.learning, Learning::Own);
        }
        for o in settings.options {
            println!("  {} = {} ({}) {:?}", o.id, o.value, o.name, o.values);
            assert!(o.values.is_empty() || o.values.iter().any(|(id, _)| *id == o.value));
        }
    }
}

/// アプリが落ちて学習のロックのファイルを閉じても、ファイルを渡した子（fcitx5）が終わるまでは、ほかのプロセスは
/// ロックを取れない。
#[test]
fn a_shared_lock_lasts_until_the_child_ends() {
    let dir = fresh("shared-lock");
    let file = crate::lock(&dir.0).unwrap();
    let mut command = Command::new("sleep");
    command.arg("60");
    share(&mut command, &file);
    let child = Process::spawn(&mut command, None, STOP_TIMEOUT).unwrap();
    drop(file);
    assert!(crate::lock(&dir.0).is_err());
    {
        let mut child = child.child();
        child.kill().unwrap();
        child.wait().unwrap();
    }
    // 並べて走るほかのテストが子を起動すると、exec までの間だけファイルを持つことがあるので、少し待つ。
    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::lock(&dir.0).is_err() {
        assert!(Instant::now() < deadline, "the lock outlived the child");
        thread::sleep(Duration::from_millis(5));
    }
}

/// 子（fcitx5）が起動して残ったプロセス（mozc_server）は、ロックを持たない。子が終われば、ほかのプロセスがロックを取れる。
#[test]
fn a_shared_lock_does_not_pass_to_what_the_child_starts() {
    let dir = fresh("left-behind");
    let file = crate::lock(&dir.0).unwrap();
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 60 >/dev/null 2>&1 & echo $!"])
        .stdout(Stdio::piped());
    share(&mut command, &file);
    let child = Process::spawn(&mut command, None, STOP_TIMEOUT).unwrap();
    drop(file);
    let mut left = String::new();
    {
        let mut child = child.child();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut left)
            .unwrap();
        child.wait().unwrap();
    }
    let left: libc::pid_t = left.trim().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let freed = loop {
        if crate::lock(&dir.0).is_ok() {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        thread::sleep(Duration::from_millis(5));
    };
    // SAFETY: 残した sleep を終わらせるだけ。sh の子なので、終了は init が回収する。
    unsafe { libc::kill(left, libc::SIGKILL) };
    assert!(freed, "a process the child started kept the lock");
}

fn sleeper() -> Process {
    Process::spawn(Command::new("sleep").arg("60"), None, STOP_TIMEOUT).unwrap()
}

/// 止めて、応答しない fcitx5 の代わりにする。止まったプロセスは SIGTERM を処理しない。止まったことを、終了を回収せずに
/// 確認してから戻る。
fn freeze(process: &Process) {
    let child = process.child();
    let pid = child.id() as libc::pid_t;
    // SAFETY: ロックの中で、まだ終了を回収していない自分の子を指すので、PID は再利用されていない。
    assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
    // SAFETY: `siginfo_t` は、すべて0でも正しい値である。
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `info` は自分の持つ値で、`waitid` が書き込む。`WNOWAIT` なので、子の状態は回収しない。
    let waited = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WSTOPPED | libc::WNOWAIT,
        )
    };
    assert_eq!(waited, 0);
    assert_eq!(info.si_code, libc::CLD_STOPPED);
}

/// `deadline` までに終了したか。終了を確認した時点でも、期限のうちでなければならない。
fn ends_by(process: &Process, deadline: Instant) -> bool {
    loop {
        if !process.running() {
            return Instant::now() <= deadline;
        }
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn killed(process: &Process) -> bool {
    use std::os::unix::process::ExitStatusExt;
    let status = process.child().wait().unwrap();
    status.signal() == Some(libc::SIGKILL)
}

/// 起動を終えた [`Start`]。
fn started() -> Arc<Start> {
    let start = Start::new(Instant::now());
    assert!(start.finish());
    start
}

/// SIGTERM を処理しない fcitx5 も、止めてから STOP_TIMEOUT のうちに強制的に終わらせ、続けて D-Bus も終わらせる。
#[test]
fn a_stop_ends_fcitx_that_does_not_answer_in_time() {
    let (daemon, fcitx) = (sleeper(), sleeper());
    freeze(&fcitx);
    let stop = Arc::new(AtomicBool::new(false));
    let _watching = watch(&daemon, &fcitx, stop.clone(), started()).unwrap();
    thread::sleep(STOP_POLL * 5);
    assert!(fcitx.running());
    stop.store(true, Ordering::Relaxed);
    let deadline = Instant::now() + STOP_TIMEOUT + STOP_POLL * 5;
    assert!(ends_by(&fcitx, deadline));
    assert!(killed(&fcitx));
    assert!(ends_by(&daemon, deadline + BUS_STOP_TIMEOUT));
}

/// 認証の途中などで応答しない D-Bus も、止めれば fcitx5 と合わせて `Ime` の待つ3秒のうちに終わらせる。
#[test]
fn a_stop_ends_a_bus_that_does_not_answer_in_time() {
    let (daemon, fcitx) = (sleeper(), sleeper());
    freeze(&fcitx);
    freeze(&daemon);
    let stop = Arc::new(AtomicBool::new(false));
    let start = Start::new(Instant::now() + START_TIMEOUT);
    let _watching = watch(&daemon, &fcitx, stop.clone(), start).unwrap();
    stop.store(true, Ordering::Relaxed);
    let deadline = Instant::now() + Duration::from_secs(3);
    assert!(ends_by(&fcitx, deadline));
    assert!(ends_by(&daemon, deadline));
    assert!(killed(&daemon));
}

/// 起動の期限を過ぎたら、応答を待っている途中でも、fcitx5 と D-Bus をすぐに終わらせる。
#[test]
fn a_late_start_ends_fcitx_and_the_bus_at_the_deadline() {
    let (daemon, fcitx) = (sleeper(), sleeper());
    freeze(&fcitx);
    let start = Start::new(Instant::now() + Duration::from_millis(200));
    let stop = Arc::new(AtomicBool::new(false));
    let _watching = watch(&daemon, &fcitx, stop, start.clone()).unwrap();
    let deadline = start.deadline + Duration::from_millis(500);
    assert!(ends_by(&fcitx, deadline));
    assert!(Instant::now() > start.deadline);
    assert!(ends_by(&daemon, deadline));
    // 監視スレッドが先に期限切れを決めたら、ワーカーは起動を終えたことにできない。
    assert!(!start.finish());
}

/// 起動を終えた後は、起動の期限を過ぎても終わらせない。
#[test]
fn a_started_fcitx_outlives_the_start_deadline() {
    let (daemon, fcitx) = (sleeper(), sleeper());
    let stop = Arc::new(AtomicBool::new(false));
    let _watching = watch(&daemon, &fcitx, stop, started()).unwrap();
    thread::sleep(STOP_POLL * 10);
    assert!(daemon.running() && fcitx.running());
}

/// 起動の期限で失敗したら、ドロップは辞書を書き出す猶予を待たずに強制的に終了させる。
#[test]
fn a_late_start_does_not_wait_for_the_processes() {
    let start = Start::new(Instant::now());
    let process = Process::spawn(
        Command::new("sleep").arg("60"),
        Some(start.clone()),
        STOP_TIMEOUT,
    )
    .unwrap();
    freeze(&process);
    assert!(start.expire());
    let child = Arc::downgrade(&process.child);
    let begin = Instant::now();
    drop(process);
    assert!(begin.elapsed() < STOP_TIMEOUT / 2);
    assert!(child.upgrade().is_none());
}

/// 応答しない fcitx5 を待っている呼び出しも、止めれば STOP_TIMEOUT のうちに戻る。
#[test]
#[ignore = "needs fcitx5"]
fn a_stop_ends_a_call_that_fcitx_does_not_answer() {
    let stop = Arc::new(AtomicBool::new(false));
    let (_dir, mut f) = start_with("frozen", stop.clone());
    freeze(&f._fcitx);
    let stopped = Arc::new(Mutex::new(None));
    let set = stopped.clone();
    let (calling, called) = std::sync::mpsc::channel();
    thread::spawn(move || {
        // 呼び出しを始めてから止める。止めた fcitx5 は応答しないので、止めたときには呼び出しは応答を待っている。
        called.recv().unwrap();
        thread::sleep(Duration::from_millis(200));
        *set.lock().unwrap() = Some(Instant::now());
        stop.store(true, Ordering::Relaxed);
    });
    calling.send(()).unwrap();
    assert!(f.engines().is_err());
    // 止める前には戻らない（止めた fcitx5 は応答しない）。
    let stopped = stopped.lock().unwrap().expect("returned before the stop");
    let deadline = stopped + STOP_TIMEOUT + STOP_POLL * 5;
    assert!(Instant::now() <= deadline);
    // 呼び出しが戻った後も、同じ期限のうちに fcitx5 が終わる。止めた fcitx5 は SIGTERM を処理しないので、終わらせたのは
    // 監視スレッドの強制終了である。
    assert!(ends_by(&f._fcitx, deadline));
    assert!(killed(&f._fcitx));
}

/// 監視スレッドが止める前にワーカーがドロップしても、応答しない D-Bus を `BUS_STOP_TIMEOUT` のうちに強制的に終わらせる。
/// fcitx5 の `STOP_TIMEOUT` と合わせて、`Ime` の待つ3秒に収まる。
#[test]
fn a_dropped_bus_that_does_not_answer_ends_in_its_own_time() {
    use std::os::unix::process::ExitStatusExt;
    let daemon = Process::spawn(
        Command::new("sleep").arg("60"),
        Some(started()),
        BUS_STOP_TIMEOUT,
    )
    .unwrap();
    freeze(&daemon);
    let child = daemon.child.clone();
    let begin = Instant::now();
    drop(daemon);
    assert!(begin.elapsed() < BUS_STOP_TIMEOUT + STOP_POLL * 5);
    // 終了を回収してから戻る。SIGTERM を処理しないので、SIGKILL で終わっている。
    let status = lock(&child).try_wait().unwrap();
    assert_eq!(
        status.and_then(|status| status.signal()),
        Some(libc::SIGKILL)
    );
}

/// 拼音の辞書を書き出せなくても fcitx5 は起動し、拼音と双拼の設定だけが失敗を示す。
#[test]
#[ignore = "needs fcitx5"]
fn an_unwritable_pinyin_dictionary_fails_only_pinyin() {
    let dir = fresh("phrases");
    // 置き換える先がフォルダーだと、辞書を書き出せない。
    std::fs::create_dir_all(dir.0.join(DATA).join("pinyin/customphrase/x")).unwrap();
    let mut f = Fcitx::start(&dir.0, Arc::new(AtomicBool::new(false)), None).unwrap();
    for engine in PINYIN {
        assert!(f.settings(engine).unwrap().failed, "{engine}");
    }
    assert!(!f.settings("hangul").unwrap().failed);
}

#[test]
fn forgetting_one_engine_removes_only_its_own_learning() {
    use crate::{Edit, change};

    let dir = fresh("forget-one");
    let data = dir.0.join(DATA);
    // エンジンの名前と同じでも、エンジンの学習でないもの（句読点の設定）は消さない。
    std::fs::create_dir_all(data.join("punctuation")).unwrap();
    change(&dir.0, Some("punctuation"), &Edit::Forget).unwrap();
    assert!(data.join("punctuation").exists());
    // 学習するかを選べる表形式のエンジンは、まだ学習した内容が無くても消せる（何も消さない）。
    change(&dir.0, Some("wbx"), &Edit::Forget).unwrap();
    // 置き場を持たない名前は断る。
    assert!(change(&dir.0, Some("table"), &Edit::Forget).is_err());
    // ほかのアプリと共有する学習は、このアプリからは消さない。
    assert!(change(&dir.0, Some("mozc"), &Edit::Forget).is_err());
    // 表形式のエンジンは、自分のファイルだけを消す。
    std::fs::create_dir_all(data.join("table")).unwrap();
    std::fs::write(data.join("table/wbx.history"), "").unwrap();
    std::fs::write(data.join("table/other.history"), "").unwrap();
    change(&dir.0, Some("wbx"), &Edit::Forget).unwrap();
    assert!(!data.join("table/wbx.history").exists());
    assert!(data.join("table/other.history").exists());
}

/// 番号 `fd` のファイルを開けるよう、開ける数のソフトの上限を上げる。ハードの上限が足りなければ `false`。
///
/// # Safety
///
/// fork した子で呼ぶ。
unsafe fn room_for(fd: libc::c_int) -> bool {
    let need = fd as libc::rlim_t + 1;
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` へ書き込むだけである。
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 || limit.rlim_max < need {
        return false;
    }
    limit.rlim_cur = limit.rlim_cur.max(need);
    // SAFETY: 値を渡すだけである。
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 }
}

/// `close_range` が無いときに読む一覧（`/proc/self/fd`）からは、開ける数の上限より大きい番号のファイルも閉じる。
#[test]
fn listed_files_are_closed_except_the_lock() {
    // SAFETY: 子は非同期シグナル安全な関数だけを呼び、`_exit` で終わる。
    unsafe {
        match libc::fork() {
            -1 => panic!("{}", std::io::Error::last_os_error()),
            0 => {
                if !room_for(300) {
                    // ハードの上限が低く、番号300のファイルを開けない環境では試さない。
                    libc::_exit(0);
                }
                let keep = libc::dup2(1, 200);
                let high = libc::dup2(1, 300);
                let mut limit = libc::rlimit {
                    rlim_cur: 128,
                    rlim_max: 4096,
                };
                libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit);
                limit.rlim_cur = 128;
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
                let ok = keep == 200
                    && high == 300
                    && close_listed(keep)
                    && libc::fcntl(keep, libc::F_GETFD) >= 0
                    && libc::fcntl(high, libc::F_GETFD) < 0
                    && libc::fcntl(0, libc::F_GETFD) < 0;
                libc::_exit(if ok { 0 } else { 1 });
            }
            child => {
                let mut status = 0;
                assert_eq!(libc::waitpid(child, &mut status, 0), child);
                assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
            }
        }
    }
}

/// 一覧も読めないときに番号の順に閉じても、開ける数の上限（ソフトもハードも）より大きい番号のファイルを閉じる。
#[test]
fn numbered_files_above_the_limit_are_closed_except_the_lock() {
    // SAFETY: 子は非同期シグナル安全な関数だけを呼び、`_exit` で終わる。
    unsafe {
        match libc::fork() {
            -1 => panic!("{}", std::io::Error::last_os_error()),
            0 => {
                if !room_for(300) {
                    // ハードの上限が低く、番号300のファイルを開けない環境では試さない。
                    libc::_exit(0);
                }
                let keep = libc::dup2(1, 100);
                let high = libc::dup2(1, 300);
                let limit = libc::rlimit {
                    rlim_cur: 128,
                    rlim_max: 128,
                };
                let ok = keep == 100
                    && high == 300
                    && libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0
                    && {
                        close_numbered(keep);
                        true
                    }
                    && libc::fcntl(keep, libc::F_GETFD) >= 0
                    && libc::fcntl(high, libc::F_GETFD) < 0
                    && libc::fcntl(0, libc::F_GETFD) < 0;
                libc::_exit(if ok { 0 } else { 1 });
            }
            child => {
                let mut status = 0;
                assert_eq!(libc::waitpid(child, &mut status, 0), child);
                assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
            }
        }
    }
}
