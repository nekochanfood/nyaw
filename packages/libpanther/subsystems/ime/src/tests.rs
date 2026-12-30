use super::*;
use std::path::PathBuf;
use std::time::Duration;

/// 打った字をためるモックエンジン。Enter で確定し、`!` で落ちる。`?` では、キー入力の結果を返した後に落ちる。打った字が
/// 候補になり、選ぶと確定する。
struct Fake(String);

impl Fake {
    fn outcome(&self, commit: &str, used: bool) -> Outcome {
        let segment = Segment {
            text: self.0.clone(),
            focused: false,
        };
        Outcome {
            commit: commit.into(),
            used,
            state: State {
                preedit: if self.0.is_empty() {
                    vec![]
                } else {
                    vec![segment]
                },
                candidates: if self.0.is_empty() {
                    vec![]
                } else {
                    vec![self.0.to_uppercase()]
                },
                ..State::default()
            },
        }
    }
}

impl Backend for Fake {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        if self.0 == "x" {
            return Err("crashed".into());
        }
        Ok(vec![Engine {
            letters: "",
            id: "fake".into(),
            name: "Fake".into(),
            language: "ja".into(),
        }])
    }
    fn begin(&mut self, _: &str) -> Result<()> {
        self.end()
    }
    fn key(&mut self, key: Key) -> Result<Outcome> {
        match key.keysym {
            0x21 => Err("crashed".into()),
            0x3f => Err(Interrupted {
                commit: "?".into(),
                used: true,
                preedit: None,
            }
            .into()),
            keysym::RETURN => {
                let text = std::mem::take(&mut self.0);
                Ok(self.outcome(&text, !text.is_empty()))
            }
            c => {
                self.0.push(char::from_u32(c).unwrap());
                Ok(self.outcome("", true))
            }
        }
    }
    fn select(&mut self, _: usize) -> Result<Outcome> {
        let text = std::mem::take(&mut self.0).to_uppercase();
        Ok(self.outcome(&text, true))
    }
    fn more(&mut self) -> Result<Outcome> {
        Ok(self.outcome("", true))
    }
    fn end(&mut self) -> Result<()> {
        self.0.clear();
        Ok(())
    }
}

fn updates(ime: &Ime, n: usize) -> Vec<Update> {
    (0..n)
        .map(
            |_| match ime.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Update(u) => u,
                e => panic!("{e:?}"),
            },
        )
        .collect()
}

fn key(keysym: u32, serial: u64) -> Command {
    Command::Key(Key {
        keysym,
        serial,
        ..Key::default()
    })
}

/// 使わなかったキー入力は番号で返り、落ちたエンジンは変換中の字を確定して、次の入力の開始で再起動する。
#[test]
fn unused_keys_come_back_and_a_crash_keeps_the_typed_text() {
    let (started, starts) = mpsc::channel();
    let ime = Ime::spawn(
        move || {
            started.send(()).unwrap();
            Ok(Box::new(Fake(String::new())))
        },
        |_, _, _| Ok(()),
    );
    let begin = |session| Command::Begin {
        session,
        engine: "fake".into(),
        private: false,
    };
    for command in [
        begin(1),
        key(0x61, 10),
        key(keysym::RETURN, 11),
        key(keysym::RETURN, 12),
        key(0x62, 13),
        key(0x21, 14),
        key(0x63, 15),
        begin(2),
        key(0x64, 16),
    ] {
        ime.send(command);
    }
    let u = updates(&ime, 9);
    let keys = [None, Some(10), Some(11), Some(12), Some(13)];
    assert_eq!(u.iter().map(|u| u.serial).collect::<Vec<_>>()[..5], keys);
    assert_eq!((u[1].state.text().as_str(), u[1].unused), ("a", None));
    assert_eq!((u[2].commit.as_str(), u[2].unused), ("a", None));
    assert_eq!((u[3].commit.as_str(), u[3].unused), ("", Some(12)));
    // 落ちたキー入力と、その後のキー入力は、使わなかったものとして返る。
    assert_eq!((u[5].commit.as_str(), u[5].unused), ("b", Some(14)));
    assert_eq!((u[6].commit.as_str(), u[6].unused), ("", Some(15)));
    assert_eq!((u[8].state.text().as_str(), u[8].session), ("d", 2));
    assert_eq!(starts.try_iter().count(), 2);
}

