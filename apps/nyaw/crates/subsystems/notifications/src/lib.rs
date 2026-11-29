//! OS の通知（トースト）を読み取り、押下されたら OS と同じ経路でアプリへ配信する。一覧の取得方法と、押したときに何をするか
//! （[`Plan`]）の決定・実行は OS ごとのバックエンド（[`Backend`]）が担い、このファイルは OS に依存しない。
//! Windows は `UserNotificationListener`（通知センターの一覧）と、通知の元の XML（ボタンと押したときの引数）を使う。
//! Linux は D-Bus の監視で通知を取得し、押下の配信と削除は通知サーバーが対応する範囲で行う。
//! 問い合わせ・アイコンの読み込み・押したときの呼び出しはワーカーが行い、メインスレッドは最新の一覧を受け取るだけ
//! （[`Notifications::now`]）。押下（[`Notifications::activate`]）もワーカーへ送信するのみで待機しない。

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, SystemTime},
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// OS に問い合わせ直す間隔。
// ponytail: 監視（NotificationChanged）はパッケージの ID が無いアプリでは利用できないため再読み取りする。遅延は最長この間隔。
const POLL: Duration = Duration::from_secs(1);
/// アプリのアイコンの一辺（px）。
const ICON_PX: u32 = 64;

/// アイコンの画像（RGBA、ストレートアルファ。ミラーリングのアプリのアイコンと同じ型）。
pub use desktop::Icon as Image;

/// 通知を出したアプリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// OS が付けた ID（Windows は AppUserModelId、Linux は `.desktop` の ID。申告がなければアプリ名）。
    pub id: String,
    /// 表示名。
    pub name: String,
    pub icon: Option<Image>,
}

/// 通知のボタン。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub label: String,
    /// 押下すると開く URL（画面がユーザーに確認してから開く）。`None` であれば [`Notifications::activate`] でアプリへ配信する。
    pub url: Option<String>,
}

/// 起動してから届いた通知（OS の通知センターに残っている間だけ。Linux はバックエンドが一覧を保持する間）。
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// 通知の ID（起動している間は一意。Windows は OS の ID、Linux はバックエンドが割り当てる）。
    pub id: u32,
    pub app: App,
    pub title: String,
    /// 本文（2 行目から。行は `\n` でつなぐ）。
    pub body: String,
    pub arrived: SystemTime,
    /// 本文を押すと開く URL。`None` なら [`Notifications::activate`] でアプリへ届ける（開く）。
    pub url: Option<String>,
    /// 押下可能なボタン（配信不可のものは含めない）。
    pub actions: Vec<Action>,
}

/// OS に送信する通知（デバッグのテスト用。[`Notifications::send`]）。押下で開くものは、すべてウェブの URL
/// （確認してから開く。アプリは起動しない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub title: String,
    pub body: String,
    /// 本文を押すと開く URL。
    pub url: String,
    /// ボタン（文字と、押すと開く URL）。
    pub buttons: Vec<(String, String)>,
}

/// ワーカーへのリクエスト。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// 通知の本文（`None`）かボタンを押した（[`Notifications::activate`]）。
    Activate(u32, Option<usize>),
    /// OS に通知を出す（[`Notifications::send`]）。
    Send(Outgoing),
    /// 通知センターから消す（[`Notifications::remove`]）。
    Remove(u32),
}

/// 押下時に実行する処理（ワーカー内部でのみ保持する）。どの処理にするかはバックエンドが決める（[`Backend::plans`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
enum Plan {
    /// URL を開く（画面がユーザーに確認してから開く）。
    Url(String),
    /// アプリの通知の受け口に値を渡す（OS が通知を押したときと同じ）。値の意味はバックエンドが決める
    /// （Windows はトーストの引数、Linux はアクションの識別子）。
    Invoke(String),
    /// アプリを起動する。
    Launch,
}

/// OS の 1 件分の問い合わせ結果。
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
struct Raw {
    id: u32,
    app_id: String,
    app_name: String,
    /// 通知の文字（1 つ目が見出し）。
    texts: Vec<String>,
    arrived: SystemTime,
    /// 同じ ID の通知の内容や、押下時の処理が変わるたびに増える値。変わらなければ 0。
    revision: u32,
}

