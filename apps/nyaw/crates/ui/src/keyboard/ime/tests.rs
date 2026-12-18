use super::*;
use gpui::{Context, TestAppContext, VisualTestContext};
use kernel::subsystems::{
    ime::{Segment, Update},
    keyboard::Layout,
};
use preferences::{KeyboardForm, LanguageKeyboard};

/// 2 つの入力欄。Enter は値に `⏎` を足す。
struct Form {
    fields: [(FocusHandle, String); 2],
    secret: Option<bool>,
    /// 画面から取り除いた欄。
    removed: Option<usize>,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = [0, 1].into_iter().filter(|i| Some(*i) != self.removed);
        div().size_full().children(shown.map(|i| {
            let (focus, value) = &self.fields[i];
            div()
                .track_focus(focus)
                .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, _| {
                    let value = &mut this.fields[i].1;
                    match (e.keystroke.key.as_str(), &e.keystroke.key_char) {
                        ("enter", _) => value.push('⏎'),
                        (_, Some(text)) => value.push_str(text),
                        _ => {}
                    }
                }))
                .child(FieldText {
                    secret: self.secret,
                    ..field_text(value, "hint", Some(focus))
                })
        }))
    }
}

fn keyboard(engine: Option<&str>) -> LanguageKeyboard {
    LanguageKeyboard {
        language: "ja".into(),
        engine: engine.map(Into::into),
        form: KeyboardForm::Xkb {
            layout: "us".into(),
            variant: String::new(),
        },
    }
}

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Form>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::install(cx);
        preferences::edit_keyboards(cx, |k| {
            *k = k.clone().with([keyboard(Some("mozc")), keyboard(None)]);
        });
    });
    let (form, cx) = cx.add_window_view(|_, cx| Form {
        fields: [0, 1].map(|_| (cx.focus_handle(), String::new())),
        secret: None,
        removed: None,
    });
    cx.run_until_parked();
    (form, cx)
}

fn focus_on(form: &gpui::Entity<Form>, i: usize, secret: bool, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let focus = form.read(cx).fields[i].0.clone();
        match secret {
            true => super::super::focus_secret_input(0, &focus, window, cx),
            false => super::super::focus_input(0, &focus, window, cx),
        }
    });
    cx.run_until_parked();
}

/// US 配列のキーの文字 `text` を打ち、エンジンへ送られた依頼を返す。
fn tap(text: &str, cx: &mut VisualTestContext) -> Vec<Command> {
    let db = crate::keyboard::view::database().as_ref().unwrap();
    let mut keys = db.keyboard(&Layout::new("us", "")).unwrap();
    let name = match text {
        "a" => "AC01",
        "b" => "AB05",
        "p" => "AD10",
        _ => "RTRN",
    };
    let input = KeyboardInput {
        stroke: keys.click(keys.code(name).unwrap()).unwrap(),
        layout: keys.layout.clone(),
    };
    cx.update(|_, cx| super::super::send_key(0, input, cx));
    cx.run_until_parked();
    sent(cx)
}

fn sent(cx: &mut VisualTestContext) -> Vec<Command> {
    cx.update(|_, cx| {
        let requests = &mut cx.default_global::<crate::PanelControl>().requests;
        let commands = std::mem::take(requests)
            .into_iter()
            .filter_map(|r| match r {
                Request::Ime(Command::List) => None,
                Request::Ime(command) => Some(command),
                _ => None,
            });
        commands.collect()
    })
}

/// 最後の打鍵までの結果を届ける。
fn answer(cx: &mut VisualTestContext, update: Update) {
    let (session, serial) = cx.update(|_, cx| {
        let composer = cx.global::<Composer>();
        (composer.session, composer.serial)
    });
    let update = Update {
        session,
        serial: Some(serial),
        ..update
    };
    // フレームループと同じく、画面の更新の外で届ける。
    cx.cx.update(|cx| event(Event::Update(update), cx));
    cx.run_until_parked();
}