/// 変換中は、要求が無くても、エンジンが後から変えた結果が届く。
#[test]
fn late_changes_arrive_without_a_command() {
    struct Live(Fake);
    impl Backend for Live {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.0.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            self.0.begin(engine)
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.0.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.0.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.0.more()
        }
        fn poll(&mut self) -> Result<Option<Outcome>> {
            let changed = self.0.0 == "a";
            if changed {
                self.0.0 = "A".into();
            }
            Ok(changed.then(|| self.0.outcome("", true)))
        }
        fn end(&mut self) -> Result<()> {
            self.0.end()
        }
    }
    let ime = Ime::spawn(|| Ok(Box::new(Live(Fake(String::new())))), |_, _, _| Ok(()));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
        private: false,
    });
    ime.send(key(0x61, 7));
    let u = updates(&ime, 3);
    assert_eq!((u[1].state.text().as_str(), u[1].serial), ("a", Some(7)));
    let late = (u[2].state.text(), u[2].serial, u[2].unused);
    assert_eq!(late, ("A".into(), None, None));

    // 入力を終えるときは、後から変えた結果を届けてから、終えたことを通知する。
    let ime = Ime::spawn(|| Ok(Box::new(Live(Fake(String::new())))), |_, _, _| Ok(()));
    ime.send(Command::Begin {
        session: 2,
        engine: "fake".into(),
        private: false,
    });
    ime.send(key(0x61, 7));
    ime.send(Command::End { serial: 8 });
    let u = updates(&ime, 4);
    assert_eq!((u[1].state.text().as_str(), u[1].serial), ("a", Some(7)));
    assert_eq!((u[2].state.text().as_str(), u[2].ended), ("A", false));
    let ended = (u[3].session, u[3].serial, u[3].ended);
    assert_eq!(ended, (2, Some(8), true));
    assert!(ime.events.recv_timeout(Duration::from_millis(200)).is_err());
}

/// 学習の消去や設定の変更で入力を終えるときも、エンジンが後から確定した字を届ける。
#[test]
fn late_commits_arrive_before_forgetting_or_editing() {
    /// 打った字を、後から確定するエンジン。
    struct Commits(Fake);
    impl Backend for Commits {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.0.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            self.0.begin(engine)
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.0.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.0.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.0.more()
        }
        fn poll(&mut self) -> Result<Option<Outcome>> {
            let changed = self.0.0 == "a";
            self.0.0.clear();
            Ok(changed.then(|| self.0.outcome("あ", true)))
        }
        fn end(&mut self) -> Result<()> {
            self.0.end()
        }
        fn settings(&mut self, engine: &str) -> Result<Settings> {
            Ok(Settings {
                engine: engine.into(),
                learning: Learning::Own,
                ..Settings::default()
            })
        }
    }
    for last in [
        Command::Forget,
        Command::Edit {
            engine: "fake".into(),
            edit: Edit::Forget,
        },
    ] {
        let ime = Ime::spawn(
            || Ok(Box::new(Commits(Fake(String::new())))),
            |_, _, _| Ok(()),
        );
        for command in [begin(1), key(0x61, 1), last] {
            ime.send(command);
        }
        // 後から変えた結果を、待つ間に受け取っていても、終える前に受け取っても、確定した字は1度だけ届く。
        let mut commit = String::new();
        while let Ok(event) = ime.events.recv_timeout(Duration::from_millis(500)) {
            if let Event::Update(u) = event {
                commit += &u.commit;
            }
        }
        assert_eq!(commit, "あ");
    }
}

/// 一覧を調べている間にエンジンが落ちても、変換中の字は確定する。
#[test]
fn a_crash_while_listing_keeps_the_typed_text() {
    let ime = Ime::spawn(|| Ok(Box::new(Fake(String::new()))), |_, _, _| Ok(()));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
        private: false,
    });
    ime.send(key(0x78, 1));
    updates(&ime, 2);
    ime.send(Command::List);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engines, Event::Engines(vec![]));
    let update = &updates(&ime, 1)[0];
    assert_eq!(
        (update.commit.as_str(), &update.state),
        ("x", &State::default())
    );
}

/// ドロップは、エンジンが終了するまで待つ。
#[test]
fn dropping_waits_for_the_engine_to_stop() {
    struct Slow(Sender<()>);
    impl Backend for Slow {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            Ok(vec![])
        }
        fn begin(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn key(&mut self, _: Key) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn select(&mut self, _: usize) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn more(&mut self) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn end(&mut self) -> Result<()> {
            Ok(())
        }
    }
    impl Drop for Slow {
        fn drop(&mut self) {
            thread::sleep(Duration::from_millis(50));
            let _ = self.0.send(());
        }
    }
    let (stopped, stops) = mpsc::channel();
    let ime = Ime::spawn(
        move || Ok(Box::new(Slow(stopped.clone()))),
        |_, _, _| Ok(()),
    );
    ime.send(Command::List);
    ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(ime);
    assert_eq!(stops.try_recv(), Ok(()));
}

/// エンジンを起動できなければ一覧は空になり、キー入力は使わずに返す。
#[test]
fn without_an_engine_every_key_comes_back() {
    let ime = Ime::spawn(|| Err("missing".into()), |_, _, _| Ok(()));
    ime.send(Command::List);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engines, Event::Engines(vec![]));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
        private: false,
    });
    ime.send(key(0x61, 1));
    assert_eq!(updates(&ime, 2)[1].unused, Some(1));
    // 候補の選択はキー入力ではないので、使わなかったキー入力としては返さない。
    ime.send(Command::Select {
        index: 0,
        candidate: String::new(),
        serial: 2,
    });
    let chosen = &updates(&ime, 1)[0];
    assert_eq!((chosen.serial, chosen.unused), (Some(2), None));
    // 入力を終えたことは返し、その後の要求には、何も返さない。
    ime.send(Command::End { serial: 3 });
    let ended = &updates(&ime, 1)[0];
    assert_eq!(
        (ended.session, ended.serial, ended.ended),
        (1, Some(3), true)
    );
    ime.send(key(0x61, 4));
    ime.send(Command::List);
    let next = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next, Event::Engines(vec![]));
}

