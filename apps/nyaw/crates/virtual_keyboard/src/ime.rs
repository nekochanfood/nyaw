//! nyaw の入力欄での文字の変換。入力欄のキーボードで打ったキーを変換エンジン（`subsystems::ime`）に渡し、確定した文字列を
//! 入力欄へ入れる。変換中の文字列は入力欄の値の後ろ（[`FieldText`]）、候補はキーボードの候補欄（[`super::panel`]）に出す。
use super::{KeyboardInput, catalog, gpui_key};
use gpui::{
    AnyWindowHandle, App, FocusHandle, HighlightStyle, KeyDownEvent, KeyUpEvent, Keystroke,
    PlatformInput, SharedString, UnderlineStyle, Window, div, prelude::*, px, rgba,
};
use kernel::{
    PanelId, Request,
    subsystems::{
        ime::{Command, Edit, Engine, Event, Key, Mode, Settings, State, Update, keysym},
        keyboard::Stroke,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};

pub(super) mod os;
pub use os::{check_desktop, choose_desktop, desktop_chosen, desktop_registered, register_desktop};

/// キーボードで打っている入力欄。
#[derive(Clone)]
pub(super) struct Field {
    /// 入力欄のあるパネル。OS の入力欄では、OS キーボードを出しているパネル。
    pub(super) panel: PanelId,
    pub(super) place: Place,
    /// パスワードなどの欄。打った字を変換エンジンに渡さない（候補に出さず、学習もさせない）。OS の入力欄では使わない
    /// （[`os::converts`] で見る）。
    pub(super) secret: bool,
}

/// 全角/半角のキーの刻印に出すもの。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sign {
    Mode(Mode),
    /// 打った字を覚えない入力の、入力モード。
    Private(Mode),
    /// 伏せる欄。打った字を変換しない。
    Secret,
}

/// 入力欄のある所。
#[derive(Clone)]
pub(super) enum Place {
    /// nyaw の画面。
    Window(AnyWindowHandle, FocusHandle),
    /// OS で選択中のアプリ。
    Os,
}

impl Field {
    fn os(panel: PanelId) -> Self {
        Self {
            panel,
            place: Place::Os,
            secret: false,
        }
    }

    fn is_os(&self) -> bool {
        matches!(self.place, Place::Os)
    }

    fn focus(&self) -> Option<&FocusHandle> {
        match &self.place {
            Place::Window(_, focus) => Some(focus),
            Place::Os => None,
        }
    }

    /// 同じ入力欄か。OS の入力欄は、どれも同じとみなす（移ったことは OS 側から [`os::event`] に届く）。
    fn same(&self, other: &Self) -> bool {
        self.focus() == other.focus()
    }

    /// 入力欄のあるウィンドウを再描画する。
    fn refresh(&self, cx: &mut App) {
        if let Place::Window(window, _) = self.place {
            let _ = cx.update_window(window, |_, window, _| window.refresh());
        }
    }
}

/// 結果を待っている要求の番号と、キー入力ならその入力（候補の選択では `None`）。
type Pending = VecDeque<(u64, Option<KeyboardInput>)>;

#[derive(Default)]
struct Composer {
    /// 使えるエンジン。調べ終えるまでは `None`。
    engines: Option<Rc<[Engine]>>,
    asked: bool,
    field: Option<Field>,
    /// 今の入力を始めたエンジン。変換しないキーボードでは `None`。
    engine: Option<String>,
    /// 今の入力を、エンジンに覚えさせない。
    private: bool,
    /// 入力を始めるたびに増やす番号。違う番号の結果は、前の入力のものなので捨てる。
    session: u64,
    serial: u64,
    /// エンジンに渡して、まだ結果の届いていないキー入力と候補の選択。
    pending: Pending,
    state: State,
    /// 入力モード。使っているエンジンにモードが無ければ `None`。
    mode: Option<Mode>,
    /// 終えた入力のうち、まだ結果の届いていない要求があるもの。
    leaving: Vec<Leaving>,
    forget_failed: bool,
    /// 設定の画面を開いている変換エンジンの設定（エンジンごとに、最後に届いたもの）。設定の画面が2つ開いていても、
    /// 後に開いた画面の結果が、先の画面のエンジンの結果を消さない。
    settings: HashMap<String, Settings>,
    /// 送った設定の問い合わせと変更のうち、結果がまだ届いていないものの数。
    settings_waiting: usize,
    /// 送った設定の問い合わせと変更の数と、結果が届いた数。結果は送った順に届く。
    settings_sent: u64,
    settings_answered: u64,
    /// 結果を残しておく変更の番号（[`edit_engine`] が返す）と、届いた結果。後の変更の結果で上書きされない。
    kept: Option<(u64, Option<Settings>)>,
    /// 閉じる画面の欄へ入れるもののうち、その画面を再描画している最中で入れられなかったもの。[`closed_in`] で入れる。
    closed: Vec<Leaving>,
    /// 入力欄のカーソルの点滅の起点。フォーカス先・文字列・位置が変わると頭に戻す（打っている間は消えない）。欄を離れたら
    /// 捨て、戻ったときも頭から点滅させる。
    blink: Option<Blink>,
}
impl gpui::Global for Composer {}

struct Blink {
    focus: FocusHandle,
    text: String,
    at: usize,
    since: Instant,
    /// 最後にこの欄のカーソルを描画した時刻。点滅の1周期より前なら、その間は欄を離れていたので起点を使わない。
    seen: Instant,
}

