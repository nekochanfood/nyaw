//! アプリのウィンドウの方針（xdg-shell と xdg-decoration）。新しいウィンドウの大きさ、ダイアログ、メニュー、装飾、
//! 最小化・閉じるの扱い。

use super::*;

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    /// 新しいウィンドウは、配信の大きさの既定（[`DEFAULT_SIZE`]）で最大化した状態にする。ダイアログ（親を
    /// 指定したウィンドウ）は、アプリが決めた大きさのままにする（[`Self::parent_changed`]）。
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        surface.with_pending_state(|state| {
            state.size = Some(DEFAULT_SIZE.into());
            state.states.set(xdg_toplevel::State::Maximized);
            // 装飾は nyaw のナビゲーションバーが担う（[`XdgDecorationHandler`]）。
            state.decoration_mode = Some(DecorationMode::ServerSide);
        });
        // 出力に入ったことは、最初のバッファが付くまで伝えない（[`CompositorHandler::commit`]）。最初のコミットの前に
        // 伝えると、mpv は初期化の途中で画面の大きさが変わったと見て、まだ決まっていない 0×0 のウィンドウの大きさを
        // `wp_viewport` に指定し、プロトコルエラーで切断される。
        let id = self.next_id;
        self.next_id += 1;
        let satellite = process::SATELLITE.load(Ordering::Relaxed);
        let pid = surface
            .wl_surface()
            .client()
            .and_then(|c| c.get_credentials(&self.display).ok())
            .and_then(|c| u32::try_from(c.pid).ok())
            .filter(|&pid| pid != std::process::id() && pid != satellite);
        self.windows.push(Managed {
            id,
            window: Window::new_wayland_window(surface),
            view: Arc::default(),
            subscribers: Vec::new(),
            dirty: false,
            listed: None,
            parent: None,
            floating: false,
            pid,
            entered: false,
        });
    }

    /// ダイアログ（親のあるウィンドウ）は一覧から外し、親の配信に重ねて映す。最大化をやめ、アプリが決めた大きさに
    /// させる。親を外したウィンドウは、一覧に戻して最大化する。
    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let parent = surface.parent().and_then(|p| self.managed_by_surface(&p));
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        let old = self
            .window(id)
            .map(|w| std::mem::replace(&mut w.parent, parent));
        if old == Some(parent) {
            return;
        }
        surface.with_pending_state(|state| {
            if parent.is_some() {
                state.size = None;
                state.states.unset(xdg_toplevel::State::Maximized);
            } else {
                state.size = Some(DEFAULT_SIZE.into());
                state.states.set(xdg_toplevel::State::Maximized);
            }
        });
        if surface.is_initial_configure_sent() {
            surface.send_pending_configure();
        }
        self.publish();
        for id in [old.flatten(), parent, Some(id)].into_iter().flatten() {
            self.redrawn(id);
        }
    }

    /// 最小化は nyaw が担う。配信に伝え（[`Session::minimized`]）、上位層がパネルをしまう。ダイアログの最小化は、
    /// 重ねて映している親の最小化にする。
    fn minimize_request(&mut self, surface: ToplevelSurface) {
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        // 独立させたウィンドウは、戻す操作が無いので最小化しない（本体のウィンドウと一緒に隠れる）。
        let root = self.root_of(id);
        if let Some(w) = self.windows.iter().find(|w| w.id == root && !w.floating) {
            w.view.minimized.store(true, Ordering::Release);
            for (_, wake) in &w.subscribers {
                wake();
            }
        }
    }

    /// ウィンドウの大きさはパネルの大きさで決める（最大化のまま）。configure で今の状態を伝え直す。
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let gone = |w: &Managed| w.window.toplevel().is_some_and(|t| t == &surface);
        // 閉じたダイアログの親（重ねて映していたもの）。
        let owner = self
            .windows
            .iter()
            .find(|w| gone(w))
            .filter(|w| w.parent.is_some())
            .map(|w| self.root_of(w.id));
        for w in self.windows.iter().filter(|w| gone(w)) {
            w.view.closed.store(true, Ordering::Release);
            for (_, wake) in &w.subscribers {
                wake();
            }
        }
        let closed: Vec<u64> = self
            .windows
            .iter()
            .filter(|w| gone(w))
            .map(|w| w.id)
            .collect();
        self.windows.retain(|w| !gone(w));
        for id in &closed {
            self.last_motion.remove(id);
        }
        self.pointer_window = self.pointer_window.filter(|id| !closed.contains(id));
        if closed.contains(&self.shared.focused.load(Ordering::Acquire)) {
            self.focus(None);
        }
        if let Some(owner) = owner {
            // ダイアログを閉じたら、親（か、残っている手前のダイアログ）にフォーカスを戻す。
            if self.shared.focused.load(Ordering::Acquire) == owner {
                self.focus(Some(self.front(owner)));
            }
            self.redrawn(owner);
        }
        self.publish();
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
        });
        self.output.enter(surface.wl_surface());
        if let Err(error) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            logger::warn!("cannot track a popup", error = format!("{error:?}"));
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        // 消えたポップアップを画像から除くため、持ち主のウィンドウを描き直す。
        if let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(surface))
            && let Some(id) = self.managed_by_surface(&root)
        {
            self.redrawn(id);
        }
    }

    /// メニューの外を押したら閉じるよう、メニューにポインタとキーボードを預ける（xdg_popup.grab）。メニューを開いた
    /// 押下（`serial`）でポインタを押さえていなければ断る。キーボードは、IME が押さえていれば（文字入力欄に
    /// フォーカスがある間、fcitx5 はキーボードを押さえ続ける）フォーカスだけをメニューへ移す。IME の grab は
    /// フォーカスの移動を通すので、キーはメニューへ届く。IME の grab を置き換えると、IME にキーが届かなくなる。
    /// それ以外の grab は置き換える。キーボードの grab が残っていることを理由に断ると、IME が押さえている間は
    /// メニューを開けない（Kate や cmake-gui で、2 回目からメニューが出なかった）。
    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        let seat = self.seat.clone();
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        let keyboard = self.keyboard.clone();
        let pointer = self.pointer.clone();
        let previous = grab.previous_serial().unwrap_or(serial);
        if pointer.is_grabbed() && !(pointer.has_grab(serial) || pointer.has_grab(previous)) {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        keyboard.set_focus(self, grab.current_grab(), serial);
        if !self.seat.input_method().keyboard_grabbed() {
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }
}

/// 装飾（タイトルバーと、閉じる・最小化のボタン）は nyaw のナビゲーションバーが担うので、アプリには描かせない
/// （xdg-decoration のサーバー側）。対応していないアプリ（GTK 4 など）は、これまでどおり自分で描く。そのボタンの
/// 閉じる・最小化も、nyaw のパネルに反映する（[`XdgShellHandler::minimize_request`]）。
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecorationMode) {
        server_side(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }
}

fn server_side(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ServerSide));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_pending_configure();
    }
}

delegate_xdg_shell!(State);
delegate_xdg_decoration!(State);
