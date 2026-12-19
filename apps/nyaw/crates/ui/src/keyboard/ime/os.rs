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
    connected: bool,
    /// OS で文字を入れる先の入力欄。
    target: Option<Target>,
    /// 変換中の文字列を出している。
    shown: bool,
}
impl gpui::Global for Link {}

/// OS キーボードで nyaw のキーボードを選べる。
pub(in crate::keyboard) fn available(cx: &App) -> bool {
    cx.try_global::<Link>().is_some_and(|l| l.supported)
}

/// OS キーボードで nyaw のキーボードを使っている。
pub(in crate::keyboard) fn active(cx: &App) -> bool {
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

fn request(command: Output, cx: &mut App) {
    crate::request(Request::DesktopIme(command), cx);
}

/// OS キーボードを出した。使えるかを調べ、前に nyaw のキーボードを選んでいればつなぐ。
pub(in crate::keyboard) fn opened(cx: &mut App) {
    request(Output::Check, cx);
    if preferences::get(cx).os_own_keyboards && !active(cx) {
        request(Output::Connect, cx);
    }
}

/// OS キーボードの配列を、nyaw のキーボードの一覧（`own`）か OS の設定に合わせる。初めて nyaw のキーボードを選んだときに、
/// OS 側の部品を置く。
pub(in crate::keyboard) fn choose(own: bool, cx: &mut App) {
    if !own {
        finish(cx);
    }
    preferences::set(Preference::OsOwnKeyboards(own), cx);
    if own && !active(cx) {
        request(Output::Connect, cx);
    }
}

/// パネル `panel` の OS キーボードで打ったキーを処理する。
pub(in crate::keyboard) fn press(
    panel: PanelId,
    input: KeyboardInput,
    cx: &mut App,
) -> Result<(), String> {
    if !active(cx) {
        send_key(panel, input, cx);
        return Ok(());
    }
    attach(panel, cx);
    super::press(&Field::os(panel), input, cx)
}

/// 打つ相手を、パネル `panel` の OS キーボードにする。
fn attach(panel: PanelId, cx: &mut App) {
    match &mut cx.default_global::<Composer>().field {
        // 別のパネルへ譲られても（`hand_over_os_keyboard`）、入れる先は同じなので変換を続ける。
        Some(field) if field.is_os() => field.panel = panel,
        _ => focus(Field::os(panel), cx),
    }
}

/// 変換しない打鍵を送る。文字は入力欄へ直接入れる（キーで送ると、OS 側の IME が変換を始めることがある）。文字の出ないキーと
/// ショートカットは、キーのまま送る。
pub(super) fn type_input(panel: PanelId, input: KeyboardInput, cx: &mut App) {
    let stroke = &input.stroke;
    if target(cx).is_some() && !stroke.shortcut() {
        if stroke.composing {
            return;
        }
        if !stroke.text.is_empty() && !stroke.text.chars().any(char::is_control) {
            commit(panel, stroke.text.clone(), cx);
            return;
        }
    }
    send_key(panel, input, cx);
}

fn send_key(panel: PanelId, input: KeyboardInput, cx: &mut App) {
    let KeyboardInput { stroke, layout } = input;
    crate::command(panel, PanelCommand::TypeToOs { stroke, layout }, cx);
}

/// 確定した文字列を入れる。出していた変換中の文字列は消える。
pub(super) fn commit(panel: PanelId, text: String, cx: &mut App) {
    cx.default_global::<Link>().shown = false;
    crate::command(panel, PanelCommand::ComposeToOs(Output::Commit(text)), cx);
}

/// 変換中の文字列を、`state` のものにする。
pub(super) fn show(panel: PanelId, state: &State, cx: &mut App) {
    let shown = !state.preedit.is_empty();
    if !std::mem::replace(&mut cx.default_global::<Link>().shown, shown) && !shown {
        return;
    }
    let preedit = Output::Preedit {
        segments: state.preedit.clone(),
        // 位置を示さないエンジンでは、変換中の字の終わりに置く。
        cursor: state.cursor.or(Some(state.text().len())),
    };
    crate::command(panel, PanelCommand::ComposeToOs(preedit), cx);
}

/// 閉じるパネルから打っていた入力の、変換中の文字列を確定する。パネルへの操作はもう届かないので、直接頼む。入力欄に出していた
/// ときだけ入れる（出していなければ、今の入力欄がその相手とは限らない）。
pub(super) fn deliver(text: String, cx: &mut App) {
    if std::mem::take(&mut cx.default_global::<Link>().shown) && !text.is_empty() {
        request(Output::Commit(text), cx);
    }
}

/// 変換を、入力欄に何も入れずにやめる。
fn cancel(cx: &mut App) {
    let composer = cx.default_global::<Composer>();
    composer.leaving.retain(|l| !l.field.is_os());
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
    if composer.engine.take().is_some() {
        composer.serial += 1;
        composer.session += 1;
        let serial = composer.serial;
        send(Command::End { serial }, cx);
    }
    show(panel, &State::default(), cx);
    follow(cx);
}

/// OS 側の部品の状態か、OS の入力欄が変わった（[`crate::Nyaw`] が呼ぶ）。
pub(crate) fn event(event: Event, cx: &mut App) {
    let link = cx.default_global::<Link>();
    match event {
        Event::Supported(supported) => link.supported = supported,
        Event::Connected(connected) => {
            link.connected = connected;
            if !connected {
                link.target = None;
                cancel(cx);
            }
        }
        Event::Cancelled if link.shown => cancel(cx),
        Event::Cancelled => {}
        Event::Field(target) => {
            link.target = target;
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
    // つながったか切れたら、次の打鍵の前に配列を替える。
    let view = cx
        .default_global::<super::super::InputRouting>()
        .view
        .clone();
    if let Some((_, view)) = view {
        let _ = view.update(cx, |view, cx| view.poll(cx));
    }
    // 最初の打鍵を待たせないよう、入力欄があればエンジンを先に始めておく。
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
