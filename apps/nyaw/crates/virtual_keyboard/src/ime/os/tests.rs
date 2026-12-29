use super::*;
use crate::{dismiss_keyboard, toggle_os_keyboard};
use gpui::TestAppContext;
use kernel::subsystems::{ime::Segment, keyboard::Layout};
use preferences::{KeyboardForm, LanguageKeyboard};

const FIELD: Event = Event::Field(Some(Target {
    id: 1,
    secret: false,
    private: false,
}));

/// 日本語に変換する nyaw のキーボードを選んで、OS キーボードを出し、OS の入力欄につないだところ。
fn open(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mozc = LanguageKeyboard {
            language: "ja".into(),
            engine: Some("mozc".into()),
            form: KeyboardForm::Xkb {
                layout: "us".into(),
                variant: String::new(),
            },
        };
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([mozc]));
        choose(true, cx);
        applied(cx);
        toggle_os_keyboard(0, cx);
        // パネルを作るときに呼ばれる。
        opened(cx);
        event(Event::Connected(true), cx);
        event(FIELD, cx);
    });
    cx.run_until_parked();
    assert!(matches!(sent(cx)[..], [Command::Begin { .. }]));
    outputs(cx);
}

/// フレームループの代わりに、設定の変更を反映する。
fn applied(cx: &mut App) {
    preferences::sync(&Default::default(), None, cx);
}

/// エンジンへ送られた要求。
fn sent(cx: &mut TestAppContext) -> Vec<Command> {
    cx.update(|cx| {
        let requests = &mut cx.default_global::<panels::PanelControl>().requests;
        let requests = std::mem::take(requests).into_iter();
        let engine = requests.filter_map(|r| match r {
            Request::Ime(Command::List) => None,
            Request::Ime(command) => Some(command),
            _ => None,
        });
        engine.collect()
    })
}

/// OS へ送られたもの。変換した文字は `下線の字` か `+確定した字`、キーは `key コード` で表す。
fn outputs(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        let panels = &mut cx.default_global::<panels::PanelControl>().panels;
        let commands = std::mem::take(&mut panels.entry(0).or_default().commands);
        let outputs = commands.into_iter().filter_map(|c| match c {
            PanelCommand::ComposeToOs(Output::Commit { text, .. }) => Some(format!("+{text}")),
            PanelCommand::ComposeToOs(Output::Preedit { segments, .. }) => {
                Some(segments.into_iter().map(|s| s.text).collect())
            }
            PanelCommand::TypeToOs { stroke, .. } => Some(format!("key {}", stroke.code)),
            _ => None,
        });
        outputs.collect()
    })
}

/// US 配列のキー `name` を打つ。
fn tap(name: &str, cx: &mut TestAppContext) {
    let db = crate::view::database().as_ref().unwrap();
    let mut keys = db.keyboard(&Layout::new("us", "")).unwrap();
    let input = KeyboardInput {
        stroke: keys.click(keys.code(name).unwrap()).unwrap(),
        layout: keys.layout.clone(),
    };
    cx.update(|cx| crate::send_key(0, input, cx));
    cx.run_until_parked();
}

/// 最後のキー入力までの結果を返す。
fn answer(cx: &mut TestAppContext, commit: &str, preedit: &str, used: bool) {
    cx.update(|cx| {
        let composer = cx.global::<Composer>();
        let segment = |text: &str| Segment {
            text: text.into(),
            focused: false,
        };
        let update = Update {
            session: composer.session,
            serial: Some(composer.serial),
            unused: (!used).then_some(composer.serial),
            commit: commit.into(),
            state: State {
                preedit: Vec::from_iter((!preedit.is_empty()).then(|| segment(preedit))),
                ..State::default()
            },
            ..Update::default()
        };
        super::super::event(super::super::Event::Update(update), cx);
    });
    cx.run_until_parked();
}

