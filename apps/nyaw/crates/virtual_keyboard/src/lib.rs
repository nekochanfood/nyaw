//! Layer 4: 仮想キーボード。`ui` が `ui::keyboard` として公開する。
//! キーボードは対象パネルにのみ入力を送信する。GPUI / OS への転送は対象パネルが登録する。
use gpui::{App, FocusHandle, Keystroke, Modifiers, Window};
use kernel::{
    PanelCommand, PanelId,
    subsystems::{
        keyboard::{Keyboard, KeyboardType, Layout, Stroke},
        os::keyboard::Settings,
    },
};
use std::{collections::HashMap, rc::Rc};

mod catalog;
mod ime;
mod keycap;
mod legend;
mod panel;
mod sound;
mod swap;
mod view;
pub use catalog::{
    LanguageEntry, edit_keyboards, engine_of, form_name, keyboards, language_autonym,
    language_keyboards, language_name, languages, languages_by_name, registered_keyboards,
    searchable,
};
pub use ime::os::event as desktop_ime_event;
pub use ime::{
    FieldText, awaiting, can_convert, candidates, check_desktop, choose_desktop, composing,
    desktop_chosen, desktop_registered, edit_engine, engine_answer, engine_answered,
    engine_settings, engine_settings_settled, event as ime_event, field_text, forget_failed,
    forget_learned, keep_engine_answer, open_engine_settings, recheck_engines, register_desktop,
    reset_dictionaries, state as conversion,
};
pub use panel::preview;
use panel::{
    KeyboardPanel, candidate_space, grab_anchor, home_offset, panel_resolution, panel_size,
};
pub use sound::KeySounds;
pub use view::{KeyAppearance, KeyboardView, LayoutSource};

/// グローバル設定のキーボード種類（設定がなければ既定値）。
fn keyboard_kind(cx: &App) -> KeyboardType {
    preferences::get(cx).keyboard
}

#[derive(Clone, Debug)]
pub struct KeyboardInput {
    pub stroke: Stroke,
    pub layout: Layout,
}
type Receiver = Rc<dyn Fn(KeyboardInput, &mut App) -> Result<(), String>>;

/// キーボードを出す相手。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardMode {
    /// nyaw の入力欄。nyaw のキーボードの一覧（[`keyboards`]）の配列にし、地球儀のキーで切り替える。
    Transient,
    /// OS で選択中のアプリ（OS キーボード）。OS の配列に従う。地球儀のキーで nyaw のキーボードも選べる（[`ime::os`]）。
    Persistent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub target: PanelId,
    pub panel: Option<PanelId>,
    pub mode: KeyboardMode,
    generation: u64,
}

#[derive(Default)]
pub struct InputRouting {
    receivers: HashMap<PanelId, Receiver>,
    pub active: Option<Session>,
    generation: u64,
    pub error: Option<String>,
    /// 出したキーボードのパネルと、その内容（[`shown_keyboard`] が読む）。
    view: Option<(PanelId, gpui::WeakEntity<KeyboardView>)>,
    /// OS キーボードのパネルと、それを呼び出しに従わせているか（[`sync_summon`] が最後に送った状態）。
    follows: Option<(PanelId, bool)>,
}
impl gpui::Global for InputRouting {}

/// `panel` が隠れている（呼び出しを終えた、フォーカスモードに入ったなど）。
fn hidden(panel: PanelId, cx: &App) -> bool {
    cx.try_global::<panels::PanelControl>()
        .and_then(|c| c.panels.get(&panel))
        .is_some_and(|p| p.status.hidden)
}

/// 出しているキーボード。隠れていれば `None`。
fn visible_session(cx: &App) -> Option<Session> {
    let session = cx.try_global::<InputRouting>()?.active?;
    (!session.panel.is_some_and(|p| hidden(p, cx))).then_some(session)
}

/// OS のフォアグラウンドアプリのキーボード状態。フレームループがカーネル（[`kernel::Kernel::os_keyboard`]）から転記する。
/// 初回呼び出し時にカーネルに監視を開始させる（それまでは既定値）。
pub fn system_keyboard(cx: &mut App) -> Settings {
    let ctl = cx.default_global::<panels::PanelControl>();
    ctl.os_keyboard_wanted = true;
    ctl.os_keyboard.clone()
}

/// OS キーボードで押している修飾キーを、その入力先のミラーリングのクリックに付ける（[`panels::PanelControl::click_modifiers`]）。
pub fn sync_click_modifiers(cx: &mut App) {
    let target = visible_session(cx)
        .filter(|s| s.mode == KeyboardMode::Persistent)
        .map(|s| s.target);
    let keys = target
        .and_then(|_| shown_keyboard(cx, Keyboard::held_modifiers))
        .unwrap_or_default();
    let ctl = cx.default_global::<panels::PanelControl>();
    ctl.click_modifiers = keys;
    ctl.click_target = target.unwrap_or_default();
}

/// 対象パネルが、そのパネルへの入力処理を登録する。
pub fn register_input(
    panel: PanelId,
    receive: impl Fn(KeyboardInput, &mut App) -> Result<(), String> + 'static,
    cx: &mut App,
) {
    cx.default_global::<InputRouting>()
        .receivers
        .insert(panel, Rc::new(receive));
}

pub fn unregister_input(panel: PanelId, cx: &mut App) {
    if cx.has_global::<InputRouting>() {
        cx.global_mut::<InputRouting>().receivers.remove(&panel);
    }
}

/// GPUI パネルの入力欄選択時の標準処理。入力先のフォーカスを保持してキーボードを起動する。欄の文字は [`field_text`] で出す
/// （変換中の文字列も出る）。
pub fn focus_input(panel: PanelId, focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    focus_field(panel, focus, false, window, cx);
}

/// パスワードなど、伏せて出す入力欄の [`focus_input`]。打った字を変換エンジンに渡さない。
pub fn focus_secret_input(panel: PanelId, focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    focus_field(panel, focus, true, window, cx);
}

fn focus_field(
    panel: PanelId,
    focus: &FocusHandle,
    secret: bool,
    window: &mut Window,
    cx: &mut App,
) {
    window.focus(focus, cx);
    let field = ime::Field {
        panel,
        place: ime::Place::Window(window.window_handle(), focus.clone()),
        secret,
    };
    let receiver = field.clone();
    register_input(panel, move |input, cx| ime::press(&receiver, input, cx), cx);
    show_keyboard(panel, KeyboardMode::Transient, cx);
    ime::focus(field, cx);
}

/// OS 操作パネル（`panel`）の仮想キーボードをトグルする（表示時に `true`）。
/// 入力はカーネル経由で OS のフォアグラウンドアプリへ送信する（[`PanelCommand::TypeToOs`]）。
pub fn toggle_os_keyboard(panel: PanelId, cx: &mut App) -> bool {
    register_os_input(panel, cx);
    let shown = toggle_keyboard(panel, cx);
    if !shown {
        unregister_input(panel, cx);
    }
    shown
}

