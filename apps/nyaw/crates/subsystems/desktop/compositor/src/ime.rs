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

    /// 変換候補の窓の位置は、描くときにウィンドウの範囲から求める（[`render_popups`]）。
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

// 文字入力欄（text-input-v3）は smithay に任せ、有効・無効だけを自前でも記録する（[`Dispatch<ZwpTextInputV3>`]）。
delegate_global_dispatch!(State: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_dispatch!(State: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
// IME（input-method-v2）は smithay に任せ、確定（commit）だけを自前で扱う（[`Dispatch<ZwpInputMethodV2>`]）。
delegate_global_dispatch!(State: [ZwpInputMethodManagerV2: InputMethodManagerGlobalData] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodManagerV2: ()] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodKeyboardGrabV2: InputMethodKeyboardUserData<State>] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputPopupSurfaceV2: InputMethodPopupSurfaceUserData] => InputMethodManagerState);

/// IME の確定（commit）では、アプリの文字入力欄に今の serial の done を送る。smithay は、IME の commit の serial が
/// IME へ送った done の数と違うと done(0) を送るが、foot などはそれを古い状態とみなして、確定した文字列を捨てる。
/// アプリが変換中にカーソルの位置を伝えるたびに IME へ done が送られるので、serial はすぐにずれる（韓国語の入力では、
/// 次の音節を打つと前の音節が確定するため、前の音節が消えていた）。sway も IME の serial を見ずに done を送る。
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
                // 確定までに変換中の文字列が送られなければ、変換中の文字列は消える（input-method-v2 の決まり）。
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

/// 文字入力欄の有効・無効を記録してから、smithay に渡す（[`State::text_fields`]）。
impl Dispatch<ZwpTextInputV3, TextInputUserData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        data: &TextInputUserData,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let at = match state.text_fields.iter().position(|(f, _, _)| f == resource) {
            Some(at) => at,
            None => {
                state.text_fields.push((resource.clone(), None, false));
                state.text_fields.len() - 1
            }
        };
        let field = &mut state.text_fields[at];
        match &request {
            zwp_text_input_v3::Request::Enable => field.1 = Some(true),
            zwp_text_input_v3::Request::Disable => field.1 = Some(false),
            zwp_text_input_v3::Request::Commit => {
                if let Some(on) = field.1.take() {
                    field.2 = on;
                }
            }
            _ => {}
        }
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, State>>::request(
            state, client, resource, request, data, dh, init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpTextInputV3,
        data: &TextInputUserData,
    ) {
        state.text_fields.retain(|(f, _, _)| f != resource);
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, State>>::destroyed(
            state, client, resource, data,
        );
    }
}