/// OS ごとの問い合わせ先。ワーカーのスレッドのみが保持する。
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
trait Backend {
    /// 通知センターにある通知。読み取り不可であれば `None`（前の一覧のまま）。
    fn read(&mut self) -> Option<Vec<Raw>>;
    /// 最初の [`Self::read`] が、起動前からある通知を含みうるか。含みうる場合、最初の読み取りにある通知は知らせない。
    fn lists_earlier(&self) -> bool {
        true
    }
    /// 通知 `raw` の本文を押したときと、各ボタン（表示名付き）を押したときに実行する処理。
    /// 押下時の情報を読めなければ、本文でアプリを起動するだけにする。
    fn plans(&mut self, raw: &Raw) -> (Plan, Vec<(String, Plan)>);
    /// 通知 `raw` を出したアプリのアイコン（一辺 [`ICON_PX`] 以内）。
    fn icon(&mut self, raw: &Raw) -> Option<Image>;
    /// 通知 `id`（アプリ `app`）の押下を、`plan` に従ってアプリへ配信する。[`Plan::Url`] は渡されない。配信成功時は `true`。
    fn activate(&mut self, id: u32, app: &str, plan: &Plan) -> bool;
    /// 通知センターから削除する。
    fn remove(&mut self, id: u32);
    /// OS に通知を送信する。
    fn send(&mut self, toast: &Outgoing);
}

/// 通知と、押したときにすること。
struct Entry {
    revision: u32,
    note: Arc<Notification>,
    launch: Plan,
    actions: Vec<Plan>,
}

/// ワーカーが持つ一覧。
#[derive(Default)]
struct State {
    /// 前回読み取った通知の ID。起動時に存在したもの（[`Backend::lists_earlier`]）は通知せず、新規到着分のみ追加する。
    /// `None` はまだ一度も読み取っていない。
    seen: Option<HashSet<u32>>,
    live: Vec<Entry>,
    /// アプリごとのアイコン（読めなかったものも覚える）。
    icons: HashMap<String, Option<Image>>,
}

impl State {
    /// 読み取った一覧を反映する（消失したものを除去し、内容が変わったものを置き換え、新規到着分を追加する）。
    /// 変更があれば `true`。
    fn update(&mut self, raws: Vec<Raw>, backend: &mut dyn Backend) -> bool {
        let ids: HashSet<u32> = raws.iter().map(|r| r.id).collect();
        let before = self.live.len();
        self.live.retain(|e| ids.contains(&e.note.id));
        let mut changed = self.live.len() != before;
        for i in 0..self.live.len() {
            let (id, revision) = (self.live[i].note.id, self.live[i].revision);
            if let Some(raw) = raws.iter().find(|r| r.id == id && r.revision != revision) {
                // 置き換えた通知は、一覧の同じ位置に残す。
                self.live[i] = self.entry(raw.clone(), backend);
                changed = true;
            }
        }
        let fresh: Vec<Raw> = match &self.seen {
            Some(seen) => raws.into_iter().filter(|r| !seen.contains(&r.id)).collect(),
            None if backend.lists_earlier() => Vec::new(),
            None => raws,
        };
        self.seen = Some(ids);
        for raw in fresh {
            // 内容は記録しない（個人のやり取りが含まれるため）。
            logger::debug!("notification arrived", id = raw.id, app = raw.app_id);
            let entry = self.entry(raw, backend);
            self.live.push(entry);
            changed = true;
        }
        changed
    }

    fn entry(&mut self, raw: Raw, backend: &mut dyn Backend) -> Entry {
        let (launch, actions) = backend.plans(&raw);
        let icon = self
            .icons
            .entry(raw.app_id.clone())
            .or_insert_with(|| backend.icon(&raw))
            .clone();
        let mut texts = raw.texts.into_iter().filter(|t| !t.trim().is_empty());
        let title = texts.next().unwrap_or_default();
        let body = texts.collect::<Vec<_>>().join("\n");
        let url = |p: &Plan| match p {
            Plan::Url(u) => Some(u.clone()),
            _ => None,
        };
        let note = Notification {
            id: raw.id,
            app: App {
                id: raw.app_id,
                name: raw.app_name,
                icon,
            },
            title,
            body,
            arrived: raw.arrived,
            url: url(&launch),
            actions: actions
                .iter()
                .map(|(label, plan)| Action {
                    label: label.clone(),
                    url: url(plan),
                })
                .collect(),
        };
        Entry {
            revision: raw.revision,
            note: Arc::new(note),
            launch,
            actions: actions.into_iter().map(|(_, p)| p).collect(),
        }
    }

