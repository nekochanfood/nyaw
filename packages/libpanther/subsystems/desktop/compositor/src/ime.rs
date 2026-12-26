//! IME の中継。text-input-v3（アプリ）と input-method-v2・仮想キーボード（IME）を、smithay で中継する。

use super::*;

impl InputMethodHandler for State {
    fn new_popup(&mut self, surface: ImePopup) {
        self.ime_popup = Some(surface.clone());
        self.redraw_ime_parent(&surface);
    }

    fn dismiss_popup(&mut self, surface: ImePopup) {
        self.ime_popup = None;
        self.redraw_ime_parent(&surface);
    }

    fn popup_repositioned(&mut self, surface: ImePopup) {
        self.ime_popup = Some(surface.clone());
        self.redraw_ime_parent(&surface);
    }

    /// 変換候補ウィンドウの位置は、描画時にウィンドウの範囲から求める（[`render_popups`]）。
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.windows
            .iter()
            .find(|w| {
                w.window
                    .toplevel()
                    .is_some_and(|t| t.wl_surface() == parent)
            })
            .map(|w| w.window.geometry())
            .unwrap_or_default()
    }
}

smithay::delegate_text_input_manager!(State);
// IME（`input-method-v2`）は `smithay` に任せ、確定（commit）だけを自前で扱う（[`Dispatch<ZwpInputMethodV2>`]）。
delegate_global_dispatch!(State: [ZwpInputMethodManagerV2: InputMethodManagerGlobalData] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodManagerV2: ()] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodKeyboardGrabV2: InputMethodKeyboardUserData<State>] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputPopupSurfaceV2: InputMethodPopupSurfaceUserData] => InputMethodManagerState);

/// IME の確定（commit）では、アプリの文字入力欄に現在の serial の done を送信する。`smithay` は、IME の commit の serial が
/// IME へ送った done の数と違うと done(0) を送るが、foot などはそれを古い状態とみなして確定した文字列を破棄する。
/// アプリが変換中にカーソルの位置を伝えるたびに IME へ done が送られるため、serial はすぐにずれる（韓国語の入力では、
/// 次の音節を打つと前の音節が確定するため、前の音節が消えていた）。sway も IME の serial を見ずに done を送信する。
impl Dispatch<ZwpInputMethodV2, InputMethodUserData<State>> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        data: &InputMethodUserData<State>,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match &request {
            zwp_input_method_v2::Request::Commit { .. } => {
                // 確定までに変換中の文字列が送られなければ、変換中の文字列は消える（`input-method-v2` の規定）。
                state.preedit = (state.preedit.1.take().unwrap_or(false), None);
                state.seat.text_input().done(false);
                return;
            }
            zwp_input_method_v2::Request::SetPreeditString { text, .. } => {
                state.preedit.1 = Some(!text.is_empty());
            }
            _ => {}
        }
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<State>,
            State,
        >>::request(state, client, resource, request, data, dh, init);
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpInputMethodV2,
        data: &InputMethodUserData<State>,
    ) {
        state.preedit = (false, None);
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<State>,
            State,
        >>::destroyed(state, client, resource, data);
    }
}
delegate_virtual_keyboard_manager!(State);