/// 全角/半角のキーに出す入力モードは、入力欄を離れると消え、戻ると出る。変換中に離れたときは、次の入力欄で変換を続けるので残す。
#[gpui::test]
fn the_input_mode_is_shown_while_a_field_takes_text(cx: &mut TestAppContext) {
    open(cx);
    let hiragana = Mode {
        script: 'あ',
        direct: false,
    };
    let after = |cx: &mut TestAppContext, field: Event| {
        cx.update(|cx| {
            event(field, cx);
            mode(cx)
        })
    };
    cx.update(|cx| super::super::event(super::super::Event::Mode(Some(hiragana)), cx));
    assert_eq!(cx.update(|cx| mode(cx)), Some(hiragana));
    assert_eq!(after(cx, Event::Field(None)), None);
    assert_eq!(after(cx, FIELD), Some(hiragana));
    tap("AC08", cx);
    answer(cx, "", "ｋ", true);
    assert_eq!(after(cx, Event::Field(None)), Some(hiragana));
}

/// パスワードの欄では南京錠を、打った字を覚えない欄では入力モードと小さな南京錠を出す。覚えない欄では、エンジンにも覚えさせない。
#[gpui::test]
fn secret_and_private_fields_show_a_lock(cx: &mut TestAppContext) {
    open(cx);
    let hiragana = Mode {
        script: 'あ',
        direct: false,
    };
    cx.update(|cx| super::super::event(super::super::Event::Mode(Some(hiragana)), cx));
    let field = |id, secret, private| {
        Event::Field(Some(Target {
            id,
            secret,
            private,
        }))
    };
    let private = |cx: &mut TestAppContext| {
        sent(cx).into_iter().find_map(|c| match c {
            Command::Begin { private, .. } => Some(private),
            _ => None,
        })
    };
    sent(cx);
    for (event, shown, begun) in [
        (FIELD, Some(Sign::Mode(hiragana)), None),
        (field(2, true, false), Some(Sign::Secret), None),
        (
            field(3, false, true),
            Some(Sign::Private(hiragana)),
            Some(true),
        ),
        (Event::Field(None), None, None),
        (field(4, false, true), Some(Sign::Private(hiragana)), None),
        (FIELD, Some(Sign::Mode(hiragana)), Some(false)),
    ] {
        cx.update(|cx| super::event(event, cx));
        assert_eq!(private(cx), begun, "{event:?}");
        assert_eq!(cx.update(|cx| sign(cx)), shown, "{event:?}");
    }
    // 変換中に覚えない欄へ移っても、そのまま覚えさせない。
    tap("AC08", cx);
    answer(cx, "", "ｋ", true);
    sent(cx);
    cx.update(|cx| super::event(field(5, false, true), cx));
    assert_eq!(private(cx), Some(true));
}

/// 選んでいるキーボードを表す字は、つないだときと、キーボードか入力モードを替えたときに、OS の表示へ送る。
#[gpui::test]
fn the_os_shows_the_chosen_keyboard(cx: &mut TestAppContext) {
    let labels = |cx: &mut TestAppContext| -> Vec<String> {
        cx.update(|cx| {
            let requests = &mut cx.default_global::<panels::PanelControl>().requests;
            let labels = std::mem::take(requests)
                .into_iter()
                .filter_map(|r| match r {
                    Request::DesktopIme(Output::Label(label)) => Some(label),
                    _ => None,
                });
            labels.collect()
        })
    };
    open(cx);
    cx.update(|cx| {
        // `open` で送った字は、要求を読み捨てているので、接続し直して確認する。
        event(Event::Connected(true), cx);
        event(FIELD, cx);
    });
    assert_eq!(labels(cx), ["あ"]);
    cx.update(|cx| {
        let mode = Mode {
            script: 'ア',
            direct: true,
        };
        super::super::event(super::super::Event::Mode(Some(mode)), cx);
    });
    assert_eq!(labels(cx), ["A"]);
    for (language, engine, label) in [
        ("ko", Some("hangul"), "한"),
        ("zh-Hans", Some("pinyin"), "简"),
        ("en", None, "EN"),
    ] {
        cx.update(|cx| {
            let keyboard = LanguageKeyboard {
                language: language.into(),
                engine: engine.map(Into::into),
                form: KeyboardForm::Xkb {
                    layout: "us".into(),
                    variant: String::new(),
                },
            };
            preferences::edit_keyboards(cx, |k| *k = k.clone().with([keyboard]));
            catalog::edit_keyboards(cx, |k| k.select(k.list().len() - 1));
            super::super::switched(cx);
        });
        assert_eq!(labels(cx), [label]);
    }
}