/// `from` 向けの OS キーボードが表示中であれば、閉じずに `to`（OS 操作パネル）へ送信先を変更する（譲渡時 `true`）。
/// 同一の OS キーボードのため、再起動せず同じ位置のまま使い続けられる。
pub fn hand_over_os_keyboard(from: PanelId, to: PanelId, cx: &mut App) -> bool {
    let routing = cx.default_global::<InputRouting>();
    let Some(session) = routing
        .active
        .as_mut()
        .filter(|s| s.target == from && s.mode == KeyboardMode::Persistent)
    else {
        return false;
    };
    session.target = to;
    let keyboard = session.panel;
    routing.error = None;
    unregister_input(from, cx);
    register_os_input(to, cx);
    redraw_nav_bar(from, cx);
    redraw_nav_bar(to, cx);
    if let Some(keyboard) = keyboard {
        panels::redraw(keyboard, cx);
    }
    true
}

/// `panel` 向けの OS キーボードを、閉じずに `panel` から切り離す（切り離したら `true`）。以後はキーボード自身のパネルから
/// 送信する。何もミラーリングしていないパネルなので、特定のウィンドウを前面化せず、OS のフォアグラウンドアプリに届く。
pub fn detach_os_keyboard(panel: PanelId, cx: &mut App) -> bool {
    let keyboard = cx
        .try_global::<InputRouting>()
        .and_then(|r| r.active)
        .filter(|s| s.target == panel)
        .and_then(|s| s.panel);
    keyboard.is_some_and(|keyboard| hand_over_os_keyboard(panel, keyboard, cx))
}

/// `panel` への入力をカーネル経由で OS のフォアグラウンドアプリへ送信する（[`PanelCommand::TypeToOs`]）。nyaw のキーボードを
/// 選んでいれば、変換してから入力欄へ出す（[`ime::os`]）。
fn register_os_input(panel: PanelId, cx: &mut App) {
    register_input(panel, move |input, cx| ime::os::press(panel, input, cx), cx);
}

/// ビューの借用解放後に対象パネルへ配送する。宛先を失っても他へ転送しない。
pub fn send_key(target: PanelId, input: KeyboardInput, cx: &mut App) {
    cx.defer(move |cx| {
        let closed = cx
            .try_global::<panels::PanelControl>()
            .and_then(|c| c.panels.get(&target))
            .is_some_and(|p| p.status.closed);
        let receive = cx
            .default_global::<InputRouting>()
            .receivers
            .get(&target)
            .cloned();
        let result = if closed {
            Err("Input panel is closed".into())
        } else if let Some(receive) = receive {
            receive(input, cx)
        } else {
            Err("Input panel is unavailable".into())
        };
        cx.default_global::<InputRouting>().error = result.err();
        panels::redraw(target, cx);
    });
}

/// `target` のナビゲーションバーを再描画する（OS キーボードトグルの色をキーボードの表示/非表示に同期する）。
fn redraw_nav_bar(target: PanelId, cx: &mut App) {
    let ctl = cx.default_global::<panels::PanelControl>();
    if let Some(&bar) = ctl.nav_bars.get(&target) {
        panels::redraw(bar, cx);
    }
}

pub fn dismiss_keyboard(cx: &mut App) {
    ime::finish(cx);
    let session = cx.default_global::<InputRouting>().active.take();
    if let Some(session) = session {
        redraw_nav_bar(session.target, cx);
    }
    if let Some(session) = session
        && let Some(panel) = session.panel
    {
        panels::command(panel, PanelCommand::Close, cx);
    }
    ime::os::closed(cx);
}

/// ピン留めして出しているパネルがある（しまったものは数えない）。
fn any_pinned(cx: &App) -> bool {
    cx.try_global::<panels::PanelControl>().is_some_and(|c| {
        let mut panels = c.panels.values();
        panels.any(|p| p.pinned && !p.status.closed && !p.status.hidden)
    })
}

/// OS キーボードを、ピン留めしていないパネルと同じく呼び出し（`ui::summon`）に従わせる。呼び出しを終えると隠れ、次の呼び出しで
/// 戻る。ピン留めしたパネルがある間は従わせず、出し続ける。フレームループが毎フレーム呼び、変わったときだけ送る。
// ponytail: キーボード自身をピン留めするボタンが無いため、ほかのパネルのピン留めで代用する。ボタンを付けたら、その指定に従わせる。
pub fn sync_summon(cx: &mut App) {
    let Some(routing) = cx.try_global::<InputRouting>() else {
        return;
    };
    let session = routing.active;
    let Some(panel) = session
        .filter(|s| s.mode == KeyboardMode::Persistent)
        .and_then(|s| s.panel)
    else {
        return;
    };
    let follows = !any_pinned(cx);
    if routing.follows != Some((panel, follows)) {
        cx.global_mut::<InputRouting>().follows = Some((panel, follows));
        panels::command(panel, PanelCommand::FollowSummon(follows), cx);
    }
}

/// `target` へ入力するキーボードを出す。同じ相手のキーボードが見えていれば何もせず、隠れていれば手元に出し直す。
pub fn show_keyboard(target: PanelId, mode: KeyboardMode, cx: &mut App) {
    if visible_session(cx).is_some_and(|s| s.target == target && s.mode == mode) {
        return;
    }
    dismiss_keyboard(cx);
    let routing = cx.default_global::<InputRouting>();
    routing.generation += 1;
    let generation = routing.generation;
    routing.active = Some(Session {
        target,
        panel: None,
        mode,
        generation,
    });
    routing.error = None;
    redraw_nav_bar(target, cx);
    // 幅は配列を読み込むまで分からない（6角形の Enter なら右端を伸ばす）ので、標準の幅で出し、読み込めたら合わせる。
    let (kind, scale) = (keyboard_kind(cx), preferences::get(cx).keyboard_scale);
    let width = kind.width();
    let above = candidate_space(mode, cx);
    let (resolution, size) = (
        panel_resolution(kind, width, above),
        panel_size(kind, width, above, scale),
    );
    let spec = panels::PanelSpec::spawn(target, move |panel, _, cx| {
        let current = cx.default_global::<InputRouting>().active.as_mut();
        let current = current.filter(|s| s.generation == generation);
        let shown = current.is_some();
        if let Some(session) = current {
            session.panel = Some(panel);
        } else {
            panels::command(panel, PanelCommand::Close, cx);
        }
        let keyboard = KeyboardPanel::new(panel, target, mode, kind, width, scale, cx);
        if shown {
            cx.default_global::<InputRouting>().view = Some((panel, keyboard.keyboard.downgrade()));
        }
        keyboard
    })
    .sized(size, resolution)
    // 仮想キーボードは独自の閉じるボタン（`close-keyboard`）で閉じる。ナビゲーションバーは付けない。
    .without_nav_bar()
    // タッチ方式ではリリースまで押下されず、押下中の手ブレでスワイプと誤認される。タッチダウン時に即押下する。
    .pointer_mode(kernel::PointerMode::Mouse)
    // 起動時の手元のタイピング位置に、対象パネル（ダッシュボードにドックした画面も含む）と同じ向きで、
    // ホームポジションを対象の中心の左右に合わせて表示する。親子関係は作らない（対象を移動しても追従しない）。
    .typing(home_offset(kind, resolution, above).x * size.x)
    .grab_anchor(grab_anchor(kind, resolution, above, size.x));
    cx.default_global::<panels::PanelControl>()
        .spawns
        .push(spec);
}

