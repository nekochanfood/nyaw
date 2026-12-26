//! Linux のキー配列（XKB）の検出。X11 のサーバー、またはシステムの設定が示す配列を返す。
//! Wayland ではコンポジターの配列がキーコードを解釈するため、`desktop` はコンポジターの配列を優先する。

/// XKB の（配列, バリアント）を `XKB_DEFAULT_LAYOUT` > `setxkbmap -query`（X11 / Xwayland） > `localectl status` の順に探索する。
/// 外部コマンドを実行するため、繰り返し呼び出さない。
pub fn detect_layout() -> Option<(String, String)> {
    if let Ok(layout) = std::env::var("XKB_DEFAULT_LAYOUT")
        && !layout.is_empty()
    {
        let variant = std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default();
        return first_layout(&layout, &variant);
    }
    let run = |program: &str, args: &[&str]| {
        std::process::Command::new(program)
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    run("setxkbmap", &["-query"])
        .and_then(|out| parse_fields(&out, "layout", "variant"))
        .or_else(|| {
            run("localectl", &["status"])
                .and_then(|out| parse_fields(&out, "X11 Layout", "X11 Variant"))
        })
}

/// `key: value` 形式の出力から配列とバリアントを読み取る。`(unset)` は未設定として扱う。
fn parse_fields(out: &str, layout_key: &str, variant_key: &str) -> Option<(String, String)> {
    let field = |key: &str| {
        out.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim().to_owned())
            .filter(|v| !v.is_empty() && v != "(unset)")
    };
    first_layout(&field(layout_key)?, &field(variant_key).unwrap_or_default())
}

/// 複数の配列（`jp,us`）が設定されていれば、先頭（既定の配列）と、それと同じ位置のバリアントを用いる。
fn first_layout(layouts: &str, variants: &str) -> Option<(String, String)> {
    let name = layouts.split(',').next()?.trim();
    if name.is_empty() {
        return None;
    }
    let variant = variants.split(',').next().unwrap_or("").trim();
    Some((name.to_owned(), variant.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_setxkbmap_query() {
        let out = "rules:      evdev\nmodel:      pc105\nlayout:     jp\nvariant:    OADG109A\n";
        assert_eq!(
            parse_fields(out, "layout", "variant"),
            Some(("jp".into(), "OADG109A".into()))
        );
    }

    #[test]
    fn reads_localectl_and_ignores_unset() {
        let out = "System Locale: LANG=en_GB.UTF-8\n    VC Keymap: jp106\n   X11 Layout: (unset)\n";
        assert_eq!(parse_fields(out, "X11 Layout", "X11 Variant"), None);
        let out = "   X11 Layout: us,jp\n  X11 Variant: dvorak,\n";
        assert_eq!(
            parse_fields(out, "X11 Layout", "X11 Variant"),
            Some(("us".into(), "dvorak".into()))
        );
    }

    #[test]
    fn the_first_layout_pairs_with_the_variant_at_the_same_position() {
        assert_eq!(
            first_layout("jp,us", "OADG109A,dvorak"),
            Some(("jp".into(), "OADG109A".into()))
        );
        // バリアントが先頭だけ空なら、2番目の配列のバリアントを使わない。
        assert_eq!(
            first_layout("jp,us", ",dvorak"),
            Some(("jp".into(), String::new()))
        );
        assert_eq!(first_layout(" us ", ""), Some(("us".into(), String::new())));
        assert_eq!(first_layout("", "dvorak"), None);
        assert_eq!(first_layout(",us", ""), None);
    }

    #[test]
    fn a_missing_variant_is_empty_and_a_missing_layout_is_none() {
        let out = "rules: evdev\nlayout: de\n";
        assert_eq!(
            parse_fields(out, "layout", "variant"),
            Some(("de".into(), String::new()))
        );
        assert_eq!(
            parse_fields("variant: nodeadkeys\n", "layout", "variant"),
            None
        );
        // 変数が `(unset)` のバリアントは空になる。
        let out = "layout: de\nvariant: (unset)\n";
        assert_eq!(
            parse_fields(out, "layout", "variant"),
            Some(("de".into(), String::new()))
        );
    }
}
