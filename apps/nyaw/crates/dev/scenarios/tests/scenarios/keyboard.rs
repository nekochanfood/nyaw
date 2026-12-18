//! 表示されたキーをレーザーまたは novr ポインタで押下し、入力欄への文字入力を検証する。
use gpui::Context;
use kernel::subsystems::keyboard::{self, Database, KeyboardType, Layout};
use preferences::{KeyboardForm, LanguageKeyboard};
use settings::Settings;
use testing::KeyboardTest;
use testkit::{Driver, on_every_runtime};

fn screen(layout: &str, variant: &str, cx: &mut Context<KeyboardTest>) -> KeyboardTest {
    // 非同期ワーカーの処理速度に依存せず、固定のレイアウトから画面操作を開始する。
    let db = Database::load().unwrap();
    let layout = Layout::new(layout, variant);
    let keyboard = db.keyboard(&layout).unwrap();
    let view = KeyboardTest::new(0, cx);
    view.keyboard.update(cx, |view, cx| {
        view.source = ui::keyboard::LayoutSource::Fixed;
        view.select_layout(layout, cx);
        view.keyboard = Some(keyboard);
        view.loading = false;
        view.kind = KeyboardType::Compact;
    });
    view
}

fn normal_shift_and_standalone_tab(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AC01").click("key-LFSH").click("key-AC01");
    assert_eq!(kit.read(|view| view.text.clone()), "aA");
    kit.click("key-TAB");
    assert_eq!(kit.read(|view| view.text.clone()), "aA\t");
    kit.click("key-TAB");
    assert_eq!(kit.read(|view| view.text.clone()), "aA\t\t");
}
on_every_runtime!(
    normal_shift_and_standalone_tab,
    |_, cx| screen("us", "", cx),
    ui::install
);

#[gpui::test]
fn convert_keys_show_no_tooltip(cx: &mut gpui::TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| screen("jp", "", cx));
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.hand(kernel::Hand::Right).hover("key-HENK");
    kit.hand(kernel::Hand::Left).hover("key-MUHE");
    for hand in [kernel::Hand::Left, kernel::Hand::Right] {
        assert_eq!(
            kit.panel_control(|c| c.tooltip.get(&hand).map(|t| t.to_string())),
            None
        );
    }
}

fn altgr_matches_the_german_key_label(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-RALT").click("key-AD01").click("key-RALT");
    assert_eq!(kit.read(|view| view.text.clone()), "@");
}
on_every_runtime!(
    altgr_matches_the_german_key_label,
    |_, cx| screen("de", "", cx),
    ui::install
);

fn dvorak_uses_the_chosen_variant(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AC01").click("key-AC02").click("key-AC03");
    assert_eq!(kit.read(|view| view.text.clone()), "aoe");
}
on_every_runtime!(
    dvorak_uses_the_chosen_variant,
    |_, cx| screen("us", "dvorak", cx),
    ui::install
);

fn japanese_kana_uses_jis_positions(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AD01").click("key-AD02").click("key-AD03");
    assert_eq!(kit.read(|view| view.text.clone()), "タテイ");
}
on_every_runtime!(
    japanese_kana_uses_jis_positions,
    |_, cx| screen("jp", "kana", cx),
    ui::install
);

fn xkb(language: &str, layout: &str, variant: &str) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        engine: None,
        form: KeyboardForm::Xkb {
            layout: layout.into(),
            variant: variant.into(),
        },
    }
}

/// nyaw の入力欄のキーボードは、nyaw のキーボードの一覧の配列で打ち、地球儀のキーで切り替える。OS キーボードの左の Super は
/// 地球儀にならない。
#[gpui::test]
fn the_globe_key_switches_between_the_registered_keyboards(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| {
            *k = k
                .clone()
                .with([xkb("en", "us", ""), xkb("en", "us", "dvorak")])
        })
    });
    kit.click("keyboard-test-field").step().step();
    kit.panel(1).step();
    assert!(kit.try_bounds("legend-globe").is_some());
    kit.click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "s");

    kit.panel(1).click("key-LWIN").settle();
    // 一覧を開いている間は、外側を押しても打たずに閉じる。
    kit.click("key-AC02").settle();
    assert!(kit.try_bounds("keyboard-list-1").is_none());
    kit.click("key-LWIN").settle();
    kit.click("keyboard-list-1").settle();
    assert_eq!(kit.app(|cx| preferences::keyboards(cx).selected()), 1);
    kit.panel(1).click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "so");

    // 次に入力欄を選んだときも、切り替えたキーボードで始まる。
    kit.panel(1).click("close-keyboard").step().step();
    kit.panel(0).click("keyboard-test-field").step().step();
    kit.panel(2).step().click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "soo");

    kit.panel(0).click("keyboard-os-toggle").step().step();
    kit.panel(3).step();
    assert!(kit.try_bounds("key-LWIN").is_some());
    assert!(kit.try_bounds("legend-globe").is_none());
}

/// 選んでいる項目の配列を読み込めなくても、US 配列で打て、地球儀のキーでほかの項目に切り替えられる。
#[gpui::test]
fn a_keyboard_that_cannot_load_leaves_the_globe_key(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| {
            *k = k
                .clone()
                .with([xkb("en", "missing", ""), xkb("en", "us", "dvorak")])
        })
    });
    kit.click("keyboard-test-field").step().step();
    kit.panel(1).step().click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "s");
    kit.panel(1).click("key-LWIN").settle();
    kit.click("keyboard-list-1").settle();
    kit.panel(1).click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "so");
}

/// 変換するキーボードでは、打った字がエンジンへ渡り、変換中の文字列を出し、候補欄で選んだものが入力欄に入る。候補欄は、
/// 広げると続きの候補を読む。
#[gpui::test]
fn candidates_are_picked_from_the_bar_above_the_keys(cx: &mut gpui::TestAppContext) {
    use kernel::subsystems::ime::{Command, Engine, Event, Ime, Segment, State, Update};
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    let (ime, commands, events) = Ime::fixed();
    kit.kernel.set_ime(ime);
    kit.app(|cx| {
        let mozc = LanguageKeyboard {
            engine: Some("mozc".into()),
            ..xkb("ja", "us", "")
        };
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([mozc]));
    });
    let engine = Engine {
        letters: "",
        id: "mozc".into(),
        name: "Mozc".into(),
        language: "ja".into(),
    };
    events.send(Event::Engines(vec![engine])).unwrap();
    kit.click("keyboard-test-field").step().step();
    kit.panel(1).step();
    let begun = commands.try_iter().find_map(|c| match c {
        Command::Begin {
            session, engine, ..
        } => Some((session, engine)),
        _ => None,
    });
    let (session, engine) = begun.unwrap();
    assert_eq!(engine, "mozc");
    // 候補の無い間は、候補欄の所に何も出さず、レーザーも素通りさせる。
    let closed = kit.try_bounds("key-AC08").unwrap();
    assert!(kit.kernel.panel(1).open_top > 0.);

    kit.click("key-AC08").step();
    assert!(matches!(commands.try_iter().last(), Some(Command::Key(k)) if k.keysym == 0x6b));
    let state = |count: usize, more| State {
        preedit: vec![Segment {
            text: "かんじ".into(),
            focused: true,
        }],
        candidates: (0..count).map(|i| format!("漢字{i}")).collect(),
        // 説明は最初の候補にだけ付ける。
        notes: vec!["今日の日付".into()],
        selected: Some(0),
        more,
        cursor: None,
        listing: true,
    };
    let answer = |commit: &str, state| {
        let commit = commit.into();
        let update = Update {
            session,
            // これまでの依頼の結果をすべて返したことにする。
            serial: Some(u64::MAX),
            commit,
            state,
            ..Update::default()
        };
        events.send(Event::Update(update)).unwrap();
    };
    answer("", state(9, true));
    kit.step().step();
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "");
    let key = kit.panel(1).try_bounds("key-AC08").unwrap();
    let first = kit.try_bounds("candidate-0").unwrap();
    assert!(first.bottom() < key.top(), "候補はキーの上に出す");
    // 説明は、その候補の中で字の下に、左右の中央をそろえて出る。説明の無い候補には出ない。
    let note = kit.try_bounds("candidate-note-0").unwrap();
    assert!(first.contains(&note.center()) && note.center().y > first.center().y);
    assert!((note.center().x - first.center().x).abs() < gpui::px(1.));
    assert!(kit.try_bounds("candidate-note-1").is_none());
    // 説明があっても、字は説明の無い候補と同じ高さに出る（字、上の空き、説明が候補の高さに収まる、文字の倍率が 1.2 くらい
    // までのとき）。倍率が大きくて収まらないときは、字を上へずらしてでも、説明を候補の中に残す。
    for scale in [0.8, 1.0, 1.15, 1.5, 1.0] {
        kit.app(|cx| preferences::set(preferences::Preference::TextScale(scale), cx));
        kit.step().step();
        let cell = kit.try_bounds("candidate-0").unwrap();
        let note = kit.try_bounds("candidate-note-0").unwrap();
        assert!(
            note.top() >= cell.top() && note.bottom() <= cell.bottom(),
            "{scale}: {note:?} {cell:?}"
        );
        let with = kit.try_bounds("candidate-text-0").unwrap();
        let without = kit.try_bounds("candidate-text-1").unwrap();
        assert!(with.top() >= cell.top(), "{scale}: {with:?} {cell:?}");
        if scale < 1.2 {
            assert!(
                (with.center().y - without.center().y).abs() < gpui::px(1.),
                "{scale}: {with:?} {without:?}"
            );
        }
    }
    // 候補欄が出ても、キーは動かない。
    assert_eq!(key, closed);
    assert_eq!(kit.kernel.panel(1).open_top, 0.);

    // 広げると、続きを 1 度だけ頼む。
    kit.click("candidates-toggle").settle();
    let asked: Vec<_> = commands.try_iter().collect();
    assert_eq!(asked, [Command::More]);
    answer("", state(60, false));
    kit.step().settle();
    let later = kit.try_bounds("candidate-30").unwrap();
    assert!(later.top() > first.bottom());
    kit.click("candidate-30").step();
    let asked: Vec<_> = commands.try_iter().collect();
    assert!(matches!(asked[..], [Command::Select { index: 30, .. }]));
    answer("漢字30", State::default());
    kit.step().step();
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "漢字30");
    // 候補が無くなれば、欄は閉じてキーを押せる。
    kit.panel(1).settle();
    assert!(kit.try_bounds("candidates-toggle").is_none());
    assert!(kit.kernel.panel(1).open_top > 0.);
    kit.click("key-AC08").step();
    assert!(matches!(commands.try_iter().last(), Some(Command::Key(_))));
}

