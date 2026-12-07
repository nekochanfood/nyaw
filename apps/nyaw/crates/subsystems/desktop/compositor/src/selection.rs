//! クリップボードの選択（data-device）と、選択した文字（primary selection）。アプリのコピーと貼り付けは、ホストの
//! クリップボードと結ぶ。選択した文字は、ゲームへのドラッグで読む（[`primary_selection`]）。

use super::*;
use smithay::wayland::selection::data_device::with_source_metadata;

impl SelectionHandler for State {
    type SelectionUserData = ();

    /// アプリがコピーした。選択が切り替わった後に、中身を読んでホストに置く（[`Command::CopyToHost`]）。
    /// 選択を消したら、ホストのクリップボードに戻す。
    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
        if target == SelectionTarget::Primary {
            // 選択できるのはキーボードのフォーカスを持つアプリだけなので、そのウィンドウの選択として覚える。
            self.primary_owner = match source {
                Some(_) => self.shared.focused.load(Ordering::Acquire),
                None => 0,
            };
        }
        if target != SelectionTarget::Clipboard || !self.host_clipboard {
            return;
        }
        let n = self.selections.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.commands.send(match source {
            Some(_) => Command::CopyToHost(n),
            None => Command::OfferHost(n),
        });
    }

    /// アプリが貼り付ける。ホストのクリップボードのテキストを渡す（読むのに時間がかかることがあるので別のスレッドで）。
    fn send_selection(
        &mut self,
        _target: SelectionTarget,
        _mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        _user_data: &(),
    ) {
        let _ = thread::Builder::new()
            .name("clipboard-paste".into())
            .spawn(move || {
                use std::io::Write;
                let _ = std::fs::File::from(fd).write_all(clipboard::read().as_bytes());
            });
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection
    }
}

impl ClientDndGrabHandler for State {
    fn started(
        &mut self,
        source: Option<WlDataSource>,
        icon: Option<WlSurface>,
        _seat: Seat<Self>,
    ) {
        *self.shared.drag_types.lock().unwrap() = source
            .as_ref()
            .and_then(|s| with_source_metadata(s, |meta| meta.mime_types.clone()).ok())
            .unwrap_or_default();
        self.drag_source = source;
        self.drag_surface = icon;
        self.update_drag_icon();
        self.start_drag_frames();
    }

    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        self.shared.drag_types.lock().unwrap().clear();
        self.drag_source = None;
        self.drag_surface = None;
        self.update_drag_icon();
    }
}
impl ServerDndGrabHandler for State {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {}
}

delegate_data_device!(State);
