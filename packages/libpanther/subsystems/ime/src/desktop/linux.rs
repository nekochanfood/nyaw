//! ユーザーのデスクトップの fcitx5 に、アドオン（`fcitx/desktop.cpp`）を読み込ませて話す。
//!
//! アドオンはユーザーの fcitx5 のデータの置き場に登録する（管理者権限は要らない）。動いている fcitx5 は、`Refresh` を要求すると
//! 再起動せずに読み込む。選んでいる入力メソッドと設定は変えない。

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use zbus::{
    MatchRule, Message,
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    export::serde::Serialize,
    message::Type,
    zvariant::DynamicType,
};

use super::{Aim, Event, Field, Host};
use crate::{Result, Segment};

const SERVICE: &str = "org.fcitx.Fcitx5";
const CONTROLLER: (&str, &str) = ("/controller", "org.fcitx.Fcitx.Controller1");
/// インターフェースを変えたら、`fcitx/desktop.cpp` と揃えて番号を上げる（古いアドオンと話さない）。
const ADDON: (&str, &str) = ("/panther/desktop", "panther.Desktop5");
const LIBRARY: &str = "fcitx5-panther-desktop";
/// fcitx5 が応答するまで待つ上限。
const CALL_TIMEOUT: Duration = Duration::from_secs(3);

/// 話す相手と、アドオンの置き場。
struct Target {
    /// D-Bus のアドレス。`None` なら、ユーザーのセッションの D-Bus。
    bus: Option<String>,
    /// アドオンのライブラリーを写す場所。
    own: PathBuf,
    /// fcitx5 のデータの置き場。
    data: PathBuf,
}

/// アドオンを作ってあり、ユーザーの fcitx5 が動いているか。
pub(super) fn supported() -> bool {
    library().is_some()
        && connect(None).is_ok_and(|bus| {
            DBusProxy::new(&bus)
                .and_then(|names| Ok(names.name_has_owner(SERVICE.try_into()?)?))
                .unwrap_or(false)
        })
}

fn connect(address: Option<&str>) -> Result<Connection> {
    let builder = match address {
        Some(address) => Builder::address(address)?,
        None => Builder::session()?,
    };
    Ok(builder.method_timeout(CALL_TIMEOUT).build()?)
}

pub(super) fn open(events: Sender<Event>) -> Result<Box<dyn Host>> {
    let target = Target {
        bus: None,
        own: os::data_dir().ok_or("no data directory")?.join("fcitx5"),
        data: fcitx_data().ok_or("no fcitx5 data directory")?,
    };
    Ok(Box::new(Link::open(target, events)?))
}

/// アドオンとの接続。
struct Link {
    bus: Connection,
    target: Arc<Target>,
    events: Sender<Event>,
    /// fcitx5 が終わるか再起動するたびに（[`Owner`] を変えるのと同じロックの中で）増やす。つながったと通知するのは、照会を始めた
    /// ときから変わっていないときだけにする（照会中に終わって、切れたと通知した後に、つながったと通知しない）。
    generation: Arc<AtomicU64>,
    owner: Owner,
    token: Token,
    aim: Aimed,
    watcher: Option<JoinHandle<()>>,
}

/// 今の fcitx5 の D-Bus 上の名前（`:1.23` のような一意の名前）。アドオンのシグナルは、ここから来たものだけ受け取る
/// （同じバスの別のプロセスが、こちらへ直接送ってきたシグナルで入力欄を偽れないように）。
type Owner = Arc<Mutex<Option<String>>>;

/// アドオンを使う（`Claim`）ともらった合言葉。アドオンは、使っている接続から合言葉を付けて呼んだときだけ働く（同じユーザーのほかの
/// プログラムが、アドオンを通して入力欄に文字を入れないように）。
type Token = Arc<Mutex<String>>;

/// 入力欄を探す範囲（[`Aim`]）。fcitx5 が再起動したら、アドオンに伝え直す。アドオンへ送る側は、値を読んでから送り終える
/// までロックを持つ（つなぎ直すスレッドが読んだ古い値を、後から送られた新しい値の後に届けない）。
type Aimed = Arc<Mutex<Aim>>;

