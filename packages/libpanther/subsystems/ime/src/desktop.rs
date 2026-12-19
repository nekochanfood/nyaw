//! ほかのアプリの入力欄への出力。このアプリで変換した文字列を、変換中は下線付きで、確定したら文字として、OS の入力欄に出す。
//!
//! 変換はしない。OS 側に置く部品（Linux では利用者の fcitx5 に読み込ませるアドオン `fcitx/desktop.cpp`）へ、変換中の文字列と
//! 確定した文字列を送るだけである。候補は送らない（このアプリのキーボードに出す）。
//!
//! やり取りはワーカースレッドが行う。呼び出し側は [`Command`] を送り、[`Event`] を後で受け取る。

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc::{self, Receiver, Sender},
};

use super::{Result, Segment};

#[cfg(target_os = "linux")]
#[path = "desktop/linux.rs"]
mod platform;

/// OS 側の部品がまだ無い環境。
#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;

    pub(super) fn supported() -> bool {
        false
    }

    pub(super) fn open(_: Sender<Event>) -> Result<Box<dyn Host>> {
        Err("not supported on this system".into())
    }
}

/// OS 側の部品との接続。ドロップすると、出していた変換中の文字列を消して切る。
pub trait Host {
    /// 部品を使えるようにし、つながったかと今の入力欄を [`Event`] で知らせる。
    fn announce(&self);
    fn preedit(&self, segments: &[Segment], cursor: Option<usize>) -> Result<()>;
    fn commit(&self, text: &str) -> Result<()>;
}

/// ワーカーへの依頼。送った順に処理する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// この環境で使えるかを調べる（[`Event::Supported`]）。利用者の環境には何も置かない。
    Check,
    /// OS 側の部品を利用者の環境に置き、つなぐ（[`Event::Connected`]）。つながるまで、入力欄へ出すものは捨てる。
    Connect,
    /// 出していた変換中の文字列を消して切る。
    Disconnect,
    /// 変換中の文字列を、前に出したものと差し替える。空なら消す。`cursor` は文字列の中の位置（バイト単位）。
    Preedit {
        segments: Vec<Segment>,
        cursor: Option<usize>,
    },
    /// 変換中の文字列を消し、確定した文字列を入れる。
    Commit(String),
}

/// 文字を入れる先の入力欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// 入力欄ごとに違う番号。
    pub id: u64,
    /// パスワードなどの伏せる欄。変換中の文字列は出せない。
    pub secret: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// [`Command::Check`] の結果。
    Supported(bool),
    /// OS 側の部品とつながったか、つなげないか、切れた。
    Connected(bool),
    /// 文字を入れる先が変わった。入力欄を選んでいなければ `None`。
    Field(Option<Field>),
    /// 出していた変換中の文字列が、[`Command`] によらず消えた（物理キーボードで打った、入力欄を離れた）。
    Cancelled,
}

/// ワーカーとのやり取り。ドロップすると、出していた変換中の文字列を消して切る。
pub struct Desktop {
    commands: Sender<Command>,
    events: Receiver<Event>,
    /// 処理を終えていない依頼の数。
    left: Arc<AtomicUsize>,
    worker: bool,
}

impl Desktop {
    pub fn start() -> Self {
        Self::with_host(platform::supported, platform::open)
    }

    /// 使えるかを `supported` で調べ、`open` でつなぐ（テストで、OS 側の部品を差し替える）。
    pub fn with_host(
        supported: impl Fn() -> bool + Send + 'static,
        open: impl Fn(Sender<Event>) -> Result<Box<dyn Host>> + Send + 'static,
    ) -> Self {
        let (mut this, commands, events) = Self::fixed();
        let left = this.left.clone();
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
        };
        (this, received, sender)
    }

    /// 依頼を送る（待たない）。
    pub fn send(&self, command: Command) {
        if self.worker {
            self.left.fetch_add(1, Ordering::AcqRel);
        }
        if self.commands.send(command).is_err() {
            self.left.store(0, Ordering::Release);
        }
    }

    /// 送った依頼を、まだ処理し終えていない。キーを続けて送るときは、確定した文字列より先に届かないよう、終わるまで待つ。
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::Acquire) > 0
    }

    /// 届いた結果（届いた順）。受け取ると空になる。
    pub fn take_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

fn work(
    commands: Receiver<Command>,
    events: &Sender<Event>,
    left: &AtomicUsize,
    supported: impl Fn() -> bool,
    open: impl Fn(Sender<Event>) -> Result<Box<dyn Host>>,
) {
    let mut link: Option<Box<dyn Host>> = None;
    for command in commands {
        let result = match (command, &link) {
            (Command::Check, _) => {
                let _ = events.send(Event::Supported(supported()));
                Ok(())
            }
            (Command::Connect, Some(link)) => {
                link.announce();
                Ok(())
            }
            (Command::Connect, None) => match open(events.clone()) {
                Ok(opened) => {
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
            (Command::Commit(text), Some(link)) => link.commit(&text),
            (Command::Preedit { .. } | Command::Commit(_), None) => Ok(()),
        };
        if let Err(e) = result {
            logger::warn!("cannot write to another app's input field", error = e);
        }
        left.fetch_sub(1, Ordering::AcqRel);
    }
}
