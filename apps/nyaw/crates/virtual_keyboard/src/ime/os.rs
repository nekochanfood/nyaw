//! OS で選択中のアプリの入力欄での変換。OS キーボードでも nyaw のキーボードを選ぶと、打った字を [`super`] と同じ変換エンジンで
//! 変換し、変換中の文字列と確定した文字列を OS の入力欄へ出す。候補はキーボードの候補欄に出す。
//!
//! 入力欄へ出すのは、OS 側に置く部品（`subsystems::ime::desktop`）である。使える環境か、つながっているか、入力欄があるかは
//! [`event`] に届く。つながっていない間は、OS キーボードは OS の配列に従い、キーをそのまま送る。
use super::*;
use kernel::{
    PanelCommand,
    subsystems::ime::desktop::{Command as Output, Event, Field as Target},
};
use preferences::Preference;

#[derive(Default)]
struct Link {
    supported: bool,
    /// PC に登録しているか（[`desktop_registered`]）。
    registered: Option<bool>,
    connected: bool,
    /// OS で文字を入れる先の入力欄。
    target: Option<Target>,
    /// 変換中の文字列を出している入力欄（[`Target::id`]）。確定した文字列は、この欄にだけ入れる。
    shown: Option<u64>,
    /// エンジンへ渡したキー入力（番号）と、入力時の入力欄。変換中の文字列を出さずに確定した文字列は、応答したキー入力の入力欄にだけ
    /// 入れる（応答を待つ間に移った先の入力欄へは入れない）。
    typed: VecDeque<(u64, Option<u64>)>,
    /// 応答が届いたキー入力のうち、最後のものの入力欄。
    answered: Option<u64>,
    /// OS キーボードで nyaw のキーボードを使うので、つないでおく。
    wanted: bool,
    /// OS の表示に出している、選んでいるキーボードを表す字（[`relabel`]）。
    label: String,
}
impl gpui::Global for Link {}

/// OS キーボードで nyaw のキーボードを選べる。
pub(crate) fn available(cx: &App) -> bool {
    cx.try_global::<Link>().is_some_and(|l| l.supported)
}

/// OS 側の部品を PC に登録しているか。登録の要らない環境では `None`。[`check_desktop`] の後に届く。
pub fn desktop_registered(cx: &App) -> Option<bool> {
    cx.try_global::<Link>().and_then(|l| l.registered)
}

/// OS 側の部品が使えるかと、登録しているかを調べる。
pub fn check_desktop(cx: &mut App) {
    request(Output::Check, cx);
}

/// OS 側の部品を PC に登録するか、登録を解く（Windows）。デスクトップに、管理者の許可を求める画面が出る。
pub fn register_desktop(on: bool, cx: &mut App) {
    request(Output::Register(on), cx);
}

/// OS キーボードで nyaw のキーボードを使う設定か。使えない環境では `None`。[`check_desktop`] の後に届く。
pub fn desktop_chosen(cx: &App) -> Option<bool> {
    available(cx).then(|| preferences::get(cx).os_own_keyboards)
}

/// OS キーボードで nyaw のキーボードを使うかを、設定画面から変える。OS キーボードを出していなければ設定だけを変え、次に出すときに
/// つなぐ（[`opened`]）。
pub fn choose_desktop(own: bool, cx: &mut App) {
    let session = cx.default_global::<super::super::InputRouting>().active;
    if session.is_some_and(|s| s.mode == super::super::KeyboardMode::Persistent) {
        choose(own, cx);
    } else {
        preferences::set(Preference::OsOwnKeyboards(own), cx);
    }
}

/// OS キーボードで nyaw のキーボードを使っている。
pub(crate) fn active(cx: &App) -> bool {
    preferences::get(cx).os_own_keyboards && cx.try_global::<Link>().is_some_and(|l| l.connected)
}

/// 文字を入れられる入力欄がある。
fn target(cx: &App) -> Option<Target> {
    let link = cx.try_global::<Link>()?;
    link.target.filter(|_| active(cx))
}

