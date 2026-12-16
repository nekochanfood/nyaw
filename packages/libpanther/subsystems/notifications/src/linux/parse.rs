//! 監視した D-Bus のメッセージ（引数と辞書）を、通知の内容に変換する。接続には依存しない。

use std::collections::HashMap;

use zbus::zvariant::{OwnedValue, Value};

use crate::{ICON_PX, Image};

/// このアプリがテスト通知に付ける、本文とボタンの URL のヒントの名前（このアプリ自身の送信だけを信用する）。
pub(super) fn urls_hint() -> String {
    format!("x-{}-urls", os::app().id)
}
/// fdo の通知で、本文の押下を表すアクションの識別子。
pub(super) const DEFAULT_KEY: &str = "default";
/// 返信の文字を要求するアクション（KDE の拡張）。文字を入力できないため除外する。
const REPLY_KEY: &str = "inline-reply";
/// 見出しと本文の長さの上限（文字）。
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 2000;
/// 書式を取り除く前の本文の長さの上限（文字）。閉じていないタグが多いと、処理時間が長さの 2 乗に比例する。
const MAX_MARKUP: usize = 4 * MAX_BODY;
/// `image-data` の一辺の上限（px）。
const MAX_IMAGE_SIDE: i32 = 1024;

/// 押下時にアプリへ渡すもの。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Command {
    /// fdo の通知のアクションの識別子。通知サーバーを介して渡す。
    Key(String),
    /// GTK・ポータルの通知の `app.` アクション（接頭辞を除いた名前）。アプリを直接呼び出す。
    Action {
        name: String,
        target: Option<OwnedValue>,
    },
}

/// 通知の内容。
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Content {
    /// `.desktop` の ID。申告がなければアプリ名。
    pub(super) app_id: String,
    /// 表示名。申告がなければ空。
    pub(super) app_name: String,
    pub(super) title: String,
    pub(super) body: String,
    /// アイコン名か画像のパス（優先する順）。
    pub(super) icons: Vec<String>,
    /// 通知に埋め込まれた画像。
    pub(super) image: Option<Image>,
    /// 本文を押したときのアクション。
    pub(super) default: Option<Command>,
    /// ボタン（表示名とアクション）。
    pub(super) buttons: Vec<(String, Command)>,
    /// 通知センターに残さない通知（`transient` ヒント）。
    pub(super) transient: bool,
    /// [`urls_hint`] の値。
    pub(super) urls: Vec<String>,
}

/// `Notify` の引数（app_name, replaces_id, app_icon, summary, body, actions, hints, expire_timeout）。
pub(super) type NotifyArgs<'a> = (
    &'a str,
    u32,
    &'a str,
    &'a str,
    &'a str,
    Vec<&'a str>,
    HashMap<&'a str, Value<'a>>,
    i32,
);

/// `Notify` の引数を内容にする。`replaces_id` も返す。
pub(super) fn notify(args: NotifyArgs<'_>) -> (Content, u32) {
    let (app_name, replaces, app_icon, summary, body, actions, hints, _) = args;
    let desktop_entry = hints.get("desktop-entry").and_then(string).unwrap_or("");
    let app_id = if desktop_entry.is_empty() {
        app_name
    } else {
        desktop_entry
    };
    let image_path = ["image-path", "image_path"]
        .iter()
        .find_map(|k| hints.get(k).and_then(string));
    let mut content = Content {
        app_id: app_id.to_owned(),
        app_name: app_name.to_owned(),
        title: clip(summary.to_owned(), MAX_TITLE),
        body: clip(plain(body), MAX_BODY),
        icons: [Some(app_icon), image_path]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        image: ["image-data", "image_data", "icon_data"]
            .iter()
            .find_map(|k| hints.get(k).and_then(image)),
        transient: hints.get("transient").is_some_and(truthy),
        urls: hints
            .get(urls_hint().as_str())
            .map(strings)
            .unwrap_or_default(),
        ..Content::default()
    };
    for &[key, label] in actions.as_chunks().0 {
        if key == DEFAULT_KEY {
            content.default = Some(Command::Key(key.to_owned()));
        } else if key != REPLY_KEY && !label.trim().is_empty() {
            content
                .buttons
                .push((label.to_owned(), Command::Key(key.to_owned())));
        }
    }
    (content, replaces)
}