/// 結果を待たずに終えた入力。届いた結果を元の入力欄へ入れ、すべて届いたら（[`Command::End`] への答えまで）、変換中の
/// 文字列も確定する。
struct Leaving {
    session: u64,
    field: Field,
    pending: Pending,
    state: State,
    /// 終えた後に、変換せずに同じ欄へ入力したキー入力。入力した順に入るように、結果が揃ってから押す。
    after: Vec<KeyboardInput>,
}

/// 結果 `update` の要求までを、待っている要求から除く。使われなかったキー入力があれば返す。
fn answered(pending: &mut Pending, update: &Update) -> Option<KeyboardInput> {
    let at = pending.iter().position(|(s, _)| Some(*s) == update.unused);
    let unused = at.and_then(|i| pending.remove(i)?.1);
    // 結果は要求した順に届く。
    pending.retain(|(s, _)| update.serial.is_none_or(|serial| *s > serial));
    unused
}

fn send(command: Command, cx: &mut App) {
    panels::request(Request::Ime(command), cx);
}

/// 使えるエンジン。初めて呼んだときに調べ始め、分かるまでは `None`。
pub(super) fn engines(cx: &mut App) -> Option<Rc<[Engine]>> {
    let composer = cx.default_global::<Composer>();
    let engines = composer.engines.clone();
    if !std::mem::replace(&mut composer.asked, true) {
        send(Command::List, cx);
    }
    engines
}

/// エンジンの一覧が空なら、次に [`engines`] を呼んだときに調べなおす。起動が一時的に失敗しただけのこともあるので、一覧を
/// 出す画面を開くときに呼ぶ（描くたびには呼ばない。エンジンが無い環境で調べ続けないため）。
pub fn recheck_engines(cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    if composer.engines.as_ref().is_some_and(|e| e.is_empty()) {
        composer.asked = false;
    }
}

/// 使える変換エンジンがある。
pub fn can_convert(cx: &mut App) -> bool {
    engines(cx).is_some_and(|engines| !engines.is_empty())
}

/// 変換エンジンが学習した内容を消す。
pub fn forget_learned(cx: &mut App) {
    cx.default_global::<Composer>().forget_failed = false;
    restart_with(Command::Forget, cx);
}

/// 変換エンジンが学習した内容と、ユーザー辞書に登録した単語を消す。成否は [`forget_failed`] で分かる。
pub fn reset_dictionaries(cx: &mut App) {
    cx.default_global::<Composer>().forget_failed = false;
    restart_with(Command::Reset, cx);
}

/// エンジンを使うのをやめさせる要求 `command` を送る。入力中の入力欄があれば、確定してから変換を始め直す。
fn restart_with(command: Command, cx: &mut App) {
    let field = cx.default_global::<Composer>().field.clone();
    finish(cx);
    send(command, cx);
    if let Some(field) = field {
        focus(field, cx);
    }
}

/// 変換エンジン `engine` の設定を調べ始める。届くまで、[`engine_settings`] は `None` を返す。
pub fn open_engine_settings(engine: String, cx: &mut App) {
    cx.default_global::<Composer>().settings.remove(&engine);
    send(Command::Settings { engine }, cx);
    let composer = cx.default_global::<Composer>();
    composer.settings_waiting += 1;
    composer.settings_sent += 1;
}

/// 変換エンジン `engine` の、最後に届いた設定。
pub fn engine_settings<'a>(engine: &str, cx: &'a App) -> Option<&'a Settings> {
    cx.try_global::<Composer>()?.settings.get(engine)
}

/// 変換エンジン `engine` の設定を変える。変えた後の設定が届くと、[`engine_settings`] に反映する。この変更の番号を返す
/// （[`keep_engine_answer`]）。
pub fn edit_engine(engine: String, edit: Edit, cx: &mut App) -> u64 {
    restart_with(Command::Edit { engine, edit }, cx);
    // ハングルの打ち方を変えると、キーに併記する字母（[`Engine::letters`]）が変わる。
    send(Command::List, cx);
    let composer = cx.default_global::<Composer>();
    composer.settings_waiting += 1;
    composer.settings_sent += 1;
    composer.settings_sent
}

/// 番号 `edit` の変更（[`edit_engine`]）の結果を、後の変更の結果とは別に残す。残すのは最後に要求した1つだけ。
pub fn keep_engine_answer(edit: u64, cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    // 結果が先に届いていることは無い（同じ処理の中で、届いた結果を受け取るより前に要求する）。
    composer.kept = (edit > composer.settings_answered).then_some((edit, None));
}

/// [`keep_engine_answer`] で残した、番号 `edit` の変更の結果。まだ届いていなければ `None`。
pub fn engine_answer(edit: u64, cx: &App) -> Option<&Settings> {
    let (kept, answer) = cx.try_global::<Composer>()?.kept.as_ref()?;
    answer.as_ref().filter(|_| *kept == edit)
}

/// 番号 `edit` の変更（[`edit_engine`]）の結果が届いた。結果は要求した順に届く。
pub fn engine_answered(edit: u64, cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_none_or(|c| c.settings_answered >= edit)
}

/// 送った設定の問い合わせと変更の結果が、すべて届いた（[`engine_settings`] が最後の変更を反映している）。
pub fn engine_settings_settled(cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_none_or(|c| c.settings_waiting == 0)
}

