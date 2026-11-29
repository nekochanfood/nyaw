//! 実機の確認: 起動してから届いた通知を出力し、指定した操作を最も新しい通知に順に実行する。
//!
//! `cargo run -p notifications --example watch -- [--app <アプリ名>] [--seconds <秒>] [操作…]`
//!
//! 操作は `send`（テスト通知の送信）、`open`（本文の押下）、`action=<番号>`（ボタンの押下）、`remove`（削除）、
//! `wait`。押下と削除は実際の通知に届く。`--app` を指定すると、そのアプリの通知だけを出力し、操作の対象にする。

use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use notifications::{Notification, Notifications, Outgoing};

/// 一覧を調べる間隔。
const TICK: Duration = Duration::from_millis(100);
/// 操作の間隔。
const STEP: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let mut app = None;
    let mut seconds = 30;
    let mut steps = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--app" => app = args.next(),
            "--seconds" => seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(seconds),
            _ => steps.push(arg),
        }
    }
    let notifications = Notifications::start();
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut steps = steps.into_iter().peekable();
    let mut shown = Vec::new();
    let mut next = Instant::now() + STEP;
    while Instant::now() < deadline {
        let list: Vec<_> = notifications
            .now()
            .iter()
            .filter(|n| app.as_deref().is_none_or(|app| n.app.name == app))
            .cloned()
            .collect();
        if list != shown {
            print(&list);
            shown = list.clone();
            next = Instant::now() + STEP;
        }
        if Instant::now() >= next
            && let Some(step) = steps.peek()
        {
            let target = list.last().map(|n| n.id);
            let done = match (step.as_str(), target) {
                ("send", _) => {
                    notifications.send(test_notification());
                    true
                }
                ("wait", _) => true,
                ("open", Some(id)) => {
                    notifications.activate(id, None);
                    true
                }
                ("remove", Some(id)) => {
                    notifications.remove(id);
                    true
                }
                (step, Some(id)) => match step.strip_prefix("action=").map(str::parse) {
                    Some(Ok(index)) => {
                        notifications.activate(id, Some(index));
                        true
                    }
                    _ => {
                        eprintln!("unknown step: {step}");
                        return ExitCode::FAILURE;
                    }
                },
                // 対象の通知が届くまで待つ。
                (_, None) => false,
            };
            if done {
                println!("step: {step}");
                steps.next();
                next = Instant::now() + STEP;
            }
        }
        thread::sleep(TICK);
    }
    if steps.peek().is_some() {
        eprintln!("steps remain: {:?}", steps.collect::<Vec<_>>());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn print(list: &[std::sync::Arc<Notification>]) {
    println!("notifications: {}", list.len());
    for n in list {
        let icon = n.app.icon.as_ref().map(|i| (i.width, i.height));
        println!(
            "  id={} app={:?} ({:?}) icon={icon:?} title={:?} body={:?} url={:?}",
            n.id, n.app.name, n.app.id, n.title, n.body, n.url
        );
        for (i, action) in n.actions.iter().enumerate() {
            println!("    action={i} {:?} url={:?}", action.label, action.url);
        }
    }
}

fn test_notification() -> Outgoing {
    let repository = "https://github.com/nekochanfood/nyaw";
    Outgoing {
        title: "nyaw test notification".into(),
        body: "Sent by the watch example. <not a tag> & done".into(),
        url: repository.into(),
        buttons: vec![("Releases".into(), format!("{repository}/releases"))],
    }
}