fn composing(text: &str) -> State {
    State {
        preedit: vec![Segment {
            text: text.into(),
            focused: false,
        }],
        ..State::default()
    }
}

/// 終えた入力のそれぞれに、エンジンが入力を終えたと答える（[`Command::End`] への答え）。
fn ended(cx: &mut VisualTestContext) {
    let ends: Vec<_> = cx.update(|_, cx| {
        let leaving = &cx.global::<Composer>().leaving;
        leaving
            .iter()
            .filter_map(|l| Some((l.session, l.pending.back()?.0)))
            .collect()
    });
    for (session, serial) in ends {
        let update = Update {
            session,
            serial: Some(serial),
            ended: true,
            ..Update::default()
        };
        cx.cx.update(|cx| event(Event::Update(update), cx));
    }
    cx.run_until_parked();
}

fn values(form: &gpui::Entity<Form>, cx: &mut VisualTestContext) -> [String; 2] {
    cx.update(|_, cx| form.read(cx).fields.clone().map(|f| f.1))
}

/// 確定した文字列だけが入力欄に入り、エンジンが使わなかった打鍵は、その後に入力欄へ届く。
#[gpui::test]
fn commits_and_unused_keys_reach_the_field_in_order(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    assert!(matches!(&sent(cx)[..], [Command::Begin { engine, .. }] if engine == "mozc"));
    let keys = tap("a", cx);
    assert!(matches!(keys[..], [Command::Key(k)] if k.keysym == 0x61));
    answer(
        cx,
        Update {
            state: composing("あ"),
            ..Update::default()
        },
    );
    assert_eq!(values(&form, cx), ["", ""]);
    let [Command::Key(enter)] = tap("\r", cx)[..] else {
        panic!("Enter was not sent")
    };
    // 確定した文字列が `enter` でも、Enter キーにはならない。
    answer(
        cx,
        Update {
            commit: "enter".into(),
            unused: Some(enter.serial),
            ..Update::default()
        },
    );
    assert_eq!(values(&form, cx), ["enter⏎", ""]);

    // 前の入力の結果は捨てる。
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    let stale = Update {
        session: session - 1,
        commit: "古".into(),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(stale), cx));
    assert_eq!(values(&form, cx), ["enter⏎", ""]);
}

/// 欄を移るか、キーボードを替えるか閉じると、変換中の文字列は打っていた欄に入る。
#[gpui::test]
fn leaving_a_field_commits_what_was_shown(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    let type_a = |cx: &mut VisualTestContext| {
        tap("a", cx);
        answer(
            cx,
            Update {
                state: composing("あ"),
                ..Update::default()
            },
        );
    };
    focus_on(&form, 0, false, cx);
    type_a(cx);
    // 同じ欄を押しても、変換は続く。
    focus_on(&form, 0, false, cx);
    assert_eq!(values(&form, cx), ["", ""]);
    focus_on(&form, 1, false, cx);
    assert_eq!(
        values(&form, cx),
        ["", ""],
        "エンジンが入力を終えたと答えるまで待つ"
    );
    ended(cx);
    assert_eq!(values(&form, cx), ["あ", ""]);
    let focused =
        cx.update(|window, cx| window.focused(cx) == Some(form.read(cx).fields[1].0.clone()));
    assert!(focused, "前の欄へ入れた後も、選んだ欄に居る");
    type_a(cx);
    cx.update(|_, cx| {
        preferences::edit_keyboards(cx, |k| k.select(1));
        follow(cx);
    });
    cx.run_until_parked();
    ended(cx);
    assert_eq!(values(&form, cx), ["あ", "あ"]);
    // 変換しないキーボードでは、そのまま入る。
    sent(cx);
    assert_eq!(tap("b", cx), []);
    assert_eq!(values(&form, cx), ["あ", "あb"]);

    cx.update(|_, cx| {
        preferences::edit_keyboards(cx, |k| k.select(0));
        follow(cx);
    });
    type_a(cx);
    cx.update(|_, cx| super::super::dismiss_keyboard(cx));
    cx.run_until_parked();
    ended(cx);
    assert_eq!(values(&form, cx), ["あ", "あbあ"]);
    assert!(matches!(sent(cx).last(), Some(Command::End { .. })));
}