/// エンジンが起動して最初に応答するまで待つ時間。エンジンの起動の上限（30 秒）と、応答を待つ上限（5 秒）を足したもの。
const STARTING: std::time::Duration = std::time::Duration::from_secs(35);
/// 起動した後の変換を待つ時間。
const RUNNING: std::time::Duration = std::time::Duration::from_secs(5);

/// 入力欄の値が `done` になり、候補の有無が `candidates` になるまで、`within` まで待つ。エンジンは別のスレッドとプロセスで
/// 動くので、実時間で待つ。
fn wait(
    kit: &mut impl Driver<KeyboardTest>,
    done: &str,
    candidates: bool,
    within: std::time::Duration,
) {
    let deadline = std::time::Instant::now() + within;
    while std::time::Instant::now() < deadline {
        kit.step();
        let typed = kit.select_panel(0).read(|view| view.text.clone());
        let shown = kit.select_panel(1).try_bounds("candidate-0").is_some();
        if typed == done && shown == candidates {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let typed = kit.select_panel(0).read(|view| view.text.clone());
    let state = kit.app(|cx| ui::keyboard::conversion(cx).cloned().unwrap_or_default());
    let (shown, candidates) = (state.text(), &state.candidates);
    panic!("expected {done:?}, got {typed:?} while converting {shown:?} {candidates:?}");
}

/// 送った打鍵の結果がすべて届き（待っている間は、押しても選ばない）、候補欄が出そろうのを待つ。候補欄のパネルを選んで返る。
fn settle_candidates(kit: &mut impl Driver<KeyboardTest>) {
    let deadline = std::time::Instant::now() + RUNNING;
    while kit.app(|cx| ui::keyboard::awaiting(cx)) {
        assert!(
            std::time::Instant::now() < deadline,
            "the keys got no results"
        );
        kit.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    kit.select_panel(1);
    for _ in 0..CANDIDATES_SETTLE {
        kit.step();
    }
}

/// 実際の変換エンジンで、キーを押してから入力欄に入るまでを通す。
#[gpui::test]
#[ignore = "needs the mozc engine (fcitx5-mozc on Linux)"]
fn the_real_engine_converts_what_the_keys_type(cx: &mut gpui::TestAppContext) {
    use kernel::subsystems::ime::Ime;
    keyboard::shared().as_ref().unwrap();
    // 学習した内容を消すので、利用者の保存先は使わない。試験の終わりに消すよう、`kit` より先に宣言する（後にドロップ
    // され、エンジンが終了してから消える）。
    let learned = Learned::new();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    kit.kernel.set_ime(Ime::start_in(learned.0.clone()));
    kit.app(|cx| {
        let mozc = LanguageKeyboard {
            engine: Some("mozc".into()),
            ..xkb("ja", "us", "")
        };
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([mozc]));
    });
    kit.click("keyboard-test-field").step().step();
    // nihongo
    for key in ["AB06", "AD08", "AC06", "AD09", "AB06", "AC05", "AD09"] {
        kit.panel(1).step().click(format!("key-{key}").leak());
    }
    wait(&mut kit, "", true, STARTING);
    kit.panel(1).click("key-SPCE").step();
    kit.click("key-RTRN");
    wait(&mut kit, "日本語", false, RUNNING);
    // 変換していないときの Enter は、改行になる。
    kit.panel(1).click("key-RTRN");
    wait(&mut kit, "日本語\n", false, RUNNING);
    // 学習した内容を消しても、打ちかけの字は残り、同じ欄で変換を続けられる。
    kit.panel(1).step().click("key-AC01");
    wait(&mut kit, "日本語\n", true, RUNNING);
    kit.app(ui::keyboard::forget_learned);
    wait(&mut kit, "日本語\nあ", false, RUNNING);
    kit.panel(1).step().click("key-AC01");
    wait(&mut kit, "日本語\nあ", true, STARTING);
}

/// 実際の変換エンジンが学習と設定（登録した単語など）を置く、この試験だけが使う新しいフォルダー。ドロップすると消す。
/// 利用者やほかの実行の学習と辞書を変えず、並べて走る試験とも保存先のロック（`ime/lock`）を取り合わない。
struct Learned(std::path::PathBuf);

impl Learned {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("ime-scenario-{}-{nanos}", std::process::id());
        // 作れたときだけ片付けを任せる（先にあったフォルダーは、この試験のものではない）。
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Learned {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 中国語と韓国語の実際の変換エンジンでも、同じ操作で変換できる。キーも候補も押すだけなので、どのランタイムでも通す。
fn the_real_engines_of_other_languages_convert(kit: &mut impl Driver<KeyboardTest>) {
    use kernel::subsystems::ime::{self, Ime};
    keyboard::shared().as_ref().unwrap();
    let learned = Learned::new();
    kit.set_ime(Ime::start_in(learned.0.clone()));
    let pinyin = if cfg!(windows) {
        "rime:pinyin_simp"
    } else {
        "pinyin"
    };
    let keyboards = [("zh-Hans", "cn", pinyin), ("ko", "kr", "hangul")];
    kit.app(|cx| {
        let list = keyboards.map(|(language, layout, engine)| LanguageKeyboard {
            engine: Some(engine.into()),
            ..xkb(language, layout, "")
        });
        preferences::edit_keyboards(cx, |k| *k = k.clone().with(list));
    });
    // 学習の保存先は新しいので、前に実行したときに登録した単語は無い。
    let word = ime::Word {
        text: "猫罐头".into(),
        reading: "nihao".into(),
        ..Default::default()
    };
    kit.click("keyboard-test-field").step().step();
    // nihao。候補を押して確定する。
    for key in ["AB06", "AD08", "AC06", "AC01", "AD09"] {
        kit.select_panel(1)
            .step()
            .click(format!("key-{key}").leak());
    }
    wait(kit, "", true, STARTING);
    settle_candidates(kit);
    kit.click("candidate-0");
    wait(kit, "你好", false, RUNNING);

    // 地球儀の一覧で韓国語に替えて、gksrmf。確定と改行が、1 回の Enter の結果として届く。
    kit.app(|cx| preferences::edit_keyboards(cx, |k| k.select(1)));
    kit.step().step();
    for key in ["AC05", "AC08", "AC02", "AD04", "AB07", "AC04"] {
        kit.select_panel(1)
            .step()
            .click(format!("key-{key}").leak());
    }
    wait(kit, "你好한", false, STARTING);
    kit.select_panel(1).click("key-RTRN");
    wait(kit, "你好한글\n", false, RUNNING);

    // 登録した単語は、次の変換で候補に出る。
    let edit = ime::Edit::Add(word.clone());
    kit.app(|cx| {
        ui::keyboard::edit_engine(pinyin.into(), edit, cx);
        preferences::edit_keyboards(cx, |k| k.select(0));
    });
    kit.step().step();
    for key in ["AB06", "AD08", "AC06", "AC01", "AD09"] {
        kit.select_panel(1)
            .step()
            .click(format!("key-{key}").leak());
    }
    wait(kit, "你好한글\n", true, STARTING);
    settle_candidates(kit);
    // 前に確定した候補の学習で、順位が変わることがある。登録した単語を、位置ではなく文字列で探す。
    let at = kit.app(|cx| {
        ui::keyboard::candidates(cx)
            .iter()
            .position(|c| *c == word.text)
    });
    let at = at.expect("the registered word is not a candidate");
    kit.click(format!("candidate-{at}").leak());
    wait(kit, "你好한글\n猫罐头", false, RUNNING);
    kit.app(|cx| ui::keyboard::open_engine_settings(pinyin.into(), cx));
    let settings = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        kit.step();
        kit.app(|cx| ui::keyboard::engine_settings(pinyin, cx).cloned())
    });
    let settings = settings.expect("the settings did not arrive");
    // 前から辞書にある単語は消さないので、数ではなく、登録した単語があるかを確かめる。
    let words = settings.dictionary.unwrap().words;
    assert!(
        words
            .iter()
            .any(|w| (&w.text, &w.reading) == (&word.text, &word.reading)),
        "{words:?}"
    );
    assert!(!settings.failed && !settings.options.is_empty());
    // 学習の保存先を消す前に、エンジンを終了させる（`kit` は、この関数より後にドロップされる）。
    kit.set_ime(Ime::fixed().0);
    drop(learned);
}
on_every_runtime!(
    #[ignore = "needs the Pinyin and Hangul engines (fcitx5-chinese-addons and fcitx5-hangul on Linux)"]
    the_real_engines_of_other_languages_convert,
    |_, cx| KeyboardTest::new(0, cx),
    ui::install
);

/// 12 キー（[`KeyboardForm::TwelveKey`]）で打つ。
mod twelve_key {
    use super::*;
    use kernel::{
        Pose,
        subsystems::ime::{Command, Event, Ime, State, Update},
        subsystems::input::Action,
        vr::{Quat, Vec3},
    };

    type Kit<'a> = testkit::VrKit<'a, KeyboardTest>;

    fn pad(language: &str, engine: Option<&str>, flick: bool) -> LanguageKeyboard {
        LanguageKeyboard {
            language: language.into(),
            engine: engine.map(Into::into),
            form: KeyboardForm::TwelveKey { flick },
        }
    }

    /// キー `keys` を空白で区切って順に押す。`5<` のように向き（`<` `^` `>` `v`）を付けたキーは、トリガーを引いたままコントローラをその向きへ回す。
    fn press(kit: &mut Kit, keys: &str) {
        for key in keys.split(' ') {
            let name = key.trim_end_matches(['<', '^', '>', 'v']);
            let id: &'static str = format!("pad-{name}").leak();
            kit.panel(1).step();
            let (x, y) = match &key[name.len()..] {
                "<" => (20., 0.),
                "^" => (0., 20.),
                ">" => (-20., 0.),
                "v" => (0., -20.),
                _ => {
                    kit.click(id);
                    continue;
                }
            };
            kit.down(id);
            turn(kit, x, y);
            kit.up();
        }
        // 打鍵は、次のフレームでエンジンへ届く。
        kit.step();
    }

    fn aim(kit: &mut Kit) -> Pose {
        kit.panel_control(|c| c.controllers[0].aim)
    }

    /// コントローラを、左へ `yaw` 度、上へ `pitch` 度だけ回す。
    fn turn(kit: &mut Kit, yaw: f32, pitch: f32) {
        let Pose {
            position,
            orientation,
        } = aim(kit);
        let turned = Quat::from_rotation_y(yaw.to_radians())
            * orientation
            * Quat::from_rotation_x(pitch.to_radians());
        kit.move_hand(Pose::new(position, turned)).step();
    }

    fn text(kit: &mut Kit) -> String {
        kit.step();
        kit.panel(0).read(|view| view.text.clone())
    }

    /// 変換しない 12 キーで、続けて押す、フリックする、直前の字を変える、面を替える、を打ち、一覧でほかのキーボードに替える。
    #[gpui::test]
    fn taps_and_flicks_type_without_an_engine(cx: &mut gpui::TestAppContext) {
        keyboard::shared().as_ref().unwrap();
        let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
        kit.app(|cx| {
            let list = [
                pad("ja", None, false),
                pad("ja", None, true),
                xkb("en", "us", ""),
            ];
            preferences::edit_keyboards(cx, |k| *k = k.clone().with(list));
        });
        kit.click("keyboard-test-field").step().step();
        press(&mut kit, "1 1 1");
        assert_eq!(text(&mut kit), "う");
        press(&mut kit, "undo");
        assert_eq!(text(&mut kit), "い");
        // → で決めると、同じキーの字を続けて打てる。
        press(&mut kit, "right 1 5< 6v star");
        assert_eq!(text(&mut kit), "いあにぼ");
        press(&mut kit, "backspace latin shift a b digits 1 1 2> main 2");
        assert_eq!(text(&mut kit), "いあにAb11€か");
        press(&mut kit, "space enter");
        assert_eq!(text(&mut kit), "いあにAb11€か \n");

        // フリックだけの 12 キーでは、続けて押しても同じ字を打つ。
        kit.panel(1).step().click("pad-globe").settle();
        kit.click("keyboard-list-1").settle();
        press(&mut kit, "1 1");
        assert_eq!(text(&mut kit), "いあにAb11€か \nああ");
        // ほかの配列に替えると、幅も変わる。
        kit.panel(1).step().click("pad-globe").settle();
        kit.click("keyboard-list-2").settle();
        kit.panel(1).step().click("key-AC02");
        assert_eq!(text(&mut kit), "いあにAb11€か \nああs");
        kit.panel(1).click("key-LWIN").settle();
        kit.click("keyboard-list-0").settle();
        kit.panel(1).step().click("close-keyboard").step().step();
        assert!(kit.kernel.panel(1).closed);
    }

    /// フリックの向きは、コントローラの回転だけで決まる。レーザーがパネルの外へ出ても続き、平行移動とスティックでは
    /// 決まらない。途中でパネルを掴めば打たない。
    #[gpui::test]
    fn only_turning_the_controller_flicks(cx: &mut gpui::TestAppContext) {
        keyboard::shared().as_ref().unwrap();
        let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
        kit.app(|cx| {
            preferences::edit_keyboards(cx, |k| *k = k.clone().with([pad("ja", None, true)]));
        });
        kit.click("keyboard-test-field").step().step();
        let shown = |kit: &mut Kit| {
            let balloons = ["flick-1", "flick-2", "flick-3", "flick-4"];
            balloons.map(|id| kit.try_bounds(id).is_some())
        };
        // 押しただけでは字を出さず、回した向きの字だけを出す。
        kit.panel(1).step().down("pad-5").step();
        assert_eq!(shown(&mut kit), [false; 4]);
        turn(&mut kit, 60., 0.);
        assert_eq!(shown(&mut kit), [true, false, false, false]);
        kit.up();
        assert_eq!(text(&mut kit), "に");
        // 戻して離せば、中央の字を打つ。
        kit.panel(1).step().down("pad-5");
        turn(&mut kit, 60., 0.);
        turn(&mut kit, -60., 0.);
        kit.up();
        assert_eq!(text(&mut kit), "にな");

        kit.panel(1).step().down("pad-5");
        let mut moved = aim(&mut kit);
        moved.position += Vec3::new(0.1, 0., 0.);
        kit.move_hand(moved).input("thumbstick/x", -1.).step();
        kit.input("thumbstick/x", 0.).up();
        assert_eq!(text(&mut kit), "になな");

        kit.panel(1).step().down("pad-5");
        turn(&mut kit, 20., 0.);
        kit.press(Action::Grab).release(Action::Grab).up();
        assert_eq!(text(&mut kit), "になな");
    }

    /// 変換するときは、字をエンジンの受け取る打鍵にして送り、打ち直しの途中の状態は見せない。
    #[gpui::test]
    fn letters_reach_the_engine_as_its_keys(cx: &mut gpui::TestAppContext) {
        keyboard::shared().as_ref().unwrap();
        let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
        let (ime, commands, events) = Ime::fixed();
        kit.kernel.set_ime(ime);
        kit.app(|cx| {
            let list = [pad("ja", Some("mozc"), false)];
            preferences::edit_keyboards(cx, |k| *k = k.clone().with(list));
        });
        kit.click("keyboard-test-field").step().step();
        press(&mut kit, "2 2");
        let sent: Vec<_> = commands.try_iter().collect();
        let session = sent.iter().find_map(|c| match c {
            Command::Begin { session, pad, .. } => pad.then_some(*session),
            _ => None,
        });
        let session = session.expect("the engine was not told that a pad types");
        let keys = sent.iter().filter_map(|c| match c {
            Command::Key(key) => Some(key),
            _ => None,
        });
        let keys: Vec<_> = keys.collect();
        let syms: Vec<_> = keys.iter().map(|k| k.keysym).collect();
        // か、消す、き
        assert_eq!(syms, [0x6b, 0x61, 0xff08, 0x6b, 0x69]);
        let mut answer = |n: usize, shown: &str| {
            let segment = kernel::subsystems::ime::Segment {
                text: shown.into(),
                focused: false,
            };
            let update = Update {
                session,
                serial: Some(keys[n].serial),
                state: State {
                    preedit: vec![segment],
                    ..State::default()
                },
                ..Update::default()
            };
            events.send(Event::Update(update)).unwrap();
            kit.step().step();
            kit.app(|cx| ui::keyboard::conversion(cx).unwrap().text())
        };
        assert_eq!(answer(1, "か"), "か");
        assert_eq!(answer(2, ""), "か");
        assert_eq!(answer(3, "k"), "か");
        assert_eq!(answer(4, "き"), "き");
        // 英字の面では変換しない。
        press(&mut kit, "latin a");
        let sent: Vec<_> = commands.try_iter().collect();
        assert!(
            matches!(sent[..], [Command::End { .. }]),
            "the Latin face still converts: {sent:?}"
        );
    }

    /// 実際の変換エンジンで、12 キーから日本語、韓国語、中国語の文字列を打ち終える。
    #[gpui::test]
    #[ignore = "needs the conversion engines (fcitx5 on Linux)"]
    fn the_real_engines_convert_what_the_pad_types(cx: &mut gpui::TestAppContext) {
        keyboard::shared().as_ref().unwrap();
        let learned = Learned::new();
        let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
        kit.kernel.set_ime(Ime::start_in(learned.0.clone()));
        kit.app(|cx| {
            let list = [
                pad("ja", Some("mozc"), false),
                pad("ko", Some("hangul"), false),
                pad("zh-Hans", Some("rime:pinyin_simp"), false),
            ];
            preferences::edit_keyboards(cx, |k| *k = k.clone().with(list));
        });
        kit.click("keyboard-test-field").step().step();
        // フリックで「にほんご」、続けて押して「とうきょう」。
        press(&mut kit, "5< 6v 0^ 2v star");
        wait(&mut kit, "", true, STARTING);
        press(&mut kit, "space enter");
        wait(&mut kit, "日本語", false, RUNNING);
        press(&mut kit, "4 4 4 4 4 1 1 1 2 2 8 8 8 star 1 1 1");
        wait(&mut kit, "日本語", true, RUNNING);
        press(&mut kit, "space enter");
        wait(&mut kit, "日本語東京", false, RUNNING);
        // 많다。ㅎ は、次の ㄷ を押したときに打つ。
        kit.app(|cx| preferences::edit_keyboards(cx, |k| k.select(1)));
        kit.step().step();
        press(&mut kit, "0 0 1 2 5 8 8 6 1 2");
        wait(&mut kit, "日本語東京많", false, STARTING);
        press(&mut kit, "enter");
        wait(&mut kit, "日本語東京많다\n", false, RUNNING);
        // ponytail: 拼音を数字で打てるのは、同梱の Rime のある Windows だけ。
        if cfg!(windows) {
            kit.app(|cx| preferences::edit_keyboards(cx, |k| k.select(2)));
            kit.step().step();
            press(&mut kit, "6 4 4 2 6");
            wait(&mut kit, "日本語東京많다\n", true, STARTING);
            settle_candidates(&mut kit);
            kit.click("candidate-0");
            wait(&mut kit, "日本語東京많다\n你好", false, RUNNING);
        }
        kit.kernel.set_ime(Ime::fixed().0);
    }
}

/// 候補欄が出てから、候補を押せる所に落ち着くまで進めるフレーム数。
const CANDIDATES_SETTLE: usize = 60;

/// 変換エンジンの機能を使い切って、決めた文章を打ち終えるシナリオ。日本語と韓国語は、Windows の同梱エンジンと
/// Linux の fcitx5 のどちらでも同じ操作で打てる。キーボードのキーと候補欄を
/// 押すだけで操作し、途中の変換の状態（文節、変換の対象、選んでいる候補、カーソル）も確かめる。
mod sentences {
    use super::*;
    use kernel::subsystems::ime::Ime;

    /// 英小文字と数字、`.` を打つキー（US 配列と日本語配列で同じ位置）。
    fn key_of(c: char) -> &'static str {
        const ROWS: [(&str, &str); 4] = [
            ("1234567890", "AE"),
            ("qwertyuiop", "AD"),
            ("asdfghjkl", "AC"),
            ("zxcvbnm,.", "AB"),
        ];
        for (chars, row) in ROWS {
            if let Some(i) = chars.find(c) {
                return format!("{row}{:02}", i + 1).leak();
            }
        }
        panic!("no key for {c:?}")
    }

    /// キー `keys`（`key-` を除いた名前）を順に押し、結果がすべて届くまで待つ。最初の打鍵はエンジンを起動するので、
    /// `within` に起動の時間を含める。
    fn press(
        kit: &mut impl Driver<KeyboardTest>,
        keys: &[&'static str],
        within: std::time::Duration,
    ) {
        for key in keys {
            kit.select_panel(1)
                .step()
                .click(format!("key-{key}").leak());
        }
        let deadline = std::time::Instant::now() + within;
        while kit.app(|cx| ui::keyboard::awaiting(cx)) {
            assert!(
                std::time::Instant::now() < deadline,
                "no results for {keys:?}"
            );
            kit.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        kit.step().step();
    }

    /// 文字列 `text` を、その字のキーで打つ。
    fn type_text(kit: &mut impl Driver<KeyboardTest>, text: &str, within: std::time::Duration) {
        let keys: Vec<_> = text.chars().map(key_of).collect();
        press(kit, &keys, within);
    }

    /// 全角/半角のキーに、今の入力モードの字 `now` が主字として、もう一方の `other` が補助の字として出ている。
    fn assert_mode(kit: &mut impl Driver<KeyboardTest>, now: &'static str, other: &'static str) {
        kit.select_panel(1).settle();
        let mark =
            |role: &str, text: &str| -> &'static str { format!("{role}-TLDE-{text}").leak() };
        for (selector, drawn) in [
            (mark("legend", now), true),
            (mark("script", other), true),
            (mark("legend", other), false),
            (mark("script", now), false),
        ] {
            assert_eq!(kit.try_bounds(selector).is_some(), drawn, "{selector}");
        }
    }

    /// 変換中の文字列。文節を `|` で区切り、変換の対象の文節を `[]` で囲む。
    fn shown(kit: &mut impl Driver<KeyboardTest>) -> String {
        let state = kit.app(|cx| ui::keyboard::conversion(cx).cloned().unwrap_or_default());
        let segments: Vec<_> = state
            .preedit
            .iter()
            .map(|s| match s.focused {
                true => format!("[{}]", s.text),
                false => s.text.clone(),
            })
            .collect();
        segments.join("|")
    }

    fn state(kit: &mut impl Driver<KeyboardTest>) -> kernel::subsystems::ime::State {
        kit.app(|cx| ui::keyboard::conversion(cx).cloned().unwrap_or_default())
    }

    /// 候補欄を広げて、候補 `text` を押す。
    fn pick(kit: &mut impl Driver<KeyboardTest>, text: &str) {
        let state = state(kit);
        // Linux の mozc は、候補の後ろに説明（` [全]` など）を付ける。
        let same = |c: &String| c.split(' ').next() == Some(text);
        let i = state.candidates.iter().position(same);
        let i = i.unwrap_or_else(|| panic!("{text:?} is not in {:?}", state.candidates));
        settle_candidates(kit);
        kit.click("candidates-toggle");
        for _ in 0..CANDIDATES_SETTLE {
            kit.step();
        }
        kit.click(format!("candidate-{i}").leak());
    }

    /// 入力欄で変換エンジンを使い始める。キーボードは `keyboard` だけにする。
    fn start(kit: &mut impl Driver<KeyboardTest>, keyboard: LanguageKeyboard) -> Learned {
        keyboard::shared().as_ref().unwrap();
        // 学習の保存先は新しいので、前に実行したときの学習で候補の順が変わらない。
        let learned = Learned::new();
        kit.set_ime(Ime::start_in(learned.0.clone()));
        kit.app(|cx| preferences::edit_keyboards(cx, |k| *k = k.clone().with([keyboard])));
        kit.click("keyboard-test-field").step().step();
        learned
    }

    /// 日本語（Mozc、日本語配列）: 「今日は良い天気ですね。nyawでネコと感情。」
    ///
    /// 変換前のカーソル移動、文節の伸縮と移動、スペースでの候補送りと ↑ での戻り、半角/全角での直接入力との切り替え、
    /// F6 から F10 での字種の変換、Esc での変換の取り消し、Backspace、Tab での予測変換、候補欄からの選択を使う。
    ///
    /// Linux の mozc は学習をデスクトップと共有するので、前の学習で候補の順が変わり得る。実行するたびに新しい
    /// `XDG_CONFIG_HOME` を渡し、動いている `mozc_server` は止めておく。
    fn japanese_sentence_with_every_mozc_operation(kit: &mut impl Driver<KeyboardTest>) {
        let learned = start(
            kit,
            LanguageKeyboard {
                engine: Some("mozc".into()),
                ..xkb("ja", "jp", "")
            },
        );
        type_text(kit, "kyouhaiitenkidesune", STARTING);
        assert_eq!(shown(kit), "きょうはいいてんきですね");
        assert_mode(kit, "あ", "A");
        let end = "きょうはいいてんきですね".len();
        assert_eq!(state(kit).cursor, Some(end));
        // 変換する前は、← → でカーソルが字の間を動く。
        press(kit, &["LEFT", "LEFT"], RUNNING);
        assert_eq!(state(kit).cursor, Some(end - "すね".len()));
        press(kit, &["RGHT", "RGHT"], RUNNING);
        assert_eq!(state(kit).cursor, Some(end));

        // スペースで変換すると、先頭の文節が変換の対象になる。Shift と ← → で、対象の文節を縮めて戻す。
        press(kit, &["SPCE"], RUNNING);
        assert_eq!(shown(kit), "[今日は]|いい天気ですね");
        // 変換しただけでは、候補の一覧を開かない（Linux の mozc は、開くまで候補も送らない）。
        assert_eq!(state(kit).selected, cfg!(windows).then_some(0));
        assert!(!state(kit).listing);
        press(kit, &["LFSH", "LEFT"], RUNNING);
        // 残りの区切り方は、mozc の版で異なる。
        assert!(shown(kit).starts_with("[今日]|は"), "{}", shown(kit));
        press(kit, &["LFSH", "RGHT"], RUNNING);
        assert_eq!(shown(kit), "[今日は]|いい天気ですね");
        // → で次の文節へ移り、スペースを押すたびに次の候補へ進む。↑ で 1 つ戻る。
        press(kit, &["RGHT"], RUNNING);
        assert_eq!(shown(kit), "今日は|[いい天気ですね]");
        press(kit, &["SPCE"], RUNNING);
        assert_eq!(shown(kit), "今日は|[良い天気ですね]");
        assert_eq!(state(kit).selected, Some(1));
        assert!(state(kit).listing);
        press(kit, &["SPCE"], RUNNING);
        assert_eq!(state(kit).selected, Some(2));
        press(kit, &["UP"], RUNNING);
        assert_eq!(shown(kit), "今日は|[良い天気ですね]");
        press(kit, &["RTRN"], RUNNING);
        wait(kit, "今日は良い天気ですね", false, RUNNING);
        type_text(kit, ".", RUNNING);
        assert_eq!(shown(kit), "。");
        press(kit, &["RTRN"], RUNNING);
        wait(kit, "今日は良い天気ですね。", false, RUNNING);

        // 半角/全角で直接入力に替えると、打った字が変換されずに入る。もう一度押すと、ひらがなに戻る。
        press(kit, &["TLDE"], RUNNING);
        assert_mode(kit, "A", "あ");
        type_text(kit, "nyaw", RUNNING);
        wait(kit, "今日は良い天気ですね。nyaw", false, RUNNING);
        press(kit, &["TLDE"], RUNNING);
        assert_mode(kit, "あ", "A");
        type_text(kit, "de", RUNNING);
        assert_eq!(shown(kit), "で");
        press(kit, &["RTRN"], RUNNING);
        wait(kit, "今日は良い天気ですね。nyawで", false, RUNNING);

        // 打ち間違いを Backspace で消し、F6 から F10 で字種を替える。Esc で変換をやめると、ひらがなに戻る。
        type_text(kit, "nekoo", RUNNING);
        press(kit, &["BKSP"], RUNNING);
        assert_eq!(shown(kit), "ねこ");
        for (key, kind) in [
            ("FK07", "[ネコ]"),
            ("FK06", "[ねこ]"),
            ("FK10", "[neko]"),
            ("FK09", "[ｎｅｋｏ]"),
            ("FK07", "[ネコ]"),
        ] {
            press(kit, &[key], RUNNING);
            assert_eq!(shown(kit), kind, "{key}");
        }
        press(kit, &["ESC"], RUNNING);
        assert_eq!(shown(kit), "ねこ");
        press(kit, &["FK07", "RTRN"], RUNNING);
        wait(kit, "今日は良い天気ですね。nyawでネコ", false, RUNNING);

        // 変換した字を Esc で 2 回取り消すと、何も入らない。
        type_text(kit, "aiueo", RUNNING);
        press(kit, &["SPCE", "ESC", "ESC"], RUNNING);
        assert_eq!(shown(kit), "");
        type_text(kit, "to", RUNNING);
        press(kit, &["RTRN"], RUNNING);
        // Tab で予測の先頭の候補を選び、もう一度押すと次の候補へ進む。↑ で戻る。
        type_text(kit, "kanji", RUNNING);
        press(kit, &["TAB"], RUNNING);
        assert_eq!(shown(kit), "[感情]");
        assert_eq!(state(kit).selected, Some(0));
        press(kit, &["TAB"], RUNNING);
        assert_eq!(state(kit).selected, Some(1));
        press(kit, &["UP"], RUNNING);
        assert_eq!(shown(kit), "[感情]");
        press(kit, &["RTRN"], RUNNING);
        wait(
            kit,
            "今日は良い天気ですね。nyawでネコと感情",
            false,
            RUNNING,
        );
        // 候補欄を広げて、句点を選ぶ。
        type_text(kit, ".", RUNNING);
        pick(kit, "。");
        wait(
            kit,
            "今日は良い天気ですね。nyawでネコと感情。",
            false,
            RUNNING,
        );
        kit.set_ime(Ime::fixed().0);
        drop(learned);
    }
    on_every_runtime!(
        #[ignore = "needs the mozc engine (fcitx5-mozc on Linux)"]
        japanese_sentence_with_every_mozc_operation,
        |_, cx| KeyboardTest::new(0, cx),
        ui::install
    );

    /// 中国語（Rime の拼音）: 「我们大家好。你好中国」
    ///
    /// カーソルを戻して変換する範囲を狭め、前の部分から順に選ぶ、Home での先頭への移動、候補欄からの選択、Page Down と
    /// Page Up での候補のページ送り、Esc での取り消し、数字キーでの選択、Backspace での拼音の修正を使う。
    #[cfg(windows)]
    fn chinese_sentence_with_every_rime_operation(kit: &mut impl Driver<KeyboardTest>) {
        let learned = start(
            kit,
            LanguageKeyboard {
                engine: Some("rime:pinyin_simp".into()),
                ..xkb("zh-Hans", "cn", "")
            },
        );
        // ← でカーソルを戻すと、カーソルの前（wo）だけを変換する。選ぶと、残り（men）の変換へ進む。
        type_text(kit, "women", STARTING);
        press(kit, &["LEFT"], RUNNING);
        assert_eq!(shown(kit), "[wo]|men");
        assert_eq!(state(kit).cursor, Some(2));
        press(kit, &["SPCE"], RUNNING);
        assert_eq!(shown(kit), "我|[men]");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "我们", false, RUNNING);

        // Home で先頭へ戻り、→ で da だけを対象にする。候補欄で「大」「家」を選び、残りの hao はスペースで選ぶ。
        type_text(kit, "dajiahao", RUNNING);
        press(kit, &["HOME", "RGHT"], RUNNING);
        assert_eq!(shown(kit), "[da]|jiahao");
        pick(kit, "大");
        press(kit, &[], RUNNING);
        assert_eq!(shown(kit), "大|[jia hao]");
        pick(kit, "家");
        press(kit, &[], RUNNING);
        assert_eq!(shown(kit), "大家|[hao]");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "我们大家好", false, RUNNING);
        // 句点は、打ったときに確定する。
        type_text(kit, ".", RUNNING);
        wait(kit, "我们大家好。", false, RUNNING);

        // Page Down と Page Up で候補のページを送り、Esc で打った字ごとやめる。
        type_text(kit, "shi", RUNNING);
        press(kit, &["PGDN"], RUNNING);
        assert_eq!(state(kit).selected, Some(5));
        press(kit, &["PGUP"], RUNNING);
        assert_eq!(state(kit).selected, Some(0));
        press(kit, &["ESC"], RUNNING);
        assert_eq!(shown(kit), "");
        // 数字キーで、その番号の候補を選ぶ。
        type_text(kit, "nihao1", RUNNING);
        wait(kit, "我们大家好。你好", false, RUNNING);
        // 打ち間違えた o を Backspace で消してから選ぶ。
        type_text(kit, "zhongguoo", RUNNING);
        press(kit, &["BKSP"], RUNNING);
        assert_eq!(shown(kit), "[zhong guo]");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "我们大家好。你好中国", false, RUNNING);
        kit.set_ime(Ime::fixed().0);
        drop(learned);
    }
    #[cfg(windows)]
    on_every_runtime!(
        #[ignore = "needs panther-ime.exe"]
        chinese_sentence_with_every_rime_operation,
        |_, cx| KeyboardTest::new(0, cx),
        ui::install
    );

    /// 中国語（Linux の fcitx5 の拼音）: 「大家好。你好中国」
    ///
    /// Home と → で変換する範囲を先頭の字だけにし、候補欄で選んで残りへ進む、Page Down と Page Up での候補のページ送り、
    /// Tab での候補送り、Esc での取り消し、数字キーでの選択、Backspace での拼音の修正を使う。
    #[cfg(target_os = "linux")]
    fn chinese_sentence_with_every_pinyin_operation(kit: &mut impl Driver<KeyboardTest>) {
        let learned = start(
            kit,
            LanguageKeyboard {
                engine: Some("pinyin".into()),
                ..xkb("zh-Hans", "cn", "")
            },
        );
        type_text(kit, "dajiahao", STARTING);
        assert_eq!(shown(kit), "[da jia hao]");
        press(kit, &["HOME"], RUNNING);
        assert_eq!(shown(kit), "da jia hao");
        assert_eq!(state(kit).cursor, Some(0));
        press(kit, &["RGHT", "RGHT"], RUNNING);
        assert_eq!(shown(kit), "[da]| jia hao");
        pick(kit, "大");
        press(kit, &[], RUNNING);
        assert_eq!(shown(kit), "[大]|jia hao");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "大家好", false, RUNNING);
        // 句点は、打ったときに確定する。
        type_text(kit, ".", RUNNING);
        wait(kit, "大家好。", false, RUNNING);

        type_text(kit, "shi", RUNNING);
        let page = state(kit).candidates.len();
        press(kit, &["PGDN"], RUNNING);
        assert_eq!(state(kit).selected, Some(page));
        press(kit, &["PGUP"], RUNNING);
        assert_eq!(state(kit).selected, Some(0));
        press(kit, &["TAB", "TAB"], RUNNING);
        assert_eq!(state(kit).selected, Some(2));
        press(kit, &["ESC"], RUNNING);
        assert_eq!(shown(kit), "");
        type_text(kit, "nihao1", RUNNING);
        wait(kit, "大家好。你好", false, RUNNING);
        type_text(kit, "zhongguoo", RUNNING);
        press(kit, &["BKSP"], RUNNING);
        assert_eq!(shown(kit), "[zhong guo]");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "大家好。你好中国", false, RUNNING);
        kit.set_ime(Ime::fixed().0);
        drop(learned);
    }
    #[cfg(target_os = "linux")]
    on_every_runtime!(
        #[ignore = "needs fcitx5-chinese-addons"]
        chinese_sentence_with_every_pinyin_operation,
        |_, cx| KeyboardTest::new(0, cx),
        ui::install
    );

    /// 韓国語（libhangul の 2 ボル式）: 「한글 韓國語」
    ///
    /// 字母を音節に組み立てる、Backspace で字母 1 つずつ戻す、次の音節を打つと前の音節が確定する、F9（漢字のキー）で
    /// 音節を漢字にする、Esc で漢字の候補を閉じる、を使う。
    fn korean_sentence_with_every_hangul_operation(kit: &mut impl Driver<KeyboardTest>) {
        let learned = start(
            kit,
            LanguageKeyboard {
                engine: Some("hangul".into()),
                ..xkb("ko", "kr", "")
            },
        );
        type_text(kit, "gks", STARTING);
        assert_eq!(shown(kit), "한");
        press(kit, &["BKSP"], RUNNING);
        assert_eq!(shown(kit), "하");
        press(kit, &["BKSP"], RUNNING);
        assert_eq!(shown(kit), "ㅎ");
        type_text(kit, "ks", RUNNING);
        assert_eq!(shown(kit), "한");
        type_text(kit, "rmf", RUNNING);
        wait(kit, "한", false, RUNNING);
        assert_eq!(shown(kit), "글");
        press(kit, &["SPCE"], RUNNING);
        wait(kit, "한글 ", false, RUNNING);

        // F9 で、打っている音節の漢字が候補に出る。Esc で閉じると、Windows ではハングルのまま打ち続けられ、Linux では
        // ハングルのまま確定する。
        type_text(kit, "gks", RUNNING);
        press(kit, &["FK09"], RUNNING);
        assert_eq!(shown(kit), "[한]");
        press(kit, &["ESC"], RUNNING);
        if cfg!(windows) {
            assert_eq!(shown(kit), "한");
        } else {
            // エンジンが使わなかった Esc は、試験用の入力欄にはその字のまま入る。
            wait(kit, "한글 한\u{1b}", false, RUNNING);
            press(kit, &["BKSP", "BKSP"], RUNNING);
            wait(kit, "한글 ", false, RUNNING);
            type_text(kit, "gks", RUNNING);
        }
        press(kit, &["FK09"], RUNNING);
        pick(kit, "韓");
        wait(kit, "한글 韓", false, RUNNING);
        for (typed, hanja, done) in [("rnr", "國", "한글 韓國"), ("dj", "語", "한글 韓國語")]
        {
            type_text(kit, typed, RUNNING);
            press(kit, &["FK09"], RUNNING);
            pick(kit, hanja);
            wait(kit, done, false, RUNNING);
        }
        kit.set_ime(Ime::fixed().0);
        drop(learned);
    }
    on_every_runtime!(
        #[ignore = "needs the Hangul engine (fcitx5-hangul on Linux)"]
        korean_sentence_with_every_hangul_operation,
        |_, cx| KeyboardTest::new(0, cx),
        ui::install
    );
}