/// 入力欄の文字列がまだ決まっていない（変換中の文字列か、結果を待っているキー入力がある）。
pub fn composing(cx: &App) -> bool {
    cx.try_global::<Composer>().is_some_and(|c| {
        !c.state.preedit.is_empty() || !c.pending.is_empty() || !c.leaving.is_empty()
    })
}

/// 送ったキー入力か候補の選択の結果を、まだ待っている（待っている間は、候補を押しても選ばない）。
pub fn awaiting(cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_some_and(|c| !c.pending.is_empty())
}

/// 前の [`forget_learned`] か [`reset_dictionaries`] で、消せなかった。
pub fn forget_failed(cx: &App) -> bool {
    cx.try_global::<Composer>().is_some_and(|c| c.forget_failed)
}

/// 候補欄に出している候補。
pub fn candidates(cx: &App) -> Vec<String> {
    state(cx).map_or_else(Vec::new, |s| s.candidates.clone())
}

/// 変換の状態（候補欄と、変換を確認するテストが読む）。
pub fn state(cx: &App) -> Option<&State> {
    cx.try_global::<Composer>().map(|c| &c.state)
}

/// 選んでいるキーボードの変換エンジンが、キーから受け取る字母。エンジンを調べ終えていないか、変換しないなら空。
pub(super) fn letters(cx: &App) -> &'static str {
    let keyboards = preferences::keyboards(cx);
    let id = keyboards.current().and_then(|k| k.engine.as_ref());
    let engines = cx.try_global::<Composer>().and_then(|c| c.engines.as_ref());
    let engine = engines
        .zip(id)
        .and_then(|(engines, id)| engines.iter().find(|e| e.id == *id));
    engine.map_or("", |e| e.letters)
}

/// 全角/半角のキーの刻印に出すもの（[`mode`] と、入力欄が伏せる欄か、打った字を覚えない欄か）。
pub(super) fn sign(cx: &App) -> Option<Sign> {
    let composer = cx.try_global::<Composer>()?;
    let secret = match &composer.field {
        Some(field) if !field.is_os() => field.secret,
        _ => os::secret(cx),
    };
    if secret {
        return Some(Sign::Secret);
    }
    mode(cx).map(|mode| match composer.private {
        true => Sign::Private(mode),
        false => Sign::Mode(mode),
    })
}

/// 今の入力のモード。変換しないキーボードと、モードの無いエンジンでは `None`。OS の入力欄を離れた
/// ときも、変換中でなければ `None`（次のキー入力はエンジンに渡らない）。
pub(super) fn mode(cx: &App) -> Option<Mode> {
    let composer = cx.try_global::<Composer>()?;
    let left = composer.field.as_ref().is_some_and(Field::is_os) && !os::converts(cx);
    composer
        .engine
        .as_ref()
        .filter(|_| !left || composing(cx))
        .and(composer.mode)
}

/// 入力欄 `field` を選んだ。変換中の欄を選びなおしたときは、変換を続ける（結果を待っているキー入力があるときも）。
pub(super) fn focus(field: Field, cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    let current = composer.field.as_ref();
    let same = current.is_some_and(|f| f.same(&field) && f.secret == field.secret);
    if same && !(composer.state.preedit.is_empty() && composer.pending.is_empty()) {
        return;
    }
    finish(cx);
    cx.default_global::<Composer>().field = Some(field);
    follow(cx);
}

/// 選んでいるキーボードのエンジンに合わせる。変わっていれば、変換中の文字列を確定してから切り替える。
pub(super) fn follow(cx: &mut App) {
    os::relabel(cx);
    let Some(field) = cx.default_global::<Composer>().field.clone() else {
        return;
    };
    let chosen = catalog::keyboards(cx)
        .current()
        .and_then(|k| k.engine.clone());
    let composer = cx.default_global::<Composer>();
    let converting = !composer.state.preedit.is_empty() || !composer.pending.is_empty();
    // OS の入力欄は、ウィンドウを切り替える間は一時的に無くなる。その間に変換を終えない。
    let keeps = field.is_os() && converting && composer.engine == chosen;
    // 打った字を覚えない欄との間を移ったら、入力を始めなおす。
    let private = match field.is_os() {
        true => os::private(cx),
        false => Some(false),
    };
    let moved = private.is_some_and(|p| p != cx.default_global::<Composer>().private);
    let engine = match field.is_os() {
        _ if keeps && !moved => return,
        true => chosen.filter(|_| os::converts(cx)),
        false => chosen.filter(|_| !field.secret),
    };
    if cx.default_global::<Composer>().engine == engine && !moved {
        return;
    }
    finish(cx);
    let composer = cx.default_global::<Composer>();
    composer.field = Some(field);
    composer.engine = engine.clone();
    composer.private = private.unwrap_or(composer.private);
    if let Some(engine) = engine {
        composer.session += 1;
        let (session, private) = (composer.session, composer.private);
        let begin = Command::Begin {
            session,
            engine,
            private,
        };
        send(begin, cx);
    }
}

/// キーボードの項目を替えた。エンジンが同じ項目へ替えても、変換中の文字列を確定してから入力を始めなおす。別の配列で打った字が、
/// 前の変換に加わらないようにする。
pub(super) fn switched(cx: &mut App) {
    let field = cx.default_global::<Composer>().field.clone();
    finish(cx);
    cx.default_global::<Composer>().field = field;
    follow(cx);
}