/// 打った結果が届く前に欄を移ると、結果は届いてから元の欄に入る。同じ欄を選びなおしても、結果は捨てない。
#[gpui::test]
fn results_that_arrive_late_go_to_the_field_they_were_typed_in(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    let [.., Command::Key(a)] = tap("a", cx)[..] else {
        panic!("the key was not sent")
    };
    focus_on(&form, 0, false, cx);
    assert_eq!(sent(cx), [], "変換を始め直さない");
    let [Command::Key(enter)] = tap("\r", cx)[..] else {
        panic!("Enter was not sent")
    };
    let [Command::Key(b)] = tap("b", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    focus_on(&form, 1, false, cx);
    for (key, commit, unused, shown) in [
        (a.serial, "", false, "あ"),
        (enter.serial, "亜", true, ""),
        (b.serial, "", false, "ｂ"),
    ] {
        assert_eq!(values(&form, cx)[1], "");
        let update = Update {
            session,
            serial: Some(key),
            commit: commit.into(),
            unused: unused.then_some(key),
            state: match shown {
                "" => State::default(),
                _ => composing(shown),
            },
            ..Update::default()
        };
        cx.cx.update(|cx| event(Event::Update(update), cx));
        cx.run_until_parked();
    }
    ended(cx);
    assert_eq!(values(&form, cx), ["亜⏎ｂ", ""]);
    let focused =
        cx.update(|window, cx| window.focused(cx) == Some(form.read(cx).fields[1].0.clone()));
    assert!(focused);
    assert!(cx.update(|_, cx| cx.global::<Composer>().leaving.is_empty()));
}

/// 候補を選んだ直後に欄を移ると、選んだ候補が元の欄に入る。打鍵の結果を待つ間は、古い一覧の候補を選べない。
#[gpui::test]
fn a_picked_candidate_survives_leaving_the_field(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    cx.update(|_, cx| select(0, "亜".into(), cx));
    assert_eq!(sent(cx), [], "一覧が古い間は選ばない");
    let shown = Update {
        state: State {
            candidates: vec!["亜".into(), "阿".into()],
            ..composing("あ")
        },
        ..Update::default()
    };
    answer(cx, shown);
    cx.update(|_, cx| select(0, "阿".into(), cx));
    assert_eq!(
        sent(cx),
        [],
        "押したボタンの候補が、今の一覧の同じ位置に無ければ選ばない"
    );
    cx.update(|_, cx| select(0, "亜".into(), cx));
    let [
        Command::Select {
            index: 0, serial, ..
        },
    ] = sent(cx)[..]
    else {
        panic!("the choice was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    focus_on(&form, 1, false, cx);
    assert_eq!(values(&form, cx), ["", ""]);
    let chosen = Update {
        session,
        serial: Some(serial),
        commit: "亜".into(),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(chosen), cx));
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["亜", ""]);
}

/// 結果が届く前に変換しないキーボードへ替えても、打った順に入る。
#[gpui::test]
fn plain_keys_wait_for_the_results_before_them(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    let [.., Command::Key(a)] = tap("a", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    cx.update(|_, cx| {
        preferences::edit_keyboards(cx, |k| k.select(1));
        follow(cx);
    });
    tap("b", cx);
    assert_eq!(values(&form, cx), ["", ""]);
    let update = Update {
        session,
        serial: Some(a.serial),
        state: composing("あ"),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(update), cx));
    cx.run_until_parked();
    ended(cx);
    assert_eq!(values(&form, cx), ["あb", ""]);
    tap("b", cx);
    assert_eq!(values(&form, cx), ["あbb", ""]);
}

/// 結果を待つ間に欄からフォーカスが離れたら、打鍵を預からず、直接打つときと同じく断る。
#[gpui::test]
fn plain_keys_for_an_unfocused_field_are_refused_while_waiting(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    let [.., Command::Key(a)] = tap("a", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    cx.update(|_, cx| {
        preferences::edit_keyboards(cx, |k| k.select(1));
        follow(cx);
    });
    // 入力の切り替えを通さずに、フォーカスだけが別の欄へ移る。
    cx.update(|window, cx| {
        let other = form.read(cx).fields[1].0.clone();
        window.focus(&other, cx);
    });
    cx.run_until_parked();
    tap("b", cx);
    let error = cx.update(|_, cx| cx.global::<crate::keyboard::InputRouting>().error.clone());
    assert_eq!(error.as_deref(), Some(UNFOCUSED));
    let update = Update {
        session,
        serial: Some(a.serial),
        state: composing("あ"),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(update), cx));
    cx.run_until_parked();
    ended(cx);
    assert_eq!(values(&form, cx), ["あ", ""]);
}

/// 結果を待つ間に画面が閉じても、見えていた文字列と、後に打った Enter は失わない。後から届く結果は捨てる。閉じたことが
/// その画面を描き直す途中で分かったとき（`during_draw`）も、描き直しの外で分かったときも同じ。
fn closing_the_panel_delivers(during_draw: bool, cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: composing("あ"),
            ..Update::default()
        },
    );
    let [.., Command::Key(p)] = tap("p", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    cx.update(|_, cx| {
        preferences::edit_keyboards(cx, |k| k.select(1));
        follow(cx);
    });
    tap("enter", cx);
    assert_eq!(values(&form, cx), ["", ""]);
    match during_draw {
        // フレームの処理と同じく、画面のウィンドウを借りている間に閉じたことを知り、状態を取り込んだ後に入れる。
        true => cx.update(|window, cx| {
            crate::keyboard::panel_closed(0, cx);
            crate::keyboard::after_sync(0, window, cx);
        }),
        false => cx.cx.update(|cx| crate::keyboard::panel_closed(0, cx)),
    }
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["あ⏎", ""]);
    let late = Update {
        session,
        serial: Some(p.serial),
        commit: "亜".into(),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(late), cx));
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["あ⏎", ""]);
}

