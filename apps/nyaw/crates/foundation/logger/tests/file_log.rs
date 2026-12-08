//! ファイルシンク経由でのログの整形・フィルタリング・書き込みを検証する。

use std::fs;

use logger::FileSink;
use logger::{Level, Logger, Record};

#[test]
fn logger_writes_logfmt_lines_through_file_sink() {
    let dir = std::env::temp_dir().join(format!("nyaw-file-log-{}", std::process::id()));
    let path = dir.join("nyaw.log");
    let _ = fs::remove_dir_all(&dir);

    let logger = Logger::new(Level::Info).sink(FileSink::create(&path).unwrap());
    let fields = [("error", "device lost".to_string()), ("panel", "0".into())];
    logger.log(&Record {
        level: Level::Warn,
        target: "ui",
        msg: "failed to get panel render",
        fields: &fields,
        block: false,
        body: "",
    });
    logger.log(&Record {
        level: Level::Debug,
        target: "ui",
        msg: "dropped",
        fields: &[],
        block: false,
        body: "",
    });
    logger.log(&Record {
        level: Level::Info,
        target: "diagnostics",
        msg: "environment",
        fields: &[],
        block: true,
        body: "Version:\tv1\nOS:\t\tLinux x86_64",
    });
    logger.flush();

    let text = fs::read_to_string(&path).unwrap();
    // ブロックは見出しの logfmt 行に続いて本体がそのまま出る（タブも実文字のまま）。
    assert!(
        text.ends_with("target=diagnostics msg=environment\nVersion:\tv1\nOS:\t\tLinux x86_64\n"),
        "{text:?}"
    );
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    let line = lines[0];
    assert!(line.starts_with("ts="), "{line}");
    assert!(
        line.ends_with(
            r#" level=warn target=ui msg="failed to get panel render" error="device lost" panel=0"#
        ),
        "{line}"
    );
    fs::remove_dir_all(&dir).unwrap();
}
