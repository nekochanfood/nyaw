//! 部品からフレームループへの依頼。部品は描き直し、効果音の再生、ツールチップの表示、リンクを開く処理を自分では実行せず、
//! このクレートに登録する。フレームループ（nyaw では `ui`）が依頼を取り出して実行する。見た目と素材は持たないため、
//! アプリは独自の部品と音を使って、同じ仕組みを利用できる。

pub mod cue;
pub mod drive;
pub mod images;
mod input;
pub mod link;
pub mod press;
pub mod tooltip;

pub use drive::Motion;
pub use input::InputSource;