#[test]
fn characters_map_to_keysyms() {
    assert_eq!(keysym::of_char('a'), 0x61);
    assert_eq!(keysym::of_char('é'), 0xe9);
    assert_eq!(keysym::of_char('あ'), 0x0100_3042);
}

/// 学習の内容は、エンジンが終了してから消す。打ちかけの字は確定し、次の入力でエンジンを再起動する。
#[test]
fn forgetting_stops_the_engine_first() {
    struct Dropped(Fake, Sender<&'static str>);
    impl Backend for Dropped {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.0.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            self.0.begin(engine)
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.0.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.0.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.0.more()
        }
        fn end(&mut self) -> Result<()> {
            self.0.end()
        }
    }
    impl Drop for Dropped {
        fn drop(&mut self) {
            let _ = self.1.send("stop");
        }
    }
    let (log, logged) = mpsc::channel();
    let forgot = log.clone();
    let ime = Ime::spawn(
        move || {
            log.send("start").unwrap();
            Ok(Box::new(Dropped(Fake(String::new()), log.clone())))
        },
        move |_, _, _| Ok(forgot.send("forget")?),
    );
    for command in [begin(1), key(0x61, 1), Command::Forget, begin(2)] {
        ime.send(command);
    }
    let events: Vec<_> = (0..5)
        .map(|_| ime.events.recv_timeout(Duration::from_secs(5)).unwrap())
        .collect();
    // 消せたことも通知する。前に失敗した表示を、後の成功で消せるようにする。
    assert_eq!(events[2], Event::Forgot { failed: false }, "{events:?}");
    let Event::Update(u) = &events[3] else {
        panic!("{events:?}")
    };
    assert_eq!((u.commit.as_str(), &u.state), ("a", &State::default()));
    let order: Vec<_> = logged.try_iter().collect();
    assert_eq!(order, ["start", "stop", "forget", "start"]);

    let ime = Ime::spawn(|| Err("missing".into()), |_, _, _| Err("denied".into()));
    ime.send(Command::Forget);
    let failed = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(failed, Event::Forgot { failed: true });
}

/// 辞書データのリセットも、エンジンを終了してから、すべてのエンジンについて行う。
#[test]
fn a_reset_reaches_every_engine() {
    let (log, logged) = mpsc::channel();
    let ime = Ime::spawn(
        || Err("missing".into()),
        move |engine, edit, _| Ok(log.send(format!("{engine:?} {edit:?}"))?),
    );
    ime.send(Command::Reset);
    let done = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(done, Event::Forgot { failed: false });
    assert_eq!(logged.try_iter().collect::<Vec<_>>(), ["None Reset"]);
}

fn begin(session: u64) -> Command {
    Command::Begin {
        session,
        engine: "fake".into(),
        private: false,
    }
}

/// 候補は、表示していた一覧と同じ位置に同じ候補があるときだけ選ぶ。
#[test]
fn a_pick_from_a_stale_list_is_ignored() {
    let ime = Ime::spawn(|| Ok(Box::new(Fake(String::new()))), |_, _, _| Ok(()));
    for command in [begin(1), key(0x61, 1), key(0x62, 2)] {
        ime.send(command);
    }
    let shown = updates(&ime, 3);
    assert_eq!(shown[1].state.candidates, ["A"]);
    // 「A」を表示していた間に選んだが、先に送ったキー入力で一覧は「AB」に変わっている。
    ime.send(Command::Select {
        index: 0,
        candidate: "A".into(),
        serial: 3,
    });
    let stale = &updates(&ime, 1)[0];
    assert_eq!(
        (stale.serial, stale.commit.as_str(), stale.unused),
        (Some(3), "", None)
    );
    assert_eq!(stale.state, shown[2].state);
    ime.send(Command::Select {
        index: 0,
        candidate: "AB".into(),
        serial: 4,
    });
    assert_eq!(updates(&ime, 1)[0].commit, "AB");
}

/// キー入力の結果を受け取った後でエンジンが止まったときは、受け取った結果を使い、変換中の文字列を足して確定する。
#[test]
fn a_crash_after_the_answer_keeps_the_answer() {
    let ime = Ime::spawn(|| Ok(Box::new(Fake(String::new()))), |_, _, _| Ok(()));
    for command in [begin(1), key(0x61, 1), key(0x3f, 2)] {
        ime.send(command);
    }
    let u = &updates(&ime, 3)[2];
    assert_eq!(
        (u.commit.as_str(), u.unused, &u.state),
        ("?a", None, &State::default())
    );
}