/// 打った字はエンジンへ渡り、変換中の文字列と確定した文字列が OS の入力欄へ出る。エンジンが使わなかったキーは、確定した
/// 文字列の後に、キーのまま届く。
#[gpui::test]
fn strokes_are_converted_and_shown_in_the_os_field(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    assert!(matches!(sent(cx)[..], [Command::Key(k)] if k.keysym == 0x61));
    assert!(outputs(cx).is_empty(), "変換する前の字は OS に送らない");
    answer(cx, "", "あ", true);
    assert_eq!(outputs(cx), ["あ"]);
    tap("RTRN", cx);
    answer(cx, "亜", "", false);
    assert_eq!(outputs(cx), ["+亜", "key 28"]);
}

/// 伏せる欄の字はエンジンに渡さず、そのまま入れる。入力欄が無いか、つながっていなければ、キーのまま送る。
#[gpui::test]
fn secret_and_missing_fields_never_reach_the_engine(cx: &mut TestAppContext) {
    open(cx);
    let secret = Event::Field(Some(Target {
        id: 2,
        secret: true,
        private: false,
    }));
    for (change, expected) in [
        (secret, "+a"),
        (Event::Field(None), "key 30"),
        (Event::Connected(false), "key 30"),
    ] {
        cx.update(|cx| event(change, cx));
        sent(cx);
        tap("AC01", cx);
        assert!(sent(cx).is_empty(), "{change:?}");
        assert_eq!(outputs(cx), [expected], "{change:?}");
    }
}

/// 入力欄の文字列が消えたら、確定せずにやめて、次のキー入力から変換し直す。
#[gpui::test]
fn a_cancelled_preedit_is_not_committed(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    outputs(cx);
    sent(cx);
    cx.update(|cx| event(Event::Cancelled, cx));
    assert!(matches!(
        sent(cx)[..],
        [Command::End { .. }, Command::Begin { .. }]
    ));
    assert_eq!(outputs(cx), [""]);
    assert!(!cx.update(|cx| composing(cx)));
    tap("AC01", cx);
    assert!(matches!(sent(cx)[..], [Command::Key(_)]));
    assert!(outputs(cx).is_empty());
}

/// 前に出したウィンドウの入力欄へ移る間（入力欄が一時的に無い間）も変換を続け、移った先に出し直す。
#[gpui::test]
fn the_preedit_follows_to_the_field_that_gets_the_focus(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    cx.update(|cx| event(Event::Field(None), cx));
    answer(cx, "", "あ", true);
    tap("AC01", cx);
    outputs(cx);
    cx.update(|cx| event(FIELD, cx));
    assert_eq!(outputs(cx), ["あ"]);
    assert!(
        !sent(cx)
            .iter()
            .any(|c| matches!(c, Command::End { .. } | Command::Begin { .. }))
    );
}

/// 確定した文字列を入れる先の入力欄（OS へ送った確定の、入力欄の番号）。
fn committed_to(cx: &mut TestAppContext) -> Vec<u64> {
    cx.update(|cx| {
        let panels = &mut cx.default_global::<panels::PanelControl>().panels;
        let commands = std::mem::take(&mut panels.entry(0).or_default().commands);
        let fields = commands.into_iter().filter_map(|c| match c {
            PanelCommand::ComposeToOs(Output::Commit { field, .. }) => Some(field),
            _ => None,
        });
        fields.collect()
    })
}