/// 設定の一覧で、言語を検索して選び、その言語のキーボードを足す。足したものは「…」のメニューで並べ替えて外せる。
#[gpui::test]
fn settings_adds_moves_and_removes_keyboards(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([xkb("en", "us", "")]));
    });
    let list = |kit: &mut testkit::VrKit<'_, Settings>| {
        kit.app(|cx| preferences::keyboards(cx).list().to_vec())
    };
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    // 最後の 1 つには、操作のメニューが無い。
    assert!(kit.try_bounds("keyboard-row-0").is_some());
    assert!(kit.try_bounds("keyboard-menu-0").is_none());

    kit.click("keyboard-add").settle();
    // 表示言語を勧める。検索している間は出さない。
    assert!(kit.try_bounds("recommended-en").is_some());
    kit.click("keyboard-search").step().step();
    for key in ["key-AC07", "key-AC01", "key-AD10", "key-AC01", "key-AB06"] {
        kit.panel(1).step().click(key);
    }
    kit.panel(0).settle();
    assert!(kit.try_bounds("recommended-en").is_none());
    kit.click("language-ja").settle();
    let forms = kit.app(|cx| ui::keyboard::language_keyboards("ja", cx));
    let mut forms = forms.iter();
    let i = forms.position(|k| *k == xkb("ja", "jp", "")).unwrap();
    kit.click(format!("keyboard-form-{i}").leak()).settle();
    assert_eq!(list(&mut kit), [xkb("en", "us", ""), xkb("ja", "jp", "")]);
    assert_eq!(
        kit.read(|s| s.pages.clone()),
        [settings::Page::Keyboard, settings::Page::Keyboards]
    );

    kit.click("keyboard-menu-1").settle();
    kit.click("keyboard-up-1").settle();
    assert_eq!(list(&mut kit), [xkb("ja", "jp", ""), xkb("en", "us", "")]);
    kit.click("keyboard-menu-0").settle();
    kit.click("keyboard-remove-0").settle();
    assert_eq!(list(&mut kit), [xkb("en", "us", "")]);
}