/// 使っていたエンジンが落ちた後の一覧では再起動せず、次の入力の開始で再起動する。
#[test]
fn listing_after_a_crash_does_not_restart_the_engine() {
    let (started, starts) = mpsc::channel();
    let ime = Ime::spawn(
        move || {
            started.send(()).unwrap();
            Ok(Box::new(Fake(String::new())))
        },
        |_, _, _| Ok(()),
    );
    for command in [begin(1), key(0x21, 1)] {
        ime.send(command);
    }
    updates(&ime, 2);
    ime.send(Command::List);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engines, Event::Engines(vec![]));
    assert_eq!(starts.try_iter().count(), 1);
    ime.send(begin(2));
    ime.send(Command::List);
    updates(&ime, 1);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(engines, Event::Engines(e) if e.len() == 1));
    assert_eq!(starts.try_iter().count(), 1);
}

/// ワーカーが動いていなければ、要求はその場で、エンジンが無いときと同じ結果になる。
#[test]
fn requests_to_a_stopped_worker_still_come_back() {
    let ime = Ime::spawn(|| panic!("the worker stopped"), |_, _, _| Ok(()));
    ime.send(begin(1));
    while !ime.worker.as_ref().is_none_or(|w| w.is_finished()) {
        thread::sleep(Duration::from_millis(5));
    }
    ime.send(Command::List);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engines, Event::Engines(vec![]));
    ime.send(key(0x61, 1));
    ime.send(Command::Select {
        index: 0,
        candidate: "A".into(),
        serial: 2,
    });
    let u = updates(&ime, 2);
    assert_eq!(
        (u[0].session, u[0].serial, u[0].unused),
        (1, Some(1), Some(1))
    );
    assert_eq!((u[1].serial, u[1].unused), (Some(2), None));
    ime.send(Command::End { serial: 3 });
    ime.send(key(0x61, 4));
    let ended = Update {
        session: 1,
        serial: Some(3),
        ended: true,
        ..Update::default()
    };
    assert_eq!(ime.take_events(), [Event::Update(ended)]);
}

/// ドロップは、残っている要求よりもエンジンの終了を先にする。
#[test]
fn dropping_skips_the_queued_requests() {
    struct Busy(Sender<u32>);
    impl Backend for Busy {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            Ok(vec![])
        }
        fn begin(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            thread::sleep(Duration::from_millis(100));
            let _ = self.0.send(key.keysym);
            Ok(Outcome::default())
        }
        fn select(&mut self, _: usize) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn more(&mut self) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn end(&mut self) -> Result<()> {
            Ok(())
        }
    }
    let (typed, keys) = mpsc::channel();
    let ime = Ime::spawn(move || Ok(Box::new(Busy(typed.clone()))), |_, _, _| Ok(()));
    ime.send(begin(1));
    for serial in 0..100 {
        ime.send(key(0x61, serial));
    }
    let started = Instant::now();
    drop(ime);
    assert!(started.elapsed() < STOP_TIMEOUT);
    assert!(keys.try_iter().count() < 100);
}