/// デスクトップパネルのトグルボタンから呼び出す。フォーカスが移動しても常駐する。
pub fn toggle_keyboard(target: PanelId, cx: &mut App) -> bool {
    if visible_session(cx).is_some_and(|s| s.target == target && s.mode == KeyboardMode::Persistent)
    {
        dismiss_keyboard(cx);
        false
    } else {
        show_keyboard(target, KeyboardMode::Persistent, cx);
        true
    }
}

pub fn keyboard_visible(target: PanelId, cx: &App) -> bool {
    visible_session(cx).is_some_and(|s| s.target == target)
}

/// 出しているキーボードが読み込み終えた配列（[`Keyboard`]）を `read` で読む。キーボードを出していない間と、
/// 配列を読み込んでいる間、読み込みに失敗した後（表示は前の配列のまま）は `None`。OS キーボードは US 配列で始まり、OS の配列が
/// 分かると読み込みなおす。
pub fn shown_keyboard<R>(cx: &App, read: impl FnOnce(&Keyboard) -> R) -> Option<R> {
    let routing = cx.try_global::<InputRouting>()?;
    let panel = routing.active?.panel?;
    let view = routing
        .view
        .as_ref()
        .filter(|(p, _)| *p == panel)?
        .1
        .upgrade()?;
    let view = view.read(cx);
    view.keyboard
        .as_ref()
        .filter(|_| !view.loading && view.error.is_none())
        .map(read)
}

/// 出しているキーボードの読み込みの世代（キーボードを出した回数と、そのキーボードが配列を選んだ回数）。配列が替わって
/// 戻っても、閉じて同じ配列で出し直しても値は戻らないので、前後で比べれば間に配列を読み込みなおしたことが分かる。
/// キーボードを出していない間は `None`。
pub fn shown_generation(cx: &App) -> Option<(u64, u64)> {
    let routing = cx.try_global::<InputRouting>()?;
    let session = routing.active?;
    let panel = session.panel?;
    let view = routing
        .view
        .as_ref()
        .filter(|(p, _)| *p == panel)?
        .1
        .upgrade()?;
    Some((session.generation, view.read(cx).generation()))
}

/// ポインターで別の場所を選択した場合のみ一時キーボードを閉じる。
pub fn pointer_selected(panel: Option<PanelId>, cx: &mut App) {
    if cx
        .try_global::<InputRouting>()
        .and_then(|r| r.active)
        .is_some_and(|s| s.mode == KeyboardMode::Transient && s.panel.is_some() && s.panel != panel)
    {
        dismiss_keyboard(cx);
    }
}

/// 画面 `panel` を再描画する途中で、状態を取り込んだ後に呼ぶ。閉じる画面の欄へまだ入れていない入力を入れる（閉じたことが
/// 再描画の途中で分かると、[`panel_closed`] の時点ではそのウィンドウを借りられない）。
pub fn after_sync(panel: PanelId, window: &mut Window, cx: &mut App) {
    ime::closed_in(panel, window, cx);
}

pub fn panel_closed(panel: PanelId, cx: &mut App) {
    if !cx.has_global::<InputRouting>() {
        return;
    }
    ime::closing(panel, cx);
    let routing = cx.global_mut::<InputRouting>();
    routing.receivers.remove(&panel);
    if let Some(session) = routing.active.filter(|s| s.panel == Some(panel)) {
        routing.active = None;
        ime::finish(cx);
        redraw_nav_bar(session.target, cx);
        // キーボードの閉じるボタンは `dismiss_keyboard` を通らないので、ここでも OS 側の部品を放す。
        ime::os::closed(cx);
    } else if routing.active.is_some_and(|s| s.target == panel) && !detach_os_keyboard(panel, cx) {
        dismiss_keyboard(cx);
    }
}

/// 呼び出し元が非表示になった場合（ダッシュボードごと非表示にしたドック中の画面等）、nyaw の入力欄のキーボードも閉じる。
/// キーボードは呼び出し元の子ではないため、自動的には非表示にならない。OS キーボードは閉じず、自分が呼び出しに従って隠れる。
/// 隠れたら、変換中の文字列を確定して OS 側の部品を解放する（隠れている間に実際のキーボードで打つ字を、横取りしない）。
/// ピン留めしたパネルがあって出し続けるときは、見えないウィンドウへ入力しないよう、隠れた呼び出し元から切り離す。
pub fn panel_hidden(panel: PanelId, cx: &mut App) {
    let Some(session) = cx.try_global::<InputRouting>().and_then(|r| r.active) else {
        return;
    };
    match session.mode {
        KeyboardMode::Transient if session.target == panel => dismiss_keyboard(cx),
        KeyboardMode::Persistent if session.panel == Some(panel) => {
            ime::finish(cx);
            ime::os::closed(cx);
            redraw_nav_bar(session.target, cx);
        }
        KeyboardMode::Persistent if session.target == panel && any_pinned(cx) => {
            detach_os_keyboard(panel, cx);
        }
        _ => {}
    }
}

/// 隠れていたパネルがまた出た。OS キーボードなら、[`panel_hidden`] で解放した OS 側の部品につなぎ直す。
pub fn panel_shown(panel: PanelId, cx: &mut App) {
    if let Some(session) = cx.try_global::<InputRouting>().and_then(|r| r.active)
        && session.panel == Some(panel)
        && session.mode == KeyboardMode::Persistent
    {
        ime::os::opened(cx);
        redraw_nav_bar(session.target, cx);
    }
}

