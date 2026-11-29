//! 監視した出来事から、現在の通知の一覧を組み立てる。接続には依存しない。

use std::collections::VecDeque;
use std::time::SystemTime;

use super::parse::Content;

/// 保持する通知の上限。超えた分は古いものから捨てる（期限切れの通知を残すため、件数を制限する）。
const MAX_RECORDS: usize = 100;
/// 応答を待つ送信の上限。
const MAX_PENDING: usize = 64;
/// `NotificationClosed` の理由「表示時間が過ぎた」。
const REASON_EXPIRED: u32 = 1;

/// 監視で観測した出来事。
#[derive(Debug)]
pub(super) enum Event {
    /// 通知の送信。サーバーが応答した時点で一覧に加える。`serial` は応答と対応させる番号で、応答を要求しない
    /// 呼び出しでは `None` とする（直ちに一覧に加える。ID を応答で受け取る fdo の通知は加えない）。
    Post {
        sender: String,
        serial: Option<u32>,
        post: Box<Post>,
    },
    /// 送信への応答。`id` は fdo のサーバーが割り当てた ID。
    Reply {
        caller: String,
        serial: u32,
        server: String,
        id: Option<u32>,
    },
    /// 送信の失敗。
    Failed { caller: String, serial: u32 },
    /// fdo の `NotificationClosed`。
    Closed {
        server: String,
        id: u32,
        reason: u32,
    },
    /// GTK・ポータルの通知の取り下げ。
    Withdraw { app: String, id: String },
}

#[derive(Debug)]
pub(super) struct Post {
    pub(super) origin: Origin,
    pub(super) content: Content,
}

/// 通知を送信したインターフェース。
#[derive(Debug)]
pub(super) enum Origin {
    /// `org.freedesktop.Notifications`。`replaces` は置き換える通知の ID（なければ 0）。
    Fdo { replaces: u32 },
    /// `org.gtk.Notifications`。
    Gtk { app: String, id: String },
    /// ポータルの実装（`org.freedesktop.impl.portal.Notification`）。`destination` は呼び出し先。
    Portal {
        app: String,
        id: String,
        destination: String,
    },
}

/// 通知を識別し、削除の方法を決める値。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Key {
    /// `server` は応答した通知サーバーの固有名。サーバーが再起動すると ID は再利用されるため併せて持つ。
    Fdo {
        server: String,
        id: u32,
    },
    Gtk {
        app: String,
        id: String,
    },
    Portal {
        app: String,
        id: String,
    },
}

#[derive(Debug)]
pub(super) struct Record {
    /// nyaw が割り当てる ID。
    pub(super) id: u32,
    pub(super) key: Key,
    pub(super) revision: u32,
    pub(super) content: Content,
    pub(super) arrived: SystemTime,
    /// 表示時間が過ぎ、アプリへ押下を届けられなくなった。
    pub(super) expired: bool,
}

#[derive(Default)]
pub(super) struct Store {
    records: VecDeque<Record>,
    pending: VecDeque<((String, u32), Post)>,
    last_id: u32,
}

impl Store {
    pub(super) fn apply(&mut self, event: Event, now: SystemTime) {
        match event {
            Event::Post {
                sender,
                serial,
                post,
            } => {
                let Some(serial) = serial else {
                    self.commit(*post, String::new(), None, now);
                    return;
                };
                if self.pending.len() == MAX_PENDING {
                    self.pending.pop_front();
                }
                self.pending.push_back(((sender, serial), *post));
            }
            Event::Reply {
                caller,
                serial,
                server,
                id,
            } => {
                if let Some(post) = self.take(&caller, serial) {
                    self.commit(post, server, id, now);
                }
            }
            Event::Failed { caller, serial } => {
                self.take(&caller, serial);
            }
            Event::Closed { server, id, reason } => {
                let key = Key::Fdo { server, id };
                let Some(i) = self.position(&key) else { return };
                let record = &mut self.records[i];
                // 利用者がまだ読んでいない可能性があるため、期限切れの通知は残す。
                if reason == REASON_EXPIRED && !record.content.transient {
                    if !record.expired {
                        record.expired = true;
                        record.revision += 1;
                    }
                } else {
                    self.records.remove(i);
                }
            }
            Event::Withdraw { app, id } => self.records.retain(|r| match &r.key {
                Key::Gtk { app: a, id: i } | Key::Portal { app: a, id: i } => (a, i) != (&app, &id),
                Key::Fdo { .. } => true,
            }),
        }
    }

