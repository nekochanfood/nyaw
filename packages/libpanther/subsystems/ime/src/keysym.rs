//! エンジンに渡すキーの番号（X11 の keysym のうち、変換で使うもの）。

pub const BACKSPACE: u32 = 0xff08;
pub const TAB: u32 = 0xff09;
pub const RETURN: u32 = 0xff0d;
pub const ESCAPE: u32 = 0xff1b;
pub const SPACE: u32 = 0x20;
pub const LEFT: u32 = 0xff51;
pub const UP: u32 = 0xff52;
pub const RIGHT: u32 = 0xff53;
pub const DOWN: u32 = 0xff54;
pub const PAGE_DOWN: u32 = 0xff56;

/// 文字 `c` を打つキー。ラテン 1 の文字は文字コードがそのまま番号になり、ほかは Unicode の番号に印のビットを付ける。
pub fn of_char(c: char) -> u32 {
    match c as u32 {
        c @ (0x20..=0x7e | 0xa0..=0xff) => c,
        c => c | 0x0100_0000,
    }
}

/// [`of_char`] の逆。文字のキーでなければ `None`。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn to_char(keysym: u32) -> Option<char> {
    match keysym {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(keysym),
        0x0100_0100..=0x0110_ffff => char::from_u32(keysym & 0x00ff_ffff),
        _ => None,
    }
}
