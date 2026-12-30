//! `nyaw.worker`: 画像処理などの重い計算を、別のスレッドの VM で行う。メインスレッドの VM の上限では足りない計算を、画面を
//! 止めずに行うためのもの。上限、値の受け渡し、スレッド、結果の受け渡しをここに置く。
//!
//! 計算ごとに新しい VM を作り、終わったら捨てる。状態を残さないので、使ったメモリーは終わるたびに戻る。

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use gpui::{App, BorrowAppContext};
use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, Table, Value};

use crate::limit::Cancel;
use crate::vm::{self, NEXT_TIMER, Vm};
use crate::{Plugins, SOCKET_POLL, deliver, frame, lock};

/// 1つの計算の時間とメモリー（バイト）の上限。JIT が生成したコードはメモリーの上限に含まない（Luau が別に上限を持つ）。
pub const JOB_BUDGET: Duration = Duration::from_secs(10);
pub const JOB_MEMORY: usize = 512 << 20;
/// 1つのプラグインが同時に要求できる計算の数（実行中のものと、順番を待つもの）。
const MAX_JOBS: usize = 8;
/// 渡す値の上限: 文字列と `buffer` の合計（バイト）、値の数、テーブルの入れ子。値の複製はメインスレッドで行い、途中で
/// 打ち切れない。要求するときの複製は呼び出しの時間にも数えるので、遅い PC でも [`crate::CALL_BUDGET`] に収まる量にする
/// （Ryzen 7 5700X3D のリリースビルドで、32 MiB の `buffer` が約11ms、20000項目の文字列のテーブルが約13ms）。
const MAX_BYTES: usize = 32 << 20;
const MAX_VALUES: usize = 20_000;
const MAX_DEPTH: usize = 32;
/// 失敗の理由の長さの上限（バイト）。そのまま `ui.text` に出せる長さにする。
const MAX_ERROR: usize = 4096;

/// VM の間で受け渡す値の複製。
#[derive(Debug, PartialEq)]
pub(crate) enum Data {
    Nil,
    Boolean(bool),
    Number(f64),
    String(Vec<u8>),
    Buffer(Vec<u8>),
    Table(Vec<(Data, Data)>),
    /// 写し取った画像（`nyaw.frame`）。複製せずに渡し、受け取る側で `{ width, height, pixels }` にする。
    Image(frame::Image),
}

/// あとどれだけ渡せるか。
struct Room {
    bytes: usize,
    values: usize,
}

impl Data {
    /// `value` を複製する。関数など、別の VM で使えない値と、上限を超えるものはエラーにする。
    fn read(value: &Value) -> mlua::Result<Self> {
        let mut room = Room {
            bytes: MAX_BYTES,
            values: MAX_VALUES,
        };
        Self::copy(value, &mut room, MAX_DEPTH)
    }

    fn copy(value: &Value, room: &mut Room, depth: usize) -> mlua::Result<Self> {
        let fail = |m: String| Err(mlua::Error::runtime(m));
        let mut bytes = |n: usize| {
            room.bytes = (room.bytes.checked_sub(n)).ok_or_else(|| {
                mlua::Error::runtime(format!("a worker takes at most {MAX_BYTES} bytes"))
            })?;
            mlua::Result::Ok(())
        };
        Ok(match value {
            Value::Nil => Self::Nil,
            Value::Boolean(b) => Self::Boolean(*b),
            Value::Integer(n) => Self::Number(*n as f64),
            Value::Number(n) => Self::Number(*n),
            Value::String(s) => {
                bytes(s.as_bytes().len())?;
                Self::String(s.as_bytes().to_vec())
            }
            Value::Buffer(b) => {
                bytes(b.len())?;
                Self::Buffer(b.to_vec())
            }
            Value::Table(t) => {
                // 自分を含むテーブルも、ここで止まる。
                let Some(depth) = depth.checked_sub(1) else {
                    return fail(format!("a worker takes tables up to {MAX_DEPTH} deep"));
                };
                let mut items = Vec::new();
                for pair in t.pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    let Some(left) = room.values.checked_sub(1) else {
                        return fail(format!("a worker takes at most {MAX_VALUES} table items"));
                    };
                    room.values = left;
                    items.push((Self::copy(&k, room, depth)?, Self::copy(&v, room, depth)?));
                }
                Self::Table(items)
            }
            Value::UserData(u) if u.is::<frame::Image>() => {
                Self::Image(u.borrow::<frame::Image>()?.clone())
            }
            other => {
                return fail(format!(
                    "a {} cannot be passed to or from a worker",
                    other.type_name()
                ));
            }
        })
    }

    fn write(&self, lua: &Lua) -> mlua::Result<Value> {
        Ok(match self {
            Self::Nil => Value::Nil,
            Self::Boolean(b) => Value::Boolean(*b),
            Self::Number(n) => Value::Number(*n),
            Self::String(s) => Value::String(lua.create_string(s)?),
            Self::Buffer(b) => Value::Buffer(lua.create_buffer(b)?),
            Self::Table(items) => {
                let t = lua.create_table()?;
                for (k, v) in items {
                    t.raw_set(k.write(lua)?, v.write(lua)?)?;
                }
                Value::Table(t)
            }
            Self::Image(image) => {
                let t = lua.create_table()?;
                t.raw_set("width", image.width)?;
                t.raw_set("height", image.height)?;
                t.raw_set("pixels", lua.create_buffer(&*image.pixels)?)?;
                Value::Table(t)
            }
        })
    }
}

