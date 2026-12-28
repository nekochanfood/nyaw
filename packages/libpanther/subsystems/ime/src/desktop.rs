//! ほかのアプリの入力欄への出力。このアプリで変換した文字列を、変換中は下線付きで、確定したら文字として、OS の入力欄に出す。
//!
//! 変換はしない。OS 側に置く部品（Linux ではユーザーの fcitx5 に読み込ませるアドオン `fcitx/desktop.cpp`、Windows ではテキスト
//! サービス `tsf/desktop.cpp`）へ、変換中の文字列と確定した文字列を送るだけである。候補は送らない（このアプリのキーボードに出す）。
//!
//! やり取りはワーカースレッドが行う。呼び出し側は [`Command`] を送り、[`Event`] を後で受け取る。

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc::{self, Receiver, Sender},
};

use super::{Result, Segment};

#[cfg(target_os = "linux")]
#[path = "desktop/linux.rs"]
mod platform;

#[cfg(windows)]
#[path = "desktop/windows.rs"]
mod platform;

/// OS 側の部品が無い環境。
#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::*;

    pub(super) fn supported() -> bool {
        false
    }

    pub(super) fn open(_: Sender<Event>) -> Result<Box<dyn Host>> {
        Err("not supported on this system".into())
    }
}

/// 部品を PC に登録しないと使えない環境（Windows）の登録。ほかの環境では、つなぐときに部品を置くので登録は要らない。
#[cfg(not(windows))]
mod registration {
    use super::*;

    pub(super) fn registered() -> Option<bool> {
        None
    }

    pub(super) fn request(_: bool) -> Result<()> {
        Err("there is nothing to register on this system".into())
    }

    pub(super) fn run(_: bool) -> Result<()> {
        request(false)
    }
}
#[cfg(windows)]
use platform::registration;

/// 管理者として再起動した実行ファイルに、部品の登録（`on`）か解除（`off`）を要求する引数。
const REGISTER: &str = "--register-ime";

/// 起動の引数（実行ファイルの名前を除く）が部品の登録か解除を要求するものなら、それを行い、成功したかを返す。アプリは、ほかの処理より
/// 先に呼び、値が返ればそのまま終わる。
pub fn run_registration(args: &[String]) -> Option<bool> {
    let [flag, on] = args else { return None };
    if flag != REGISTER {
        return None;
    }
    let result = match on.as_str() {
        "on" => registration::run(true),
        "off" => registration::run(false),
        _ => Err("expected on or off".into()),
    };
    if let Err(e) = &result {
        logger::error!(
            "cannot change the registration of the text service",
            error = e
        );
    }
    Some(result.is_ok())
}

/// OS 側の部品との接続。ドロップすると、出していた変換中の文字列を消して切る。
pub trait Host {
    /// 部品を使えるようにし、つながったかと今の入力欄を [`Event`] で通知する。
    fn announce(&self);
    fn preedit(&self, segments: &[Segment], cursor: Option<usize>) -> Result<()>;
    /// `text` を入力欄 `field`（[`Field::id`]）に入れる。今の入力欄が `field` でなければ入れない。
    fn commit(&self, text: &str, field: u64) -> Result<()>;
    /// 選んでいるキーボードを表す短い字を、OS の表示に出す。出す所の無い環境では何もしない。
    fn label(&self, _: &str) -> Result<()> {
        Ok(())
    }
    /// 入力欄を探す範囲を変える。範囲を分けない環境では何もしない。
    fn aim(&self, _: &Aim) -> Result<()> {
        Ok(())
    }
}

/// 入力欄を探す範囲。アプリが自分のコンポジター（内蔵コンポジター）で動かすウィンドウと、それ以外のウィンドウは、それぞれが
/// 同時に入力欄を持てる。キーの宛先の側の入力欄にだけ出す。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aim {
    /// キーの宛先が、内蔵コンポジターのウィンドウか。
    pub embedded: bool,
    /// 内蔵コンポジターの X11 のアプリが使う X ディスプレイ（`:10` など）。
    pub x11: Option<String>,
}