/// シグナルを受け取るスレッドが持つもの。
struct Watched {
    bus: Connection,
    target: Arc<Target>,
    events: Sender<Event>,
    generation: Arc<AtomicU64>,
    owner: Owner,
    token: Token,
    aim: Aimed,
}

impl Link {
    fn open(target: Target, events: Sender<Event>) -> Result<Self> {
        let bus = connect(target.bus.as_deref())?;
        let names = DBusProxy::new(&bus)?;
        // アドオンのシグナルと、fcitx5 の起動と終了を受け取る。
        names.add_match_rule(
            MatchRule::builder()
                .msg_type(Type::Signal)
                .sender(SERVICE)?
                .interface(ADDON.1)?
                .build(),
        )?;
        names.add_match_rule(
            MatchRule::builder()
                .msg_type(Type::Signal)
                .sender("org.freedesktop.DBus")?
                .member("NameOwnerChanged")?
                .arg(0, SERVICE)?
                .build(),
        )?;
        let target = Arc::new(target);
        let generation = Arc::new(AtomicU64::new(0));
        // 持ち主を照会する前に受け取り始める（照会した後に替わっても、`NameOwnerChanged` で追える）。
        let messages = MessageIterator::from(&bus);
        // 照会できなくても、つながったと通知する前（`announce`）にもう一度照会する。
        let owner = Owner::default();
        let token = Token::default();
        let aim = Aimed::default();
        let _ = learn_owner(&bus, &owner, &generation, 0);
        let watched = Watched {
            bus: bus.clone(),
            target: target.clone(),
            events: events.clone(),
            generation: generation.clone(),
            owner: owner.clone(),
            token: token.clone(),
            aim: aim.clone(),
        };
        let watcher = thread::Builder::new()
            .name("ime-desktop-signals".into())
            .spawn(move || {
                for message in messages.map_while(|m| m.ok()) {
                    receive(&watched, &message);
                }
            })?;
        Ok(Self {
            bus,
            target,
            events,
            generation,
            owner,
            token,
            aim,
            watcher: Some(watcher),
        })
    }
}

impl Host for Link {
    fn announce(&self) {
        announce(
            &self.bus,
            &self.target,
            &self.events,
            &self.generation,
            &self.owner,
            &self.token,
            &self.aim,
        );
    }

    fn preedit(&self, segments: &[Segment], cursor: Option<usize>) -> Result<()> {
        let segments: Vec<_> = segments.iter().map(|s| (&s.text, s.focused)).collect();
        let cursor = cursor.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1);
        let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let addon = peer(&self.owner)?;
        call(
            &self.bus,
            &addon,
            ADDON,
            "Preedit",
            &(token, segments, cursor),
        )?;
        Ok(())
    }

    fn commit(&self, text: &str, field: u64) -> Result<()> {
        let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let addon = peer(&self.owner)?;
        let reply = call(&self.bus, &addon, ADDON, "Commit", &(token, text, field))?;
        match reply.body().deserialize()? {
            true => Ok(()),
            false => Err("the input field lost the focus".into()),
        }
    }

    fn aim(&self, aim: &Aim) -> Result<()> {
        let mut latest = self.aim.lock().unwrap_or_else(|e| e.into_inner());
        latest.clone_from(aim);
        let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // まだ使っていなければ、使うとき（`ensure`）に伝える。
        if token.is_empty() {
            return Ok(());
        }
        send_aim(&self.bus, &peer(&self.owner)?, &token, aim)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.preedit(&[], None);
        let _ = self.bus.clone().close();
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
    }
}

fn announce(
    bus: &Connection,
    target: &Target,
    events: &Sender<Event>,
    generation: &AtomicU64,
    owner: &Owner,
    token: &Token,
    aim: &Aimed,
) {
    let asked = generation.load(Ordering::Acquire);
    // アドオンの応答（`Changed`）を受け取れるよう、照会する前に fcitx5 の名前を確認する。
    let known = learn_owner(bus, owner, generation, asked);
    let ensured = known.and_then(|()| ensure(bus, &peer(owner)?, target, token, aim));
    match ensured {
        // 照会している間に fcitx5 が替われば、そのことはもう通知してある（終わったなら切れたと、再起動したならその後で）。
        _ if generation.load(Ordering::Acquire) != asked => {}
        Ok(()) => {
            let _ = events.send(Event::Connected(true));
        }
        Err(e) => {
            logger::warn!("the fcitx5 addon is not available", error = e);
            let _ = events.send(Event::Connected(false));
        }
    }
}