#[gpui::test]
fn closing_the_panel_while_drawing_it_delivers_what_was_waiting(cx: &mut TestAppContext) {
    closing_the_panel_delivers(true, cx);
}

#[gpui::test]
fn closing_the_panel_between_draws_delivers_what_was_waiting(cx: &mut TestAppContext) {
    closing_the_panel_delivers(false, cx);
}

/// 変換中に結果を待ったまま画面が閉じても、見えていた文字列は失わない。入力は閉じるときに終わるので、終えたときに待っていた
/// 打鍵も、閉じた画面の欄へ入れる。後から届く結果は捨てる。
fn closing_the_panel_while_converting_delivers(during_draw: bool, cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: composing("あ"),
            ..Update::default()
        },
    );
    let [.., Command::Key(p)] = tap("p", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    assert_eq!(values(&form, cx), ["", ""]);
    match during_draw {
        true => cx.update(|window, cx| {
            crate::keyboard::panel_closed(0, cx);
            crate::keyboard::after_sync(0, window, cx);
        }),
        false => cx.cx.update(|cx| crate::keyboard::panel_closed(0, cx)),
    }
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["あ", ""]);
    let late = Update {
        session,
        serial: Some(p.serial),
        commit: "亜".into(),
        ..Update::default()
    };
    cx.cx.update(|cx| event(Event::Update(late), cx));
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["あ", ""]);
}

#[gpui::test]
fn closing_the_panel_while_drawing_it_delivers_what_was_converting(cx: &mut TestAppContext) {
    closing_the_panel_while_converting_delivers(true, cx);
}

