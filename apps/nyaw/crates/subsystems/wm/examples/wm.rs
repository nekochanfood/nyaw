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
        ["click", global, connector, x, y] => {
            let mut cast = wm::Cast::new(
                env!("CARGO_PKG_NAME"),
                global.parse().expect("a global"),
                connector,
                (0, 0),
            )
            .expect("a screen cast")
            .expect("the screen cast starts");
            println!("node: {}", cast.node());
            let (x, y): (f64, f64) = (x.parse().unwrap(), y.parse().unwrap());
            cast.motion(x, y).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            cast.button(0x110, true).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            cast.button(0x110, false).unwrap();
            println!("clicked");
        }
        _ => {
            eprintln!("usage: wm windows | wm focus <pid> | wm click <global> <connector> <x> <y>")
        }
    }
}