/// 今の fcitx5 の一意の名前を照会して、`owner` に入れる。照会し始めたとき（世代 `asked`）から fcitx5 が替わっていれば、古い答えなので
/// 入れない（`NameOwnerChanged` で入れた新しい名前を戻さない）。
fn learn_owner(bus: &Connection, owner: &Owner, generation: &AtomicU64, asked: u64) -> Result<()> {
    let names = DBusProxy::new(bus)?;
    let name = names.get_name_owner(SERVICE.try_into()?)?.to_string();
    // 世代は、名前を変えるときに同じロックの中で増やす。
    let mut owner = owner.lock().unwrap_or_else(|e| e.into_inner());
    if generation.load(Ordering::Acquire) == asked {
        *owner = Some(name);
    }
    Ok(())
}

/// アドオンを使い（`Claim`）、今の入力欄を照会する（応答は `Changed` で届く）。読み込まれていなければ読み込ませる。登録は、読み込まれて
/// いるときも、使えたら新しくする（アプリを更新した後に fcitx5 が再起動すると、新しいアドオンになる）。ほかの接続が使っている
/// ときは、登録を書き換えない（使っているほかのプロセスのアドオンを、fcitx5 が次に読み込むものごと差し替えない）。
fn ensure(
    bus: &Connection,
    addon: &str,
    target: &Target,
    token: &Token,
    aim: &Aimed,
) -> Result<()> {
    // 再起動するたびに別のスレッドで照会するので、同じファイルを同時に書かないよう一つずつにする。
    static ENSURING: Mutex<()> = Mutex::new(());
    let _ensuring = ENSURING.lock().unwrap_or_else(|e| e.into_inner());
    let claimed = match claim(bus, addon) {
        Ok(claimed) => {
            if !claimed.is_empty()
                && let Err(e) = register(target)
            {
                logger::warn!("cannot update the fcitx5 addon", error = e);
            }
            claimed
        }
        Err(_) => {
            register(target)?;
            call(bus, addon, CONTROLLER, "Refresh", &())?;
            claim(bus, addon)?
        }
    };
    if claimed.is_empty() {
        return Err("another program is using the fcitx5 addon".into());
    }
    *token.lock().unwrap_or_else(|e| e.into_inner()) = claimed.clone();
    send_aim(
        bus,
        addon,
        &claimed,
        &aim.lock().unwrap_or_else(|e| e.into_inner()),
    )?;
    call(bus, addon, ADDON, "State", &(claimed,))?;
    Ok(())
}

/// 入力欄を探す範囲をアドオンに伝える。内蔵コンポジターの入力欄は、このプロセスの番号で判別する。
fn send_aim(bus: &Connection, addon: &str, token: &str, aim: &Aim) -> Result<()> {
    let x11 = aim.x11.as_deref().unwrap_or("");
    let body = (token, aim.embedded, std::process::id(), x11);
    call(bus, addon, ADDON, "Aim", &body)?;
    Ok(())
}

/// アドオンを使う。合言葉を返す（ほかの接続が使っていれば空）。
fn claim(bus: &Connection, addon: &str) -> Result<String> {
    Ok(call(bus, addon, ADDON, "Claim", &())?
        .body()
        .deserialize()?)
}

/// 今の fcitx5 の一意の名前。fcitx5 への要求は、この名前に宛てる。`org.fcitx.Fcitx5` に宛てると、動いていないときに
/// D-Bus が fcitx5 を起動する（ibus を使うユーザーのセッションで起動すると、ibus の役を引き継いでしまう）。
fn peer(owner: &Owner) -> Result<String> {
    let owner = owner.lock().unwrap_or_else(|e| e.into_inner());
    Ok(owner.clone().ok_or("fcitx5 is not running")?)
}

fn call<B: Serialize + DynamicType>(
    bus: &Connection,
    to: &str,
    (path, interface): (&str, &str),
    method: &str,
    body: &B,
) -> Result<Message> {
    Ok(bus.call_method(Some(to), path, Some(interface), method, body)?)
}