#[gpui::test]
fn closing_the_panel_between_draws_delivers_what_was_converting(cx: &mut TestAppContext) {
    closing_the_panel_while_converting_delivers(false, cx);
}

/// 結果を待っていなくても、閉じる画面の欄で変換中の文字列は、ウィンドウが無くなる前に入れる。
#[gpui::test]
fn closing_the_panel_delivers_what_was_composed(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: composing("あ"),
            ..Update::default()
        },
    );
    let window = cx.update(|window, _| window.window_handle());
    cx.cx.update(|cx| {
        crate::keyboard::panel_closed(0, cx);
        let _ = cx.update_window(window, |_, window, _| window.remove_window());
    });
    cx.cx.run_until_parked();
    let value = cx.cx.update(|cx| form.read(cx).fields[0].1.clone());
    assert_eq!(value, "あ");
}

/// 伏せる欄に打った字は、エンジンに渡さない。
#[gpui::test]
fn secret_fields_never_reach_the_engine(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, true, cx);
    assert_eq!(tap("p", cx), []);
    assert_eq!(values(&form, cx), ["p", ""]);
}

/// 打っている途中で欄が伏せる欄に替わったら、欄を選びなおさなくても、その後の字はエンジンに渡さない。
#[gpui::test]
fn a_field_that_turns_secret_stops_reaching_the_engine(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    let turn = |secret, cx: &mut VisualTestContext| {
        form.update(cx, |form, cx| {
            form.secret = Some(secret);
            cx.notify();
        });
        cx.run_until_parked();
    };
    turn(false, cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    let shown = Update {
        state: composing("あ"),
        ..Update::default()
    };
    answer(cx, shown);
    turn(true, cx);
    assert!(matches!(sent(cx)[..], [Command::End { .. }]));
    assert_eq!(tap("p", cx), []);
    ended(cx);
    assert_eq!(values(&form, cx), ["あp", ""]);
    turn(false, cx);
    assert!(matches!(tap("a", cx)[..], [.., Command::Key(_)]));
}

/// 同じエンジンを使う別の項目へ替えると、変換中の文字列を確定し、入力を始めなおす。同じ項目を選びなおしたときは続ける。
#[gpui::test]
fn switching_to_another_keyboard_with_the_same_engine_commits(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    let english = LanguageKeyboard {
        language: "en".into(),
        ..keyboard(Some("mozc"))
    };
    cx.update(|_, cx| preferences::edit_keyboards(cx, |k| k.add(english)));
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: composing("あ"),
            ..Update::default()
        },
    );
    sent(cx);
    cx.update(|_, cx| follow(cx));
    cx.run_until_parked();
    assert_eq!(
        values(&form, cx),
        ["", ""],
        "選びなおしただけなら変換を続ける"
    );
    assert_eq!(sent(cx), []);
    cx.update(|_, cx| {
        // 最後に足した英語の項目を選ぶ。
        preferences::edit_keyboards(cx, |k| k.select(usize::MAX));
        switched(cx);
    });
    cx.run_until_parked();
    ended(cx);
    assert_eq!(values(&form, cx), ["あ", ""]);
    let sent = sent(cx);
    assert!(
        matches!(sent[..], [Command::End { .. }, Command::Begin { .. }]),
        "{sent:?}"
    );
}

fn lists(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| {
        let requests = &mut cx.default_global::<crate::PanelControl>().requests;
        let lists = requests
            .iter()
            .filter(|r| matches!(r, Request::Ime(Command::List)))
            .count();
        requests.clear();
        lists
    })
}