/// 要求された計算。
pub(crate) struct Job {
    id: u64,
    /// ファイルの名前と内容（`return function(input) ... end` の形のコード）。
    name: String,
    code: Arc<[u8]>,
    input: Data,
}

#[derive(Default)]
pub(crate) struct State {
    /// 計算に使えるファイル（プラグインの `.luau`。`init.luau` は除く）。
    files: HashMap<String, Arc<[u8]>>,
    /// 結果を待っている計算（ID → 結果で呼ぶ関数）と、まだホストに渡していない計算、取り消し。
    waiting: RefCell<HashMap<u64, Function>>,
    queued: RefCell<Vec<Job>>,
    cancelled: RefCell<Vec<u64>>,
}

impl State {
    pub(crate) fn new(files: &[(String, Vec<u8>)]) -> Self {
        let files = (files.iter())
            .filter(|(path, _)| path.ends_with(".luau") && path != "init.luau")
            .map(|(path, code)| (path.clone(), code.as_slice().into()))
            .collect();
        Self {
            files,
            ..Self::default()
        }
    }
}

/// `nyaw.worker` を入れる（外に触れないので、権限は要らない）。
pub(crate) fn install(vm: &Vm, nyaw: &Table) -> mlua::Result<()> {
    let lua = &vm.lua;
    let worker = lua.create_table()?;
    let shared = vm.shared.clone();
    let run = move |_: &Lua, (name, input, f): (String, Value, Function)| {
        let fail = |m: String| Err(mlua::Error::runtime(m));
        let state = &shared.worker;
        if shared.rendering.get() {
            return fail("nyaw.worker.run cannot be called while rendering".into());
        }
        let Some(code) = state.files.get(&name).cloned() else {
            return fail(format!("{name:?} is not a .luau file of this plugin"));
        };
        if state.waiting.borrow().len() >= MAX_JOBS {
            return fail(format!("more than {MAX_JOBS} worker jobs are pending"));
        }
        let input = Data::read(&input)?;
        let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
        state.waiting.borrow_mut().insert(id, f);
        state.queued.borrow_mut().push(Job {
            id,
            name,
            code,
            input,
        });
        Ok(id)
    };
    worker.set("run", lua.create_function(run)?)?;
    let shared = vm.shared.clone();
    worker.set(
        "cancel",
        lua.create_function(move |_, id: u64| {
            // 結果は渡さない。
            if shared.worker.waiting.borrow_mut().remove(&id).is_some() {
                shared.worker.queued.borrow_mut().retain(|j| j.id != id);
                shared.worker.cancelled.borrow_mut().push(id);
            }
            Ok(())
        })?,
    )?;
    nyaw.set("worker", worker)
}

impl Vm {
    /// 前回から要求された計算と、取り消された計算の ID。
    fn take_jobs(&self) -> (Vec<Job>, Vec<u64>) {
        let state = &self.shared.worker;
        (state.queued.take(), state.cancelled.take())
    }

    /// 計算 `id` の結果を渡して呼ぶ関数と引数（`{ value }` か `{ error }`）。取り消していれば `None`。結果をこの VM に
    /// 複製できなければ（メモリーの上限）、計算の失敗として渡す。
    fn job_done(
        &self,
        id: u64,
        result: Result<Data, String>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.worker.waiting.borrow_mut().remove(&id) else {
            return Ok(None);
        };
        let value = result.and_then(|data| {
            // 回収前のメモリーも上限に数えるので、足りなければ回収してからもう一度試す。
            let retry = |_| {
                self.lua.gc_collect()?;
                data.write(&self.lua)
            };
            data.write(&self.lua)
                .or_else(retry)
                .map_err(|e| shorten(e.to_string()))
        });
        let t = self.lua.create_table()?;
        match value {
            Ok(value) => t.set("value", value)?,
            Err(e) => t.set("error", e)?,
        }
        Ok(Some((f, Value::Table(t))))
    }
}

/// スレッドと分け合う、中止の状態。
#[derive(Default)]
struct Stop {
    /// プラグインを止めた。残りの計算も行わない。
    all: bool,
    /// 取り消した計算（始める前のもの）と、最後に終えた計算。ID は要求した順に増え、計算もその順に行う。
    jobs: HashSet<u64>,
    done: u64,
    /// 実行中の計算。
    current: Option<(u64, Cancel)>,
}

type Reply = mpsc::Sender<Result<Data, String>>;

/// プラグイン1つの、計算を順に行うスレッド。落とすと、実行中の計算を打ち切って終わる。
pub(crate) struct Worker {
    jobs: mpsc::Sender<(Job, Reply)>,
    stop: Arc<Mutex<Stop>>,
}

