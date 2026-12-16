//! アプリの識別情報の保持。値の定義は基盤層の [`appinfo`] クレートが持ち、ここはプロセスに 1 つだけ持つことだけを担う。

use std::sync::OnceLock;

pub use appinfo::AppInfo;

static APP: OnceLock<AppInfo> = OnceLock::new();

/// アプリの識別情報を指定する。ロガーや設定の読み込みを含め、このクレート群のほかの関数より先に呼び出す。
///
/// # Panics
///
/// 値が書式に合わない場合と、別の値を指定した後か [`app`] で参照した後に呼び出した場合。後者は、一部の処理が
/// 指定前の値を使用していることになるためである。
pub fn set_app(info: AppInfo) {
    assert!(info.is_valid(), "invalid app identity: {info:?}");
    let stored = *APP.get_or_init(|| info);
    assert_eq!(
        stored, info,
        "the app identity was already set, or was read before set_app"
    );
}

/// アプリが読む環境変数 `name`（接頭辞は [`AppInfo::env_name`]）の値。設定されていなければ `None`。UTF-8 でない部分は置換文字にする。
pub fn env(name: &str) -> Option<String> {
    std::env::var_os(app().env_name(name)).map(|v| v.to_string_lossy().into_owned())
}

/// アプリの識別情報。指定していなければ [`AppInfo::UNNAMED`] とし、以降は変更できない。
pub fn app() -> AppInfo {
    *APP.get_or_init(|| AppInfo::UNNAMED)
}