/// つまみを掴んで、一覧の端まで動かすと、離したときに並びが変わる。掴んで元に戻しても変わらない。「…」のボタンの周りの
/// 余白は、上下と右で等しい。
fn settings_reorders_the_keyboards_by_dragging<K: Driver<Settings>>(kit: &mut K) {
    keyboard::shared().as_ref().unwrap();
    let keyboards = ["us", "jp", "de"].map(|layout| xkb("en", layout, ""));
    let [us, jp, de] = keyboards.clone();
    kit.app(|cx| preferences::edit_keyboards(cx, |k| *k = k.clone().with(keyboards)));
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    let list = |kit: &mut K| kit.app(|cx| preferences::keyboards(cx).list().to_vec());
    let (row, menu) = (
        kit.try_bounds("keyboard-row-1").unwrap(),
        kit.try_bounds("keyboard-menu-1").unwrap(),
    );
    let (top, bottom, right) = (
        menu.top() - row.top(),
        row.bottom() - menu.bottom(),
        row.right() - menu.right(),
    );
    assert!((top - bottom).abs() < gpui::px(1.) && (top - right).abs() < gpui::px(1.));

    // 一覧の外まで引っ張ると、端に入る。ほかの行は場所を空けて動くので、動かないものまで引っ張る。
    kit.drag("keyboard-list-handle-0", "keyboard-add").settle();
    assert_eq!(list(kit), [jp.clone(), de.clone(), us.clone()]);
    kit.drag("keyboard-list-handle-1", "settings-back").settle();
    assert_eq!(list(kit), [de.clone(), jp.clone(), us.clone()]);
    kit.down("keyboard-list-handle-0").step().up().settle();
    assert_eq!(list(kit), [de.clone(), jp.clone(), us.clone()]);
    // 掴んでいる間に（描き直す前に）ほかの操作で並びが替わったら、離しても古い位置の行を動かさない。
    kit.down("keyboard-list-handle-0")
        .step()
        .hover("keyboard-add")
        .step();
    kit.app(|cx| preferences::edit_keyboards(cx, |k| k.move_to(1, 0)));
    kit.up().settle();
    assert_eq!(list(kit), [jp, de, us]);
    // 掴んでも、戻るスワイプにはならない。
    assert_eq!(kit.read(|s| s.pages.len()), 2);
}
on_every_runtime!(
    settings_reorders_the_keyboards_by_dragging,
    |_, _| Settings::new(0),
    ui::install
);