/// 入力を終える。変換中の文字列は、打っていた入力欄へそのまま入れる（欄が無くなっていれば捨てる）。結果を待っているキー入力が
/// あれば、届いてから入れる（[`Leaving`]）。
pub(super) fn finish(cx: &mut App) {
    end(false, cx);
}

/// 入力を終える。`closing` なら、入力欄の画面が閉じるところなので、変換中の文字列を後から入れずに、終えた入力
/// （[`Leaving`]）として残す（[`closing`] がすぐに入れる）。
fn end(closing: bool, cx: &mut App) {
    let Some(composer) = cx.try_global::<Composer>() else {
        return;
    };
    if composer.field.is_none() {
        return;
    }
    let composer = cx.global_mut::<Composer>();
    let Some(field) = composer.field.take() else {
        return;
    };
    composer.blink = None;
    let state = std::mem::take(&mut composer.state);
    let mut pending = std::mem::take(&mut composer.pending);
    let text = state.text();
    if composer.engine.take().is_some() {
        // 変換中なら、エンジンが後から変えた結果（キー入力の結果とは別に届く）が、まだ届いていないことがある。入力を終えたと
        // エンジンが答えるまで待ち、その前に届いた結果を元の欄へ入れる。
        composer.serial += 1;
        let serial = composer.serial;
        // 変換中の文字列が無く候補だけが出ているときも、エンジンは後から確定することがある（ワーカーは、状態が空でない
        // 間は結果を受け取り続ける）。
        let waiting = !pending.is_empty() || state != State::default();
        let kept = waiting || (closing && !text.is_empty());
        if kept {
            if waiting {
                pending.push_back((serial, None));
            }
            composer.leaving.push(Leaving {
                session: composer.session,
                field: field.clone(),
                pending,
                state,
                after: Vec::new(),
            });
        }
        // 届いていない結果が、後の入力に混ざらないようにする。
        composer.session += 1;
        send(Command::End { serial }, cx);
        if kept {
            if !closing {
                refresh_field(&field, cx);
            }
            return;
        }
    }
    if !closing {
        refresh_field(&field, cx);
    }
    if !text.is_empty() {
        // 呼び出し元がその画面を更新している途中のことがあるので、終わってから入れる。
        cx.defer(move |cx| {
            let _ = insert(&field, text, cx);
        });
    }
}

/// 入力を終えた欄を再描画する（カーソルと変換中の文字列を消す）。
fn refresh_field(field: &Field, cx: &mut App) {
    panels::redraw(field.panel, cx);
    let field = field.clone();
    cx.defer(move |cx| field.refresh(cx));
}

/// 打ったキーを処理する。変換するキーボードならエンジンに渡し（結果は [`event`] に届く）、そうでなければ入力欄へ渡す。
pub(super) fn press(field: &Field, input: KeyboardInput, cx: &mut App) -> Result<(), String> {
    follow(cx);
    let composer = cx.default_global::<Composer>();
    let own = composer.field.as_ref().is_some_and(|f| f.same(field));
    if !own || composer.engine.is_none() {
        let waits = composer.leaving.iter().any(|l| l.field.same(field));
        if !waits {
            return type_stroke(field, input, cx);
        }
        // 前の入力の結果を待つ間も、直接打つときと同じく、欄にフォーカスが無ければ受けない。
        if !has_focus(field, cx)? {
            return Err(UNFOCUSED.into());
        }
        let composer = cx.global_mut::<Composer>();
        let mut leaving = composer.leaving.iter_mut().rev();
        if let Some(l) = leaving.find(|l| l.field.same(field)) {
            l.after.push(input);
        }
        return Ok(());
    }
    let Some(keysym) = keysym_of(&input.stroke) else {
        return Ok(());
    };
    composer.serial += 1;
    let key = Key {
        keysym,
        shift: input.stroke.shift,
        control: input.stroke.control,
        alt: input.stroke.alt,
        super_key: input.stroke.super_key,
        serial: composer.serial,
    };
    composer.pending.push_back((key.serial, Some(input)));
    send(Command::Key(key), cx);
    Ok(())
}

/// キー入力の keysym。文字の出るキーは、入力した文字（デッドキーの合成の結果を含む）にする。
fn keysym_of(stroke: &Stroke) -> Option<u32> {
    let mut text = stroke.text.chars();
    match (text.next(), text.next()) {
        (Some(c), None) if !c.is_control() && !stroke.shortcut() => Some(keysym::of_char(c)),
        _ => stroke.symbols.first().map(|s| s.0),
    }
}

/// 候補を選ぶ。`candidate` は、押したボタンが表示していた候補。結果を待っている要求があるか、今の一覧の同じ位置が別の候補なら、
/// 見えていた一覧は古いので選ばない。ワーカーも、届いた時点の一覧で同じように確認する。選んだかを返す。
pub(super) fn select(index: usize, candidate: String, cx: &mut App) -> bool {
    let composer = cx.default_global::<Composer>();
    if !composer.pending.is_empty() || composer.state.candidates.get(index) != Some(&candidate) {
        return false;
    }
    composer.serial += 1;
    let serial = composer.serial;
    composer.pending.push_back((serial, None));
    send(
        Command::Select {
            index,
            candidate,
            serial,
        },
        cx,
    );
    true
}

