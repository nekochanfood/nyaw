//! 実機の確認用: 今のデスクトップで wm が見ているウィンドウを表示し、前面化を試す。
//! 使い方: `cargo run -p wm --example wm -- windows` / `focus <pid>`
#![allow(clippy::disallowed_methods)]

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("backend: {:?}", wm::backend());
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["windows"] => match wm::windows() {
            Some(windows) => {
                for w in windows {
                    let r = w.rect;
                    println!(
                        "{} {} {} {} {} {}",
                        w.pid, r.x, r.y, r.width, r.height, w.focused
                    );
                }
            }
            None => println!("the query failed"),
        },
        ["focus", pid] => {
            let pid = pid.parse().expect("a pid");
            println!("focused: {}", wm::focus(pid, Duration::from_secs(2)));
        }
        _ => eprintln!("usage: wm windows | wm focus <pid>"),
    }
}