/// ウィンドウを切り替えて表示済みの入力欄を離れても変換を続け、移った先に出し直して、そこへ確定する。
#[gpui::test]
fn leaving_a_shown_field_keeps_converting_for_the_next_field(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    outputs(cx);
    sent(cx);
    // コンポーネントは離れた欄の文字列を消し、入力欄が無くなったと通知する。
    cx.update(|cx| event(Event::Field(None), cx));
    assert!(outputs(cx).is_empty());
    let next = Event::Field(Some(Target {
        id: 3,
        secret: false,
        private: false,
    }));
    cx.update(|cx| event(next, cx));
    assert_eq!(outputs(cx), ["あ"]);
    assert!(
        !sent(cx)
            .iter()
            .any(|c| matches!(c, Command::End { .. } | Command::Begin { .. }))
    );
    tap("RTRN", cx);
    answer(cx, "亜", "", true);
    assert_eq!(committed_to(cx), [3]);
}

/// 確定した文字列は、変換中の文字列を出した入力欄の番号と一緒に送る（部品は、今の入力欄と違えば入れない）。
#[gpui::test]
fn commits_go_to_the_field_that_showed_the_preedit(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    outputs(cx);
    tap("RTRN", cx);
    answer(cx, "亜", "", true);
    assert_eq!(committed_to(cx), [1]);
}

/// 変換中の文字列を出さないまま答えを待つ間に入力欄が移っても、確定した文字列はキーを打った入力欄の番号で送る（移った先の
/// 入力欄には入れない）。
#[gpui::test]
fn commits_without_a_preedit_go_to_the_field_that_was_typed_in(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    cx.update(|cx| {
        event(Event::Field(None), cx);
        event(
            Event::Field(Some(Target {
                id: 3,
                secret: false,
                private: false,
            })),
            cx,
        );
    });
    answer(cx, "あ", "", true);
    assert_eq!(committed_to(cx), [1]);
}

/// 応答を待つ間に移った入力欄で次のキーを打っても、先のキー入力の確定は、先のキー入力を打った入力欄の番号で送る。
#[gpui::test]
fn each_answer_commits_to_the_field_its_key_was_typed_in(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    let first = cx.update(|cx| cx.global::<Composer>().serial);
    cx.update(|cx| {
        event(Event::Field(None), cx);
        event(
            Event::Field(Some(Target {
                id: 3,
                secret: false,
                private: false,
            })),
            cx,
        );
    });
    tap("AC02", cx);
    // 先のキー入力にだけ応答する。
    cx.update(|cx| {
        let composer = cx.global::<Composer>();
        let update = Update {
            session: composer.session,
            serial: Some(first),
            commit: "あ".into(),
            ..Update::default()
        };
        super::super::event(super::super::Event::Update(update), cx);
    });
    cx.run_until_parked();
    assert_eq!(committed_to(cx), [1]);
    answer(cx, "い", "", true);
    assert_eq!(committed_to(cx), [3]);
}

/// 終えた入力の答えを待つ間に打ったキーは、変換が取り消されても送る。
#[gpui::test]
fn keys_typed_while_leaving_survive_a_cancel(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    cx.update(|cx| {
        choose(false, cx);
        applied(cx);
    });
    tap("RTRN", cx);
    outputs(cx);
    cx.update(|cx| event(Event::Cancelled, cx));
    assert_eq!(outputs(cx), ["key 28"]);
}

/// キーボードを閉じると、変換中の文字列を確定する。
#[gpui::test]
fn closing_the_keyboard_commits_the_preedit(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    outputs(cx);
    cx.update(dismiss_keyboard);
    assert!(requests(cx).is_empty(), "確定する前に切らない");
    ended(cx);
    assert_eq!(outputs(cx), ["+あ"]);
    assert_eq!(requests(cx), [Output::Disconnect]);
}

/// 終えた入力に、エンジンが終えたと答える。
fn ended(cx: &mut TestAppContext) {
    let (session, serial) = cx.update(|cx| {
        let leaving = &cx.global::<Composer>().leaving[0];
        (leaving.session, leaving.pending.back().unwrap().0)
    });
    let update = Update {
        session,
        serial: Some(serial),
        ended: true,
        ..Update::default()
    };
    cx.update(|cx| super::super::event(super::super::Event::Update(update), cx));
}