    /// 通知 `id` の本文（`action` が `None`）かボタンを押す。アプリへ届けたら通知センターから消し、一覧からも落とす（`true`）。
    fn activate(&mut self, id: u32, action: Option<usize>, backend: &mut dyn Backend) -> bool {
        let Some(i) = self.live.iter().position(|e| e.note.id == id) else {
            return false;
        };
        let e = &self.live[i];
        let plan = match action {
            None => Some(&e.launch),
            Some(a) => e.actions.get(a),
        };
        let done = match plan {
            // URL は画面が確かめてから開く（ここには来ない）。
            Some(Plan::Url(_)) | None => false,
            Some(plan) => backend.activate(id, &e.note.app.id, plan),
        };
        if done {
            backend.remove(id);
            self.live.remove(i);
        }
        done
    }

    /// 通知 `id` を通知センターから消し、一覧からも落とす（押さずに片付けた）。無ければ `false`。
    fn remove(&mut self, id: u32, backend: &mut dyn Backend) -> bool {
        let Some(i) = self.live.iter().position(|e| e.note.id == id) else {
            return false;
        };
        backend.remove(id);
        self.live.remove(i);
        true
    }

    fn list(&self) -> Arc<[Arc<Notification>]> {
        self.live.iter().map(|e| e.note.clone()).collect()
    }
}