/// 行のつまみ以外の所でも、動かさずに長押しすれば掴める。短く押しただけでは掴まない。行の中の「…」を長押しして掴んだら、
/// 離してもメニューを開かない。
fn settings_reorders_the_keyboards_by_holding_a_row<K: Driver<Settings>>(kit: &mut K) {
    keyboard::shared().as_ref().unwrap();
    let keyboards = ["us", "jp", "de"].map(|layout| xkb("en", layout, ""));
    let [us, jp, de] = keyboards.clone();
    kit.app(|cx| preferences::edit_keyboards(cx, |k| *k = k.clone().with(keyboards)));
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    let list = |kit: &mut K| kit.app(|cx| preferences::keyboards(cx).list().to_vec());
    let hold = |kit: &mut K, selector| {
        kit.down(selector).step();
        std::thread::sleep(design::components::REORDER_HOLD + std::time::Duration::from_millis(50));
        // 本番のフレームループは長押しの時刻に描き直す。テストのキットは時刻で描き直さないので、代わりに描き直す。
        kit.app(|cx| cx.refresh_windows());
        kit.step().step();
    };

    // 短く押して動かしても、掴まない。
    kit.down("keyboard-row-0")
        .step()
        .hover("keyboard-add")
        .up()
        .settle();
    assert_eq!(list(kit), [us.clone(), jp.clone(), de.clone()]);
    hold(kit, "keyboard-row-0");
    kit.hover("keyboard-add").up().settle();
    assert_eq!(list(kit), [jp.clone(), de.clone(), us.clone()]);
    hold(kit, "keyboard-menu-2");
    kit.hover("settings-back").up().settle();
    assert_eq!(list(kit), [us, jp, de]);
    assert!(
        kit.try_bounds("keyboard-remove-0").is_none(),
        "the menu stays closed"
    );
    // 長押しで掴んでも、戻るスワイプにはならない。
    assert_eq!(kit.read(|s| s.pages.len()), 2);
}
on_every_runtime!(
    settings_reorders_the_keyboards_by_holding_a_row,
    |_, _| Settings::new(0),
    ui::install
);

