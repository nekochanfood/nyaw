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
        let id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
        let satellite = process::SATELLITE.load(Ordering::Relaxed);
        let process = surface.wl_surface().client().and_then(|client| {
            let pid = u32::try_from(client.get_credentials(&self.display).ok()?.pid).ok()?;
            let fd = client.get_data::<ClientState>()?.pidfd.clone()?;
            (pid > 1 && pid != std::process::id() && pid != satellite)
                .then(|| Process::from_peer(pid, fd))
        });
        self.windows.push(Managed {
            id,
            window: Window::new_wayland_window(surface),
            view: Arc::default(),
            subscribers: Vec::new(),
            dirty: false,
            listed: None,
            parent: None,
            floating: false,
            process,
            entered: false,
        });
    }

    /// ダイアログ（親のあるウィンドウ）は一覧から外し、親の配信に重ねて映す。最大化をやめ、アプリが決めた大きさに
    /// させる。親を外したウィンドウは、一覧に戻して最大化する。
    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let parent = surface
            .parent()
            .filter(mapped)
            .and_then(|p| self.managed_by_surface(&p));
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        let old = self.window(id).and_then(|w| w.parent);
        if self.set_parent(id, parent) {
            self.publish();
            for id in [old, parent, Some(id)].into_iter().flatten() {
                self.redrawn(id);
            }
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.refresh_metadata(surface.wl_surface());
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.refresh_metadata(surface.wl_surface());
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
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        self.remove_from_scene(id, true);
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

impl State {
    fn set_parent(&mut self, id: u64, parent: Option<u64>) -> bool {
        let parent_surface = parent
            .and_then(|id| self.window(id))
            .and_then(|w| w.window.toplevel())
            .map(|t| t.wl_surface().clone());
        let Some(w) = self.window(id) else {
            return false;
        };
        if let Some(surface) = w.window.toplevel() {
            set_role_parent(surface, parent_surface);
        }
        if w.parent == parent {
            return false;
        }
        w.parent = parent;
        if let Some(surface) = w.window.toplevel() {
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
        }
        true
    }

    fn refresh_metadata(&mut self, surface: &WlSurface) {
        let Some(id) = self.managed_by_surface(surface) else {
            return;
        };
        if let Some(w) = self.window(id)
            && w.listed.is_some()
        {
            w.listed = listing(&w.window);
            self.publish();
        }
    }

    /// 非表示と破棄の両方で、場面から外れたウィンドウの親子関係と入力先を更新する。
    pub(super) fn remove_from_scene(&mut self, id: u64, destroyed: bool) {
        let old_root = self.root_of(id);
        let focused_root = self.shared.focused.load(Ordering::Acquire);
        let focused = self.keyboard.current_focus().and_then(|surface| {
            let root = self
                .popups
                .find_popup(&surface)
                .and_then(|popup| find_popup_root_surface(&popup).ok())
                .unwrap_or(surface);
            self.managed_by_surface(&root)
        });
        let Some(w) = self.window(id) else {
            return;
        };
        let parent = w.parent.take();
        w.listed = None;
        // 非表示のときは、同じオブジェクトが再表示されたら配信を再開できるようにする。
        if destroyed {
            w.view.closed.store(true, Ordering::Release);
            for (_, wake) in &w.subscribers {
                wake();
            }
            self.windows.retain(|w| w.id != id);
        } else if let Some(surface) = w.window.toplevel() {
            set_role_parent(surface, None);
        }
        let children: Vec<_> = self
            .windows
            .iter()
            .filter(|w| w.parent == Some(id))
            .map(|w| w.id)
            .collect();
        for &child in &children {
            self.set_parent(child, parent);
        }
        self.pointing.forget_windows(&[id]);
        if focused_root != 0 {
            if focused == Some(id) || (focused.is_none() && focused_root == id) {
                self.focus(parent.map(|parent| self.front(self.root_of(parent))));
            } else if let Some(active) = focused
                && self.root_of(active) != focused_root
            {
                self.focus(Some(active));
            }
        }
        self.publish();
        if old_root != id {
            self.redrawn(old_root);
        }
        for child in children {
            self.redrawn(child);
        }
    }
}

/// Smithay の親も更新し、クライアントが同じ親を指定し直したときに変更を検出できるようにする。
fn set_role_parent(toplevel: &ToplevelSurface, parent: Option<WlSurface>) {
    with_states(toplevel.wl_surface(), |states| {
        if let Some(role) = states.data_map.get::<XdgToplevelSurfaceData>() {
            role.lock().unwrap().parent = parent;
        }
    });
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