/// `Changed` の内容を読む。
fn field(message: &Message) -> Result<Option<Field>> {
    let (present, secret, private, id): (bool, bool, bool, u64) = message.body().deserialize()?;
    Ok(present.then_some(Field {
        id,
        secret,
        private,
    }))
}

fn receive(watched: &Watched, message: &Message) {
    let Watched {
        bus,
        target,
        events,
        generation,
        owner,
        token,
        aim,
    } = watched;
    let header = message.header();
    if header.message_type() != Type::Signal {
        return;
    }
    let sender = header.sender().map(|s| s.as_str());
    let from_addon = || {
        let owner = owner.lock().unwrap_or_else(|e| e.into_inner());
        sender.is_some() && sender == owner.as_deref()
    };
    match header.member().map(|m| m.as_str()) {
        Some("Changed") if from_addon() => match field(message) {
            Ok(field) => {
                let _ = events.send(Event::Field(field));
            }
            Err(e) => logger::warn!("unreadable signal from the fcitx5 addon", error = e),
        },
        Some("Cancelled") if from_addon() => {
            let _ = events.send(Event::Cancelled);
        }
        Some("NameOwnerChanged") if sender == Some("org.freedesktop.DBus") => {
            let changed = message.body().deserialize::<(String, String, String)>();
            let Ok((name, _, now)) = changed else { return };
            if name != SERVICE {
                return;
            }
            {
                let mut owner = owner.lock().unwrap_or_else(|e| e.into_inner());
                *owner = (!now.is_empty()).then(|| now.clone());
                generation.fetch_add(1, Ordering::AcqRel);
            }
            if now.is_empty() {
                let _ = events.send(Event::Field(None));
                let _ = events.send(Event::Connected(false));
            } else {
                // fcitx5 が再起動した。受信を止めないよう、別のスレッドで照会する。
                let (bus, target, events) = (bus.clone(), target.clone(), events.clone());
                let (generation, owner, token) = (generation.clone(), owner.clone(), token.clone());
                let aim = aim.clone();
                thread::spawn(move || {
                    announce(&bus, &target, &events, &generation, &owner, &token, &aim);
                });
            }
        }
        _ => {}
    }
}

/// 配布物かビルドの置き場にあるアドオンのライブラリー。
fn library() -> Option<PathBuf> {
    crate::platform::beside_exe(&format!("{LIBRARY}.so"))
}

/// アドオンをユーザーの fcitx5 に登録する。ライブラリーはユーザーのデータの置き場へ写して、そこを指す。アプリの場所は変わる
/// ことがあり（AppImage は起動のたびに違う場所に置かれる）、アプリを消しても fcitx5 が読み込みに失敗しないようにする。
fn register(Target { own, data, .. }: &Target) -> Result<()> {
    let library = library().ok_or("the fcitx5 addon was not built")?;
    std::fs::create_dir_all(own)?;
    let placed = own.join(format!("{LIBRARY}.so"));
    let built = std::fs::read(library)?;
    if std::fs::read(&placed).ok().as_ref() != Some(&built) {
        // fcitx5 が読み込んでいるファイルを書き換えないよう、置き換える。
        os::replace_file(&placed, built)?;
    }
    // fcitx5 は `Library` に `.so` を付けて探す。
    let conf = format!(
        "[Addon]\nName={LIBRARY}\nCategory=Module\nLibrary={}\nType=SharedLibrary\n\
         OnDemand=False\n\n[Addon/Dependencies]\n0=dbus\n",
        placed.with_extension("").display()
    );
    os::write_file(&data.join("addon").join("panther-desktop.conf"), &conf)?;
    Ok(())
}

/// ユーザーの fcitx5 のデータの置き場。
fn fcitx_data() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    set("FCITX_DATA_HOME").map(PathBuf::from).or_else(|| {
        let data = set("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.or_else(|| Some(PathBuf::from(set("HOME")?).join(".local/share")))?;
        Some(data.join("fcitx5"))
    })
}

#[cfg(test)]
#[path = "linux/tests.rs"]
mod tests;
