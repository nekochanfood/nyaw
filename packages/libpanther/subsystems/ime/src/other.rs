//! 変換エンジンが無い OS。

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use crate::{Backend, Dictionary, Learning, Result, Word};

pub(crate) fn backend(_: &Path, _: &Arc<AtomicBool>, _: &File) -> Result<Box<dyn Backend>> {
    Err("no input method engine for this system".into())
}

pub(crate) fn dictionary(_: &str) -> Option<(&'static str, Dictionary)> {
    None
}

/// fcitx5 は Linux だけで使う。
pub(crate) fn registered() -> Vec<super::Registered> {
    Vec::new()
}

pub(crate) fn learned_together(_: &str) -> bool {
    false
}

pub(crate) fn pad_digits(_: &str) -> bool {
    false
}

pub(crate) fn learning(_: &Path, _: &str) -> Learning {
    Learning::Unknown
}

/// `word` を、`key` の辞書に書けるか。このエンジンの辞書には、登録できる単語はすべて書ける。
pub(crate) fn writable(_: &str, _: &Word) -> bool {
    true
}

pub(crate) fn learned(_: &Path, _: Option<&str>) -> Result<Vec<PathBuf>> {
    Ok(Vec::new())
}
