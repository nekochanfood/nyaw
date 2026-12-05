//! クリップボードの選択（data-device）。アプリのコピーと貼り付けを、ホストのクリップボードと結ぶ。

use super::*;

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

impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {}
}

delegate_data_device!(State);