fn gpui_key(stroke: &Stroke) -> Keystroke {
    let symbol = stroke.symbols.first().and_then(|s| s.name()).unwrap_or("");
    let key = match symbol {
        "BackSpace" => "backspace".into(),
        "Return" | "KP_Enter" => "enter".into(),
        "Tab" | "ISO_Left_Tab" => "tab".into(),
        "Escape" => "escape".into(),
        "space" => "space".into(),
        "Delete" | "KP_Delete" => "delete".into(),
        "Prior" | "KP_Prior" => "pageup".into(),
        "Next" | "KP_Next" => "pagedown".into(),
        _ => stroke
            .symbols
            .first()
            .and_then(|s| s.char())
            .filter(|c| !c.is_control())
            .map(|c| c.to_string())
            .unwrap_or_else(|| symbol.trim_start_matches("KP_").to_lowercase()),
    };
    Keystroke {
        key,
        key_char: (!stroke.text.is_empty()).then(|| stroke.text.clone()),
        modifiers: Modifiers {
            control: stroke.control,
            alt: stroke.alt,
            shift: stroke.shift,
            platform: stroke.super_key,
            function: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        panel::{HAND_DISTANCE, INSET, SIZE_SCALE},
        *,
    };
    use gpui::TestAppContext;
    use kernel::Vec2;
    use std::cell::RefCell;

    /// 呼び出し元が閉じても隠れても、nyaw の入力欄のキーボードは閉じる（子ではないので自分では消えない）。
    #[gpui::test]
    fn closing_or_hiding_the_caller_closes_the_field_keyboard(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for gone in [panel_closed, panel_hidden] {
                cx.default_global::<InputRouting>().active = Some(Session {
                    target: 5,
                    panel: Some(9),
                    mode: KeyboardMode::Transient,
                    generation: 1,
                });
                gone(5, cx);
                assert!(cx.global::<InputRouting>().active.is_none());
                let ctl = cx.global_mut::<panels::PanelControl>();
                let commands = &mut ctl.panels.get_mut(&9).unwrap().commands;
                assert_eq!(std::mem::take(commands), [PanelCommand::Close]);
            }
        });
    }

    /// OS キーボードは、呼び出し元が隠れても閉じても残る。隠れただけなら送信先を変えず、閉じたらキーボード自身のパネルから
    /// 送信する。
    #[gpui::test]
    fn the_os_keyboard_outlives_its_caller(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(toggle_os_keyboard(5, cx));
            let session = cx.global_mut::<InputRouting>().active.as_mut();
            session.unwrap().panel = Some(9);
            panel_hidden(5, cx);
            assert_eq!(cx.global::<InputRouting>().active.unwrap().target, 5);
            panel_closed(5, cx);
            assert_eq!(cx.global::<InputRouting>().active.unwrap().target, 9);
            send_key(9, input("a"), cx);
        });
        cx.update(|cx| {
            assert_eq!(cx.global::<InputRouting>().error, None);
            let commands = &cx.global::<panels::PanelControl>().panels[&9].commands;
            assert!(
                matches!(commands[..], [PanelCommand::TypeToOs { .. }]),
                "{commands:?}"
            );
            panel_closed(9, cx);
            let routing = cx.global::<InputRouting>();
            assert!(routing.active.is_none() && routing.receivers.is_empty());
        });
    }

    /// ピン留めしたパネルがある間は呼び出しに従わせず、隠れた呼び出し元から切り離す。
    #[gpui::test]
    fn a_pinned_panel_keeps_the_os_keyboard_out(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(toggle_os_keyboard(5, cx));
            let session = cx.global_mut::<InputRouting>().active.as_mut();
            session.unwrap().panel = Some(9);
            for pinned in [false, true, false, true] {
                let ctl = cx.global_mut::<panels::PanelControl>();
                ctl.panels.entry(3).or_default().pinned = pinned;
                sync_summon(cx);
                sync_summon(cx);
                let ctl = cx.global_mut::<panels::PanelControl>();
                let commands = &mut ctl.panels.entry(9).or_default().commands;
                let sent = std::mem::take(commands);
                assert_eq!(sent, [PanelCommand::FollowSummon(!pinned)]);
            }
            panel_hidden(5, cx);
            assert_eq!(cx.global::<InputRouting>().active.unwrap().target, 9);
        });
    }

    /// 隠れている OS キーボードは、閉じていなくても出ているとはみなさない。トグルを押すと、閉じずに出し直す。
    #[gpui::test]
    fn toggling_a_hidden_os_keyboard_brings_up_a_new_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(toggle_os_keyboard(5, cx));
            let session = cx.global_mut::<InputRouting>().active.as_mut();
            session.unwrap().panel = Some(9);
            assert!(keyboard_visible(5, cx));
            let ctl = cx.global_mut::<panels::PanelControl>();
            ctl.panels.entry(9).or_default().status.hidden = true;
            panel_hidden(9, cx);
            assert!(!keyboard_visible(5, cx));
            assert!(cx.global::<InputRouting>().active.is_some());
            assert!(toggle_os_keyboard(5, cx));
            assert!(keyboard_visible(5, cx));
            let ctl = cx.global::<panels::PanelControl>();
            assert_eq!(ctl.spawns.len(), 2);
            assert_eq!(ctl.panels[&9].commands, [PanelCommand::Close]);
        });
    }

    fn input(text: &str) -> KeyboardInput {
        KeyboardInput {
            layout: Layout::new("us", ""),
            stroke: Stroke {
                code: 30,
                text: text.into(),
                ..Stroke::default()
            },
        }
    }

    /// OS キーボードのトグルの色を合わせるため、キーボードを出す・閉じるたびに持ち主のバー（だけ）を再描画させる。
    #[gpui::test]
    fn showing_and_dismissing_redraws_the_owners_nav_bar(cx: &mut TestAppContext) {
        let redraw = |cx: &mut App, id| {
            std::mem::take(
                &mut cx
                    .default_global::<panels::PanelControl>()
                    .panels
                    .entry(id)
                    .or_default()
                    .redraw,
            )
        };
        cx.update(|cx| {
            cx.default_global::<panels::PanelControl>()
                .nav_bars
                .insert(0, 5);
            assert!(toggle_keyboard(0, cx));
            assert!(redraw(cx, 5) && !redraw(cx, 0));
            assert!(!toggle_keyboard(0, cx));
            assert!(redraw(cx, 5));
        });
    }

    /// OS キーボードを譲ると、閉じずに打つ先だけが変わり、元のパネルへはもう届かない。
    #[gpui::test]
    fn handing_over_the_os_keyboard_keeps_it_open_for_the_new_target(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(toggle_os_keyboard(0, cx));
            let spawns = cx.global::<panels::PanelControl>().spawns.len();
            assert!(
                !hand_over_os_keyboard(7, 1, cx),
                "出ていない先からは譲らない"
            );
            assert!(hand_over_os_keyboard(0, 1, cx));
            let routing = cx.global::<InputRouting>();
            assert_eq!(routing.active.unwrap().target, 1);
            assert!(!routing.receivers.contains_key(&0) && routing.receivers.contains_key(&1));
            assert_eq!(cx.global::<panels::PanelControl>().spawns.len(), spawns);
            assert!(!toggle_os_keyboard(1, cx));
        });
    }

    #[gpui::test]
    fn one_panel_receives_each_input_and_closed_targets_never_fall_back(cx: &mut TestAppContext) {
        let first = Rc::new(RefCell::new(String::new()));
        let second = Rc::new(RefCell::new(String::new()));
        let (a, b) = (first.clone(), second.clone());
        cx.update(|cx| {
            register_input(
                0,
                move |input, _| {
                    a.borrow_mut().push_str(&input.stroke.text);
                    Ok(())
                },
                cx,
            );
            register_input(
                1,
                move |input, _| {
                    b.borrow_mut().push_str(&input.stroke.text);
                    Ok(())
                },
                cx,
            );
            send_key(0, input("a"), cx);
        });
        cx.run_until_parked();
        assert_eq!(&*first.borrow(), "a");
        assert!(second.borrow().is_empty());
        cx.update(|cx| send_key(1, input("b"), cx));
        cx.run_until_parked();
        assert_eq!(&*first.borrow(), "a");
        assert_eq!(&*second.borrow(), "b");
        cx.update(|cx| {
            cx.default_global::<panels::PanelControl>()
                .panels
                .entry(0)
                .or_default()
                .status
                .closed = true;
            send_key(0, input("discard"), cx);
        });
        cx.run_until_parked();
        assert_eq!(&*first.borrow(), "a");
        assert_eq!(&*second.borrow(), "b");
        cx.update(|cx| send_key(9, input("missing"), cx));
        cx.run_until_parked();
        assert_eq!(&*second.borrow(), "b");
    }

    #[gpui::test]
    fn persistent_and_transient_sessions_have_distinct_dismissal_rules(cx: &mut TestAppContext) {
        cx.update(|cx| {
            show_keyboard(0, KeyboardMode::Persistent, cx);
            cx.global_mut::<InputRouting>()
                .active
                .as_mut()
                .unwrap()
                .panel = Some(10);
            pointer_selected(Some(8), cx);
            assert_eq!(cx.global::<InputRouting>().active.unwrap().panel, Some(10));
            show_keyboard(1, KeyboardMode::Transient, cx);
            assert_eq!(
                cx.global::<panels::PanelControl>().panels[&10].commands,
                [PanelCommand::Close]
            );
            assert_eq!(cx.global::<InputRouting>().active.unwrap().target, 1);
            let specs = &cx.global::<panels::PanelControl>().spawns;
            assert_eq!(specs.len(), 2);
            assert!(
                specs
                    .iter()
                    .all(|s| s.parent().is_none() && !s.is_locked() && s.typing_center().is_some())
            );
            cx.global_mut::<InputRouting>()
                .active
                .as_mut()
                .unwrap()
                .panel = Some(11);
            pointer_selected(Some(11), cx);
            assert!(cx.global::<InputRouting>().active.is_some());
            pointer_selected(Some(1), cx);
            assert!(cx.global::<InputRouting>().active.is_none());
            assert_eq!(
                cx.global::<panels::PanelControl>().panels[&11].commands,
                [PanelCommand::Close]
            );
            assert!(toggle_keyboard(0, cx));
            assert!(!toggle_keyboard(0, cx));
            assert!(cx.global::<InputRouting>().active.is_none());
        });
    }

    #[gpui::test]
    fn spawned_keyboard_is_in_front_of_the_head_with_home_centered_and_independent(
        cx: &mut TestAppContext,
    ) {
        let mut kernel = kernel::Kernel::with_backend(
            kernel::vr::mock::MockBackend::default(),
            kernel::Config::default(),
        );
        let target = kernel
            .add_panel(
                "target",
                kernel::Pose::new(
                    kernel::vr::Vec3::new(1., 2., -2.),
                    kernel::vr::Quat::IDENTITY,
                ),
                Vec2::new(1.2, 1.),
                (1200, 1000),
            )
            .unwrap();
        cx.update(|cx| {
            show_keyboard(target, KeyboardMode::Transient, cx);
            let spec = cx.global::<panels::PanelControl>().spawns.last().unwrap();
            let pose = spec.pose_for(&kernel, 1);
            // 対象パネル（右上）ではなく、頭の前の少し下に出る。
            let hmd = kernel.hmd();
            let local = hmd.leveled().inverse().transform_point(pose.position);
            assert!(local.y < -0.2 && local.z < -0.4, "{local}");
            // ホームポジションが対象の中心の左右に来る（頭の正面ではなく）。
            let home = pose.transform_point(
                // 種類を選んでいなければテンキーレスで、変換するキーボードが無いので候補欄は無い。
                kernel::vr::Vec3::X
                    * home_offset(KeyboardType::Tenkeyless, spec.resolution(), 0.).x
                    * spec.base_size().x,
            );
            let target_x = kernel.panel(target).pose.position.x;
            assert!((home.x - target_x).abs() < 1e-4, "{home}");
            // 左右の向きは対象と同じ（頭の方へ回り込まない）で、仰ぐ角度だけ頭へ向ける。
            let normal = pose.orientation * kernel::vr::Vec3::Z;
            assert!(normal.x.abs() < 1e-4 && normal.z > 0.5, "{normal}");
            assert!(spec.parent().is_none());
            let panel = kernel
                .add_panel("keyboard", pose, spec.base_size(), spec.resolution())
                .unwrap();
            kernel.apply(target, PanelCommand::Place(kernel::Pose::IDENTITY));
            kernel.tick();
            assert_eq!(kernel.panel(panel).pose, pose);
            assert_eq!(kernel.panel(panel).parent, None);
        });
    }
    /// 標準の大きさでは、キーの大きさが種類によらずそろう。[`SIZE_SCALE`] で割ると、フルサイズはホームポジションに向けた
    /// 手首を外へ 22.5° 倒して遠い方のキーの端にちょうど届き、ほかの種類はその内側に収まる。
    #[gpui::test]
    fn keys_are_the_same_size_across_types_and_a_light_wrist_tilt_reaches_them(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut pitches = Vec::new();
            for kind in KeyboardType::ALL {
                cx.default_global::<preferences::State>().current.keyboard = kind;
                dismiss_keyboard(cx);
                show_keyboard(0, KeyboardMode::Persistent, cx);
                let spec = cx
                    .global_mut::<panels::PanelControl>()
                    .spawns
                    .pop()
                    .unwrap();
                // パネルの中心から見たキーの並びの左右の端と、出す位置の基準（ホームポジション）（m）。
                let m_per_px = spec.base_size().x / spec.resolution().0 as f32;
                let inset = INSET;
                let left = (inset - spec.resolution().0 as f32 / 2.) * m_per_px;
                let right = left + kind.width() * view::KEY_UNIT * m_per_px;
                let home = spec.typing_center().unwrap();
                let tilt = |x: f32| {
                    ((x - home).abs() / SIZE_SCALE / HAND_DISTANCE)
                        .atan()
                        .to_degrees()
                };
                let far = tilt(left).max(tilt(right));
                if kind == KeyboardType::Full {
                    assert!((far - 22.5).abs() < 1e-3, "{kind:?}: {far}");
                } else {
                    assert!(far < 22.5, "{kind:?}: {far}");
                }
                pitches.push((m_per_px, spec.base_size().y / spec.resolution().1 as f32));
            }
            let (x, y) = pitches[0];
            for (kind, &(px, py)) in KeyboardType::ALL.iter().zip(&pitches) {
                assert!((px / x - 1.).abs() < 1e-4, "{kind:?}: {px} != {x}");
                assert!((py / y - 1.).abs() < 1e-4, "{kind:?}: {py} != {y}");
            }
        });
    }

    /// 種類か大きさの設定を変えると、出ているキーボードのパネルがその標準の大きさになり、掴む点もホームポジションへ移る。
    /// ホームポジションは空間で動かない。大きさの設定は、キーの並びの形を変えずにパネルの大きさだけに掛かる。
    #[gpui::test]
    fn changing_the_type_or_size_resizes_the_open_keyboard_around_the_home_position(
        cx: &mut TestAppContext,
    ) {
        let mut opened = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            show_keyboard(0, KeyboardMode::Persistent, cx);
            let spec = cx
                .default_global::<panels::PanelControl>()
                .spawns
                .pop()
                .unwrap();
            // 種類を選んでいなければテンキーレス。
            assert_eq!(
                spec.resolution(),
                panel_resolution(KeyboardType::Tenkeyless, 18.5, 0.)
            );
            opened = Some((spec.base_size(), spec.resolution()));
            panels::PanelRoot::new(spec.build(1, window, cx))
        });
        cx.run_until_parked();
        // 同じパネルをカーネルにも置き、キューイングされた操作を流してホームポジションの空間の位置を見る。
        let (size, resolution) = opened.unwrap();
        let mut kernel = kernel::Kernel::with_backend(
            kernel::vr::mock::MockBackend::default(),
            kernel::Config::default(),
        );
        let pose = kernel::Pose::new(
            kernel::vr::Vec3::new(0.3, 1.1, -0.7),
            kernel::vr::Quat::from_rotation_y(0.4) * kernel::vr::Quat::from_rotation_x(-0.5),
        );
        let id = kernel
            .add_panel("keyboard", pose, size, resolution)
            .unwrap();
        kernel.apply(
            id,
            PanelCommand::GrabAnchor(Some(grab_anchor(
                KeyboardType::Tenkeyless,
                resolution,
                0.,
                size.x,
            ))),
        );
        let home = |kernel: &kernel::Kernel<kernel::vr::mock::MockBackend>| {
            let panel = kernel.panel(id);
            (panel.pose * panel.grab_anchor.unwrap()).position
        };
        let fixed = home(&kernel);
        for (kind, scale) in [
            (KeyboardType::Compact, 1.),
            (KeyboardType::Full, 1.),
            (KeyboardType::Full, 2.),
        ] {
            cx.update(|window, cx| {
                let current = &mut cx.default_global::<preferences::State>().current;
                (current.keyboard, current.keyboard_scale) = (kind, scale);
                window.refresh();
            });
            cx.run_until_parked();
            let width = kind.width();
            let (to, size) = (
                panel_resolution(kind, width, 0.),
                panel_size(kind, width, 0., scale),
            );
            assert!(
                size.abs_diff_eq(panel_size(kind, width, 0., 1.) * scale, 1e-6),
                "{size}"
            );
            let commands = cx.update(|_, cx| {
                std::mem::take(
                    &mut cx
                        .global_mut::<panels::PanelControl>()
                        .panels
                        .get_mut(&1)
                        .unwrap()
                        .commands,
                )
            });
            assert_eq!(
                commands,
                [
                    PanelCommand::Resize(to.0, to.1),
                    PanelCommand::FitHeight(size.y),
                    PanelCommand::MoveGrabAnchorAcross(home_offset(kind, to, 0.)),
                ]
            );
            for command in commands {
                kernel.apply(id, command);
            }
            assert!(kernel.panel(id).size.abs_diff_eq(size, 1e-5), "{kind:?}");
            assert!(home(&kernel).abs_diff_eq(fixed, 1e-5), "{kind:?} {scale}");
            assert_eq!(kernel.panel(id).pose.orientation, pose.orientation);
        }
    }

    /// 候補欄を出し入れしても（開いた後にエンジンの一覧が読めて、変換するキーボードが加わったときなど）、パネルの高さが
    /// 変わるだけで、キーの並びは空間で動かない。掴む点も、キーの並びの同じ点のまま。手で変えた大きさも残す。
    #[test]
    fn adding_or_removing_the_candidate_bar_keeps_the_keys_in_place() {
        type Kernel = kernel::Kernel<kernel::vr::mock::MockBackend>;
        let kind = KeyboardType::Tenkeyless;
        let width = kind.width();
        for (from_above, to_above) in [(0., 40.), (40., 0.)] {
            let mut kernel = Kernel::with_backend(Default::default(), kernel::Config::default());
            let pose = kernel::Pose::new(
                kernel::vr::Vec3::new(0.3, 1.1, -0.7),
                kernel::vr::Quat::from_rotation_y(0.4) * kernel::vr::Quat::from_rotation_x(-0.5),
            );
            let from = panel_resolution(kind, width, from_above);
            // 手で標準より大きくしてある。
            let size = panel_size(kind, width, from_above, 1.) * 1.3;
            let id = kernel.add_panel("keyboard", pose, size, from).unwrap();
            kernel.apply(
                id,
                PanelCommand::GrabAnchor(Some(grab_anchor(kind, from, from_above, size.x))),
            );
            // キーの並びの左上の角の、空間の位置。キーの並びはパネルの上の縁から余白と候補欄の分だけ下にある。
            let corner = |kernel: &Kernel, resolution: (u32, u32), above: f32| {
                let panel = kernel.panel(id);
                let m_per_px = panel.size.x / resolution.0 as f32;
                panel.pose.transform_point(kernel::vr::Vec3::new(
                    (INSET - resolution.0 as f32 / 2.) * m_per_px,
                    (resolution.1 as f32 / 2. - INSET - above) * m_per_px,
                    0.,
                ))
            };
            let home = |kernel: &Kernel| {
                let panel = kernel.panel(id);
                (panel.pose * panel.grab_anchor.unwrap()).position
            };
            let (corner_before, home_before) = (corner(&kernel, from, from_above), home(&kernel));
            let width_before = kernel.panel(id).size.x;
            let to = panel_resolution(kind, width, to_above);
            for command in [
                PanelCommand::Resize(to.0, to.1),
                PanelCommand::MoveGrabAnchorAcross(home_offset(kind, to, to_above)),
            ] {
                kernel.apply(id, command);
            }
            let after = corner(&kernel, to, to_above);
            assert!(
                after.abs_diff_eq(corner_before, 1e-5),
                "{after} {corner_before}"
            );
            assert!(home(&kernel).abs_diff_eq(home_before, 1e-5), "{from_above}");
            // 1 px あたりの長さ（手で変えた大きさ）は変わらない。
            assert!((kernel.panel(id).size.x - width_before).abs() < 1e-6);
        }
    }

    /// 開いたキーボードのパネル（種類 `kind`、配列 `layout`）を、解像度どおりのウィンドウに出す。
    fn open<'a>(
        cx: &'a mut TestAppContext,
        kind: KeyboardType,
        layout: &str,
        stretch: f32,
    ) -> (&'a mut gpui::VisualTestContext, (u32, u32)) {
        let db = kernel::subsystems::keyboard::Database::bundled().unwrap();
        let keyboard = db.keyboard(&Layout::new(layout, "")).unwrap();
        let resolution = panel_resolution(kind, keyboard.width(kind, stretch), 0.);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let current = &mut cx.default_global::<preferences::State>().current;
            (current.keyboard, current.enter_stretch) = (kind, stretch);
            dismiss_keyboard(cx);
            show_keyboard(0, KeyboardMode::Persistent, cx);
            let spec = cx
                .default_global::<panels::PanelControl>()
                .spawns
                .pop()
                .unwrap();
            let view = spec.build(1, window, cx);
            let panel = view.clone().downcast::<KeyboardPanel>().unwrap();
            panel.read(cx).keyboard.clone().update(cx, |view, _| {
                view.keyboard = Some(keyboard);
                view.source = LayoutSource::Fixed;
                view.loading = false;
            });
            panels::PanelRoot::new(view)
        });
        cx.simulate_resize(gpui::size(
            gpui::px(resolution.0 as f32),
            gpui::px(resolution.1 as f32),
        ));
        cx.run_until_parked();
        (cx, resolution)
    }

    /// 出したキーボードが読み込み終えた配列を読める。読み込み中と、閉じた後は読めない。
    #[gpui::test]
    fn the_shown_keyboard_is_the_one_that_finished_loading(cx: &mut TestAppContext) {
        let (cx, _) = open(cx, KeyboardType::Compact, "de", 0.);
        let shown = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| shown_keyboard(cx, |k| k.layout.name.clone()))
        };
        assert_eq!(shown(cx).as_deref(), Some("de"));
        cx.update(|_, cx| {
            let routing = cx.global::<InputRouting>();
            let view = routing.view.as_ref().unwrap().1.upgrade().unwrap();
            view.update(cx, |view, _| view.loading = true);
        });
        assert_eq!(shown(cx), None);
        // 読み込み終えた状態から閉じる。閉じたビューを読まないことを確認する。
        cx.update(|_, cx| {
            let routing = cx.global::<InputRouting>();
            let view = routing.view.as_ref().unwrap().1.upgrade().unwrap();
            view.update(cx, |view, _| view.loading = false);
        });
        assert_eq!(shown(cx).as_deref(), Some("de"));
        let first = cx.update(|_, cx| shown_generation(cx)).unwrap();
        cx.update(|_, cx| dismiss_keyboard(cx));
        assert_eq!(shown(cx), None);
        assert_eq!(cx.update(|_, cx| shown_generation(cx)), None);
        // 閉じて出し直したキーボードは、配列を選んだ回数が同じでも、前の世代とは違う。
        let _panel = cx.update(|window, cx| {
            show_keyboard(0, KeyboardMode::Persistent, cx);
            let spec = cx
                .default_global::<panels::PanelControl>()
                .spawns
                .pop()
                .unwrap();
            spec.build(1, window, cx)
        });
        let again = cx.update(|_, cx| shown_generation(cx)).unwrap();
        assert_eq!(again.1, first.1, "{first:?} {again:?}");
        assert_ne!(again, first);
    }

    /// どの種類も Esc と F1〜F12 を 1u ずつ詰めて並べ（F1 は数字の1の真上）、余った 2u（右端を伸ばせばその分広い）に、
    /// キーの形の地球儀のキーと閉じるボタンを置く。キーの上に段は設けず、F キーの段の下に隙間なく数字の段が続く。
    /// 閉じるボタンの右端はメインのキーの右端（Backspace の右端）に揃い、右端を伸ばすと一緒に伸びる。
    #[gpui::test]
    fn the_function_row_is_packed_and_closes_from_its_right_end(cx: &mut TestAppContext) {
        for kind in KeyboardType::ALL {
            for (layout, stretch) in [("us", 0.), ("jp", 0.), ("jp", 1.)] {
                let (cx, _) = open(cx, kind, layout, stretch);
                let at = format!("{kind:?} {layout} +{stretch}u");
                let inset = INSET;
                let keys = cx.debug_bounds("virtual-keyboard").unwrap();
                assert_eq!(f32::from(keys.origin.y), inset, "{at}");
                let gap = KeyAppearance::for_type(kind).gap;
                let [esc, f1, f12, globe, digit, backspace] = [
                    "key-ESC",
                    "key-FK01",
                    "key-FK12",
                    "key-GLOBE",
                    "key-AE01",
                    "key-BKSP",
                ]
                .map(|s| cx.debug_bounds(s).unwrap());
                assert_eq!(f32::from(esc.size.width), view::KEY_UNIT - gap, "{at}");
                assert_eq!(f1.left(), digit.left(), "{at}");
                assert!(
                    (f32::from(f1.origin.x - esc.right()) - gap).abs() < 0.01,
                    "{at}"
                );
                assert!(
                    (f32::from(f12.right() - keys.origin.x) - (13. * view::KEY_UNIT - gap / 2.))
                        .abs()
                        < 0.01,
                    "{at}"
                );
                assert!(
                    (f32::from(digit.origin.y - f1.bottom()) - gap).abs() < 0.01,
                    "{at}"
                );
                // 地球儀のキーと閉じるボタンはキーと同じ隙間で F12 の右に並び、閉じるボタンの右端は Backspace の右端（伸ばせば一緒に伸びる）に揃う。
                let close = cx.debug_bounds("close-keyboard").unwrap();
                for (left, right) in [(f12, globe), (globe, close)] {
                    assert!(
                        (f32::from(right.left() - left.right()) - gap).abs() < 0.01,
                        "{at}"
                    );
                }
                assert!(
                    (f32::from(close.right() - backspace.right())).abs() < 0.01,
                    "{at}"
                );
                assert_eq!(
                    (close.top(), close.size.height),
                    (f12.top(), f12.size.height),
                    "{at}"
                );
                let wide = kind.width() + if layout == "jp" { stretch } else { 0. };
                assert!(
                    (f32::from(keys.size.width) - wide * view::KEY_UNIT).abs() < 0.01,
                    "{at}"
                );
            }
        }
    }

    /// 6角形の Enter の配列では、右端を伸ばす設定を変えると、開いているキーボードのパネルも伸ばした幅に合わせる。
    /// 長方形の Enter の配列では幅は変わらない。
    #[gpui::test]
    fn stretching_the_enter_resizes_the_open_keyboard_only_for_a_stepped_enter(
        cx: &mut TestAppContext,
    ) {
        for (layout, wide) in [("jp", 24.), ("us", 23.)] {
            let (cx, from) = open(cx, KeyboardType::Full, layout, 0.);
            let take = |cx: &mut gpui::VisualTestContext| {
                cx.update(|_, cx| {
                    let control = cx.global_mut::<panels::PanelControl>();
                    control
                        .panels
                        .get_mut(&1)
                        .map(|p| std::mem::take(&mut p.commands))
                        .unwrap_or_default()
                })
            };
            take(cx);
            cx.update(|window, cx| {
                cx.default_global::<preferences::State>()
                    .current
                    .enter_stretch = 1.;
                window.refresh();
            });
            cx.run_until_parked();
            let commands = take(cx);
            let to = panel_resolution(KeyboardType::Full, wide, 0.);
            if layout == "jp" {
                // 幅だけが変わったので、標準の高さへは戻さない（手で変えた大きさを残す）。
                assert_eq!(
                    commands,
                    [
                        PanelCommand::Resize(to.0, to.1),
                        PanelCommand::MoveGrabAnchorAcross(home_offset(KeyboardType::Full, to, 0.)),
                    ],
                    "{layout}"
                );
                // 手で大きくしたパネルに流しても、高さはそのままで、ホームポジションは空間で動かない。
                let mut kernel = kernel::Kernel::with_backend(
                    kernel::vr::mock::MockBackend::default(),
                    kernel::Config::default(),
                );
                let pose = kernel::Pose::new(
                    kernel::vr::Vec3::new(0.3, 1.1, -0.7),
                    kernel::vr::Quat::from_rotation_y(0.4),
                );
                let size = panel_size(KeyboardType::Full, 23., 0., 1.) * 1.3;
                let id = kernel.add_panel("keyboard", pose, size, from).unwrap();
                kernel.apply(
                    id,
                    PanelCommand::GrabAnchor(Some(grab_anchor(
                        KeyboardType::Full,
                        from,
                        0.,
                        size.x,
                    ))),
                );
                let home = |kernel: &kernel::Kernel<kernel::vr::mock::MockBackend>| {
                    let panel = kernel.panel(id);
                    (panel.pose * panel.grab_anchor.unwrap()).position
                };
                let fixed = home(&kernel);
                for command in commands {
                    kernel.apply(id, command);
                }
                let panel = kernel.panel(id);
                assert!((panel.size.y - size.y).abs() < 1e-6, "{}", panel.size);
                assert!(
                    (panel.size.x - size.x * to.0 as f32 / from.0 as f32).abs() < 1e-6,
                    "{}",
                    panel.size
                );
                assert!(home(&kernel).abs_diff_eq(fixed, 1e-5));
            } else {
                assert!(
                    !commands
                        .iter()
                        .any(|c| matches!(c, PanelCommand::Resize(..))),
                    "{layout}: {commands:?}"
                );
            }
            let keys = cx.debug_bounds("virtual-keyboard").unwrap();
            assert!(
                (f32::from(keys.size.width) - wide * view::KEY_UNIT).abs() < 0.01,
                "{layout}"
            );
        }
    }

    /// 候補欄は、候補が届くと少しずつ出て、広げるボタンで少しずつキーの並びの上まで広がり、変換が終わると引っ込む。その間、
    /// キーは動かない。
    #[gpui::test]
    fn the_candidate_bar_slides_without_moving_the_keys(cx: &mut TestAppContext) {
        use kernel::subsystems::ime::{Event, Segment, State, Update};
        cx.update(|cx| {
            cx.set_global(design::Motion::default());
            let mozc = preferences::LanguageKeyboard {
                language: "ja".into(),
                engine: Some("mozc".into()),
                form: preferences::KeyboardForm::Xkb {
                    layout: "us".into(),
                    variant: String::new(),
                },
            };
            preferences::edit_keyboards(cx, |k| *k = k.clone().with([mozc]));
        });
        design::drive::hold();
        let db = kernel::subsystems::keyboard::Database::bundled().unwrap();
        let keyboard = db.keyboard(&Layout::new("us", "")).unwrap();
        let mut size = (0, 0);
        let mut session = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            focus_input(0, &cx.focus_handle(), window, cx);
            let control = cx.default_global::<panels::PanelControl>();
            session = control.requests.drain(..).find_map(|r| match r {
                kernel::Request::Ime(kernel::subsystems::ime::Command::Begin {
                    session, ..
                }) => Some(session),
                _ => None,
            });
            show_keyboard(0, KeyboardMode::Transient, cx);
            let control = cx.default_global::<panels::PanelControl>();
            let spec = control.spawns.pop().unwrap();
            size = spec.resolution();
            let view = spec.build(1, window, cx);
            let panel = view.clone().downcast::<KeyboardPanel>().unwrap();
            let keys = panel.read(cx).keyboard.clone();
            keys.update(cx, |view, _| {
                view.keyboard = Some(keyboard);
                view.loading = false;
            });
            panels::PanelRoot::new(view)
        });
        cx.simulate_resize(gpui::size(gpui::px(size.0 as f32), gpui::px(size.1 as f32)));
        let send = |candidates: &[&str], cx: &mut gpui::VisualTestContext| {
            let preedit = candidates.iter().take(1).map(|text| Segment {
                text: (*text).into(),
                focused: true,
            });
            let update = Update {
                session: session.unwrap(),
                state: State {
                    preedit: preedit.collect(),
                    candidates: candidates.iter().map(|c| (*c).into()).collect(),
                    ..State::default()
                },
                ..Update::default()
            };
            cx.cx.update(|cx| ime::event(Event::Update(update), cx));
        };
        // 時計を `ms` 進めて再描画し、候補欄の高さ（無ければ0）とキーの並びの位置を返す。
        let after = |ms: u64, cx: &mut gpui::VisualTestContext| {
            design::drive::advance(std::time::Duration::from_millis(ms));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let bar = cx.debug_bounds("candidate-bar");
            (
                bar.map_or(0., |b| f32::from(b.size.height)),
                cx.debug_bounds("virtual-keyboard").unwrap(),
            )
        };
        let (none, keys) = after(0, cx);
        assert_eq!(none, 0.);
        // 出る途中と、出終わり。
        send(&["漢字", "感じ"], cx);
        after(0, cx);
        let (rising, at) = after(40, cx);
        let (row, _) = after(2000, cx);
        assert!(0. < rising && rising < row, "{rising} {row}");
        assert_eq!(at, keys);
        // 広げる途中と、広げ終わり。
        let toggle = cx.debug_bounds("candidates-toggle").unwrap().center();
        cx.simulate_click(toggle, gpui::Modifiers::none());
        after(0, cx);
        let (growing, at) = after(40, cx);
        let (full, _) = after(2000, cx);
        assert!(row < growing && growing < full, "{row} {growing} {full}");
        assert_eq!(at, keys);
        // 変換が終わると、縮みながら引っ込む。
        send(&[], cx);
        after(0, cx);
        let (falling, at) = after(40, cx);
        assert!(0. < falling && falling < full, "{falling}");
        assert_eq!(at, keys);
        assert_eq!(after(2000, cx), (0., keys));
    }

    #[gpui::test]
    fn summoned_keys_fit_the_card_and_close_button_closes_only_the_keyboard(
        cx: &mut TestAppContext,
    ) {
        let db = kernel::subsystems::keyboard::Database::bundled().unwrap();
        let keyboard = db.keyboard(&Layout::new("jp", "")).unwrap();
        let names: Vec<_> = keyboard
            .keycaps(KeyboardType::Tenkeyless, 0.)
            .into_iter()
            .map(|k| k.name)
            .collect();
        let resolution = panel_resolution(KeyboardType::Tenkeyless, 18.5, 0.);
        let (_, cx) = cx.add_window_view(|window, cx| {
            show_keyboard(0, KeyboardMode::Persistent, cx);
            let spec = cx
                .default_global::<panels::PanelControl>()
                .spawns
                .pop()
                .unwrap();
            assert!(!spec.is_locked());
            let view = spec.build(1, window, cx);
            let panel = view.clone().downcast::<KeyboardPanel>().unwrap();
            let keys = panel.read(cx).keyboard.clone();
            keys.update(cx, |view, _| {
                view.keyboard = Some(keyboard);
                view.source = LayoutSource::Fixed;
                view.loading = false;
                view.error = Some("A long OS status must not displace any keys".into());
            });
            panels::PanelRoot::new(view)
        });
        cx.simulate_resize(gpui::size(
            gpui::px(resolution.0 as f32),
            gpui::px(resolution.1 as f32),
        ));
        cx.run_until_parked();
        assert!(cx.debug_bounds("keyboard-error").is_none());
        let keys = cx.debug_bounds("virtual-keyboard").unwrap();
        let inset = INSET;
        assert_eq!(f32::from(keys.origin.x), inset);
        assert_eq!(f32::from(keys.origin.y), inset);
        assert!(f32::from(keys.right()) <= resolution.0 as f32 - inset);
        assert!(f32::from(keys.bottom()) <= resolution.1 as f32 - inset);
        for name in &names {
            let name = Box::leak(format!("key-{name}").into_boxed_str());
            let key = cx.debug_bounds(name).unwrap();
            assert!(key.origin.x >= keys.origin.x && key.origin.y >= keys.origin.y);
            assert!(
                key.right() <= keys.right() && key.bottom() <= keys.bottom(),
                "{name}"
            );
        }
        // 閉じるボタンはキーの並びの中（地球儀のキーの右）に収まり、どのキーにも重ならない。
        let close = cx.debug_bounds("close-keyboard").unwrap();
        assert!(close.top_right().x <= keys.right() && close.origin.y >= keys.origin.y);
        for name in &names {
            let name = Box::leak(format!("key-{name}").into_boxed_str());
            assert!(!cx.debug_bounds(name).unwrap().intersects(&close), "{name}");
        }
        let close = close.center();
        cx.simulate_click(close, gpui::Modifiers::none());
        cx.update(|_, cx| {
            assert_eq!(
                cx.global::<panels::PanelControl>().panels[&1].commands,
                [PanelCommand::Close]
            );
            assert!(!cx.global::<panels::PanelControl>().panels.contains_key(&0));
            panel_closed(1, cx);
            assert!(cx.global::<InputRouting>().active.is_none());
        });
    }
}