/// ワーカーへの要求。送った順に処理する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// この環境で使えるかを調べる（[`Event::Supported`] と [`Event::Registered`]）。ユーザーの環境には何も置かない。
    Check,
    /// 部品を PC に登録するか、登録を解く（Windows）。管理者の許可を求める画面が出る。終わると [`Command::Check`] と同じ
    /// 結果を返す。
    Register(bool),
    /// OS 側の部品をユーザーの環境に置き、つなぐ（[`Event::Connected`]）。つながるまで、入力欄へ出すものは捨てる。
    Connect,
    /// 出していた変換中の文字列を消して切る。
    Disconnect,
    /// 変換中の文字列を、前に出したものと差し替える。空なら消す。`cursor` は文字列の中の位置（バイト単位）。
    Preedit {
        segments: Vec<Segment>,
        cursor: Option<usize>,
    },
    /// 変換中の文字列を消し、確定した文字列を入力欄 `field`（[`Field::id`]）に入れる。処理するときにフォーカスが別の入力欄へ
    /// 移っていたら入れない（要求した後に移った先へ、ユーザーが見ていない字を入れない）。
    Commit { text: String, field: u64 },
    /// 選んでいるキーボードを表す短い字（`あ`、`한`、`EN` など）を、OS の表示（Windows のタスクバー）に出す。
    Label(String),
    /// 入力欄を探す範囲を変える。つないでいない間に変えた範囲は、つないだときに使う。
    Aim(Aim),
}

/// 文字を入れる先の入力欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// 入力欄ごとに違う番号。
    pub id: u64,
    /// パスワードなどの伏せる欄。変換中の文字列は出せない。
    pub secret: bool,
    /// 打った字を覚えないよう求めている欄（ブラウザーのプライベートブラウズなど）。
    pub private: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// [`Command::Check`] の結果。[`Command::Connect`] でつなげるか。
    Supported(bool),
    /// 部品を PC に登録しているか。登録が要らない環境と、登録する部品が無い環境では `None`。
    Registered(Option<bool>),
    /// OS 側の部品とつながったか、つなげないか、切れた。
    Connected(bool),
    /// 文字を入れる先が変わった。入力欄を選んでいなければ `None`。入力欄を離れると、出していた変換中の文字列は消える
    /// （変換は続けられる。次の入力欄に出し直す）。
    Field(Option<Field>),
    /// 出していた変換中の文字列が、[`Command`] によらず消えた（物理キーボードで打った、入力欄がリセットされた）。
    Cancelled,
}

/// ワーカーとのやり取り。ドロップすると、出していた変換中の文字列を消して切る。
pub struct Desktop {
    commands: Sender<Command>,
    events: Receiver<Event>,
    /// 処理を終えていない要求の数。
    left: Arc<AtomicUsize>,
    worker: bool,
    /// ワーカーに渡せなかった要求の結果を返す先（ワーカーを動かすときだけ）。
    reply: Option<Sender<Event>>,
}

impl Desktop {
    pub fn start() -> Self {
        // 部品を含めないビルドでは、前のビルドが置いた部品が残っていても（fcitx5 が読み込んだままのアドオンなど）つながない。
        // 登録を解くことはできる（[`run_registration`]）。
        const INCLUDED: bool = cfg!(feature = "desktop");
        Self::with_host(
            || INCLUDED && platform::supported(),
            |events| match INCLUDED {
                true => platform::open(events),
                false => Err("left out of this build".into()),
            },
        )
    }

    /// 使えるかを `supported` で調べ、`open` でつなぐ（テストで、OS 側の部品を差し替える）。
    pub fn with_host(
        supported: impl Fn() -> bool + Send + Clone + 'static,
        open: impl Fn(Sender<Event>) -> Result<Box<dyn Host>> + Send + 'static,
    ) -> Self {
        let (mut this, commands, events) = Self::fixed();
        let left = this.left.clone();
        this.reply = Some(events.clone());
        this.worker = std::thread::Builder::new()
            .name("ime-desktop".into())
            .spawn(move || work(commands, &events, &left, supported, open))
            .is_ok();
        this
    }