/// エンジンの一覧が空なら、一覧を出す画面を開いたときに調べなおす。描くたびには調べない。
#[gpui::test]
fn an_empty_engine_list_is_checked_again(cx: &mut TestAppContext) {
    let (_form, cx) = open(cx);
    lists(cx);
    cx.update(|_, cx| engines(cx));
    assert_eq!(lists(cx), 1);
    cx.cx.update(|cx| event(Event::Engines(Vec::new()), cx));
    cx.update(|_, cx| engines(cx));
    assert_eq!(lists(cx), 0, "描くたびには調べない");
    cx.update(|_, cx| {
        recheck_engines(cx);
        engines(cx);
        engines(cx);
    });
    assert_eq!(lists(cx), 1);
    let engine = Engine {
        letters: "",
        id: "mozc".into(),
        name: "Mozc".into(),
        language: "ja".into(),
    };
    cx.cx.update(|cx| event(Event::Engines(vec![engine]), cx));
    cx.update(|_, cx| {
        assert!(can_convert(cx));
        recheck_engines(cx);
        engines(cx);
    });
    assert_eq!(lists(cx), 0, "エンジンがあれば調べなおさない");
}

/// 画面から取り除いた入力欄の結果は、どこにも入れない。描かれていない欄へ送ると、打鍵がウィンドウのルートに届くため。
#[gpui::test]
fn results_for_a_removed_field_go_nowhere(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    let remove = |i, cx: &mut VisualTestContext| {
        form.update(cx, |form, cx| {
            form.removed = i;
            cx.notify();
        });
        cx.run_until_parked();
    };
    let commit = Update {
        commit: "亜".into(),
        ..Update::default()
    };
    // 打っている欄
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    remove(Some(0), cx);
    answer(cx, commit.clone());
    assert_eq!(values(&form, cx), ["", ""]);
    let error = cx.update(|_, cx| cx.global::<crate::keyboard::InputRouting>().error.clone());
    assert_eq!(error.as_deref(), Some(GONE));
    // 離れた欄
    remove(None, cx);
    focus_on(&form, 0, false, cx);
    let [.., Command::Key(a)] = tap("a", cx)[..] else {
        panic!("the key was not sent")
    };
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    focus_on(&form, 1, false, cx);
    remove(Some(0), cx);
    let update = Update {
        session,
        serial: Some(a.serial),
        ..commit
    };
    cx.cx.update(|cx| event(Event::Update(update), cx));
    cx.run_until_parked();
    assert_eq!(values(&form, cx), ["", ""]);
    let focused =
        cx.update(|window, cx| window.focused(cx) == Some(form.read(cx).fields[1].0.clone()));
    assert!(focused);
}

/// 入力欄を移るとき、エンジンが後から変えた結果（打鍵の結果とは別に届く）がまだ届いていなくても、入力を終えたと
/// 答えるまで待ち、その結果を元の欄に入れる。
#[gpui::test]
fn late_changes_from_the_engine_survive_leaving_the_field(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: composing("a"),
            ..Update::default()
        },
    );
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    sent(cx);
    focus_on(&form, 1, false, cx);
    let [Command::End { serial }, ..] = sent(cx)[..] else {
        panic!("the end was not sent")
    };
    assert_eq!(values(&form, cx), ["", ""]);
    // エンジンが後から変えた結果は、入力を終えたという答えより先に届く。
    for update in [
        Update {
            session,
            state: composing("A"),
            ..Update::default()
        },
        Update {
            session,
            serial: Some(serial),
            ended: true,
            ..Update::default()
        },
    ] {
        cx.cx.update(|cx| event(Event::Update(update), cx));
        cx.run_until_parked();
    }
    assert_eq!(values(&form, cx), ["A", ""]);
    assert!(cx.update(|_, cx| cx.global::<Composer>().leaving.is_empty()));
}

