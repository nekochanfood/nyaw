use super::*;
use std::time::Duration;

/// 打った字をためる偽のエンジン。Enter で確定し、`!` で落ちる。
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
        Ok(self.outcome("", true))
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

/// 使わなかった打鍵は番号で返り、落ちたエンジンは変換中の字を確定して、次の入力の開始で起動し直す。
#[test]
fn unused_keys_come_back_and_a_crash_keeps_the_typed_text() {
    let (started, starts) = mpsc::channel();
    let ime = Ime::spawn(
        move || {
            started.send(()).unwrap();
            Ok(Box::new(Fake(String::new())))
        },
        || Ok(()),
    );
    let begin = |session| Command::Begin {
        session,
        engine: "fake".into(),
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
    // 落ちた打鍵と、その後の打鍵は、使わなかったものとして返る。
    assert_eq!((u[5].commit.as_str(), u[5].unused), ("b", Some(14)));
    assert_eq!((u[6].commit.as_str(), u[6].unused), ("", Some(15)));
    assert_eq!((u[8].state.text().as_str(), u[8].session), ("d", 2));
    assert_eq!(starts.try_iter().count(), 2);
}

/// 変換中は、依頼が無くても、エンジンが後から変えた結果が届く。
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
    let ime = Ime::spawn(|| Ok(Box::new(Live(Fake(String::new())))), || Ok(()));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
    });
    ime.send(key(0x61, 7));
    let u = updates(&ime, 3);
    assert_eq!((u[1].state.text().as_str(), u[1].serial), ("a", Some(7)));
    let late = (u[2].state.text(), u[2].serial, u[2].unused);
    assert_eq!(late, ("A".into(), None, None));
}

/// 一覧を調べている間にエンジンが落ちても、変換中の字は確定する。
#[test]
fn a_crash_while_listing_keeps_the_typed_text() {
    let ime = Ime::spawn(|| Ok(Box::new(Fake(String::new()))), || Ok(()));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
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
    let ime = Ime::spawn(move || Ok(Box::new(Slow(stopped.clone()))), || Ok(()));
    ime.send(Command::List);
    drop(ime);
    assert_eq!(stops.try_recv(), Ok(()));
}

/// エンジンを起動できなければ一覧は空になり、打鍵は使わずに返す。
#[test]
fn without_an_engine_every_key_comes_back() {
    let ime = Ime::spawn(|| Err("missing".into()), || Ok(()));
    ime.send(Command::List);
    let engines = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(engines, Event::Engines(vec![]));
    ime.send(Command::Begin {
        session: 1,
        engine: "fake".into(),
    });
    ime.send(key(0x61, 1));
    assert_eq!(updates(&ime, 2)[1].unused, Some(1));
    // 候補の選択は打鍵ではないので、使わなかった打鍵としては返さない。
    ime.send(Command::Select {
        index: 0,
        serial: 2,
    });
    let chosen = &updates(&ime, 1)[0];
    assert_eq!((chosen.serial, chosen.unused), (Some(2), None));
    // 入力を終えた後の依頼には、何も返さない。
    ime.send(Command::End);
    ime.send(key(0x61, 2));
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

/// 学習の内容は、エンジンが終了してから消す。打ちかけの字は確定し、次の入力でエンジンを起動し直す。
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
        move || Ok(forgot.send("forget")?),
    );
    let begin = |session| Command::Begin {
        session,
        engine: "fake".into(),
    };
    for command in [begin(1), key(0x61, 1), Command::Forget, begin(2)] {
        ime.send(command);
    }
    let u = updates(&ime, 4);
    assert_eq!(
        (u[2].commit.as_str(), &u[2].state),
        ("a", &State::default())
    );
    let order: Vec<_> = logged.try_iter().collect();
    assert_eq!(order, ["start", "stop", "forget", "start"]);

    let ime = Ime::spawn(|| Err("missing".into()), || Err("denied".into()));
    ime.send(Command::Forget);
    let failed = ime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(failed, Event::ForgetFailed);
}