/// 打った字を変換できる入力欄がある（伏せる欄の字は、変換エンジンに渡さない）。
pub(super) fn converts(cx: &App) -> bool {
    target(cx).is_some_and(|t| !t.secret)
}

/// 伏せる入力欄がある。
pub(super) fn secret(cx: &App) -> bool {
    target(cx).is_some_and(|t| t.secret)
}

/// 入力欄が、入力した字を保持しないよう求めているか。入力欄が無ければ `None`。
pub(super) fn private(cx: &App) -> Option<bool> {
    target(cx).map(|t| t.private)
}

fn request(command: Output, cx: &mut App) {
    panels::request(Request::DesktopIme(command), cx);
}

/// OS キーボードを出した。使えるかを調べ、前に nyaw のキーボードを選んでいればつなぐ。
pub(crate) fn opened(cx: &mut App) {
    check_desktop(cx);
    if preferences::get(cx).os_own_keyboards {
        connect(cx);
    }
}

fn connect(cx: &mut App) {
    let link = cx.default_global::<Link>();
    link.wanted = true;
    if !link.connected {
        request(Output::Connect, cx);
    }
}

/// 選んでいるキーボードを表す字を、変わっていれば OS の表示に出す。日本語に変換するキーボードでは、入力モードの字にする。
pub(super) fn relabel(cx: &mut App) {
    if !active(cx) {
        return;
    }
    let keyboards = catalog::keyboards(cx);
    let Some(keyboard) = keyboards.current() else {
        return;
    };
    let mode = cx.default_global::<Composer>().mode;
    let label = match (&*keyboard.language, &keyboard.engine, mode) {
        ("ja", Some(_), Some(mode)) if mode.direct => "A".into(),
        ("ja", Some(_), mode) => mode.map_or('あ', |m| m.script).into(),
        (language, ..) => catalog::language_sign(language),
    };
    let link = cx.default_global::<Link>();
    if link.label != label {
        link.label.clone_from(&label);
        request(Output::Label(label), cx);
    }
}

/// OS キーボードを閉じたか、OS の設定に合わせることにした。OS 側の部品を解放する（Windows では、接続中はユーザーの IME の代わりに
/// 選択しているので、元に戻す）。
pub(crate) fn closed(cx: &mut App) {
    cx.default_global::<Link>().wanted = false;
    release(cx);
}

/// 終えた入力を出し終えていれば、[`closed`] の後で切る。
pub(super) fn release(cx: &mut App) {
    let link = cx.default_global::<Link>();
    if link.wanted || !link.connected || leaving(cx) {
        return;
    }
    let link = cx.default_global::<Link>();
    (link.connected, link.target) = (false, None);
    request(Output::Disconnect, cx);
}

/// OS の入力欄で終えた入力の、エンジンの答えを待っている。
fn leaving(cx: &App) -> bool {
    cx.try_global::<Composer>()
        .is_some_and(|c| c.leaving.iter().any(|l| l.field.is_os()))
}

/// OS キーボードの配列を、nyaw のキーボードの一覧（`own`）か OS の設定に合わせる。初めて nyaw のキーボードを選んだときに、
/// OS 側の部品を置く。
pub(crate) fn choose(own: bool, cx: &mut App) {
    preferences::set(Preference::OsOwnKeyboards(own), cx);
    if own {
        connect(cx);
    } else {
        finish(cx);
        closed(cx);
    }
}

/// パネル `panel` の OS キーボードで打ったキーを処理する。
pub(crate) fn press(panel: PanelId, input: KeyboardInput, cx: &mut App) -> Result<(), String> {
    if active(cx) {
        attach(panel, cx);
    } else if !leaving(cx) {
        send_key(panel, input, cx);
        return Ok(());
    }
    settle(cx);
    let (field, before) = (target(cx).map(|t| t.id), serial(cx));
    let pressed = super::press(&Field::os(panel), input, cx);
    let after = serial(cx);
    if after != before {
        cx.default_global::<Link>().typed.push_back((after, field));
    }
    pressed
}