/// `org.gtk.Notifications` とポータルの `AddNotification` の辞書を内容にする。`app` はアプリの ID。
pub(super) fn application(app: &str, dict: &HashMap<&str, Value<'_>>) -> Content {
    let text = |key: &str| dict.get(key).and_then(string);
    let body = match text("markup-body") {
        Some(markup) => plain(markup),
        None => text("body").unwrap_or("").to_owned(),
    };
    let buttons = dict
        .get("buttons")
        .map(items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|button| {
            let button = entries(button);
            let label = button.get("label").copied().and_then(string)?;
            let command = command(
                button.get("action").copied().and_then(string)?,
                button.get("target").copied(),
            )?;
            Some((label.to_owned(), command))
        })
        .collect();
    Content {
        app_id: app.to_owned(),
        title: clip(text("title").unwrap_or("").to_owned(), MAX_TITLE),
        body: clip(body, MAX_BODY),
        default: text("default-action")
            .and_then(|name| command(name, dict.get("default-action-target"))),
        buttons,
        ..Content::default()
    }
}

/// `app.` で始まるアクションだけを返す。それ以外は送信元のポータルしかアプリへ通知できない。
fn command(action: &str, target: Option<&Value<'_>>) -> Option<Command> {
    let name = action.strip_prefix("app.")?;
    Some(Command::Action {
        name: name.to_owned(),
        target: target.and_then(|t| unwrap(t).try_to_owned().ok()),
    })
}

/// variant に入れ子になった値を取り出す。
fn unwrap<'a, 'v>(value: &'a Value<'v>) -> &'a Value<'v> {
    match value {
        Value::Value(inner) => unwrap(inner),
        other => other,
    }
}

fn string<'a>(value: &'a Value<'_>) -> Option<&'a str> {
    match unwrap(value) {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn truthy(value: &Value<'_>) -> bool {
    match unwrap(value) {
        Value::Bool(b) => *b,
        Value::U8(n) => *n != 0,
        Value::I32(n) => *n != 0,
        Value::U32(n) => *n != 0,
        _ => false,
    }
}

fn items<'a, 'v>(value: &'a Value<'v>) -> Vec<&'a Value<'v>> {
    match unwrap(value) {
        Value::Array(array) => array.iter().collect(),
        _ => Vec::new(),
    }
}

fn strings(value: &Value<'_>) -> Vec<String> {
    items(value)
        .into_iter()
        .filter_map(|v| string(v).map(str::to_owned))
        .collect()
}

/// 文字列をキーとする辞書の中身。辞書でなければ空。
fn entries<'a, 'v>(value: &'a Value<'v>) -> HashMap<&'a str, &'a Value<'v>> {
    match unwrap(value) {
        Value::Dict(dict) => dict
            .iter()
            .filter_map(|(k, v)| Some((string(k)?, v)))
            .collect(),
        _ => HashMap::new(),
    }
}

/// `image-data` ヒント（width, height, rowstride, has_alpha, bits_per_sample, channels, data）を画像にする。
fn image(value: &Value<'_>) -> Option<Image> {
    let Value::Structure(structure) = unwrap(value) else {
        return None;
    };
    let [
        Value::I32(width),
        Value::I32(height),
        Value::I32(stride),
        Value::Bool(_),
        Value::I32(8),
        Value::I32(channels),
        data @ Value::Array(_),
    ] = structure.fields()
    else {
        return None;
    };
    let (width, height) = (*width, *height);
    if !(1..=MAX_IMAGE_SIDE).contains(&width)
        || !(1..=MAX_IMAGE_SIDE).contains(&height)
        || !(3..=4).contains(channels)
    {
        return None;
    }
    let (width, height, channels) = (width as usize, height as usize, *channels as usize);
    let stride = usize::try_from(*stride).ok()?;
    let data: Vec<u8> = Vec::try_from(data.try_clone().ok()?).ok()?;
    // 最後の行は、行末の余白を持たなくてよい。
    let needed = stride
        .checked_mul(height - 1)?
        .checked_add(width * channels)?;
    if stride < width * channels || data.len() < needed {
        return None;
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        let line = &data[row * stride..][..width * channels];
        for pixel in line.chunks_exact(channels) {
            let alpha = if channels == 4 { pixel[3] } else { u8::MAX };
            rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], alpha]);
        }
    }
    let image = image::RgbaImage::from_raw(width as u32, height as u32, rgba)?;
    let image = if image.width() > ICON_PX || image.height() > ICON_PX {
        image::DynamicImage::from(image)
            .thumbnail(ICON_PX, ICON_PX)
            .into_rgba8()
    } else {
        image
    };
    Some(Image {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw().into(),
    })
}