    /// ワーカーを動かさずに作る（テスト用）。送ったものを受け取る側と、結果を返す側を返す。
    pub fn fixed() -> (Self, Receiver<Command>, Sender<Event>) {
        let (commands, received) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let this = Self {
            commands,
            events,
            left: Arc::default(),
            worker: false,
            reply: None,
        };
        (this, received, sender)
    }

    /// 要求を送る（待たない）。ワーカーが動いていなければ、結果を待つ要求には、使えない・つながらないと返す。
    pub fn send(&self, command: Command) {
        if self.worker {
            self.left.fetch_add(1, Ordering::AcqRel);
        }
        if let Err(mpsc::SendError(command)) = self.commands.send(command) {
            self.left.store(0, Ordering::Release);
            let failed = match command {
                // 登録を変えられなかったときも、今の登録と、使えないことを返す（設定の表示を戻す）。
                Command::Check | Command::Register(_) => vec![
                    Event::Registered(registration::registered()),
                    Event::Supported(false),
                ],
                Command::Connect => vec![Event::Connected(false)],
                _ => Vec::new(),
            };
            if let Some(reply) = &self.reply {
                for event in failed {
                    let _ = reply.send(event);
                }
            }
        }
    }

    /// 送った要求を、まだ処理し終えていない。キーを続けて送るときは、確定した文字列より先に届かないよう、終わるまで待つ。
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::Acquire) > 0
    }

    /// 届いた結果（届いた順）。受け取ると空になる。
    pub fn take_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// 今の登録と使えるかを通知する。調べてから通知するまでを一度に一つずつ行い（登録を変えたスレッドと、`Command::Check` が同時に
/// 調べることがある）、後で調べた結果を先に調べた結果で上書きしない。
fn check(events: &Sender<Event>, supported: impl Fn() -> bool) {
    static CHECKING: Mutex<()> = Mutex::new(());
    let _checking = CHECKING.lock().unwrap_or_else(|e| e.into_inner());
    let registered = registration::registered();
    let supported = supported();
    let _ = events.send(Event::Registered(registered));
    let _ = events.send(Event::Supported(supported));
}