/// OS 側の部品への要求。
fn requests(cx: &mut TestAppContext) -> Vec<Output> {
    cx.update(|cx| {
        let requests = &mut cx.default_global::<panels::PanelControl>().requests;
        let requests = std::mem::take(requests).into_iter();
        let desktop = requests.filter_map(|r| match r {
            Request::DesktopIme(Output::Label(_)) => None,
            Request::DesktopIme(command) => Some(command),
            _ => None,
        });
        desktop.collect()
    })
}

/// OS の設定に合わせることにすると、変換中の文字列を確定してから、その後に打ったキーを送り、部品を切る。
#[gpui::test]
fn leaving_the_own_keyboards_keeps_the_order(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    outputs(cx);
    cx.update(|cx| {
        choose(false, cx);
        applied(cx);
    });
    tap("RTRN", cx);
    assert!(outputs(cx).is_empty(), "確定する前に Enter を送らない");
    assert!(requests(cx).is_empty(), "確定する前に切らない");
    ended(cx);
    assert_eq!(outputs(cx), ["+あ", "key 28"]);
    assert_eq!(requests(cx), [Output::Disconnect]);
}

/// キーボードの閉じるボタンでパネルを閉じても、OS の入力欄との接続を切る。
#[gpui::test]
fn the_close_button_disconnects(cx: &mut TestAppContext) {
    open(cx);
    requests(cx);
    cx.update(|cx| {
        let routing = cx.default_global::<crate::InputRouting>();
        routing.active.as_mut().unwrap().panel = Some(7);
        crate::panel_closed(7, cx);
    });
    cx.run_until_parked();
    assert_eq!(requests(cx), [Output::Disconnect]);
}

/// キーボードが隠れている間は OS の入力欄との接続を切り、また出たらつなぎ直す。
#[gpui::test]
fn hiding_the_keyboard_disconnects_until_it_returns(cx: &mut TestAppContext) {
    open(cx);
    requests(cx);
    cx.update(|cx| {
        let routing = cx.default_global::<crate::InputRouting>();
        routing.active.as_mut().unwrap().panel = Some(7);
        crate::panel_hidden(7, cx);
    });
    cx.run_until_parked();
    assert_eq!(requests(cx), [Output::Disconnect]);
    cx.update(|cx| crate::panel_shown(7, cx));
    assert_eq!(requests(cx), [Output::Check, Output::Connect]);
}

/// 選ぶまでは、調べるだけでつながない。OS の設定に合わせている間は、キーのまま送る。
#[gpui::test]
fn nothing_is_connected_until_chosen(cx: &mut TestAppContext) {
    cx.update(|cx| {
        toggle_os_keyboard(0, cx);
        opened(cx);
    });
    assert_eq!(requests(cx), [Output::Check]);
    tap("AC01", cx);
    assert_eq!(outputs(cx), ["key 30"]);
    cx.update(|cx| {
        choose(true, cx);
        applied(cx);
    });
    assert_eq!(requests(cx), [Output::Connect]);
    cx.update(|cx| {
        event(Event::Connected(true), cx);
        event(FIELD, cx);
        choose(false, cx);
        applied(cx);
    });
    outputs(cx);
    tap("AC01", cx);
    assert_eq!(outputs(cx), ["key 30"]);
}

/// つながる前に OS キーボードを閉じても、つないだままにしない。
#[gpui::test]
fn closing_before_the_connection_disconnects(cx: &mut TestAppContext) {
    open(cx);
    cx.update(|cx| {
        cx.default_global::<Link>().connected = false;
        closed(cx);
    });
    assert!(requests(cx).is_empty());
    cx.update(|cx| event(Event::Connected(true), cx));
    assert_eq!(requests(cx), [Output::Disconnect]);
}

/// OS の設定に合わせた後、終えた入力の答えを待つ間に変換が取り消されても、つないだままにしない。
#[gpui::test]
fn cancelling_while_leaving_disconnects(cx: &mut TestAppContext) {
    open(cx);
    tap("AC01", cx);
    answer(cx, "", "あ", true);
    cx.update(|cx| {
        choose(false, cx);
        applied(cx);
    });
    assert!(requests(cx).is_empty(), "確定する前に切らない");
    cx.update(|cx| event(Event::Cancelled, cx));
    assert_eq!(requests(cx), [Output::Disconnect]);
}