/// 本文の書式（`b`・`i`・`u`・`a`・`img`・`br` のタグと文字参照）を取り除く。それ以外の `<` は文字として残す。
pub(super) fn plain(markup: &str) -> String {
    let mut rest = prefix(markup, MAX_MARKUP);
    let mut out = String::with_capacity(rest.len());
    while let Some(i) = rest.find(['<', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some((text, len)) = tag(rest).or_else(|| entity(rest)) {
            out.push_str(&text);
            rest = &rest[len..];
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// 先頭のタグを置き換える文字と、タグの長さ。
fn tag(text: &str) -> Option<(String, usize)> {
    let inner = text.strip_prefix('<')?;
    let inner = inner.strip_prefix('/').unwrap_or(inner);
    let name_len = inner
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(inner.len());
    let (name, after) = inner.split_at(name_len);
    if !after.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
        return None;
    }
    // 属性の値に含まれる `>` は、タグの終わりとみなさない。
    let mut quote = None;
    let end = after.char_indices().find_map(|(i, c)| match quote {
        Some(q) if c == q => {
            quote = None;
            None
        }
        Some(_) => None,
        None if c == '"' || c == '\'' => {
            quote = Some(c);
            None
        }
        None => (c == '>').then_some(i),
    })?;
    let replacement = match name.to_ascii_lowercase().as_str() {
        "b" | "i" | "u" | "a" => String::new(),
        "br" => "\n".into(),
        "img" => attribute(&after[..end], "alt").map_or_else(String::new, |alt| plain(&alt)),
        _ => return None,
    };
    Some((replacement, text.len() - after.len() + end + 1))
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let value = &attributes[attributes.find(&format!("{name}="))? + name.len() + 1..];
    let quote = value.chars().next().filter(|&c| c == '"' || c == '\'')?;
    let value = &value[1..];
    Some(value[..value.find(quote)?].to_owned())
}

/// 先頭の文字参照が表す文字と、参照の長さ。
fn entity(text: &str) -> Option<(String, usize)> {
    let end = text.strip_prefix('&')?.find(';')?;
    let name = &text[1..=end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((c.into(), end + 2))
}

/// 先頭の `max` 文字。
fn prefix(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(end, _)| &text[..end])
}

/// `max` 文字を超える部分を切り捨てる。
fn clip(mut text: String, max: usize) -> String {
    text.truncate(prefix(&text, max).len());
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Structure;

    fn args<'a>(
        actions: Vec<&'a str>,
        hints: Vec<(&'a str, Value<'a>)>,
        body: &'a str,
    ) -> NotifyArgs<'a> {
        (
            "Chat",
            7,
            "chat-icon",
            "Alice",
            body,
            actions,
            hints.into_iter().collect(),
            -1,
        )
    }

    #[test]
    fn notify_arguments_become_content() {
        let (content, replaces) = notify(args(
            vec![
                "default",
                "Open",
                "mute",
                "Mute",
                "inline-reply",
                "Reply",
                "hidden",
                " ",
                "dangling",
            ],
            vec![
                ("desktop-entry", "org.example.Chat".into()),
                ("image-path", "/tmp/avatar.png".into()),
                ("transient", true.into()),
                (urls_hint().as_str(), vec!["https://example.com/"].into()),
            ],
            "<b>Hi</b> &amp; bye",
        ));
        assert_eq!(replaces, 7);
        assert_eq!(content.app_id, "org.example.Chat");
        assert_eq!(content.app_name, "Chat");
        assert_eq!(
            (content.title.as_str(), content.body.as_str()),
            ("Alice", "Hi & bye")
        );
        assert_eq!(content.icons, ["chat-icon", "/tmp/avatar.png"]);
        assert_eq!(content.default, Some(Command::Key("default".into())));
        assert_eq!(
            content.buttons,
            [("Mute".to_owned(), Command::Key("mute".into()))]
        );
        assert!(content.transient);
        assert_eq!(content.urls, ["https://example.com/"]);
    }

    #[test]
    fn the_app_name_identifies_an_app_without_a_desktop_entry() {
        let (content, _) = notify(args(vec![], vec![], ""));
        assert_eq!(content.app_id, "Chat");
        assert_eq!(content.default, None);
        assert!(!content.transient);
    }

    #[test]
    fn only_known_markup_is_removed() {
        for (markup, text) in [
            ("<b>bold</b> <i>it</i> <u>u</u>", "bold it u"),
            (r#"<a href="https://e.test/?a>b">link</a>"#, "link"),
            (r#"x <img src="a.png" alt="A &lt; B"/> y"#, "x A < B y"),
            ("one<br>two<br/>three", "one\ntwo\nthree"),
            ("1 < 2 && 3 > 2", "1 < 2 && 3 > 2"),
            ("<video> and Vec<u8> stay", "<video> and Vec<u8> stay"),
            ("&amp;lt; &#65;&#x42; &unknown; &", "&lt; AB &unknown; &"),
            ("<b unterminated", "<b unterminated"),
            ("日本語 <b>太字</b>", "日本語 太字"),
        ] {
            assert_eq!(plain(markup), text, "{markup}");
        }
    }

    fn pixels(
        width: i32,
        height: i32,
        stride: i32,
        channels: i32,
        data: Vec<u8>,
    ) -> Value<'static> {
        Value::from(Structure::from((
            width,
            height,
            stride,
            channels == 4,
            8i32,
            channels,
            data,
        )))
    }

    #[test]
    fn embedded_images_are_converted_to_rgba() {
        // 3 チャンネルで行末に 2 バイトの余白があり、最後の行は余白を持たない。
        let data = vec![1, 2, 3, 0, 0, 4, 5, 6];
        let image = image(&pixels(1, 2, 5, 3, data)).unwrap();
        assert_eq!((image.width, image.height), (1, 2));
        assert_eq!(&image.rgba[..], [1, 2, 3, 255, 4, 5, 6, 255]);
        let large = image_of(128, 128);
        assert_eq!((large.width, large.height), (ICON_PX, ICON_PX));
    }

    fn image_of(width: i32, height: i32) -> Image {
        let data = vec![9; (width * height * 4) as usize];
        image(&pixels(width, height, width * 4, 4, data)).unwrap()
    }

    #[test]
    fn inconsistent_images_are_rejected() {
        for value in [
            pixels(2, 2, 8, 4, vec![0; 15]),
            pixels(2, 1, 4, 4, vec![0; 8]),
            pixels(0, 1, 4, 4, vec![0; 4]),
            pixels(i32::MAX, i32::MAX, i32::MAX, 4, vec![0; 4]),
            pixels(1, 1, -4, 4, vec![0; 4]),
            pixels(1, 1, 2, 2, vec![0; 2]),
            Value::from("not a structure"),
        ] {
            assert_eq!(image(&value), None, "{value:?}");
        }
    }

    #[test]
    fn application_notifications_keep_only_application_actions() {
        let button = |label: &'static str, action: &'static str| {
            HashMap::from([
                ("label", Value::from(label)),
                ("action", Value::from(action)),
                ("target", Value::new(Value::from("room-1"))),
            ])
        };
        let dict = HashMap::from([
            ("title", Value::from("Alice")),
            ("body", Value::from("a <b> c")),
            ("default-action", Value::from("app.open")),
            (
                "buttons",
                Value::from(vec![
                    button("Reply", "app.reply"),
                    button("Dismiss", "dismiss"),
                ]),
            ),
        ]);
        let content = application("org.example.Chat", &dict);
        assert_eq!(content.body, "a <b> c", "GTK の本文は書式を持たない");
        assert_eq!(
            content.default,
            Some(Command::Action {
                name: "open".into(),
                target: None
            })
        );
        assert_eq!(
            content.buttons,
            [(
                "Reply".to_owned(),
                Command::Action {
                    name: "reply".into(),
                    target: Value::from("room-1").try_to_owned().ok(),
                }
            )]
        );
        let markup = HashMap::from([("markup-body", Value::from("<i>x</i>"))]);
        assert_eq!(application("a.b", &markup).body, "x");
    }

    #[test]
    fn long_texts_are_clipped_on_a_character_boundary() {
        assert_eq!(clip("あいう".into(), 2), "あい");
        assert_eq!(clip("ab".into(), 2), "ab");
        let unterminated = "<b ".repeat(MAX_MARKUP);
        assert_eq!(plain(&unterminated).chars().count(), MAX_MARKUP);
    }
}