/// タッチ操作でも、つまみは長押しを待たずに掴める（押してすぐ動かすと、スクロールではなく並べ替えになる）。
#[gpui::test]
fn touch_grabs_the_keyboard_handle_at_once(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.kernel
        .set(kernel::Setting::PointerMode(kernel::PointerMode::Touch));
    let keyboards = ["us", "jp", "de"].map(|layout| xkb("en", layout, ""));
    let [us, jp, de] = keyboards.clone();
    kit.app(|cx| preferences::edit_keyboards(cx, |k| *k = k.clone().with(keyboards)));
    kit.step();
    for page in ["settings-input", "settings-keyboard", "settings-keyboards"] {
        kit.click(page);
        kit.settle();
    }
    kit.hover("keyboard-list-handle-0").step();
    kit.down("keyboard-list-handle-0").step();
    kit.hover("keyboard-add").step();
    kit.up().settle();
    assert_eq!(
        kit.app(|cx| preferences::keyboards(cx).list().to_vec()),
        [jp, de, us]
    );
}

/// タッチ操作で行を長押しすると、押下になった時点で掴む（長押しを 2 回待たない。待ち終えてすぐ動かしても並べ替わる）。
#[gpui::test]
fn touch_grabs_a_held_keyboard_row_without_waiting_again(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.kernel
        .set(kernel::Setting::PointerMode(kernel::PointerMode::Touch));
    let keyboards = ["us", "jp", "de"].map(|layout| xkb("en", layout, ""));
    let [us, jp, de] = keyboards.clone();
    kit.app(|cx| preferences::edit_keyboards(cx, |k| *k = k.clone().with(keyboards)));
    kit.step();
    for page in ["settings-input", "settings-keyboard", "settings-keyboards"] {
        kit.click(page);
        kit.settle();
    }
    kit.hover("keyboard-row-0").step();
    kit.down("keyboard-row-0").step();
    std::thread::sleep(ui::LONG_PRESS + std::time::Duration::from_millis(50));
    // 長押しを待ち終えた次の移動で押下になる。並べ替えの側では、もう待たない。
    kit.step().step();
    kit.hover("keyboard-add").step();
    kit.up().settle();
    assert_eq!(
        kit.app(|cx| preferences::keyboards(cx).list().to_vec()),
        [jp, de, us]
    );
}