/// 入力の開始の前に終了していたエンジンは、その開始で再起動する。一覧では再起動しない。
#[test]
fn an_engine_that_exited_restarts_on_begin() {
    struct Exited;
    impl Backend for Exited {
        fn alive(&mut self) -> bool {
            false
        }
        fn engines(&mut self) -> Result<Vec<Engine>> {
            Ok(vec![])
        }
        fn begin(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn key(&mut self, _: Key) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn select(&mut self, _: usize) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn more(&mut self) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn end(&mut self) -> Result<()> {
            Ok(())
        }
    }
    let (started, starts) = mpsc::channel();
    let ime = Ime::spawn(
        move || {
            started.send(()).unwrap();
            Ok(Box::new(Exited))
        },
        |_, _, _| Ok(()),
    );
    for _ in 0..2 {
        ime.send(Command::List);
        let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(engines, Event::Engines(vec![]));
    }
    assert_eq!(starts.try_iter().count(), 1);
    ime.send(begin(1));
    updates(&ime, 1);
    assert_eq!(starts.try_iter().count(), 1);
}

/// 好みの設定はエンジンが変え、辞書と学習は、エンジンが終了してから変える。どちらも、変えた後の設定が届く。
#[test]
fn settings_are_changed_and_reported() {
    struct Tuned(Fake, String);
    impl Backend for Tuned {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.0.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            self.0.begin(engine)
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.0.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.0.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.0.more()
        }
        fn end(&mut self) -> Result<()> {
            self.0.end()
        }
        fn settings(&mut self, engine: &str) -> Result<Settings> {
            Ok(Settings {
                engine: engine.into(),
                options: vec![Choice {
                    id: "wide".into(),
                    name: "Wide".into(),
                    value: self.1.clone(),
                    values: Vec::new(),
                }],
                learning: match engine {
                    "fake" => Learning::Own,
                    _ => Learning::Unknown,
                },
                ..Settings::default()
            })
        }
        fn set(&mut self, _: &str, id: &str, value: &str) -> Result<()> {
            if id != "wide" {
                return Err("unknown".into());
            }
            self.1 = value.into();
            self.0.end()
        }
    }
    let (log, logged) = mpsc::channel();
    let starts = log.clone();
    let ime = Ime::spawn(
        move || {
            starts.send("start".to_owned()).unwrap();
            Ok(Box::new(Tuned(Fake(String::new()), OFF.into())))
        },
        move |engine, edit, _| match edit {
            Edit::Remove(_) => Err("denied".into()),
            _ => Ok(log.send(format!("{engine:?} {edit:?}"))?),
        },
    );
    let edit = |edit| Command::Edit {
        engine: "fake".into(),
        edit,
    };
    let set = |id: &str| {
        edit(Edit::Set {
            id: id.into(),
            value: ON.into(),
        })
    };
    let next = || ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    let settings = || match next() {
        Event::Settings(s) => (s.options[0].value.clone(), s.failed),
        e => panic!("{e:?}"),
    };
    ime.send(Command::Settings {
        engine: "fake".into(),
    });
    assert_eq!(settings(), (OFF.into(), false));
    ime.send(begin(1));
    ime.send(key(0x61, 1));
    updates(&ime, 2);
    ime.send(set("wide"));
    assert_eq!(settings(), (ON.into(), false));
    // 打ちかけの字は確定する。
    assert_eq!(updates(&ime, 1)[0].commit, "a");
    ime.send(set("what"));
    assert_eq!(settings(), (ON.into(), true));
    // 設定を変えた後のキー入力は、次に入力を始めるまで変換しない（結果も届かない）。
    ime.send(key(0x62, 2));
    ime.send(Command::Settings {
        engine: "fake".into(),
    });
    assert_eq!(settings(), (ON.into(), false));
    // 変えられなかったときも、打ちかけの字は確定する。
    ime.send(begin(2));
    ime.send(key(0x62, 3));
    updates(&ime, 2);
    ime.send(set("what"));
    assert_eq!(settings(), (ON.into(), true));
    assert_eq!(updates(&ime, 1)[0].commit, "b");
    for (session, (change, failed)) in [
        (3, (Edit::Forget, false)),
        (4, (Edit::Remove(Word::default()), true)),
    ] {
        ime.send(begin(session));
        updates(&ime, 1);
        ime.send(edit(change));
        // 再起動したエンジンの設定が届く。
        assert_eq!(settings(), (OFF.into(), failed));
        updates(&ime, 1);
    }
    // エンジンが学習すると示さない ID（ない ID など）は、置き場が名前で決まっても消したことにしない。
    ime.send(begin(5));
    updates(&ime, 1);
    ime.send(Command::Edit {
        engine: "none".into(),
        edit: Edit::Forget,
    });
    assert_eq!(settings(), (OFF.into(), true));
    updates(&ime, 1);
    let order: Vec<_> = logged.try_iter().collect();
    assert_eq!(order, ["start", "Some(\"fake\") Forget", "start", "start"]);

    let ime = Ime::spawn(|| Err("missing".into()), |_, _, _| Ok(()));
    ime.send(set("wide"));
    let Event::Settings(s) = ime.events.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("not settings")
    };
    assert!(s.failed && s.unavailable && s.engine == "fake");

    // 初めの要求が1つのエンジンの学習の消去でも、エンジンを起動して学習の置き場を照会してから消す。
    let (log, logged) = mpsc::channel();
    let starts = log.clone();
    let ime = Ime::spawn(
        move || {
            starts.send("start".to_owned()).unwrap();
            Ok(Box::new(Tuned(Fake(String::new()), OFF.into())))
        },
        move |engine, edit, _| Ok(log.send(format!("{engine:?} {edit:?}"))?),
    );
    ime.send(Command::Edit {
        engine: "fake".into(),
        edit: Edit::Forget,
    });
    let Event::Settings(s) = ime.events.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("not settings")
    };
    assert!(!s.failed && !s.unavailable);
    let order: Vec<_> = logged.try_iter().collect();
    assert_eq!(order, ["start", "Some(\"fake\") Forget", "start"]);

    // 変更を保存できた後に、エンジンを再起動できなかったときは、変更の失敗とは分けて通知する。
    let started = Arc::new(AtomicBool::new(false));
    let ime = Ime::spawn(
        move || match started.swap(true, Ordering::Relaxed) {
            false => Ok(Box::new(Tuned(Fake(String::new()), OFF.into()))),
            true => Err("locked by another process".into()),
        },
        |_, edit, _| match edit {
            Edit::Remove(_) => Err("denied".into()),
            _ => Ok(()),
        },
    );
    let next = || match ime.events.recv_timeout(Duration::from_secs(5)).unwrap() {
        Event::Settings(s) => (s.failed, s.unavailable),
        e => panic!("{e:?}"),
    };
    let edit = |edit| Command::Edit {
        engine: "fake".into(),
        edit,
    };
    ime.send(Command::Settings {
        engine: "fake".into(),
    });
    assert_eq!(next(), (false, false));
    ime.send(edit(Edit::Add(Word::default())));
    assert_eq!(next(), (false, true));
    ime.send(edit(Edit::Remove(Word::default())));
    assert_eq!(next(), (true, true));
}