fn work(
    commands: Receiver<Command>,
    events: &Sender<Event>,
    left: &AtomicUsize,
    supported: impl Fn() -> bool + Send + Clone + 'static,
    open: impl Fn(Sender<Event>) -> Result<Box<dyn Host>>,
) {
    let mut link: Option<Box<dyn Host>> = None;
    let mut aim = Aim::default();
    // 登録を解いている（管理者の確認を待っている）。その間はつながない（解こうとしているサービスを選び直さない）。解けなかった
    // ときも自動ではつなぎ直さず、ユーザーが配列を選び直すのを待つ。
    let unregistering = Arc::new(AtomicUsize::new(0));
    for command in commands {
        let result = match (command, &link) {
            (Command::Connect, _) if unregistering.load(Ordering::Acquire) > 0 => {
                let _ = events.send(Event::Connected(false));
                Err("the text service is being unregistered".into())
            }
            (Command::Check, _) => {
                check(events, &supported);
                Ok(())
            }
            (Command::Register(on), _) => {
                // 解くときは、使っている部品を先に放す。
                if !on && link.take().is_some() {
                    let _ = events.send(Event::Connected(false));
                }
                if !on {
                    unregistering.fetch_add(1, Ordering::AcqRel);
                }
                // ユーザーが答えるまで戻らないので、ほかの要求を待たせない。
                let (sender, asking, waiting) =
                    (events.clone(), supported.clone(), unregistering.clone());
                let spawned = std::thread::Builder::new()
                    .name("ime-register".into())
                    .spawn(move || {
                        // 登録と解除は一度に一つずつ行う（設定のスイッチは、処理している間も押せる）。
                        static CHANGING: Mutex<()> = Mutex::new(());
                        let changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
                        if let Err(e) = registration::request(on) {
                            logger::warn!("the text service was not registered", error = e);
                        }
                        drop(changing);
                        if !on {
                            waiting.fetch_sub(1, Ordering::AcqRel);
                        }
                        check(&sender, asking);
                    });
                match spawned {
                    Ok(_) => Ok(()),
                    // 頼めなかったときも、今の状態を返す。
                    Err(e) => {
                        if !on {
                            unregistering.fetch_sub(1, Ordering::AcqRel);
                        }
                        check(events, &supported);
                        Err(e.into())
                    }
                }
            }
            (Command::Connect, Some(link)) => {
                link.announce();
                Ok(())
            }
            (Command::Connect, None) => match open(events.clone()) {
                Ok(opened) => {
                    if let Err(e) = opened.aim(&aim) {
                        logger::warn!("cannot choose which input fields to write to", error = e);
                    }
                    opened.announce();
                    link = Some(opened);
                    Ok(())
                }
                Err(e) => {
                    let _ = events.send(Event::Connected(false));
                    Err(e)
                }
            },
            (Command::Disconnect, _) => {
                link = None;
                Ok(())
            }
            (Command::Preedit { segments, cursor }, Some(link)) => link.preedit(&segments, cursor),
            (Command::Commit { text, field }, Some(link)) => link.commit(&text, field),
            (Command::Label(text), Some(link)) => link.label(&text),
            (Command::Preedit { .. } | Command::Commit { .. } | Command::Label(_), None) => Ok(()),
            (Command::Aim(next), _) => {
                aim = next;
                link.as_ref().map_or(Ok(()), |link| link.aim(&aim))
            }
        };
        if let Err(e) = result {
            logger::warn!("cannot write to another app's input field", error = e);
        }
        left.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    /// 確定した文字列は、入れる先の入力欄の番号と一緒に部品へ渡る（部品が今の入力欄と比べる）。
    #[test]
    fn commits_carry_the_field_they_are_meant_for() {
        type Commits = Arc<Mutex<Vec<(String, u64)>>>;
        struct Recorder(Commits);
        impl Host for Recorder {
            fn announce(&self) {}
            fn preedit(&self, _: &[Segment], _: Option<usize>) -> Result<()> {
                Ok(())
            }
            fn commit(&self, text: &str, field: u64) -> Result<()> {
                self.0.lock().unwrap().push((text.into(), field));
                Ok(())
            }
        }
        let commits = Commits::default();
        let seen = commits.clone();
        let desktop = Desktop::with_host(
            || true,
            move |_| Ok(Box::new(Recorder(seen.clone())) as Box<dyn Host>),
        );
        desktop.send(Command::Connect);
        desktop.send(Command::Commit {
            text: "猫".into(),
            field: 7,
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while desktop.busy() {
            assert!(Instant::now() < deadline, "still busy");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(*commits.lock().unwrap(), [("猫".to_string(), 7)]);
    }

    /// 部品を含めないビルドでは、使える環境でも、使えない・つながらないと返す。
    #[cfg(not(feature = "desktop"))]
    #[test]
    fn nothing_connects_without_the_parts() {
        let register = [REGISTER.to_string(), "on".to_string()];
        assert_eq!(run_registration(&register), Some(false));
        let desktop = Desktop::start();
        desktop.send(Command::Check);
        desktop.send(Command::Connect);
        let deadline = Instant::now() + Duration::from_secs(3);
        while desktop.busy() {
            assert!(Instant::now() < deadline, "still busy");
            std::thread::sleep(Duration::from_millis(1));
        }
        let events = desktop.take_events();
        assert!(events.contains(&Event::Registered(None)), "{events:?}");
        assert!(events.contains(&Event::Supported(false)), "{events:?}");
        assert!(events.contains(&Event::Connected(false)), "{events:?}");
    }

    /// ワーカーが止まっていても、結果を待つ要求には、使えない・つながらないと返す。
    #[test]
    fn requests_the_worker_cannot_take_are_answered() {
        let desktop = Desktop::with_host(|| true, |_| Err("unavailable".into()));
        // ワーカーは、要求を受け取れなくなったら終わる。
        let (stopped, _) = mpsc::channel();
        let desktop = Desktop {
            commands: stopped,
            ..desktop
        };
        desktop.send(Command::Check);
        desktop.send(Command::Register(true));
        desktop.send(Command::Connect);
        desktop.send(Command::Disconnect);
        let registered = Event::Registered(registration::registered());
        assert_eq!(
            desktop.events.try_iter().collect::<Vec<_>>(),
            [
                registered,
                Event::Supported(false),
                registered,
                Event::Supported(false),
                Event::Connected(false)
            ]
        );
        assert!(!desktop.busy());
    }

    /// 要求の処理が終わるまで待つ。
    fn wait(desktop: &Desktop) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while desktop.busy() {
            assert!(Instant::now() < deadline, "still busy");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// つなぐ前に選んだ範囲は、つないだときに部品へ渡る。つないだ後の範囲と短い字は、すぐに渡る。つなぐ前の字は捨てる。
    #[test]
    fn the_aim_chosen_before_connecting_is_used() {
        type Calls = Arc<Mutex<Vec<String>>>;
        struct Recorder(Calls);
        impl Host for Recorder {
            fn announce(&self) {
                self.0.lock().unwrap().push("announce".into());
            }
            fn preedit(&self, _: &[Segment], _: Option<usize>) -> Result<()> {
                Ok(())
            }
            fn commit(&self, _: &str, _: u64) -> Result<()> {
                Ok(())
            }
            fn label(&self, text: &str) -> Result<()> {
                self.0.lock().unwrap().push(format!("label {text}"));
                Ok(())
            }
            fn aim(&self, aim: &Aim) -> Result<()> {
                self.0.lock().unwrap().push(format!("aim {}", aim.embedded));
                Ok(())
            }
        }
        let calls = Calls::default();
        let seen = calls.clone();
        let desktop = Desktop::with_host(
            || true,
            move |_| Ok(Box::new(Recorder(seen.clone())) as Box<dyn Host>),
        );
        let aim = |embedded| {
            Command::Aim(Aim {
                embedded,
                x11: None,
            })
        };
        desktop.send(Command::Label("EN".into()));
        desktop.send(aim(true));
        desktop.send(Command::Connect);
        desktop.send(Command::Label("あ".into()));
        desktop.send(aim(false));
        wait(&desktop);
        assert_eq!(
            *calls.lock().unwrap(),
            ["aim true", "announce", "label あ", "aim false"]
        );
    }

    /// 登録を解く要求は、つないでいた部品を先に放し、解き終えたら今の状態を返す。
    // Windows では、フィーチャー `desktop` の有無によらず、管理者の許可を求めて実際の登録を解こうとするため、実行しない。
    #[cfg(not(windows))]
    #[test]
    fn unregistering_lets_go_of_the_part_first() {
        struct Held(Arc<AtomicUsize>);
        impl Drop for Held {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }
        impl Host for Held {
            fn announce(&self) {}
            fn preedit(&self, _: &[Segment], _: Option<usize>) -> Result<()> {
                Ok(())
            }
            fn commit(&self, _: &str, _: u64) -> Result<()> {
                Ok(())
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let seen = dropped.clone();
        let desktop = Desktop::with_host(
            || true,
            move |_| Ok(Box::new(Held(seen.clone())) as Box<dyn Host>),
        );
        desktop.send(Command::Connect);
        desktop.send(Command::Register(false));
        wait(&desktop);
        assert_eq!(dropped.load(Ordering::Acquire), 1);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut events = Vec::new();
        while !events.contains(&Event::Supported(true)) {
            assert!(Instant::now() < deadline, "{events:?}");
            events.extend(desktop.take_events());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            events,
            [
                Event::Connected(false),
                Event::Registered(registration::registered()),
                Event::Supported(true)
            ]
        );
    }

    /// 登録の要求でない引数では何もしない。登録か解除か分からない要求は失敗にする。
    #[test]
    fn only_registration_arguments_are_handled() {
        let args = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(run_registration(&args(&[])), None);
        assert_eq!(run_registration(&args(&["--openvr", "on"])), None);
        assert_eq!(run_registration(&args(&[REGISTER, "maybe"])), Some(false));
    }
}