/// デスクトップの入力メソッドに登録してあるキーボードを、推奨言語に並べ、1 回押すだけで足せる。使えないエンジンは出さない。
#[gpui::test]
fn settings_offers_the_keyboards_of_the_desktop(cx: &mut gpui::TestAppContext) {
    use kernel::subsystems::ime::{Engine, Event, Ime, Registered};
    keyboard::shared().as_ref().unwrap();
    let mut view = None;
    let mut kit = scenarios::vr(cx, |_, cx| {
        view = Some(cx.entity());
        Settings::new(0)
    });
    let view = view.unwrap();
    let (ime, _commands, events) = Ime::fixed();
    kit.kernel.set_ime(ime);
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([xkb("en", "us", "")]));
    });
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    let engine = Engine {
        letters: "",
        id: "mozc".into(),
        name: "Mozc".into(),
        language: "ja".into(),
    };
    events.send(Event::Engines(vec![engine])).unwrap();
    kit.step().settle().click("keyboard-add").settle();
    let item = |engine: Option<&str>, layout: &str| Registered {
        engine: engine.map(Into::into),
        layout: (layout.into(), String::new()),
    };
    // この PC の fcitx5 の登録によらないように、読んだ結果を差し替える。
    kit.app(|cx| {
        view.update(cx, |s, cx| {
            s.adding.registered = vec![
                item(None, "us"),
                item(Some("missing"), "us"),
                item(Some("mozc"), "jp"),
            ];
            cx.notify();
        })
    });
    kit.settle();
    assert!(kit.try_bounds("recommended-en").is_some());
    assert!(kit.try_bounds("registered-2").is_none());
    // 足してあるものは選べない。
    kit.click("registered-0").settle();
    assert_eq!(kit.read(|s| s.pages.len()), 3);
    // 配列を選ぶ画面は、IME ありとなしを分ける。IME の無い言語では分けない。
    kit.click("recommended-en").settle();
    assert!(kit.try_bounds("settings.keyboards.with_ime").is_none());
    kit.click("settings-back").settle();
    kit.app(|cx| {
        view.update(cx, |s, cx| {
            s.adding.language = "ja".into();
            s.pages.push(settings::Page::AddKeyboardForm);
            cx.notify();
        })
    });
    kit.settle();
    let with = kit.try_bounds("settings.keyboards.with_ime").unwrap();
    let without = kit.try_bounds("settings.keyboards.without_ime").unwrap();
    let converts = kit.try_bounds("keyboard-form-0").unwrap();
    assert!(with.bottom() < without.top() && with.contains(&converts.center()));
    kit.click("settings-back").settle();
    kit.click("registered-1").settle();
    let mozc = LanguageKeyboard {
        engine: Some("mozc".into()),
        ..xkb("ja", "jp", "")
    };
    let list = kit.app(|cx| preferences::keyboards(cx).list().to_vec());
    assert_eq!(list, [xkb("en", "us", ""), mozc]);
    assert_eq!(kit.read(|s| s.pages.len()), 2);
}

/// 変換エンジンがあるときだけ、学習した内容を消す操作を出す。確認で進むまでは消さない。
#[gpui::test]
fn settings_clears_the_learned_words_after_a_confirmation(cx: &mut gpui::TestAppContext) {
    use kernel::subsystems::ime::{Command, Engine, Event, Ime};
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    let (ime, commands, events) = Ime::fixed();
    kit.kernel.set_ime(ime);
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    assert!(kit.try_bounds("keyboard-forget").is_none());
    let engine = Engine {
        letters: "",
        id: "mozc".into(),
        name: "Mozc".into(),
        language: "ja".into(),
    };
    events.send(Event::Engines(vec![engine])).unwrap();
    kit.step().settle();
    // 確認のダイアログは、開くたびに新しいパネルになる。
    for (dialog, button, forgotten) in [(1, "confirm-cancel", false), (2, "confirm-ok", true)] {
        let _ = commands.try_iter().count();
        kit.panel(0).click("keyboard-forget").step();
        let early = commands.try_iter().any(|c| c == Command::Forget);
        assert!(!early, "確かめる前に消さない");
        kit.panel(dialog).click(button).step();
        let asked = commands.try_iter().any(|c| c == Command::Forget);
        assert_eq!(asked, forgotten, "{button}");
    }
    // 消せなければ、押しなおせるボタンの下で知らせる。
    kit.panel(0).settle();
    assert!(kit.try_bounds("keyboard-forget-failed").is_none());
    events.send(Event::Forgot { failed: true }).unwrap();
    kit.step().settle();
    let failed = kit.try_bounds("keyboard-forget-failed").unwrap();
    let retry = kit.try_bounds("keyboard-forget").unwrap();
    assert!(failed.top() >= retry.bottom());
    // 後の消去が成功すれば、知らせを消す。
    events.send(Event::Forgot { failed: false }).unwrap();
    kit.step().settle();
    assert!(kit.try_bounds("keyboard-forget-failed").is_none());
}