/// 学習した内容を使うプロセスは1つだけで、エンジンが終了してから次のプロセスが使える。
#[test]
fn only_one_process_uses_the_learned_words() {
    /// ドロップしたときに、ロックがまだ持たれているかを記録するモックエンジン。
    struct Probe(PathBuf, Arc<AtomicBool>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.1.store(lock(&self.0).is_err(), Ordering::Relaxed);
        }
    }
    impl Backend for Probe {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            Ok(Vec::new())
        }
        fn begin(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn key(&mut self, _: Key) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn select(&mut self, _: usize) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn more(&mut self) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn end(&mut self) -> Result<()> {
            Ok(())
        }
    }

    let dir = fresh_dir("lock");
    let held = Arc::new(AtomicBool::new(false));
    let engine = Locked {
        backend: Box::new(Probe(dir.clone(), held.clone())),
        _lock: lock(&dir).unwrap(),
    };
    // 別のプロセスは、ロックを取れない（同じプロセスでも、開いたファイルごとにロックする）
    assert!(lock(&dir).is_err());
    drop(engine);
    // エンジンが終了するまではロックを持ち、その後で外す
    assert!(held.load(Ordering::Relaxed));
    drop(lock(&dir).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 学習した内容は、ほかのプロセスが使っていなければ消す。使っていれば消さない。
#[test]
fn changes_wait_for_the_other_process() {
    let dir = fresh_dir("forget");
    let learned = platform::learned(&dir, None).unwrap();
    for path in &learned {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "words").unwrap();
    }
    let other = lock(&dir).unwrap();
    assert!(change_alone(&dir, None, &Edit::Forget, None).is_err());
    assert!(learned.iter().all(|path| path.exists()));
    drop(other);
    change_alone(&dir, None, &Edit::Forget, None).unwrap();
    assert!(learned.iter().all(|path| !path.exists()));
    assert!(dir.join(LOCK).exists());
    // 無いフォルダーは、消せたことにする
    std::fs::remove_dir_all(&dir).unwrap();
    change_alone(&dir, None, &Edit::Forget, None).unwrap();
    assert!(!dir.exists());
}

