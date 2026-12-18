//! エンジンのテストが共用する部品と、プロセスの選び方のテスト。

use super::*;
use crate::keysym;

/// 学習した内容を置く一時フォルダー。日本語と空白を含む場所でも動くことを兼ねて確かめる。
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new(name: &str) -> Self {
        let name = format!("変換 ime-{}-{name}", std::process::id());
        let dir = Self(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&dir.0);
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// テストの実行ファイルの親のどれかに置いた、エンジンの実行ファイル。
pub(super) fn program(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let found = exe.ancestors().map(|dir| dir.join(name));
    found.into_iter().find(|p| p.exists()).expect(name)
}

#[test]
fn a_huge_reply_is_an_error() {
    assert!(read(&mut &u32::MAX.to_le_bytes()[..]).is_err());
}

#[test]
fn only_the_bundled_engines_are_listed() {
    let dir = Dir::new("list");
    let mut engines = Engines::at(&dir.0, &dir.0, Arc::default());
    assert!(engines.engines().unwrap().is_empty());
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join(mozc::PROGRAM), "").unwrap();
    let listed = engines.engines().unwrap();
    assert_eq!(listed, [engine("mozc", "Mozc", "ja")]);
    // 起動できなければ、打鍵を使わずに、呼び出し側へ知らせる。
    assert!(engines.begin("mozc").is_err());
    assert!(!engines.key(Key::default()).unwrap().used);
}

#[test]
#[ignore = "needs panther-mozc.exe and panther-ime.exe"]
fn every_engine_converts_and_the_input_moves_between_them() {
    let dir = Dir::new("engines");
    let mozc = program(mozc::PROGRAM);
    let mut e = Engines::at(mozc.parent().unwrap(), &dir.0, Arc::default());
    assert_eq!(e.engines().unwrap().len(), 1 + panther::ENGINES.len());
    for _ in 0..2 {
        for (engine, typed, shown) in [
            ("mozc", "nihongo", "にほんご"),
            ("rime:pinyin_simp", "nihao", "ni hao"),
            ("rime:bopomofo_tw", "su3", "ㄋㄧˇ"),
            ("rime:cangjie5", "onf", "onf（人弓火）"),
            ("hangul", "gks", "한"),
        ] {
            e.begin(engine).unwrap();
            let mut state = Default::default();
            for c in typed.chars() {
                let key = Key {
                    keysym: keysym::of_char(c),
                    ..Key::default()
                };
                let outcome = e.key(key).unwrap();
                assert!(outcome.used, "{engine}");
                state = outcome.state;
            }
            assert_eq!(state.text(), shown, "{engine}");
        }
    }
    e.begin("no-such-engine").unwrap();
    assert!(!e.key(Key::default()).unwrap().used);
    // 終了した後は、学習した内容を消せる。
    drop(e);
    std::fs::remove_dir_all(&dir.0).unwrap();
}