/// 変換中の文字列が無く候補だけが出ているときも、エンジンが後から確定した文字列は、元の入力欄へ入る。
#[gpui::test]
fn a_late_commit_while_only_candidates_were_shown_reaches_the_field(cx: &mut TestAppContext) {
    let (form, cx) = open(cx);
    focus_on(&form, 0, false, cx);
    tap("a", cx);
    answer(
        cx,
        Update {
            state: State {
                candidates: vec!["亜".into(), "阿".into()],
                ..State::default()
            },
            ..Update::default()
        },
    );
    let session = cx.update(|_, cx| cx.global::<Composer>().session);
    sent(cx);
    focus_on(&form, 1, false, cx);
    let [Command::End { serial }, ..] = sent(cx)[..] else {
        panic!("the end was not sent")
    };
    for update in [
        Update {
            session,
            commit: "亜".into(),
            ..Update::default()
        },
        Update {
            session,
            serial: Some(serial),
            ended: true,
            ..Update::default()
        },
    ] {
        cx.cx.update(|cx| event(Event::Update(update), cx));
        cx.run_until_parked();
    }
    assert_eq!(values(&form, cx), ["亜", ""]);
    assert!(cx.update(|_, cx| cx.global::<Composer>().leaving.is_empty()));
}

/// カーソルの点滅は「点灯維持 → フェードアウト → 消灯維持 → フェードイン」を周期的に繰り返す。
#[test]
fn caret_blink_cycles_between_visible_fade_and_hidden() {
    let fade = Duration::from_millis(BLINK_FADE.duration_ms());
    let period = BLINK_HOLD_ON + fade + BLINK_HOLD_OFF + fade;

    assert_eq!(caret_blink(Duration::ZERO), (1.0, Some(BLINK_HOLD_ON)));
    assert_eq!(
        caret_blink(Duration::from_millis(200)),
        (1.0, Some(BLINK_HOLD_ON - Duration::from_millis(200)))
    );

    let (mid_out, wait) = caret_blink(BLINK_HOLD_ON + fade / 2);
    assert!((mid_out - 0.5).abs() < 1e-3 && wait.is_none(), "{mid_out}");

    assert_eq!(
        caret_blink(BLINK_HOLD_ON + fade),
        (0.0, Some(BLINK_HOLD_OFF))
    );

    let (mid_in, wait) = caret_blink(BLINK_HOLD_ON + fade + BLINK_HOLD_OFF + fade / 2);
    assert!((mid_in - 0.5).abs() < 1e-3 && wait.is_none(), "{mid_in}");

    assert_eq!(caret_blink(period), (1.0, Some(BLINK_HOLD_ON)));
    assert_eq!(
        caret_blink(period * 3 + Duration::from_millis(100)),
        (1.0, Some(BLINK_HOLD_ON - Duration::from_millis(100)))
    );
}

/// フォーカスのある入力欄はカーソルの点滅を描き直し、文字入力で点滅を頭に戻す。
/// 動きを減らす設定とフォーカス解除では描き直しを止める。
#[gpui::test]
fn focused_field_blinks_and_stops_when_dismissed_or_reduced(cx: &mut TestAppContext) {
    design::drive::hold();
    let (form, cx) = open(cx);
    cx.update(|_, cx| {
        cx.set_global(design::drive::Motion::driven());
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let now = design::drive::now();
            cx.global_mut::<design::drive::Motion>().begin_frame(now);
            cx.global_mut::<design::drive::Motion>()
                .drawing(window.window_handle().window_id());
            window.refresh();
            window.draw(cx).clear(cx);
            cx.global::<design::drive::Motion>()
                .animating
                .get(&window.window_handle().window_id())
                .copied()
        })
    };

    // フォーカス前: カーソルは描かず、描き直しも頼まない。
    assert_eq!(draw(cx), None);

    // フォーカス直後（空の入力欄）: 点灯維持の終わり（BLINK_HOLD_ON 後）に描き直しを予約する。
    focus_on(&form, 0, false, cx);
    let t0 = design::drive::now();
    assert_eq!(draw(cx), Some(t0 + BLINK_HOLD_ON));

    // フェードアウトの途中: 装飾の頻度（DECOR_INTERVAL）で描き直す。
    let fade = Duration::from_millis(BLINK_FADE.duration_ms());
    design::drive::advance(BLINK_HOLD_ON + fade / 2);
    let t1 = design::drive::now();
    assert_eq!(draw(cx), Some(t1 + design::drive::DECOR_INTERVAL));

    // 消灯維持の始まり: 消灯維持の終わり（BLINK_HOLD_OFF 後）まで描き直さない。
    design::drive::advance(fade - fade / 2);
    let t2 = design::drive::now();
    assert_eq!(draw(cx), Some(t2 + BLINK_HOLD_OFF));

    // 文字が変わると点滅が頭（点灯維持）に戻る。
    form.update(cx, |this, cx| {
        this.fields[0].1.push('a');
        cx.notify();
    });
    let t3 = design::drive::now();
    assert_eq!(draw(cx), Some(t3 + BLINK_HOLD_ON));

    // 動きを減らす設定では点滅させず（描き直しを頼まない）、戻すと再開する。
    cx.update(|_, cx| {
        design::drive::set_reduced(true, cx);
    });
    assert_eq!(draw(cx), None);
    cx.update(|_, cx| {
        design::drive::set_reduced(false, cx);
    });
    assert!(draw(cx).is_some());

    // キーボードを閉じると点滅の起点が消え、パネルの再描画が要求されて点滅が止まる。
    cx.update(|_, cx| {
        cx.default_global::<crate::PanelControl>()
            .panels
            .entry(0)
            .or_default()
            .redraw = false;
        super::super::dismiss_keyboard(cx);
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.global::<Composer>().blink.is_none()));
    assert!(cx.update(|_, cx| cx.global::<crate::PanelControl>().panels[&0].redraw));
    assert_eq!(draw(cx), None);
}