/// 画像のファイルの中身を読み、一辺 [`ICON_PX`] に収める（バックエンドがアイコンを返すときに使う）。
#[cfg_attr(not(windows), allow(dead_code))]
fn decode(bytes: &[u8]) -> Option<Image> {
    let image = image::load_from_memory(bytes).ok()?;
    let image = if image.width() > ICON_PX || image.height() > ICON_PX {
        image.thumbnail(ICON_PX, ICON_PX)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    Some(Image {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw().into(),
    })
}

/// 通知を見張るワーカー。落とすと止まる。
pub struct Notifications {
    latest: Arc<Mutex<Arc<[Arc<Notification>]>>>,
    requests: Sender<Request>,
    stop: Arc<AtomicBool>,
}

impl Notifications {
    /// ワーカーを起こす。OS が対応していない・通知へのアクセスが許されていなければ、何も届かないまま。
    pub fn start() -> Self {
        Self::spawn(backend)
    }

    /// `backend` が作る問い合わせ先を見張るワーカーを起こす。
    fn spawn(backend: impl FnOnce() -> Option<Box<dyn Backend>> + Send + 'static) -> Self {
        let latest: Arc<Mutex<Arc<[Arc<Notification>]>>> = Arc::new(Mutex::new(Arc::new([])));
        let stop = Arc::new(AtomicBool::new(false));
        let (requests, rx) = mpsc::channel::<Request>();
        let (out, stopping) = (latest.clone(), stop.clone());
        let spawned = thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                let Some(mut backend) = backend() else {
                    logger::info!("notifications are unavailable on this system");
                    return;
                };
                let mut state = State::default();
                let mut pending = Vec::new();
                while !stopping.load(Ordering::Acquire) {
                    let mut changed = false;
                    pending.extend(rx.try_iter());
                    for request in pending.drain(..) {
                        match request {
                            Request::Activate(id, action) => {
                                changed |= state.activate(id, action, backend.as_mut());
                            }
                            Request::Send(toast) => backend.send(&toast),
                            Request::Remove(id) => changed |= state.remove(id, backend.as_mut()),
                        }
                    }
                    if let Some(raws) = backend.read() {
                        changed |= state.update(raws, backend.as_mut());
                    }
                    if changed {
                        *out.lock().unwrap() = state.list();
                    }
                    match rx.recv_timeout(POLL) {
                        Ok(a) => pending.push(a),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        if let Err(e) = spawned {
            logger::warn!("cannot start the notification worker", error = e);
        }
        Self {
            latest,
            requests,
            stop,
        }
    }

    /// OS を見ずに、決まった一覧 `list` を届いたものとして返す（E2E・見本用）。頼みごと（押した・出した）は受け口に届く。
    pub fn fixed(list: Vec<Notification>) -> (Self, mpsc::Receiver<Request>) {
        let (requests, received) = mpsc::channel();
        let list: Arc<[Arc<Notification>]> = list.into_iter().map(Arc::new).collect();
        let notifications = Self {
            latest: Arc::new(Mutex::new(list)),
            requests,
            stop: Arc::new(AtomicBool::new(false)),
        };
        (notifications, received)
    }

    /// 起動してから届いた通知（通知センターに残っているもの。届いた順）。
    pub fn now(&self) -> Arc<[Arc<Notification>]> {
        // 入れ替えるのは参照だけなので、待っても一瞬。読めないフレームに空を返すと、消えて届き直したように見える。
        self.latest.lock().unwrap().clone()
    }

    /// 通知 `id` の本文（`action` が `None`）か `action` 番目のボタンを押したことをアプリへ届ける（待たない）。
    /// 届けた通知は OS の通知センターからも消える。URL を開くもの（[`Notification::url`]）は画面が開く。
    pub fn activate(&self, id: u32, action: Option<usize>) {
        let _ = self.requests.send(Request::Activate(id, action));
    }

    /// OS に通知を出す（デバッグのテスト用。待たない）。Windows は PowerShell の名前で出す（nyaw は通知を出すための
    /// アプリの ID を登録していない）。Linux は nyaw の名前で出す。届いた通知は、ほかのアプリのものと同じく一覧に入る。
    pub fn send(&self, toast: Outgoing) {
        let _ = self.requests.send(Request::Send(toast));
    }

    /// 通知 `id` を押さずに片付ける: OS の通知センターから消す（待たない。消えた通知は一覧から落ちる）。
    pub fn remove(&self, id: u32) {
        let _ = self.requests.send(Request::Remove(id));
    }
}

impl Drop for Notifications {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn backend() -> Option<Box<dyn Backend>> {
    #[cfg(windows)]
    return windows::Listener::new().map(|b| Box::new(b) as Box<dyn Backend>);
    #[cfg(target_os = "linux")]
    return linux::Linux::new().map(|b| Box::new(b) as Box<dyn Backend>);
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 押下時の処理の組（本文、表示名付きのボタン）。
    type Plans = (Plan, Vec<(String, Plan)>);

    /// 決まった一覧を返す問い合わせ先。届けた・消した・アイコンを読んだ回数を覚える。
    #[derive(Default)]
    struct Fake {
        raws: Vec<Raw>,
        plans: HashMap<u32, Plans>,
        activated: Vec<(u32, String, Plan)>,
        removed: Vec<u32>,
        icon_reads: usize,
        /// 起動後に届いた通知だけを一覧にする（[`Backend::lists_earlier`] が `false`）。
        only_new: bool,
    }

    impl Backend for Fake {
        fn read(&mut self) -> Option<Vec<Raw>> {
            Some(self.raws.clone())
        }
        fn lists_earlier(&self) -> bool {
            !self.only_new
        }
        fn plans(&mut self, raw: &Raw) -> Plans {
            let unknown = (Plan::Launch, Vec::new());
            self.plans.get(&raw.id).cloned().unwrap_or(unknown)
        }
        fn icon(&mut self, _: &Raw) -> Option<Image> {
            self.icon_reads += 1;
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(128, 128, image::Rgba([1, 2, 3, 255]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            decode(&png)
        }
        fn activate(&mut self, id: u32, app: &str, plan: &Plan) -> bool {
            self.activated.push((id, app.into(), plan.clone()));
            true
        }
        fn remove(&mut self, id: u32) {
            self.removed.push(id);
        }
        fn send(&mut self, _: &Outgoing) {}
    }

    fn raw(id: u32) -> Raw {
        Raw {
            id,
            app_id: "Chat".into(),
            app_name: "Chat".into(),
            texts: vec!["Hi".into(), "line 1".into(), " ".into(), "line 2".into()],
            arrived: SystemTime::UNIX_EPOCH,
            revision: 0,
        }
    }

    fn step(state: &mut State, fake: &mut Fake) -> bool {
        let raws = fake.read().unwrap();
        state.update(raws, fake)
    }

    /// 起動時に通知センターにあったものは知らせず、後から来たものだけを足し、通知センターから消えたら落とす。
    #[test]
    fn only_notifications_arriving_after_start_are_reported() {
        let mut fake = Fake {
            raws: vec![raw(1)],
            ..Default::default()
        };
        let mut state = State::default();
        assert!(!step(&mut state, &mut fake), "起動時にあったもの");
        assert!(state.list().is_empty());
        fake.raws.push(raw(2));
        assert!(step(&mut state, &mut fake));
        let list = state.list();
        assert_eq!(list.iter().map(|n| n.id).collect::<Vec<_>>(), [2]);
        assert_eq!(
            (list[0].title.as_str(), list[0].body.as_str()),
            ("Hi", "line 1\nline 2")
        );
        assert!(!step(&mut state, &mut fake), "変わらなければ知らせない");
        fake.raws.retain(|r| r.id != 2);
        assert!(step(&mut state, &mut fake));
        assert!(state.list().is_empty());
    }

    /// 起動前の通知を一覧にしないバックエンドでは、最初の読み取りにある通知も新着とする。
    #[test]
    fn the_first_read_is_reported_when_it_cannot_hold_earlier_notifications() {
        let mut fake = Fake {
            raws: vec![raw(1)],
            only_new: true,
            ..Default::default()
        };
        let mut state = State::default();
        assert!(step(&mut state, &mut fake));
        assert_eq!(state.list().len(), 1);
        assert!(!step(&mut state, &mut fake), "同じ通知は一度だけ");
    }

    /// 版が変わった通知は、同じ位置で内容と押下時の処理を置き換える。版が同じなら変更とみなさない。
    #[test]
    fn a_new_revision_replaces_the_notification_in_place() {
        let mut fake = Fake::default();
        let mut state = State::default();
        step(&mut state, &mut fake);
        fake.raws = vec![raw(1), raw(2)];
        step(&mut state, &mut fake);
        fake.raws[0].texts = vec!["Updated".into()];
        assert!(!step(&mut state, &mut fake), "版が同じ");
        fake.raws[0].revision = 1;
        fake.plans.insert(1, (Plan::Invoke("again".into()), vec![]));
        assert!(step(&mut state, &mut fake));
        let list = state.list();
        assert_eq!(
            list.iter()
                .map(|n| (n.id, n.title.as_str()))
                .collect::<Vec<_>>(),
            [(1, "Updated"), (2, "Hi")]
        );
        assert!(state.activate(1, None, &mut fake));
        assert_eq!(fake.activated[0].2, Plan::Invoke("again".into()));
    }

    /// アイコンはアプリごとに一度だけ読み、一辺 64px に収める。
    #[test]
    fn icons_are_read_once_per_app() {
        let mut fake = Fake::default();
        let mut state = State::default();
        step(&mut state, &mut fake);
        fake.raws = vec![raw(1), raw(2)];
        step(&mut state, &mut fake);
        assert_eq!(fake.icon_reads, 1);
        let icon = state.list()[1].app.icon.clone().unwrap();
        assert_eq!((icon.width, icon.height), (ICON_PX, ICON_PX));
    }

    /// 押すとアプリへ届け、通知センターから消して一覧からも落とす。URL のボタンはワーカーでは何もしない。
    #[test]
    fn activating_delivers_and_removes() {
        let plans = (
            Plan::Invoke("open-chat".into()),
            vec![
                ("Mute".to_owned(), Plan::Invoke("mute".into())),
                (
                    "Open site".to_owned(),
                    Plan::Url("https://example.com/a".into()),
                ),
            ],
        );
        let mut fake = Fake {
            plans: HashMap::from([(2, plans)]),
            ..Default::default()
        };
        let mut state = State::default();
        step(&mut state, &mut fake);
        fake.raws = vec![raw(2), raw(3)];
        step(&mut state, &mut fake);
        let note = state.list()[0].clone();
        assert_eq!(
            note.actions[1].url.as_deref(),
            Some("https://example.com/a")
        );
        assert!(!state.activate(2, Some(1), &mut fake), "URL は画面が開く");
        assert!(!state.activate(2, Some(9), &mut fake));
        assert!(state.activate(2, Some(0), &mut fake));
        assert_eq!(
            fake.activated,
            [(2, "Chat".to_owned(), Plan::Invoke("mute".into()))]
        );
        assert_eq!(fake.removed, [2]);
        // 押下時の情報が読めなかった通知は、本文でアプリを開く。
        assert!(state.activate(3, None, &mut fake));
        assert_eq!(fake.activated[1], (3, "Chat".to_owned(), Plan::Launch));
        assert!(state.list().is_empty());
    }

    /// 片付けると、アプリへは届けずに通知センターから消し、一覧からも落とす。
    #[test]
    fn removing_clears_without_delivering() {
        let mut fake = Fake::default();
        let mut state = State::default();
        step(&mut state, &mut fake);
        fake.raws = vec![raw(4), raw(5)];
        step(&mut state, &mut fake);
        assert!(state.remove(4, &mut fake));
        assert!(!state.remove(4, &mut fake), "もう無い");
        assert_eq!(fake.removed, [4]);
        assert!(fake.activated.is_empty());
        assert_eq!(state.list().iter().map(|n| n.id).collect::<Vec<_>>(), [5]);
    }
}