impl Worker {
    fn start(plugin: &str) -> std::io::Result<Self> {
        let (jobs, todo) = mpsc::channel::<(Job, Reply)>();
        let stop = Arc::<Mutex<Stop>>::default();
        let (plugin, shared) = (plugin.to_string(), stop.clone());
        (std::thread::Builder::new().name("plugin-worker".into())).spawn(move || {
            for (job, reply) in todo {
                let id = job.id;
                let result = compute(&plugin, job, &shared);
                let mut stop = lock(&shared);
                stop.current = None;
                stop.done = id;
                stop.jobs.retain(|&job| job > id);
                // プラグインを止めていたら、受け取る側はもういない。
                let _ = reply.send(result);
            }
        })?;
        Ok(Self { jobs, stop })
    }

    fn cancel(&self, id: u64) {
        let mut stop = lock(&self.stop);
        match &stop.current {
            Some((current, cancel)) if *current == id => cancel.cancel(),
            _ if id > stop.done => {
                stop.jobs.insert(id);
            }
            _ => {}
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut stop = lock(&self.stop);
        stop.all = true;
        if let Some((_, cancel)) = &stop.current {
            cancel.cancel();
        }
    }
}

/// 失敗の理由を [`MAX_ERROR`] バイトまでに切り詰める。
fn shorten(mut error: String) -> String {
    error.truncate(error.floor_char_boundary(MAX_ERROR));
    error
}

/// 計算を1つ行う（計算のスレッドで呼ぶ）。VM はこの中で作って捨てる。
fn compute(plugin: &str, job: Job, stop: &Mutex<Stop>) -> Result<Data, String> {
    crate::freeze::check()?;
    let cancelled = |stop: &Stop| stop.all || stop.jobs.contains(&job.id);
    if cancelled(&lock(stop)) {
        return Err("cancelled".into());
    }
    let lua = Lua::new();
    let printed = Rc::<Cell<u32>>::default();
    let run = || {
        let limit = vm::secure(&lua, plugin, JOB_MEMORY, &printed)?;
        // 渡すのは、外に触れない関数だけ。
        let nyaw = lua.create_table()?;
        nyaw.set("json", vm::json(&lua)?)?;
        nyaw.set("hash", vm::hash(&lua)?)?;
        nyaw.set("base64", vm::base64(&lua)?)?;
        vm::close(&nyaw)?;
        lua.globals().set("nyaw", nyaw)?;
        lua.sandbox(true)?;
        {
            let mut stop = lock(stop);
            if cancelled(&stop) {
                return Err(mlua::Error::runtime("cancelled"));
            }
            stop.current = Some((job.id, limit.cancel()));
        }
        let input = job.input.write(&lua)?;
        let output: Value = limit.within(JOB_BUDGET, || {
            // `init.luau` と同じく、ソースだけを受け付ける。
            let f: Function = (lua.load(&*job.code).set_mode(ChunkMode::Text))
                .set_name(format!("@{}", job.name))
                .eval()?;
            f.call(input)
        })?;
        Data::read(&output)
    };
    run().map_err(|e| shorten(e.to_string()))
}

/// プラグイン `key` が要求した計算をスレッドに渡し、取り消しを伝える。結果は、要求元の読み込みのまま動いていれば渡す。
pub(crate) fn dispatch(key: &str, cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        return;
    }
    let started = cx.update_global::<Plugins, _>(|plugins, _| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let (jobs, cancelled) = plugin.vm.as_ref()?.take_jobs();
        let generation = plugin.generation;
        let mut waiting = Vec::new();
        for job in jobs {
            let (reply, result) = mpsc::channel();
            waiting.push((job.id, result));
            let worker = match plugins.workers.entry(key.to_string()) {
                Entry::Occupied(e) => Ok(e.into_mut()),
                Entry::Vacant(e) => Worker::start(key).map(|w| e.insert((generation, w))),
            };
            // 渡せなければ `reply` が落ち、受け取る側が失敗にする。
            match worker {
                Ok((_, worker)) => drop(worker.jobs.send((job, reply))),
                Err(e) => drop(reply.send(Err(e.to_string()))),
            }
        }
        if let Some((_, worker)) = plugins.workers.get(key) {
            for id in cancelled {
                worker.cancel(id);
            }
        }
        Some((generation, waiting))
    });
    let Some((generation, waiting)) = started else {
        return;
    };
    for (id, result) in waiting {
        // WebSocket と同じく、結果はメインスレッドで [`SOCKET_POLL`] ごとに取りに行く。
        let owner = key.to_string();
        cx.spawn(async move |cx| {
            let result = loop {
                cx.background_executor().timer(SOCKET_POLL).await;
                match result.try_recv() {
                    Ok(result) => break result,
                    Err(mpsc::TryRecvError::Empty) => {}
                    // プラグインを止めたか、スレッドが途中で終わった（止めたときは、下の `deliver` が何もしない）。
                    Err(mpsc::TryRecvError::Disconnected) => {
                        break Err("the worker stopped".into());
                    }
                }
            };
            cx.update(|cx| deliver(&owner, generation, |vm| vm.job_done(id, result), cx));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