/// 候補の続きを読む。
pub(super) fn more(cx: &mut App) {
    send(Command::More, cx);
}

/// 変換エンジンの結果が届いた（`ui` の `Nyaw` が呼ぶ）。
pub fn event(event: Event, cx: &mut App) {
    let update = match event {
        Event::Engines(engines) => {
            cx.default_global::<Composer>().engines = Some(engines.into());
            // 一覧を出している画面（設定、地球儀の一覧）を再描画する。
            cx.refresh_windows();
            return;
        }
        // 後に送った消去の結果で上書きする。前の消去の失敗が後から届いても、次の成功で表示が消える。
        Event::Forgot { failed } => {
            cx.default_global::<Composer>().forget_failed = failed;
            cx.refresh_windows();
            return;
        }
        Event::Settings(settings) => {
            let composer = cx.default_global::<Composer>();
            composer.settings_waiting = composer.settings_waiting.saturating_sub(1);
            composer.settings_answered += 1;
            if let Some((edit, answer)) = &mut composer.kept
                && *edit == composer.settings_answered
            {
                *answer = Some(settings.clone());
            }
            composer.settings.insert(settings.engine.clone(), settings);
            cx.refresh_windows();
            return;
        }
        Event::Mode(mode) => {
            cx.default_global::<Composer>().mode = mode;
            os::relabel(cx);
            cx.refresh_windows();
            return;
        }
        Event::Update(update) => update,
    };
    let composer = cx.default_global::<Composer>();
    let left = |l: &Leaving| l.session == update.session;
    if let Some(i) = composer.leaving.iter().position(left) {
        leaving_event(i, update, cx);
        return;
    }
    if update.session != composer.session || composer.engine.is_none() {
        return;
    }
    let Some(field) = composer.field.clone() else {
        return;
    };
    let unused = answered(&mut composer.pending, &update);
    composer.state = update.state;
    let state = field.is_os().then(|| composer.state.clone());
    let inserted = match update.commit.is_empty() {
        true => Ok(()),
        false => insert(&field, update.commit, cx),
    };
    if let Some(state) = state {
        os::show(field.panel, &state, cx);
    }
    let typed = unused.map_or(Ok(()), |input| type_stroke(&field, input, cx));
    let routing = cx.default_global::<super::InputRouting>();
    routing.error = inserted.and(typed).err();
    let keyboard = routing.active.and_then(|s| s.panel);
    for panel in keyboard.into_iter().chain([field.panel]) {
        panels::redraw(panel, cx);
    }
    // 入力欄がキャッシュした子のビューにあっても、変換中の文字列を再描画する。
    field.refresh(cx);
}

/// 画面 `panel` が閉じる。その画面の欄で結果を待っている入力は、待たずに今の文字列を入れ、後に行ったキー入力も押す（閉じた後では
/// 入れられないので、閉じる前に打った Enter などを失わないようにする）。後から届く結果は捨てる。
pub(super) fn closing(panel: PanelId, cx: &mut App) {
    let Some(composer) = cx.try_global::<Composer>() else {
        return;
    };
    // 閉じる画面の欄で打っている入力は、ここで終える。後から入れるのでは、欄が無くなっている。
    if composer.field.as_ref().is_some_and(|f| f.panel == panel) {
        end(true, cx);
    }
    let composer = cx.global_mut::<Composer>();
    let (closing, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut composer.leaving)
        .into_iter()
        .partition(|l| l.field.panel == panel);
    composer.leaving = rest;
    for leaving in closing {
        let Place::Window(window, _) = leaving.field.place else {
            // 打つ相手のパネルが無くなるので、後に打ったもののうち入れられるのは文字だけである。
            let after = leaving.after.iter().map(|i| &i.stroke);
            let typed = after.filter_map(os::text).collect::<String>();
            os::deliver(leaving.state.text() + &typed, cx);
            continue;
        };
        // 画面を閉じたことは、その画面を再描画している最中にも分かる。そのときはウィンドウを借りられないので、同じ再描画の
        // 中で閉じる前に [`closed_in`] で入れる。
        let mut waiting = Some(leaving);
        let _ = cx.update_window(window, |_, window, cx| {
            deliver(waiting.take().unwrap(), window, cx)
        });
        // 借りられないのが、ウィンドウがもう無いからなら、再描画も来ないので残さない。
        if let Some(leaving) = waiting
            && cx.windows().contains(&window)
        {
            cx.global_mut::<Composer>().closed.push(leaving);
        }
    }
    os::release(cx);
}

/// 画面 `panel` を再描画する途中で、閉じる画面の欄へまだ入れていないものを、ウィンドウ `window` で入れる。
pub(super) fn closed_in(panel: PanelId, window: &mut Window, cx: &mut App) {
    let Some(composer) = cx.try_global::<Composer>() else {
        return;
    };
    if composer.closed.iter().all(|l| l.field.panel != panel) {
        return;
    }
    let composer = cx.global_mut::<Composer>();
    let (closed, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut composer.closed)
        .into_iter()
        .partition(|l| l.field.panel == panel);
    composer.closed = rest;
    for leaving in closed {
        deliver(leaving, window, cx);
    }
}

