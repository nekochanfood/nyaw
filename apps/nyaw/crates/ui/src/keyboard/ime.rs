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
        ime::{Command, Edit, Engine, Event, Key, Mode, Segment, Settings, State, Update, keysym},
        keyboard::Stroke,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

/// キーボードで打っている入力欄。
#[derive(Clone)]
pub(super) struct Field {
    pub(super) panel: PanelId,
    pub(super) window: AnyWindowHandle,
    pub(super) focus: FocusHandle,
    /// パスワードなどの欄。打った字を変換エンジンに渡さない（候補に出さず、学習もさせない）。
    pub(super) secret: bool,
}

/// 結果を待っている依頼の番号と、打鍵ならその入力（候補の選択では `None`）。
type Pending = VecDeque<(u64, Option<KeyboardInput>)>;

#[derive(Default)]
struct Composer {
    /// 使えるエンジン。調べ終えるまでは `None`。
    engines: Option<Rc<[Engine]>>,
    asked: bool,
    field: Option<Field>,
    /// 今の入力を始めたエンジン。変換しないキーボードでは `None`。
    engine: Option<String>,
    /// 今の入力を、12 キーから打っている（[`Command::Begin`] の `pad`）。
    pad: bool,
    /// 12 キーの英字か数字の面で、変換せずに打っている。
    direct: bool,
    /// 12 キーで、まだ打たずに見せている字と、決まったときに打つ入力（[`hold`]）。
    held: Option<(String, Option<KeyboardInput>)>,
    /// 最後の一続きの入力のうち、状態を見せない打鍵の番号（[`KeyboardInput::more`]）。
    quiet: std::ops::Range<u64>,
    /// 打鍵とは別に、変換中の文字列が替わった回数（候補の選択、入力の終わり）。12 キーが、直前に打った字を忘れるのに使う。
    breaks: u64,
    /// 入力を始めるたびに増やす番号。違う番号の結果は、前の入力のものなので捨てる。
    session: u64,
    serial: u64,
    /// エンジンに渡して、まだ結果の届いていない打鍵と候補の選択。
    pending: Pending,
    state: State,
    /// 入力モード。使っているエンジンにモードが無ければ `None`。
    mode: Option<Mode>,
    /// 終えた入力のうち、まだ結果の届いていない依頼があるもの。
    leaving: Vec<Leaving>,
    forget_failed: bool,
    /// 設定の画面を開いている変換エンジンの設定（エンジンごとに、最後に届いたもの）。設定の画面が 2 つ開いていても、
    /// 後に開いた画面の結果が、先の画面のエンジンの結果を消さない。
    settings: HashMap<String, Settings>,
    /// 送った設定の問い合わせと変更のうち、結果がまだ届いていないものの数。
    settings_waiting: usize,
    /// 送った設定の問い合わせと変更の数と、結果が届いた数。結果は送った順に届く。
    settings_sent: u64,
    settings_answered: u64,
    /// 結果を残しておく変更の番号（[`edit_engine`] が返す）と、届いた結果。後の変更の結果で上書きされない。
    kept: Option<(u64, Option<Settings>)>,
    /// 閉じる画面の欄へ入れるもののうち、その画面を描き直している最中で入れられなかったもの。[`closed_in`] で入れる。
    closed: Vec<Leaving>,
}
impl gpui::Global for Composer {}

/// 結果を待たずに終えた入力。届いた結果を元の入力欄へ入れ、すべて届いたら（[`Command::End`] への答えまで）、変換中の
/// 文字列も確定する。
struct Leaving {
    session: u64,
    field: Field,
    pending: Pending,
    state: State,
    /// 終えた後に、変換せずに同じ欄へ打った打鍵。打った順に入るように、結果が揃ってから押す。
    after: Vec<Stroke>,
}

/// 結果 `update` の依頼までを、待っている依頼から除く。使われなかった打鍵があれば返す。
fn answered(pending: &mut Pending, update: &Update) -> Option<KeyboardInput> {
    let at = pending.iter().position(|(s, _)| Some(*s) == update.unused);
    let unused = at.and_then(|i| pending.remove(i)?.1);
    // 結果は依頼した順に届く。
    pending.retain(|(s, _)| update.serial.is_none_or(|serial| *s > serial));
    unused
}