fn serial(cx: &mut App) -> u64 {
    cx.default_global::<Composer>().serial
}

/// 答えが届いたキー入力を [`Link::typed`] から除き、最後のものの入力欄を [`Link::answered`] にして返す。答えは、エンジンへ
/// 渡した要求（今の入力と、終えた入力）から除いてある。
fn settle(cx: &mut App) -> Option<u64> {
    let composer = cx.default_global::<Composer>();
    let waiting: Vec<u64> = composer
        .pending
        .iter()
        .chain(composer.leaving.iter().flat_map(|l| &l.pending))
        .map(|(serial, _)| *serial)
        .collect();
    let link = cx.default_global::<Link>();
    let (done, rest) = std::mem::take(&mut link.typed)
        .into_iter()
        .partition::<VecDeque<_>, _>(|(serial, _)| !waiting.contains(serial));
    link.typed = rest;
    if let Some((_, field)) = done.back() {
        link.answered = *field;
    }
    link.answered
}

/// 打つ相手を、パネル `panel` の OS キーボードにする。
fn attach(panel: PanelId, cx: &mut App) {
    match &mut cx.default_global::<Composer>().field {
        // 別のパネルへ譲られても（`hand_over_os_keyboard`）、入れる先は同じなので変換を続ける。
        Some(field) if field.is_os() => field.panel = panel,
        _ => focus(Field::os(panel), cx),
    }
}

/// 変換しないキー入力を送る。文字は入力欄へ直接入れる（キーで送ると、OS 側の IME が変換を始めることがある）。文字の出ないキーと
/// ショートカットは、キーのまま送る。
pub(super) fn type_input(panel: PanelId, input: KeyboardInput, cx: &mut App) {
    let stroke = &input.stroke;
    if target(cx).is_some() {
        if stroke.composing && !stroke.shortcut() {
            return;
        }
        if let (Some(text), Some(field)) = (text(stroke), target(cx)) {
            put(panel, text.to_owned(), field.id, cx);
            return;
        }
    }
    send_key(panel, input, cx);
}

/// キー入力で入る文字。文字の出ないキーとショートカットでは `None`。
pub(super) fn text(stroke: &Stroke) -> Option<&str> {
    let typed = !stroke.shortcut()
        && !stroke.composing
        && !stroke.text.is_empty()
        && !stroke.text.chars().any(char::is_control);
    typed.then_some(stroke.text.as_str())
}

fn send_key(panel: PanelId, input: KeyboardInput, cx: &mut App) {
    let KeyboardInput { stroke, layout } = input;
    panels::command(panel, PanelCommand::TypeToOs { stroke, layout }, cx);
}

/// 変換して確定した文字列を入れる。出していた変換中の文字列は消える。変換中の文字列を出していた入力欄があればそこへ、無ければ
/// 応答したキー入力を行ったときの入力欄へ入れる（今の入力欄へは入れない。応答を待つ間に移った先は、入力相手とは限らない）。入れる先が
/// その後フォーカスを失っていたら、部品は入れない。
pub(super) fn commit(panel: PanelId, text: String, cx: &mut App) {
    let shown = cx.default_global::<Link>().shown.take();
    if let Some(field) = shown.or_else(|| settle(cx)) {
        put(panel, text, field, cx);
    }
}

/// 文字列 `text` を、入力欄 `field` へ入れるよう要求する。
fn put(panel: PanelId, text: String, field: u64, cx: &mut App) {
    panels::command(
        panel,
        PanelCommand::ComposeToOs(Output::Commit { text, field }),
        cx,
    );
}

/// 変換中の文字列を、`state` のものにする。
pub(super) fn show(panel: PanelId, state: &State, cx: &mut App) {
    let composing = !state.preedit.is_empty();
    // 入力欄が無ければ、どこにも出ない。
    let shown = target(cx).filter(|_| composing).map(|t| t.id);
    if std::mem::replace(&mut cx.default_global::<Link>().shown, shown).is_none() && !composing {
        return;
    }
    let preedit = Output::Preedit {
        segments: state.preedit.clone(),
        // 位置を示さないエンジンでは、変換中の字の終わりに置く。
        cursor: state.cursor.or(Some(state.text().len())),
    };
    panels::command(panel, PanelCommand::ComposeToOs(preedit), cx);
}