/// 閉じる画面の欄へ、終えた入力の今の文字列と、後に行ったキー入力を入れる。
fn deliver(leaving: Leaving, window: &mut Window, cx: &mut App) {
    let text = leaving.state.text();
    if !text.is_empty() {
        let key = Keystroke {
            key_char: Some(text),
            ..Keystroke::default()
        };
        let _ = dispatch_in(&leaving.field, key, true, window, cx);
    }
    for KeyboardInput { stroke, .. } in leaving.after {
        if !stroke.composing {
            let _ = dispatch_in(
                &leaving.field,
                gpui_key(&stroke),
                !stroke.shortcut(),
                window,
                cx,
            );
        }
    }
}

/// 終えた入力（`leaving` の `i` 番目）の結果が届いた。欄が無くなっていれば捨てる。
fn leaving_event(i: usize, update: Update, cx: &mut App) {
    let leaving = &mut cx.global_mut::<Composer>().leaving;
    let unused = answered(&mut leaving[i].pending, &update);
    // 入力を終えたという答えは状態を持たないので、前に届いた状態を確定する。
    if !update.ended {
        leaving[i].state = update.state;
    }
    let field = leaving[i].field.clone();
    let done = leaving[i].pending.is_empty();
    let (rest, after) = match done {
        true => {
            let done = leaving.remove(i);
            (done.state.text(), done.after)
        }
        false => Default::default(),
    };
    let press = |input: KeyboardInput, cx: &mut App| {
        if field.is_os() {
            os::type_input(field.panel, input, cx);
        } else if !input.stroke.composing {
            let character = !input.stroke.shortcut();
            let _ = dispatch_to(&field, gpui_key(&input.stroke), character, cx);
        }
    };
    if !update.commit.is_empty() {
        let _ = insert(&field, update.commit, cx);
    }
    if let Some(input) = unused {
        press(input, cx);
    }
    if !rest.is_empty() {
        let _ = insert(&field, rest, cx);
    }
    for input in after {
        press(input, cx);
    }
    // 入力を終えた欄は、確定した字が無くても再描画する（変換中かどうかで変わる表示がある。辞書の「登録」など）。
    if done {
        field.refresh(cx);
        os::release(cx);
    }
}

/// 欄にフォーカスが無い（ほかの欄へ移った）ときの理由。
const UNFOCUSED: &str = "Input field no longer has focus";

/// 入力欄 `field` に、今フォーカスがあるか。
fn has_focus(field: &Field, cx: &mut App) -> Result<bool, String> {
    let Place::Window(window, focus) = &field.place else {
        return Ok(true);
    };
    cx.update_window(*window, |_, window, cx| {
        window.focused(cx).as_ref() == Some(focus)
    })
    .map_err(|e| e.to_string())
}

/// 欄 `focus` が、キー入力の宛先になる画面にあるか。キー入力の配送と同じく、変わったところがあれば先に再描画する。
fn is_rendered(focus: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    if window.is_dirty() {
        window.draw(cx).clear(cx);
    }
    focus.is_rendered(window)
}

/// キー入力を、入力欄のキー押下にする。
fn type_stroke(field: &Field, input: KeyboardInput, cx: &mut App) -> Result<(), String> {
    let Place::Window(window, focus) = &field.place else {
        os::type_input(field.panel, input, cx);
        return Ok(());
    };
    let stroke = input.stroke;
    if stroke.composing {
        return Ok(());
    }
    cx.update_window(*window, |_, window, cx| {
        if window.focused(cx).as_ref() != Some(focus) {
            return Err(UNFOCUSED.into());
        }
        if !is_rendered(focus, window, cx) {
            return Err(GONE.into());
        }
        dispatch(gpui_key(&stroke), !stroke.shortcut(), window, cx);
        Ok(())
    })
    .map_err(|e| e.to_string())?
}

/// 文字列 `text` を入力欄へ入れる。キーの名前は空にする（`enter` と打って確定しても、Enter キーと取り違えない）。
fn insert(field: &Field, text: String, cx: &mut App) -> Result<(), String> {
    if field.is_os() {
        os::commit(field.panel, text, cx);
        return Ok(());
    }
    let key = Keystroke {
        key_char: Some(text),
        ..Keystroke::default()
    };
    dispatch_to(field, key, true, cx)
}

/// 入力欄が画面から消えた（プラグインが欄を取り除いたなど）。消えた欄へ送ると、キー入力はウィンドウのルートに届く。
const GONE: &str = "Input field no longer exists";

/// フォーカスがほかの欄にあっても、入力欄 `field` でキー `key` を押す。欄が画面から消えていれば押さない。
fn dispatch_to(field: &Field, key: Keystroke, character: bool, cx: &mut App) -> Result<(), String> {
    let Place::Window(window, _) = field.place else {
        return Err(GONE.into());
    };
    cx.update_window(window, |_, window, cx| {
        dispatch_in(field, key, character, window, cx)
    })
    .map_err(|e| e.to_string())?
}

/// [`dispatch_to`] を、入力欄 `field` のあるウィンドウ `window` で行う。
fn dispatch_in(
    field: &Field,
    key: Keystroke,
    character: bool,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    // 入力欄を移った後に前の欄へ入れるときは、入れる間だけフォーカスを戻す。フォーカスを移すと再描画することになるので、
    // 移してから、キー入力の配送と同じ再描画した画面で欄を探す。
    let Some(focus) = field.focus() else {
        return Err(GONE.into());
    };
    let now = window.focused(cx);
    window.focus(focus, cx);
    let rendered = is_rendered(focus, window, cx);
    if rendered {
        dispatch(key, character, window, cx);
    }
    match now {
        Some(now) if now != *focus => window.focus(&now, cx),
        None if !rendered => window.blur(cx),
        _ => {}
    }
    match rendered {
        true => Ok(()),
        false => Err(GONE.to_string()),
    }
}