fn send(command: Command, cx: &mut App) {
    crate::request(Request::Ime(command), cx);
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

/// エンジンを使うのをやめさせる依頼 `command` を送る。打っている入力欄があれば、確定してから変換を始め直す。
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

/// 番号 `edit` の変更（[`edit_engine`]）の結果を、後の変更の結果とは別に残す。残すのは最後に頼んだ 1 つだけ。
pub fn keep_engine_answer(edit: u64, cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    // 結果が先に届いていることは無い（同じ処理の中で、届いた結果を受け取るより前に頼む）。
    composer.kept = (edit > composer.settings_answered).then_some((edit, None));
}

/// [`keep_engine_answer`] で残した、番号 `edit` の変更の結果。まだ届いていなければ `None`。
pub fn engine_answer(edit: u64, cx: &App) -> Option<&Settings> {
    let (kept, answer) = cx.try_global::<Composer>()?.kept.as_ref()?;
    answer.as_ref().filter(|_| *kept == edit)
}

/// 番号 `edit` の変更（[`edit_engine`]）の結果が届いた。結果は頼んだ順に届く。
pub fn engine_answered(edit: u64, cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_none_or(|c| c.settings_answered >= edit)
}

/// 送った設定の問い合わせと変更の結果が、すべて届いた（[`engine_settings`] が最後の変更を反映している）。
pub fn engine_settings_settled(cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_none_or(|c| c.settings_waiting == 0)
}

/// 入力欄の文字列がまだ決まっていない（変換中の文字列か、結果を待っている打鍵がある）。
pub fn composing(cx: &App) -> bool {
    cx.try_global::<Composer>().is_some_and(|c| {
        !c.state.preedit.is_empty()
            || !c.pending.is_empty()
            || !c.leaving.is_empty()
            || c.held.is_some()
    })
}

/// 送った打鍵か候補の選択の結果を、まだ待っている（待っている間は、候補を押しても選ばない）。
pub fn awaiting(cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_some_and(|c| !c.pending.is_empty())
}

/// 前の [`forget_learned`] で、学習した内容を消せなかった。
pub fn forget_failed(cx: &App) -> bool {
    cx.try_global::<Composer>().is_some_and(|c| c.forget_failed)
}

/// 候補欄に出している候補。
pub fn candidates(cx: &App) -> Vec<String> {
    state(cx).map_or_else(Vec::new, |s| s.candidates.clone())
}

/// 変換の状態（候補欄と、変換を確かめる試験が読む）。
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

/// 今の入力のモード（全角/半角のキーの刻印に出す）。変換しないキーボードと、モードの無いエンジンでは `None`。
pub(super) fn mode(cx: &App) -> Option<Mode> {
    let composer = cx.try_global::<Composer>()?;
    composer.engine.as_ref().and(composer.mode)
}

/// 入力欄 `field` を選んだ。変換中の欄を選びなおしたときは、変換を続ける（結果を待っている打鍵があるときも）。
pub(super) fn focus(field: Field, cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    let key = |f: &Field| (f.focus.clone(), f.secret);
    let same = composer.field.as_ref().map(key) == Some(key(&field));
    if same && !(composer.state.preedit.is_empty() && composer.pending.is_empty()) {
        return;
    }
    finish(cx);
    cx.default_global::<Composer>().field = Some(field);
    follow(cx);
}

/// 選んでいるキーボードのエンジンに合わせる。変わっていれば、変換中の文字列を確定してから切り替える。
pub(super) fn follow(cx: &mut App) {
    let Some(field) = cx.default_global::<Composer>().field.clone() else {
        return;
    };
    let keyboards = catalog::keyboards(cx);
    let keyboard = keyboards.current();
    let pad = keyboard.is_some_and(catalog::is_twelve_key);
    let composer = cx.default_global::<Composer>();
    let engine = match field.secret || (pad && composer.direct) {
        true => None,
        false => keyboard.and_then(|k| k.engine.clone()),
    };
    if (&composer.engine, composer.pad) == (&engine, pad) {
        return;
    }
    finish(cx);
    let composer = cx.default_global::<Composer>();
    composer.field = Some(field);
    (composer.engine, composer.pad) = (engine.clone(), pad);
    if let Some(engine) = engine {
        composer.session += 1;
        let session = composer.session;
        send(
            Command::Begin {
                session,
                engine,
                pad,
            },
            cx,
        );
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

/// 入力を終える。変換中の文字列は、打っていた入力欄へそのまま入れる（欄が無くなっていれば捨てる）。結果を待っている打鍵が
/// あれば、届いてから入れる（[`Leaving`]）。
pub(super) fn finish(cx: &mut App) {
    end(false, cx);
}

/// 入力を終える。`closing` なら、入力欄の画面が閉じるところなので、変換中の文字列を後から入れずに、終えた入力
/// （[`Leaving`]）として残す（[`closing`] がすぐに入れる）。
fn end(closing: bool, cx: &mut App) {
    // 見せているだけの字も、打ってから終える。
    release(cx);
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
    composer.breaks += 1;
    let state = std::mem::take(&mut composer.state);
    let mut pending = std::mem::take(&mut composer.pending);
    let text = state.text();
    if composer.engine.take().is_some() {
        // 変換中なら、エンジンが後から変えた結果（打鍵の結果とは別に届く）が、まだ届いていないことがある。入力を終えたと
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
        if waiting {
            // 変換中の文字列は、欄からいったん消える。
            let window = field.window;
            cx.defer(move |cx| {
                let _ = cx.update_window(window, |_, window, _| window.refresh());
            });
        }
        if kept {
            return;
        }
    }
    if !text.is_empty() {
        // 呼び出し元がその画面を更新している途中のことがあるので、終わってから入れる。
        cx.defer(move |cx| {
            let _ = insert(&field, text, cx);
        });
    }
}

/// 打ったキーを処理する。変換するキーボードならエンジンに渡し（結果は [`event`] に届く）、そうでなければ入力欄へ渡す。
pub(super) fn press(field: &Field, input: KeyboardInput, cx: &mut App) -> Result<(), String> {
    follow(cx);
    release(cx);
    enter(field, input, cx)
}

/// [`press`] のうち、始めている入力のまま打つところ。
fn enter(field: &Field, input: KeyboardInput, cx: &mut App) -> Result<(), String> {
    let composer = cx.default_global::<Composer>();
    let own = composer.field.as_ref().map(|f| &f.focus) == Some(&field.focus);
    if !own || composer.engine.is_none() {
        let waits = composer
            .leaving
            .iter()
            .any(|l| l.field.focus == field.focus);
        if !waits {
            return type_stroke(field, &input.stroke, cx);
        }
        // 前の入力の結果を待つ間も、直接打つときと同じく、欄にフォーカスが無ければ受けない。
        if !has_focus(field, cx)? {
            return Err(UNFOCUSED.into());
        }
        let composer = cx.global_mut::<Composer>();
        let mut leaving = composer.leaving.iter_mut().rev();
        if let Some(l) = leaving.find(|l| l.field.focus == field.focus) {
            l.after.push(input.stroke);
        }
        return Ok(());
    }
    let keys: Vec<u32> = match input.keys.is_empty() {
        true => keysym_of(&input.stroke).into_iter().collect(),
        false => input.keys.clone(),
    };
    // 前の入力から続いていなければ、新しい一続きを始める。
    let first = composer.serial + 1;
    if composer.quiet.end != first {
        composer.quiet.start = first;
    }
    composer.quiet.end = first + (keys.len() - usize::from(!input.more && !keys.is_empty())) as u64;
    let shift = |keysym: u32| match input.keys.is_empty() {
        true => input.stroke.shift,
        false => char::from_u32(keysym).is_some_and(|c| c.is_ascii_uppercase()),
    };
    let last = keys.len().saturating_sub(1);
    let mut sent = Vec::new();
    for (i, (keysym, serial)) in keys.into_iter().zip(first..).enumerate() {
        composer.serial = serial;
        // エンジンが使わなければ、最後の打鍵の分として、入力を 1 度だけ欄へ渡す。
        let typed = (i == last).then(|| input.clone());
        composer.pending.push_back((serial, typed));
        sent.push(Key {
            keysym,
            shift: shift(keysym),
            control: input.stroke.control,
            alt: input.stroke.alt,
            super_key: input.stroke.super_key,
            serial,
        });
    }
    for key in sent {
        send(Command::Key(key), cx);
    }
    Ok(())
}

/// 12 キーで、まだ打たずに字 `text` を見せる。`input` は、続けて押し終えて字が決まったとき（[`release`]）か、次のキーを
/// 打つときに打つ入力。`None` なら、見せるだけで打たない。前に見せていた字は、`replace` なら捨て、そうでなければ打つ。
pub(super) fn hold(text: String, input: Option<KeyboardInput>, replace: bool, cx: &mut App) {
    if !replace {
        release(cx);
    }
    let composer = cx.default_global::<Composer>();
    composer.held = (!text.is_empty()).then_some((text, input));
    redraw_field(cx);
}

/// [`hold`] で見せている字のうち、打つ入力のあるものだけを打つ。
pub(super) fn release_letter(cx: &mut App) {
    let held = cx.try_global::<Composer>().and_then(|c| c.held.as_ref());
    if held.is_some_and(|(_, input)| input.is_some()) {
        release(cx);
    }
}

/// [`hold`] で見せている字を打つ。打つ入力の無いものは捨てる。
pub(super) fn release(cx: &mut App) {
    let Some(composer) = cx.try_global::<Composer>() else {
        return;
    };
    if composer.held.is_none() {
        return;
    }
    let composer = cx.global_mut::<Composer>();
    let held = composer.held.take().and_then(|(_, input)| input);
    if let (Some(input), Some(field)) = (held, composer.field.clone()) {
        let result = enter(&field, input, cx);
        cx.default_global::<super::InputRouting>().error = result.err();
    }
    redraw_field(cx);
}

fn redraw_field(cx: &mut App) {
    let field = cx.default_global::<Composer>().field.as_ref();
    if let Some(window) = field.map(|f| f.window) {
        let _ = cx.update_window(window, |_, window, _| window.refresh());
    }
}

/// 12 キーの面を替えた。`direct` なら、変換せずに打つ。
pub(super) fn set_direct(direct: bool, cx: &mut App) {
    cx.default_global::<Composer>().direct = direct;
    follow(cx);
}

/// 打っている欄が、伏せる欄（パスワードなど）か。
pub(super) fn secret(cx: &App) -> bool {
    let field = cx.try_global::<Composer>().and_then(|c| c.field.as_ref());
    field.is_some_and(|f| f.secret)
}

/// 打鍵とは別に、変換中の文字列が替わった回数。
pub(super) fn breaks(cx: &App) -> u64 {
    cx.try_global::<Composer>().map_or(0, |c| c.breaks)
}

/// 変換中の文字列の、カーソルの直前の字。結果を待っている打鍵があるときと、文節を変換しているときは `None`。
pub(super) fn last_typed(cx: &App) -> Option<char> {
    let composer = cx.try_global::<Composer>()?;
    let state = &composer.state;
    let ready = composer.pending.is_empty() && state.preedit.iter().all(|s| !s.focused);
    let text = state.text();
    text.get(..state.cursor.unwrap_or(text.len()))
        .filter(|_| ready)?
        .chars()
        .next_back()
}

/// 打鍵の keysym。文字の出るキーは、打った文字（デッドキーの合成の結果を含む）にする。
fn keysym_of(stroke: &Stroke) -> Option<u32> {
    let mut text = stroke.text.chars();
    match (text.next(), text.next()) {
        (Some(c), None) if !c.is_control() && !stroke.shortcut() => Some(keysym::of_char(c)),
        _ => stroke.symbols.first().map(|s| s.0),
    }
}

/// 候補を選ぶ。`candidate` は、押したボタンが表示していた候補。結果を待っている依頼があるか、今の一覧の同じ位置が別の候補なら、
/// 見えていた一覧は古いので選ばない。ワーカーも、届いた時点の一覧で同じように確かめる。選んだかを返す。
pub(super) fn select(index: usize, candidate: String, cx: &mut App) -> bool {
    let composer = cx.default_global::<Composer>();
    if !composer.pending.is_empty() || composer.state.candidates.get(index) != Some(&candidate) {
        return false;
    }
    composer.serial += 1;
    composer.breaks += 1;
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

/// 変換エンジンの結果が届いた（[`crate::Nyaw`] が呼ぶ）。
pub(crate) fn event(event: Event, cx: &mut App) {
    let update = match event {
        Event::Engines(engines) => {
            cx.default_global::<Composer>().engines = Some(engines.into());
            // 一覧を出している画面（設定、地球儀の一覧）を描き直す。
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
    if update.serial.is_none_or(|s| !composer.quiet.contains(&s)) {
        composer.state = update.state;
    }
    let inserted = match update.commit.is_empty() {
        true => Ok(()),
        false => insert(&field, update.commit, cx),
    };
    let typed = unused.map_or(Ok(()), |input| type_stroke(&field, &input.stroke, cx));
    let routing = cx.default_global::<super::InputRouting>();
    routing.error = inserted.and(typed).err();
    let keyboard = routing.active.and_then(|s| s.panel);
    for panel in keyboard.into_iter().chain([field.panel]) {
        crate::redraw(panel, cx);
    }
    // 入力欄がキャッシュした子のビューにあっても、変換中の文字列を描き直す。
    let _ = cx.update_window(field.window, |_, window, _| window.refresh());
}

/// 画面 `panel` が閉じる。その画面の欄で結果を待っている入力は、待たずに今の文字列を入れ、後に打った打鍵も押す（閉じた後では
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
        // 画面を閉じたことは、その画面を描き直している最中にも分かる。そのときはウィンドウを借りられないので、同じ描き直しの
        // 中で閉じる前に [`closed_in`] で入れる。
        let mut waiting = Some(leaving);
        let _ = cx.update_window(waiting.as_ref().unwrap().field.window, |_, window, cx| {
            deliver(waiting.take().unwrap(), window, cx)
        });
        // 借りられないのが、ウィンドウがもう無いからなら、描き直しも来ないので残さない。
        if let Some(leaving) = waiting
            && cx.windows().contains(&leaving.field.window)
        {
            cx.global_mut::<Composer>().closed.push(leaving);
        }
    }
}

/// 画面 `panel` を描き直す途中で、閉じる画面の欄へまだ入れていないものを、ウィンドウ `window` で入れる。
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

/// 閉じる画面の欄へ、終えた入力の今の文字列と、後に打った打鍵を入れる。
fn deliver(leaving: Leaving, window: &mut Window, cx: &mut App) {
    let text = leaving.state.text();
    if !text.is_empty() {
        let key = Keystroke {
            key_char: Some(text),
            ..Keystroke::default()
        };
        let _ = dispatch_in(&leaving.field, key, true, window, cx);
    }
    for stroke in leaving.after {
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
    let press = |stroke: Stroke, cx: &mut App| {
        if !stroke.composing {
            let _ = dispatch_to(&field, gpui_key(&stroke), !stroke.shortcut(), cx);
        }
    };
    if !update.commit.is_empty() {
        let _ = insert(&field, update.commit, cx);
    }
    if let Some(input) = unused {
        press(input.stroke, cx);
    }
    if !rest.is_empty() {
        let _ = insert(&field, rest, cx);
    }
    for stroke in after {
        press(stroke, cx);
    }
    // 入力を終えた欄は、確定した字が無くても描き直す（変換中かどうかで変わる表示がある。辞書の「登録」など）。
    if done {
        let _ = cx.update_window(field.window, |_, window, _| window.refresh());
    }
}

/// 欄にフォーカスが無い（ほかの欄へ移った）ときの理由。
const UNFOCUSED: &str = "Input field no longer has focus";

/// 入力欄 `field` に、今フォーカスがあるか。
fn has_focus(field: &Field, cx: &mut App) -> Result<bool, String> {
    cx.update_window(field.window, |_, window, cx| {
        window.focused(cx).as_ref() == Some(&field.focus)
    })
    .map_err(|e| e.to_string())
}

/// 打鍵を、入力欄のキーの押下にする。
fn type_stroke(field: &Field, stroke: &Stroke, cx: &mut App) -> Result<(), String> {
    if stroke.composing {
        return Ok(());
    }
    cx.update_window(field.window, |_, window, cx| {
        if window.focused(cx).as_ref() != Some(&field.focus) {
            return Err(UNFOCUSED.into());
        }
        if !field.focus.is_rendered(window, cx) {
            return Err(GONE.into());
        }
        dispatch(gpui_key(stroke), !stroke.shortcut(), window, cx);
        Ok(())
    })
    .map_err(|e| e.to_string())?
}

/// 文字列 `text` を入力欄へ入れる。キーの名前は空にする（`enter` と打って確定しても、Enter キーと取り違えない）。
fn insert(field: &Field, text: String, cx: &mut App) -> Result<(), String> {
    let key = Keystroke {
        key_char: Some(text),
        ..Keystroke::default()
    };
    dispatch_to(field, key, true, cx)
}

/// 入力欄が画面から消えた（プラグインが欄を取り除いたなど）。消えた欄へ送ると、打鍵はウィンドウのルートに届く。
const GONE: &str = "Input field no longer exists";

/// フォーカスがほかの欄にあっても、入力欄 `field` でキー `key` を押す。欄が画面から消えていれば押さない。
fn dispatch_to(field: &Field, key: Keystroke, character: bool, cx: &mut App) -> Result<(), String> {
    cx.update_window(field.window, |_, window, cx| {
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
    // 入力欄を移った後に前の欄へ入れるときは、入れる間だけフォーカスを戻す。フォーカスを移すと描き直すことになるので、
    // 移してから、打鍵の配送と同じ描き直した画面で欄を探す。
    let now = window.focused(cx);
    window.focus(&field.focus, cx);
    let rendered = field.focus.is_rendered(window, cx);
    if rendered {
        dispatch(key, character, window, cx);
    }
    match now {
        Some(now) if now != field.focus => window.focus(&now, cx),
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

/// 入力欄の文字。値の後ろに変換中の文字列を続け、変換の前と後、変換の対象の文節、候補を選んでいる間を、背景と下線で
/// 見分けられるようにする（[`preedit_highlights`]）。変換中は、その中のカーソルも描く。どちらも無ければ案内を薄く出す。
/// 1 行に収め、あふれた分は省略する（[`FieldText::wrap`] で折り返す）。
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

    /// 伏せる欄かどうか。打っている間に替わったら、その後の打鍵に反映する（伏せる欄の字は変換エンジンに渡さない）。
    pub fn secret(mut self, secret: bool) -> Self {
        self.secret = Some(secret);
        self
    }
}

impl RenderOnce for FieldText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| design::Theme::current(cx));
        let current = cx.try_global::<Composer>().and_then(|c| c.field.as_ref());
        if let Some(secret) = self.secret
            && current.is_some_and(|f| Some(&f.focus) == self.focus.as_ref() && f.secret != secret)
        {
            if let Some(field) = &mut cx.global_mut::<Composer>().field {
                field.secret = secret;
            }
            follow(cx);
        }
        let composing = cx.try_global::<Composer>().filter(|c| {
            let field = c.field.as_ref().map(|f| &f.focus);
            field.is_some() && field == self.focus.as_ref()
        });
        let mut text = self.value.to_string();
        let state = composing.map(|c| {
            let mut state = c.state.clone();
            if let Some((held, _)) = &c.held {
                // まだ打っていない字を、変換中の文字列の後ろに見せる。
                state.preedit.push(Segment {
                    text: held.clone(),
                    focused: false,
                });
                state.cursor = None;
            }
            state
        });
        let state = state.as_ref();
        let preedit = state.map_or(&[][..], |s| &s.preedit[..]);
        let highlights = preedit_highlights(&theme, &mut text, state);
        // 変換中の字の中のカーソル。エンジンが位置を知らせなければ、変換中の字の終わりに置く。文節を変換している間は、
        // カーソルが字の途中にある（その前だけを変換している）ときだけ描く。
        let converting = preedit.iter().any(|s| s.focused);
        let caret = state.filter(|_| !preedit.is_empty()).and_then(|s| {
            let (start, len) = (self.value.len(), text.len() - self.value.len());
            let at = s.cursor.unwrap_or(len).min(len);
            (!converting || at < len).then_some(start + at)
        });
        let empty = text.is_empty();
        let text = if empty { self.hint } else { text.into() };
        let styled = gpui::StyledText::new(text).with_highlights(highlights);
        let layout = styled.layout().clone();
        let color = rgba(theme.accent_solid);
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .when(!self.wrap, |d| d.truncate())
            .when(empty, |d| d.text_color(rgba(theme.neutral_text_low)))
            .child(styled)
            .children(caret.map(|at| {
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if let Some(origin) = layout.position_for_index(at) {
                            let size = gpui::size(px(2.), layout.line_height());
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