    fn take(&mut self, caller: &str, serial: u32) -> Option<Post> {
        let i = self
            .pending
            .iter()
            .position(|((c, s), _)| c == caller && *s == serial)?;
        self.pending.remove(i).map(|(_, post)| post)
    }

    fn commit(&mut self, post: Post, server: String, id: Option<u32>, now: SystemTime) {
        let (key, replaces) = match post.origin {
            Origin::Fdo { replaces } => {
                let Some(id) = id.filter(|&id| id != 0) else {
                    return;
                };
                (Key::Fdo { server, id }, replaces == id)
            }
            // 同じアプリの同じ ID は、置き換えを表す。
            Origin::Gtk { app, id } => (Key::Gtk { app, id }, true),
            Origin::Portal { app, id, .. } => (Key::Portal { app, id }, true),
        };
        if let Some(i) = self.position(&key) {
            if replaces {
                let record = &mut self.records[i];
                record.content = post.content;
                record.expired = false;
                record.revision += 1;
                return;
            }
            // 置き換えの指定がないのに同じ ID が割り当てられた場合は、前の通知は残っていない。
            self.records.remove(i);
        }
        if self.records.len() == MAX_RECORDS {
            self.records.pop_front();
        }
        self.last_id = self.last_id.wrapping_add(1);
        self.records.push_back(Record {
            id: self.last_id,
            key,
            revision: 0,
            content: post.content,
            arrived: now,
            expired: false,
        });
    }

    fn position(&self, key: &Key) -> Option<usize> {
        self.records.iter().position(|r| r.key == *key)
    }