fn dispatch(keystroke: Keystroke, character: bool, window: &mut Window, cx: &mut App) {
    let down = KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: character,
    };
    window.dispatch_event(PlatformInput::KeyDown(down), cx);
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    window.refresh();
}

/// 変換中の文字列 `state` を `text` の後ろに続け、文節ごとの見た目を返す。
///
/// - 変換する前の字（どの文節も変換の対象でないとき）: 薄い背景と細い下線。
/// - 変換した後の、対象でない文節: 細い下線だけ。
/// - 変換の対象の文節: アクセントの色の背景と太い下線。エンジンが候補の一覧を開いている間（[`State::listing`]）は、
///   背景を濃くする。
fn preedit_highlights(
    theme: &design::Theme,
    text: &mut String,
    state: Option<&State>,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let Some(state) = state else {
        return Vec::new();
    };
    let converting = state.preedit.iter().any(|s| s.focused);
    let mut highlights = Vec::new();
    for segment in &state.preedit {
        let start = text.len();
        text.push_str(&segment.text);
        let (thickness, line, background) = match (segment.focused, converting) {
            (true, _) => {
                let background = match state.listing {
                    true => theme.accent_bg_active,
                    false => theme.accent_bg,
                };
                (3., theme.accent_solid, Some(background))
            }
            (false, true) => (1., theme.neutral_text, None),
            (false, false) => (1., theme.neutral_text, Some(theme.neutral_bg_active)),
        };
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: px(thickness),
                color: Some(rgba(line).into()),
                wavy: false,
            }),
            background_color: background.map(|b| rgba(b).into()),
            ..HighlightStyle::default()
        };
        highlights.push((start..text.len(), style));
    }
    highlights
}

/// カーソルの点滅で点灯を保つ時間。
const BLINK_HOLD_ON: Duration = Duration::from_millis(450);
/// カーソルの点滅のフェード（消える・現れるそれぞれ）。
const BLINK_FADE: design::animation::Curve = design::animation::Curve::new(
    design::animation::duration_ms::QUICK,
    design::animation::Ease::InOutCubic,
);
/// カーソルの点滅で消灯を保つ時間。
const BLINK_HOLD_OFF: Duration = Duration::from_millis(300);

/// カーソルの点滅の1周期。
fn blink_period() -> Duration {
    let fade = Duration::from_millis(BLINK_FADE.duration_ms());
    BLINK_HOLD_ON + fade + BLINK_HOLD_OFF + fade
}

/// 起点から `elapsed` 経った時点のカーソルの不透明度（0..=1）と、次の変化までの待ち時間（フェード中は `None`）。
fn caret_blink(elapsed: Duration) -> (f32, Option<Duration>) {
    let fade = Duration::from_millis(BLINK_FADE.duration_ms());
    let fade_out_end = BLINK_HOLD_ON + fade;
    let hold_off_end = fade_out_end + BLINK_HOLD_OFF;
    let period = blink_period();
    let phase = Duration::from_nanos((elapsed.as_nanos() % period.as_nanos()) as u64);
    if phase < BLINK_HOLD_ON {
        (1.0, Some(BLINK_HOLD_ON - phase))
    } else if phase < fade_out_end {
        (
            1.0 - BLINK_FADE.ease(BLINK_FADE.progress(phase - BLINK_HOLD_ON)),
            None,
        )
    } else if phase < hold_off_end {
        (0.0, Some(hold_off_end - phase))
    } else {
        (
            BLINK_FADE.ease(BLINK_FADE.progress(phase - hold_off_end)),
            None,
        )
    }
}

/// 省略して描いた字 `shown` での、元の字 `text` の位置 `at`。入力中の欄は頭を省いて末尾（打っているところ）を見せる
/// ので、末尾からの距離で数える。省いた部分にあるときは、頭の省略記号の直後に置く。
fn shown_caret(text: &str, at: usize, shown: &str) -> usize {
    if shown == text {
        return at;
    }
    let head = if shown.starts_with(ELLIPSIS) {
        ELLIPSIS.len_utf8()
    } else {
        0
    };
    shown
        .len()
        .saturating_sub(text.len() - at)
        .max(head)
        .min(shown.len())
}

/// 入力欄からあふれた字を省いたところに出す記号（GPUI の `truncate` と同じ）。
const ELLIPSIS: char = '…';

/// 入力欄の文字。値の後ろに変換中の文字列を続け、変換の前と後、変換の対象の文節、候補を選んでいる間を、背景と下線で
/// 判別できるようにする（[`preedit_highlights`]）。フォーカスのある欄には点滅するカーソルを描く（動きを止める設定では
/// 点滅せず常に表示する）。どちらも無ければ案内を薄く出す。1行に収め、あふれた分は省略する（打っている間は頭を省いて
/// カーソルのある末尾を見せる。[`FieldText::wrap`] で折り返す）。
#[derive(IntoElement)]
pub struct FieldText {
    value: SharedString,
    hint: SharedString,
    focus: Option<FocusHandle>,
    wrap: bool,
    secret: Option<bool>,
    theme: Option<design::Theme>,
}

