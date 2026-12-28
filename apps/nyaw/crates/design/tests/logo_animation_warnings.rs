//! nyaw のロゴのどのフレームや、大きさが0の形を描いても、tiny-skia が警告を出さないこと（長さのない線や、面積のない塗りを
//! 描かせない）。
//! ログの受け口はプロセスに1つなので、他のテストと分ける。

use std::sync::Mutex;

use lottie::Animation;

/// 拡大率が0の塗り、高さが0の塗り、幅が0のマスク。
const FLAT: &str = r#"{"v":"5.12.2","w":20,"h":20,"fr":60,"ip":0,"op":1,"layers":[
    {"ty":4,"ip":0,"op":1,"ks":{"s":{"k":[0,0]}},"shapes":[
        {"ty":"rc","p":{"k":[5,5]},"s":{"k":[10,10]},"r":{"k":0}},
        {"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}}]},
    {"ty":4,"ip":0,"op":1,"ks":{},"shapes":[
        {"ty":"rc","p":{"k":[5,5]},"s":{"k":[10,0]},"r":{"k":0}},
        {"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}}]},
    {"ty":4,"ip":0,"op":1,"ks":{},"masksProperties":[
        {"mode":"a","o":{"k":100},"pt":{"k":{"c":true,
            "v":[[5,0],[5,10]],"i":[[0,0],[0,0]],"o":[[0,0],[0,0]]}}}],"shapes":[
        {"ty":"rc","p":{"k":[5,5]},"s":{"k":[10,10]},"r":{"k":0}},
        {"ty":"fl","c":{"k":[1,0,0,1]},"o":{"k":100}}]}
]}"#;

static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Collect;

impl log::Log for Collect {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            WARNINGS.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[test]
fn rendering_every_frame_logs_no_warnings() {
    log::set_logger(&Collect).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    for json in [
        include_str!("../../../../../assets/animations/logo-full/logo-full-light.json"),
        include_str!("../../../../../assets/animations/logo-full/logo-full-dark.json"),
        FLAT,
    ] {
        let anim = Animation::from_json(json).unwrap();
        for frame in anim.in_point as u32..anim.out_point as u32 {
            anim.render(f64::from(frame), 401, 199).unwrap();
        }
    }
    let warnings = WARNINGS.lock().unwrap();
    assert!(
        warnings.is_empty(),
        "{} warnings: {:?}",
        warnings.len(),
        warnings.first()
    );
}