    /// 通知の一覧（到着順）。
    pub(super) fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.iter()
    }

    pub(super) fn get(&self, id: u32) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }

    pub(super) fn remove(&mut self, id: u32) -> Option<Record> {
        let i = self.records.iter().position(|r| r.id == id)?;
        self.records.remove(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(serial: u32, origin: Origin, title: &str) -> Event {
        Event::Post {
            sender: ":1.5".into(),
            serial: Some(serial),
            post: Box::new(Post {
                origin,
                content: Content {
                    title: title.into(),
                    ..Content::default()
                },
            }),
        }
    }

    fn reply(serial: u32, id: Option<u32>) -> Event {
        Event::Reply {
            caller: ":1.5".into(),
            serial,
            server: ":1.1".into(),
            id,
        }
    }

    fn closed(id: u32, reason: u32) -> Event {
        Event::Closed {
            server: ":1.1".into(),
            id,
            reason,
        }
    }

    fn apply(store: &mut Store, events: impl IntoIterator<Item = Event>) {
        for event in events {
            store.apply(event, SystemTime::UNIX_EPOCH);
        }
    }

    /// 一覧の (nyaw の ID, 版, 見出し)。
    fn list(store: &Store) -> Vec<(u32, u32, &str)> {
        store
            .records()
            .map(|r| (r.id, r.revision, r.content.title.as_str()))
            .collect()
    }

    const NEW: Origin = Origin::Fdo { replaces: 0 };

    #[test]
    fn a_notification_is_listed_once_the_server_replies() {
        let mut store = Store::default();
        apply(&mut store, [post(1, NEW, "a")]);
        assert!(list(&store).is_empty());
        // 別の呼び出し元の応答と、番号の違う応答は対応しない。
        apply(&mut store, [reply(2, Some(9))]);
        assert!(list(&store).is_empty());
        apply(&mut store, [reply(1, Some(9))]);
        assert_eq!(list(&store), [(1, 0, "a")]);
    }

    #[test]
    fn a_failed_or_empty_reply_adds_nothing() {
        let mut store = Store::default();
        apply(
            &mut store,
            [
                post(1, NEW, "a"),
                Event::Failed {
                    caller: ":1.5".into(),
                    serial: 1,
                },
                reply(1, Some(1)),
                post(2, NEW, "b"),
                reply(2, Some(0)),
                post(3, NEW, "c"),
                reply(3, None),
            ],
        );
        assert!(list(&store).is_empty());
    }

    #[test]
    fn replacing_keeps_the_id_and_position() {
        let mut store = Store::default();
        apply(
            &mut store,
            [
                post(1, NEW, "a"),
                reply(1, Some(1)),
                post(2, NEW, "b"),
                reply(2, Some(2)),
                closed(1, REASON_EXPIRED),
                post(3, Origin::Fdo { replaces: 1 }, "a2"),
                reply(3, Some(1)),
            ],
        );
        assert_eq!(list(&store), [(1, 2, "a2"), (2, 0, "b")]);
        assert!(!store.get(1).unwrap().expired);
        // 一覧にない ID の置き換えは、新しい通知になる。
        apply(
            &mut store,
            [post(4, Origin::Fdo { replaces: 9 }, "c"), reply(4, Some(9))],
        );
        assert_eq!(list(&store).len(), 3);
    }

    #[test]
    fn an_id_reused_without_replacing_is_a_new_notification() {
        let mut store = Store::default();
        apply(
            &mut store,
            [
                post(1, NEW, "old"),
                reply(1, Some(1)),
                post(2, NEW, "new"),
                reply(2, Some(1)),
            ],
        );
        assert_eq!(list(&store), [(2, 0, "new")]);
    }

    #[test]
    fn expired_notifications_stay_and_closed_ones_leave() {
        let mut store = Store::default();
        for id in 1..=3 {
            apply(&mut store, [post(id, NEW, "n"), reply(id, Some(id))]);
        }
        apply(&mut store, [closed(1, 1), closed(1, 1), closed(2, 2)]);
        assert_eq!(list(&store), [(1, 1, "n"), (3, 0, "n")]);
        assert!(store.get(1).unwrap().expired);
        // 期限切れの後で利用者が消した通知は一覧から除く。別のサーバーの信号は無視する。
        apply(
            &mut store,
            [
                closed(1, 2),
                Event::Closed {
                    server: ":1.9".into(),
                    id: 3,
                    reason: 3,
                },
            ],
        );
        assert_eq!(list(&store), [(3, 0, "n")]);
    }

    #[test]
    fn expired_transient_notifications_leave() {
        let mut store = Store::default();
        let mut event = post(1, NEW, "volume");
        if let Event::Post { post, .. } = &mut event {
            post.content.transient = true;
        }
        apply(&mut store, [event, reply(1, Some(1)), closed(1, 1)]);
        assert!(list(&store).is_empty());
    }

    #[test]
    fn application_notifications_are_replaced_and_withdrawn_by_their_own_id() {
        let gtk = |id: &str| Origin::Gtk {
            app: "org.example.Chat".into(),
            id: id.into(),
        };
        let mut store = Store::default();
        apply(
            &mut store,
            [
                post(1, gtk("m"), "a"),
                reply(1, None),
                post(2, gtk("n"), "b"),
                reply(2, None),
                post(3, gtk("m"), "a2"),
                reply(3, None),
            ],
        );
        assert_eq!(list(&store), [(1, 1, "a2"), (2, 0, "b")]);
        apply(
            &mut store,
            [Event::Withdraw {
                app: "org.example.Chat".into(),
                id: "m".into(),
            }],
        );
        assert_eq!(list(&store), [(2, 0, "b")]);
    }

    /// GLib は GTK の通知を、応答を要求せずに送信する。
    #[test]
    fn calls_expecting_no_reply_are_listed_at_once() {
        let unanswered = |origin| {
            let mut event = post(1, origin, "n");
            if let Event::Post { serial, .. } = &mut event {
                *serial = None;
            }
            event
        };
        let mut store = Store::default();
        let gtk = Origin::Gtk {
            app: "org.example.Chat".into(),
            id: "m".into(),
        };
        apply(&mut store, [unanswered(gtk)]);
        assert_eq!(list(&store), [(1, 0, "n")]);
        // fdo の通知は、サーバーの ID がなければ閉じたことを追跡できないため加えない。
        apply(&mut store, [unanswered(NEW)]);
        assert_eq!(list(&store).len(), 1);
        assert!(store.pending.is_empty());
    }

    #[test]
    fn the_list_and_the_pending_calls_are_bounded() {
        let mut store = Store::default();
        for n in 1..=MAX_RECORDS as u32 + 5 {
            apply(&mut store, [post(n, NEW, "n"), reply(n, Some(n))]);
        }
        assert_eq!(store.records().count(), MAX_RECORDS);
        assert_eq!(store.records().next().unwrap().id, 6);
        for n in 1000..1000 + MAX_PENDING as u32 + 1 {
            apply(&mut store, [post(n, NEW, "p")]);
        }
        assert_eq!(store.pending.len(), MAX_PENDING);
    }

    #[test]
    fn removing_returns_the_record() {
        let mut store = Store::default();
        apply(&mut store, [post(1, NEW, "a"), reply(1, Some(4))]);
        let record = store.remove(1).unwrap();
        assert_eq!(
            record.key,
            Key::Fdo {
                server: ":1.1".into(),
                id: 4
            }
        );
        assert!(store.remove(1).is_none());
    }
}