/// 入力欄 `focus` の値 `value` と、空のときの案内 `hint` を出す（[`FieldText`]）。
pub fn field_text(
    value: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    focus: Option<&FocusHandle>,
) -> FieldText {
    FieldText {
        value: value.into(),
        hint: hint.into(),
        focus: focus.cloned(),
        wrap: false,
        secret: None,
        theme: None,
    }
}

impl FieldText {
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// アプリ全体と違うテーマで描く欄の、そのテーマ。
    pub fn theme(mut self, theme: &design::Theme) -> Self {
        self.theme = Some(*theme);
        self
    }

    /// 伏せる欄かどうか。入力中に替わったら、その後のキー入力に反映する（伏せる欄の字は変換エンジンに渡さない）。
    pub fn secret(mut self, secret: bool) -> Self {
        self.secret = Some(secret);
        self
    }
}

impl RenderOnce for FieldText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| design::Theme::current(cx));
        let current = cx.try_global::<Composer>().and_then(|c| c.field.as_ref());
        let shows = |f: &Field| f.focus().is_some() && f.focus() == self.focus.as_ref();
        if let Some(secret) = self.secret
            && current.is_some_and(|f| shows(f) && f.secret != secret)
        {
            if let Some(field) = &mut cx.global_mut::<Composer>().field {
                field.secret = secret;
            }
            follow(cx);
        }
        let composing = cx
            .try_global::<Composer>()
            .filter(|c| c.field.as_ref().is_some_and(shows));
        let active =
            composing.is_some() && self.focus.as_ref().is_some_and(|f| f.is_focused(window));
        let mut text = self.value.to_string();
        let state = composing.map(|c| &c.state);
        let preedit = state.map_or(&[][..], |s| &s.preedit[..]);
        let highlights = preedit_highlights(&theme, &mut text, state);
        // 変換中はエンジンが示す位置（無ければ変換中の字の終わり。文節を変換している間は字の途中にあるときだけ）に、
        // 変換していないときは入力欄の値の終わり（空なら先頭）にカーソルを置く。
        let converting = preedit.iter().any(|s| s.focused);
        let caret = active
            .then(|| {
                if !preedit.is_empty() {
                    let (start, len) = (self.value.len(), text.len() - self.value.len());
                    let at = state.and_then(|s| s.cursor).unwrap_or(len).min(len);
                    (!converting || at < len).then_some(start + at)
                } else {
                    Some(text.len())
                }
            })
            .flatten();
        // 離れた欄と、カーソルを描かない間（文節の変換中に末尾へ移ったとき）の点滅の起点は捨て、再び描くときに頭から
        // 点滅させる（離れた欄が再描画されないときは `seen` で判別する）。
        if (!active || caret.is_none())
            && let Some(focus) = self.focus.as_ref()
            && cx.has_global::<Composer>()
        {
            let composer = cx.global_mut::<Composer>();
            if composer.blink.as_ref().is_some_and(|b| b.focus == *focus) {
                composer.blink = None;
            }
        }
        let alpha = caret.map_or(0.0, |at| {
            if !design::drive::animated(cx) {
                return 1.0;
            }
            let now = design::drive::now();
            let focus = self.focus.as_ref().expect("active caret requires focus");
            let composer = cx.global_mut::<Composer>();
            let since = match &mut composer.blink {
                Some(b)
                    if b.focus == *focus
                        && b.at == at
                        && b.text == text
                        && now.saturating_duration_since(b.seen) <= blink_period() =>
                {
                    b.seen = now;
                    b.since
                }
                blink => {
                    *blink = Some(Blink {
                        focus: focus.clone(),
                        text: text.clone(),
                        at,
                        since: now,
                        seen: now,
                    });
                    now
                }
            };
            let (alpha, wait) = caret_blink(now.saturating_duration_since(since));
            match wait {
                Some(rest) => design::drive::draw_at(now + rest, window, cx),
                None => design::drive::keep_drawing_decor(window, cx),
            }
            alpha
        });
        let empty = text.is_empty();
        // 打っている欄は、あふれたら頭を省いて末尾を見せる（カーソルは末尾からの距離で置く。[`shown_caret`]）。
        let tail = active && !empty && !self.wrap;
        let text: SharedString = if empty { self.hint } else { text.into() };
        let original = text.clone();
        let styled = gpui::StyledText::new(text).with_highlights(highlights);
        let layout = styled.layout().clone();
        let mut color: gpui::Hsla = rgba(theme.accent_solid).into();
        color.a *= alpha;
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .when(!self.wrap && !tail, |d| d.truncate())
            .when(tail, |d| {
                d.overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
            })
            .when(empty, |d| d.text_color(rgba(theme.neutral_text_low)))
            .child(styled)
            .children(caret.filter(|_| alpha > 0.0).map(|at| {
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let at = if empty {
                            at
                        } else {
                            shown_caret(&original, at, &layout.text())
                        };
                        if let Some(mut origin) = layout.position_for_index(at) {
                            // 字が欄の幅いっぱいでも、末尾のカーソルが切り取られないよう欄の内側に収める。
                            let width = px(2.);
                            origin.x = origin.x.min(bounds.right() - width).max(bounds.left());
                            let size = gpui::size(width, layout.line_height());
                            window.paint_quad(gpui::fill(gpui::Bounds::new(origin, size), color));
                        }
                    },
                )
                .absolute()
                .size_full()
            }))
    }
}

#[cfg(test)]
mod tests;