/// 閉じるパネルから入力していた文字列の、変換中の文字列を確定する。パネルへの操作はもう届かないので、直接要求する。入力欄に出していた
/// ときだけ、その入力欄に入れる（出していなければ、今の入力欄がその相手とは限らない）。
pub(super) fn deliver(text: String, cx: &mut App) {
    if let Some(field) = cx.default_global::<Link>().shown.take()
        && !text.is_empty()
    {
        request(Output::Commit { text, field }, cx);
    }
}

/// 変換を、入力欄に何も入れずにやめる。終えた入力の応答を待つ間に行った、変換しないキー入力は捨てずに送る。
fn cancel(cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut composer.leaving)
        .into_iter()
        .partition(|l| l.field.is_os());
    composer.leaving = rest;
    for leaving in gone {
        for input in leaving.after {
            type_input(leaving.field.panel, input, cx);
        }
    }
    release(cx);
    let composer = cx.default_global::<Composer>();
    let Some(panel) = composer
        .field
        .as_ref()
        .filter(|f| f.is_os())
        .map(|f| f.panel)
    else {
        return;
    };
    composer.state = State::default();
    composer.pending.clear();
    let link = cx.default_global::<Link>();
    (link.typed, link.answered) = Default::default();
    let composer = cx.default_global::<Composer>();
    if composer.engine.take().is_some() {
        composer.serial += 1;
        composer.session += 1;
        let serial = composer.serial;
        send(Command::End { serial }, cx);
    }
    show(panel, &State::default(), cx);
    follow(cx);
}

/// OS 側の部品の状態か、OS の入力欄が変わった（`ui` の `Nyaw` が呼ぶ）。
pub fn event(event: Event, cx: &mut App) {
    let link = cx.default_global::<Link>();
    match event {
        Event::Supported(supported) => link.supported = supported,
        Event::Registered(registered) => link.registered = registered,
        Event::Connected(connected) => {
            link.connected = connected;
            link.label.clear();
            if connected {
                relabel(cx);
                // つながる前に閉じていた。
                release(cx);
            } else {
                link.target = None;
                cancel(cx);
            }
        }
        Event::Cancelled if link.shown.is_some() => cancel(cx),
        Event::Cancelled => {}
        Event::Field(target) => {
            link.target = target;
            // 入力欄を離れると、部品はその欄の変換中の文字列を消す。変換は続け、次の入力欄に出し直す。
            if target.is_none() {
                link.shown = None;
            }
            let composer = cx.default_global::<Composer>();
            let panel = composer
                .field
                .as_ref()
                .filter(|f| f.is_os())
                .map(|f| f.panel);
            match (target, panel) {
                (Some(target), _) if target.secret => cancel(cx),
                // ミラーのウィンドウを前に出す間に打った字は、出す先の入力欄が決まってから出す。
                (Some(_), Some(panel)) => {
                    let state = composer.state.clone();
                    show(panel, &state, cx);
                }
                _ => {}
            }
        }
    }
    // 接続したか切れたら、次のキー入力の前に配列を替える。
    let view = cx
        .default_global::<super::super::InputRouting>()
        .view
        .clone();
    if let Some((_, view)) = view {
        let _ = view.update(cx, |view, cx| view.poll(cx));
    }
    // 最初のキー入力を待たせないよう、入力欄があればエンジンを先に始めておく。
    let session = cx.default_global::<super::super::InputRouting>().active;
    if let Some(session) = session.filter(|s| s.mode == super::super::KeyboardMode::Persistent)
        && converts(cx)
    {
        attach(session.target, cx);
        follow(cx);
    }
    cx.refresh_windows();
}

#[cfg(test)]
mod tests;
