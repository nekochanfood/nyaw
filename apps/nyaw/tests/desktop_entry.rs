//! 配布物の `.desktop` の検査。

/// WiVRn は、`Categories` に `X-WiVRn-VR` を含む `.desktop` だけをアプリの一覧に載せる。
#[test]
fn the_desktop_entry_is_listed_by_wivrn() {
    let entry = include_str!("../installer/nyaw.desktop");
    let categories = entry
        .lines()
        .find_map(|l| l.strip_prefix("Categories="))
        .expect("Categories is missing");
    assert!(
        categories.split(';').any(|c| c == "X-WiVRn-VR"),
        "{categories}"
    );
}