/// リセットは、学習した内容と、すべてのエンジンに登録した単語を消し、変換の好みは残す。
#[test]
fn a_reset_removes_words_and_learning_but_keeps_options() {
    let dir = fresh_dir("reset");
    let learned = platform::learned(&dir, None).unwrap();
    for path in &learned {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "words").unwrap();
    }
    let word = Word {
        text: "猫".into(),
        reading: "ねこ".into(),
        kind: String::new(),
    };
    Store::set(&dir, "a", "width", "wide").unwrap();
    for engine in ["a", "b"] {
        Store::add(&dir, engine, word.clone()).unwrap();
    }
    change_alone(&dir, None, &Edit::Reset, None).unwrap();
    assert!(learned.iter().all(|path| !path.exists()));
    let store = Store::load(&dir).unwrap();
    assert!(store.words("a").is_empty() && store.words("b").is_empty());
    assert_eq!(store.option("a", "width"), Some("wide"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 保存した設定が読めなければ、登録した単語が無いようには見せず、読めなかったと通知する。
#[test]
fn unreadable_settings_are_reported() {
    let dir = std::env::temp_dir().join(format!("ime-unreadable-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!describe(&dir, "fake", Vec::new()).failed);
    std::fs::write(dir.join(settings::FILE), "{ broken").unwrap();
    assert!(describe(&dir, "fake", Vec::new()).failed);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 保存先そのものがほかの場所へのリンクなら、リンク先のファイルを消さない。
#[cfg(unix)]
#[test]
fn forgetting_leaves_a_linked_folder() {
    let target = fresh_dir("linked-target");
    std::fs::write(target.join("notes"), "not learning").unwrap();
    let dir = fresh_dir("linked");
    std::fs::remove_dir(&dir).unwrap();
    std::os::unix::fs::symlink(&target, &dir).unwrap();
    assert!(change_alone(&dir, None, &Edit::Forget, None).is_err());
    assert!(target.join("notes").exists());
    std::fs::remove_file(&dir).unwrap();
    std::fs::remove_dir_all(&target).unwrap();
}

/// アプリが落ちた後も学習を書き出しているエンジン（Windows の同梱のエンジンは、保存先に自分でロックを取る）がいれば、消さない。
/// 書き出し終えたら、エンジンのロックのファイルを残して消す。
#[test]
fn forgetting_waits_for_the_engine_that_is_saving() {
    let dir = fresh_dir("saving");
    let learned = platform::learned(&dir, None).unwrap();
    let saved = &learned[0];
    std::fs::create_dir_all(saved.join("sub")).unwrap();
    std::fs::write(saved.join("user.db"), "words").unwrap();
    std::fs::write(saved.join("sub/more.db"), "words").unwrap();
    let saving = lock_file(&saved.join(ENGINE_LOCK)).unwrap();
    assert!(change_alone(&dir, None, &Edit::Forget, None).is_err());
    assert!(saved.join("user.db").exists());
    drop(saving);
    change_alone(&dir, None, &Edit::Forget, None).unwrap();
    let left: Vec<_> = std::fs::read_dir(saved)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, [ENGINE_LOCK]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 1つのエンジンの学習だけを消すときも、学習を含むフォルダーにあるエンジンのロック（Windows の同梱のエンジンの
/// プロファイル）を確認する。学習の置き場そのものにはロックが無い。
#[cfg(windows)]
#[test]
fn forgetting_one_engine_waits_for_the_engine_that_is_saving() {
    let dir = fresh_dir("saving-one");
    let engine = "rime:pinyin_simp";
    let learned = platform::learned(&dir, Some(engine)).unwrap();
    let saved = &learned[0];
    std::fs::create_dir_all(saved).unwrap();
    std::fs::write(saved.join("data"), "words").unwrap();
    let profile = saved
        .ancestors()
        .find(|at| at.parent() == Some(dir.as_path()))
        .unwrap();
    let saving = lock_file(&profile.join(ENGINE_LOCK)).unwrap();
    assert!(change_alone(&dir, Some(engine), &Edit::Forget, None).is_err());
    assert!(saved.join("data").exists());
    drop(saving);
    change_alone(&dir, Some(engine), &Edit::Forget, None).unwrap();
    assert!(!saved.exists());
    assert!(profile.join(ENGINE_LOCK).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 入力を終えるときにエンジンが止まっても、そのロックは外さずに持ち、続けて消すときに引き継ぐ。外すと、その間に
/// ほかのプロセスが同じ学習を使って書き出し、その内容まで消すことがある。
#[test]
fn a_stopped_engine_keeps_its_lock_until_forgetting() {
    /// 後から変えた結果を受け取ろうとすると止まるエンジン。
    struct Breaks;
    impl Backend for Breaks {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            Ok(Vec::new())
        }
        fn begin(&mut self, _: &str) -> Result<()> {
            Ok(())
        }
        fn key(&mut self, _: Key) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn select(&mut self, _: usize) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn more(&mut self) -> Result<Outcome> {
            Ok(Outcome::default())
        }
        fn poll(&mut self) -> Result<Option<Outcome>> {
            Err("crashed".into())
        }
        fn end(&mut self) -> Result<()> {
            Ok(())
        }
    }

    let dir = fresh_dir("stopped");
    let (log, logged) = mpsc::channel();
    let (started, forgotten) = (dir.clone(), dir.clone());
    let ime = Ime::spawn(
        move || {
            Ok(Box::new(Locked {
                backend: Box::new(Breaks),
                _lock: lock(&started)?,
            }))
        },
        move |engine, edit, held| {
            log.send(held.is_some())?;
            change_alone(&forgotten, engine, edit, held)
        },
    );
    ime.send(begin(1));
    updates(&ime, 1);
    ime.send(Command::End { serial: 0 });
    assert!(updates(&ime, 1)[0].ended);
    // エンジンは止まったが、ロックは持ったまま
    assert!(lock(&dir).is_err());
    ime.send(Command::Forget);
    let forgot = (0..2)
        .map(|_| ime.events.recv_timeout(Duration::from_secs(5)).unwrap())
        .find(|e| matches!(e, Event::Forgot { .. }));
    assert_eq!(forgot, Some(Event::Forgot { failed: false }));
    assert_eq!(logged.try_iter().collect::<Vec<_>>(), [true]);
    drop(ime);
    drop(lock(&dir).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 消すときは、終了したエンジンのロックを外さずに引き継ぐ。外してから再取得すると、その間にほかのプロセスがエンジンを使い、
/// 消すように要求した後に記録した内容まで消すことがある。
#[test]
fn forgetting_keeps_the_engine_lock() {
    let dir = fresh_dir("handover");
    let learned = platform::learned(&dir, None).unwrap();
    for path in &learned {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "words").unwrap();
    }
    let (log, logged) = mpsc::channel();
    let (started, forgotten) = (dir.clone(), dir.clone());
    let ime = Ime::spawn(
        move || {
            Ok(Box::new(Locked {
                backend: Box::new(Fake(String::new())),
                _lock: lock(&started)?,
            }))
        },
        move |engine, edit, held| {
            // ロックを持ったまま、ほかのプロセスに取られずに消す
            log.send((held.is_some(), lock(&forgotten).is_err()))?;
            change_alone(&forgotten, engine, edit, held)
        },
    );
    for command in [begin(1), Command::Forget] {
        ime.send(command);
    }
    let forgot = (0..3)
        .map(|_| ime.events.recv_timeout(Duration::from_secs(5)).unwrap())
        .find(|e| matches!(e, Event::Forgot { .. }));
    assert_eq!(forgot, Some(Event::Forgot { failed: false }));
    assert_eq!(logged.try_iter().collect::<Vec<_>>(), [(true, true)]);
    assert!(learned.iter().all(|path| !path.exists()));
    // 消し終えたら、ロックを外す
    drop(lock(&dir).unwrap());
    drop(ime);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// テストの間だけ使う、新しく作ったフォルダー。共有の一時フォルダーに前から残っていたもの（PID の再利用など）は使わない。
fn fresh_dir(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("ime-{name}-{}-{nanos}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir(&dir).unwrap();
    dir
}

/// サンプルのワーカーは、入力を終えたことをすぐに返す。ほかの要求には何も返さない。
#[test]
fn the_fixed_engine_answers_the_end() {
    let (ime, commands, _events) = Ime::fixed();
    ime.send(begin(5));
    ime.send(key(0x61, 1));
    assert!(ime.take_events().is_empty());
    ime.send(Command::End { serial: 2 });
    let ended = Update {
        session: 5,
        serial: Some(2),
        ended: true,
        ..Update::default()
    };
    assert_eq!(ime.take_events(), [Event::Update(ended)]);
    assert_eq!(commands.try_iter().count(), 3);
}

/// 別々のプロセスで動くエンジンの1つが始められなくても、ほかのエンジンはそのまま使い続ける（再起動しない）。
#[test]
fn a_failure_in_one_engine_keeps_the_others() {
    struct Engines(Fake);
    impl Backend for Engines {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.0.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            match engine {
                "broken" => Err("cannot begin".into()),
                _ => self.0.begin(engine),
            }
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.0.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.0.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.0.more()
        }
        fn end(&mut self) -> Result<()> {
            self.0.end()
        }
        fn recovers(&mut self) -> bool {
            true
        }
    }
    let (started, starts) = mpsc::channel();
    let ime = Ime::spawn(
        move || {
            started.send(()).unwrap();
            Ok(Box::new(Engines(Fake(String::new()))))
        },
        |_, _, _| Ok(()),
    );
    ime.send(begin(1));
    ime.send(key(0x61, 10));
    ime.send(Command::Begin {
        session: 2,
        engine: "broken".into(),
        private: false,
    });
    ime.send(begin(3));
    ime.send(key(0x62, 11));
    let u = updates(&ime, 5);
    assert_eq!(u[1].state.text(), "a");
    // 始められなかった入力では変換しない。
    assert_eq!((u[2].session, u[2].state.text().as_str()), (2, ""));
    assert_eq!((u[4].session, u[4].state.text().as_str()), (3, "b"));
    assert_eq!(starts.try_iter().count(), 1);
}

/// エンジンが止まれば、入力を終えるときも、入力を始めていないとき（学習の消去）も、モードが無くなったことが届く。
/// 止まらなければ、入力を終えても届かない。
#[test]
fn the_mode_goes_away_when_the_engine_stops() {
    const MODE: Mode = Mode {
        script: 'あ',
        direct: false,
    };
    /// モードを持ち、`fails` が立っていれば、入力を終えるときに落ちる。
    struct Moded {
        fake: Fake,
        fails: bool,
    }
    impl Backend for Moded {
        fn engines(&mut self) -> Result<Vec<Engine>> {
            self.fake.engines()
        }
        fn begin(&mut self, engine: &str) -> Result<()> {
            self.fake.begin(engine)
        }
        fn key(&mut self, key: Key) -> Result<Outcome> {
            self.fake.key(key)
        }
        fn select(&mut self, index: usize) -> Result<Outcome> {
            self.fake.select(index)
        }
        fn more(&mut self) -> Result<Outcome> {
            self.fake.more()
        }
        fn end(&mut self) -> Result<()> {
            match self.fails {
                true => Err("crashed".into()),
                false => self.fake.end(),
            }
        }
        fn mode(&self) -> Option<Mode> {
            Some(MODE)
        }
    }
    let spawn = |fails| {
        Ime::spawn(
            move || {
                Ok(Box::new(Moded {
                    fake: Fake(String::new()),
                    fails,
                }))
            },
            |_, _, _| Ok(()),
        )
    };
    let begin = Command::Begin {
        session: 1,
        engine: "fake".into(),
        private: false,
    };
    let events = |ime: &Ime, n: usize| -> Vec<Event> {
        (0..n)
            .map(|_| ime.events.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect()
    };
    let ended = |e: &Event| matches!(e, Event::Update(u) if u.ended);

    // 入力を終えるときに落ちた。
    let ime = spawn(true);
    ime.send(begin.clone());
    ime.send(Command::End { serial: 1 });
    let e = events(&ime, 4);
    assert_eq!(e[0], Event::Mode(Some(MODE)), "{e:?}");
    assert_eq!(e[2], Event::Mode(None), "{e:?}");
    assert!(ended(&e[3]), "{e:?}");

    // 落ちずに終えた後、入力を始めていないときに学習を消して、エンジンを止めた。
    let ime = spawn(false);
    ime.send(begin);
    ime.send(Command::End { serial: 1 });
    ime.send(Command::Forget);
    let e = events(&ime, 5);
    assert_eq!(e[0], Event::Mode(Some(MODE)), "{e:?}");
    assert!(ended(&e[2]), "{e:?}");
    assert_eq!(e[3], Event::Forgot { failed: false }, "{e:?}");
    assert_eq!(e[4], Event::Mode(None), "{e:?}");
    assert!(ime.events.recv_timeout(Duration::from_millis(200)).is_err());
}
