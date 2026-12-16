//! nyaw ならではの、空間での操作。オーバーレイ層に差し込む（[`kernel::overlay::Gesture`]）。画面との状態の受け渡しは `ui` が行う。

mod two_hand_frame;

pub use two_hand_frame::TwoHandFrame;