/// OS へ送られたキーの操作（どのキーを、どの修飾キーと一緒に打ったか）。キー以外のものが送られていれば失敗する。
fn keys_sent(cx: &mut TestAppContext) -> Vec<Stroke> {
    cx.update(|cx| {
        let panels = &mut cx.default_global::<panels::PanelControl>().panels;
        let commands = std::mem::take(&mut panels.entry(0).or_default().commands);
        let strokes = commands.into_iter().filter_map(|c| match c {
            PanelCommand::TypeToOs { stroke, .. } => Some(stroke),
            PanelCommand::ComposeToOs(output) => panic!("{output:?}"),
            _ => None,
        });
        strokes.collect()
    })
}

/// 文字を打つ以外の操作（ショートカット、編集と移動のキー、ファンクションキー、修飾キーの単押し）は、nyaw のキーボードを
/// 選んでいても、OS の配列に従うときと同じキーで届く。文字として打ったり、入力欄へ入れたりしない。
#[gpui::test]
fn shortcuts_and_editing_keys_reach_the_os_unchanged(cx: &mut TestAppContext) {
    open(cx);
    let db = crate::view::database().as_ref().unwrap();
    let mut keys = db.keyboard(&Layout::new("us", "")).unwrap();
    let alone = [
        "BKSP", "DELE", "INS", "RTRN", "TAB", "ESC", "LEFT", "RGHT", "UP", "DOWN", "HOME", "END",
        "PGUP", "PGDN", "FK01", "FK02", "FK05", "FK11", "FK12", "PRSC", "MENU",
    ];
    let with_modifiers: [&[&str]; 25] = [
        &["LCTL", "AC01"],
        &["LCTL", "AB03"],
        &["LCTL", "AB04"],
        &["LCTL", "AB02"],
        &["LCTL", "AB01"],
        &["LCTL", "AE01"],
        &["LCTL", "SPCE"],
        &["LCTL", "BKSP"],
        &["LCTL", "LEFT"],
        &["LCTL", "RTRN"],
        &["LCTL", "LFSH", "AD05"],
        &["LCTL", "LFSH", "ESC"],
        &["LCTL", "LFSH", "RGHT"],
        &["LCTL", "LALT", "DELE"],
        &["LFSH", "LEFT"],
        &["LFSH", "TAB"],
        &["LFSH", "RTRN"],
        &["LFSH", "INS"],
        &["LALT", "TAB"],
        &["LALT", "FK04"],
        &["LALT", "AC04"],
        &["LWIN", "AC03"],
        &["LWIN", "LFSH", "AC02"],
        // 単押し（スタート メニュー、メニュー バー）。
        &["LWIN", "LWIN"],
        &["LALT", "LALT"],
    ];
    let single = alone.iter().map(std::slice::from_ref);
    for names in single.chain(with_modifiers) {
        let codes: Vec<u16> = names.iter().map(|n| keys.code(n).expect(n)).collect();
        let (&key, held) = codes.split_last().unwrap();
        for &modifier in held {
            assert!(keys.click(modifier).is_none(), "{names:?}");
        }
        let stroke = keys.click(key).expect("a stroke");
        let layout = keys.layout.clone();
        let input = || KeyboardInput {
            stroke: stroke.clone(),
            layout: layout.clone(),
        };
        // OS の配列に従うとき。
        cx.update(|cx| send_key(0, input(), cx));
        let expected = keys_sent(cx);
        assert_eq!(
            (expected[0].code, &expected[0].held[..]),
            (key, if held == [key] { &[][..] } else { held }),
            "{names:?}"
        );
        // nyaw のキーボードを選んでいるとき。エンジンは使わない（`no_engine_takes_the_shortcuts_and_editing_keys`）。
        cx.update(|cx| crate::send_key(0, input(), cx));
        cx.run_until_parked();
        assert!(matches!(sent(cx)[..], [Command::Key(_)]), "{names:?}");
        answer(cx, "", "", false);
        assert_eq!(keys_sent(cx), expected, "{names:?}");
    }
}