/// 変換エンジンの設定の画面で、好みを変え、単語を登録して削除し、学習した内容を消せる。
fn settings_of_an_engine_change_options_words_and_learning<K: Driver<Settings>>(kit: &mut K) {
    use kernel::subsystems::ime::{
        Choice, Command, Dictionary, Edit, Engine, Event, Ime, Learning, OFF, ON, Reading, Word,
    };
    use settings::Page;
    keyboard::shared().as_ref().unwrap();
    let (ime, commands, events) = Ime::fixed();
    kit.set_ime(ime);
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| {
            let converted = LanguageKeyboard {
                engine: Some("cat".into()),
                ..xkb("zh-Hans", "cn", "")
            };
            *k = k.clone().with([xkb("en", "us", ""), converted]);
        });
    });
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboards")
        .settle();
    assert!(kit.try_bounds("keyboard-engine-0").is_none());
    let engine = |id: &str| Engine {
        letters: "",
        id: id.into(),
        name: "Cat".into(),
        language: "zh-Hans".into(),
    };
    let listed = vec![engine("dog"), engine("cat")];
    events.send(Event::Engines(listed)).unwrap();
    kit.step().settle();
    // 変換するキーボードの「…」のメニューにだけ、そのエンジンの設定が並ぶ。
    kit.click("keyboard-menu-0").settle();
    assert!(kit.try_bounds("keyboard-engine-0").is_none());
    kit.click("keyboard-menu-0").settle();
    kit.click("keyboard-menu-1").settle();
    kit.click("keyboard-engine-1").settle();
    let asked = Command::Settings {
        engine: "cat".into(),
    };
    assert!(commands.try_iter().any(|c| c == asked));
    let mut now = kernel::subsystems::ime::Settings {
        engine: "cat".into(),
        options: vec![
            Choice {
                id: "full_shape".into(),
                name: "Wide".into(),
                value: OFF.into(),
                values: Vec::new(),
            },
            Choice {
                id: "Order".into(),
                name: "Order".into(),
                value: "a".into(),
                values: vec![("a".into(), "A".into()), ("b".into(), "B".into())],
            },
        ],
        dictionary: Some(Dictionary {
            reading: Reading::Letters,
            kinds: vec!["noun".into(), "place".into()],
            words: Vec::new(),
        }),
        learning: Learning::Own,
        learned_together: false,
        failed: false,
        unavailable: false,
    };
    let mut answer = |kit: &mut K, change: &dyn Fn(&mut kernel::subsystems::ime::Settings)| {
        change(&mut now);
        events.send(Event::Settings(now.clone())).unwrap();
        kit.step().settle();
    };
    let edited = |kit: &mut K| {
        kit.step();
        let edits = commands.try_iter().filter_map(|c| match c {
            Command::Edit { engine, edit } => Some((engine, edit)),
            _ => None,
        });
        let edits: Vec<_> = edits.collect();
        assert!(edits.iter().all(|(engine, _)| engine == "cat"));
        edits.into_iter().map(|(_, edit)| edit).collect::<Vec<_>>()
    };
    let set = |id: &str, value: &str| Edit::Set {
        id: id.into(),
        value: value.into(),
    };
    answer(&mut *kit, &|_| {});
    kit.click("engine-option-full_shape");
    assert_eq!(edited(&mut *kit), [set("full_shape", ON)]);
    answer(&mut *kit, &|s| s.options[0].value = ON.into());
    kit.click("engine-option-full_shape");
    assert_eq!(edited(&mut *kit), [set("full_shape", OFF)]);
    answer(&mut *kit, &|s| s.options[0].value = OFF.into());
    // 結果を待つ間にもう一度押すと、頼んだ値から次の値を決める（同じ値を 2 回送らない）。
    kit.click("engine-option-full_shape");
    assert_eq!(edited(&mut *kit), [set("full_shape", ON)]);
    kit.click("engine-option-full_shape");
    assert_eq!(edited(&mut *kit), [set("full_shape", OFF)]);
    answer(&mut *kit, &|s| s.options[0].value = ON.into());
    answer(&mut *kit, &|s| s.options[0].value = OFF.into());
    kit.click("engine-option-Order").settle();
    kit.click("engine-option-Order-1").settle();
    assert_eq!(edited(&mut *kit), [set("Order", "b")]);
    answer(&mut *kit, &|s| s.options[1].value = "b".into());

    // 単語と読みを打ち、種類を選んで登録する。揃うまでは登録できない。
    kit.click("engine-words").settle();
    let pages = [
        Page::Keyboard,
        Page::Keyboards,
        Page::Engine,
        Page::EngineWords,
    ];
    assert_eq!(kit.read(|s| s.pages.clone()), pages);
    kit.click("engine-word-add");
    assert_eq!(edited(&mut *kit), []);
    kit.click("engine-word-text").step().step();
    kit.select_panel(1).step().click("key-AC01");
    // 別の欄を押すと、キーボードは新しいパネルで開き直す。
    kit.select_panel(0)
        .click("engine-word-reading")
        .step()
        .step();
    let keyboard = kit.find("key-AB03").unwrap();
    for key in ["key-AB03", "key-AB05"] {
        kit.select_panel(keyboard).step().click(key);
    }
    kit.select_panel(0).settle();
    kit.click("engine-word-kind").settle();
    kit.click("engine-word-kind-1").settle();
    // 単語と読みの欄に打った文字列。
    let typed = |kit: &mut K| {
        kit.read(|s| {
            let (text, reading) = s.engine.typed();
            format!("{text}/{reading}")
        })
    };
    assert_eq!(typed(&mut *kit), "a/cb");
    kit.click("engine-word-add");
    let word = Word {
        text: "a".into(),
        reading: "cb".into(),
        kind: "place".into(),
    };
    assert_eq!(edited(&mut *kit), [Edit::Add(word.clone())]);
    assert!(kit.try_bounds("engine-word-0").is_none());
    let added = word.clone();
    answer(&mut *kit, &|s| {
        s.dictionary.as_mut().unwrap().words = vec![added.clone()];
    });
    assert!(kit.try_bounds("engine-word-0").is_some());
    // 登録できたら、単語と読みの欄を空にする（空なので、もう一度は登録できない）。
    assert_eq!(typed(&mut *kit), "/");
    kit.click("engine-word-add");
    assert_eq!(edited(&mut *kit), []);
    kit.click("engine-word-remove-0");
    assert_eq!(edited(&mut *kit), [Edit::Remove(word.clone())]);
    // 保存できなければ知らせる。
    assert!(kit.try_bounds("engine-failed").is_none());
    answer(&mut *kit, &|s| s.failed = true);
    assert!(kit.try_bounds("engine-failed").is_some());
    // 削除し直して保存できたが、エンジンを起動し直せなかったことは、保存の失敗とは分けて知らせる。
    kit.click("engine-word-remove-0");
    assert_eq!(edited(&mut *kit), [Edit::Remove(word)]);
    answer(&mut *kit, &|s| {
        (s.failed, s.unavailable) = (false, true);
        s.dictionary.as_mut().unwrap().words.clear();
    });
    assert!(kit.try_bounds("engine-failed").is_none());
    assert!(kit.try_bounds("engine-unavailable").is_some());
    assert!(kit.try_bounds("engine-word-0").is_none());
    kit.click("settings-back").settle();

    // 学習した内容は、確かめてから消す。
    kit.click("engine-forget").step();
    assert_eq!(edited(&mut *kit), []);
    let confirm = kit.find("confirm-ok").unwrap();
    kit.select_panel(confirm).click("confirm-ok").step();
    assert_eq!(edited(&mut *kit), [Edit::Forget]);
    // デスクトップと共有するエンジンでは、消す操作の代わりに説明を出す。
    kit.select_panel(0).settle();
    answer(&mut *kit, &|s| {
        s.learning = Learning::Shared;
        s.dictionary = None;
    });
    assert!(kit.try_bounds("engine-forget").is_none());
    assert!(kit.try_bounds("engine-words").is_none());
    assert!(kit.try_bounds("engine-shared").is_some());
}
on_every_runtime!(
    settings_of_an_engine_change_options_words_and_learning,
    |_, _| Settings::new(0),
    ui::install
);