/// 頭を省いて描いた字では、カーソルを末尾からの距離で置き、省いた部分にあれば省略記号の直後に置く。
#[test]
fn shown_caret_counts_from_the_end_of_truncated_text() {
    // 省いていなければそのまま。
    assert_eq!(shown_caret("abc", 1, "abc"), 1);
    // 頭を省いた字: 末尾、末尾から 2 字目、省いた部分。
    let text = "きょうはいいてんきですね";
    let shown = "…てんきですね";
    assert_eq!(shown_caret(text, text.len(), shown), shown.len());
    assert_eq!(
        shown_caret(text, text.len() - "すね".len(), shown),
        shown.len() - "すね".len()
    );
    assert_eq!(shown_caret(text, "きょう".len(), shown), '…'.len_utf8());
}

/// 欄を離れて戻ると、文字列と位置が同じでも点滅を頭（点灯維持）から始める。離れた欄が描き直されなくても、最後に描いて
/// から 1 周期以上空いていれば頭に戻す。
#[gpui::test]
fn caret_blink_restarts_after_leaving_the_field(cx: &mut TestAppContext) {
    design::drive::hold();
    let (form, cx) = open(cx);
    cx.update(|_, cx| {
        cx.set_global(design::drive::Motion::driven());
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let now = design::drive::now();
            cx.global_mut::<design::drive::Motion>().begin_frame(now);
            cx.global_mut::<design::drive::Motion>()
                .drawing(window.window_handle().window_id());
            window.refresh();
            window.draw(cx).clear(cx);
            cx.global::<design::drive::Motion>()
                .animating
                .get(&window.window_handle().window_id())
                .copied()
        })
    };
    let fade = Duration::from_millis(BLINK_FADE.duration_ms());

    focus_on(&form, 0, false, cx);
    let t0 = design::drive::now();
    assert_eq!(draw(cx), Some(t0 + BLINK_HOLD_ON));

    // 描かれないまま 1 周期を超えて空いた後（欄を離れていた）: 消灯維持の途中ではなく、点灯維持から始める。
    design::drive::advance(blink_period() * 2 + BLINK_HOLD_ON + fade + Duration::from_millis(10));
    let t1 = design::drive::now();
    assert_eq!(draw(cx), Some(t1 + BLINK_HOLD_ON));

    // フォーカスのない状態で描くと、その欄の起点を捨てる。
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    assert!(cx.update(|_, cx| cx.global::<Composer>().blink.is_none()));
}
