//! One key has another number in every system.

#[derive(Debug, PartialEq, Eq)]
pub struct Key {
    /// Of USB keyboards, which clients send.
    pub code: u8,
    /// Of old PC keyboards, which Windows still uses.
    pub scan: u16,
    /// The scan code has 0xE0 before it.
    pub extended: bool,
    pub linux: u16,
    pub mac: u16,
}

pub const ENTER: u8 = 40;
pub const TAB: u8 = 43;

const fn key(code: u8, scan: u16, extended: bool, linux: u16, mac: u16) -> Key {
    Key { code, scan, extended, linux, mac }
}

pub fn find(code: u8) -> Option<&'static Key> {
    KEYS.binary_search_by_key(&code, |k| k.code).ok().map(|i| &KEYS[i])
}

#[rustfmt::skip]
pub static KEYS: [Key; 83] = [
    key(4, 0x1e, false, 30, 0x00), // A
    key(5, 0x30, false, 48, 0x0b), // B
    key(6, 0x2e, false, 46, 0x08), // C
    key(7, 0x20, false, 32, 0x02), // D
    key(8, 0x12, false, 18, 0x0e), // E
    key(9, 0x21, false, 33, 0x03), // F
    key(10, 0x22, false, 34, 0x05), // G
    key(11, 0x23, false, 35, 0x04), // H
    key(12, 0x17, false, 23, 0x22), // I
    key(13, 0x24, false, 36, 0x26), // J
    key(14, 0x25, false, 37, 0x28), // K
    key(15, 0x26, false, 38, 0x25), // L
    key(16, 0x32, false, 50, 0x2e), // M
    key(17, 0x31, false, 49, 0x2d), // N
    key(18, 0x18, false, 24, 0x1f), // O
    key(19, 0x19, false, 25, 0x23), // P
    key(20, 0x10, false, 16, 0x0c), // Q
    key(21, 0x13, false, 19, 0x0f), // R
    key(22, 0x1f, false, 31, 0x01), // S
    key(23, 0x14, false, 20, 0x11), // T
    key(24, 0x16, false, 22, 0x20), // U
    key(25, 0x2f, false, 47, 0x09), // V
    key(26, 0x11, false, 17, 0x0d), // W
    key(27, 0x2d, false, 45, 0x07), // X
    key(28, 0x15, false, 21, 0x10), // Y
    key(29, 0x2c, false, 44, 0x06), // Z
    key(30, 0x02, false, 2, 0x12), // 1
    key(31, 0x03, false, 3, 0x13), // 2
    key(32, 0x04, false, 4, 0x14), // 3
    key(33, 0x05, false, 5, 0x15), // 4
    key(34, 0x06, false, 6, 0x17), // 5
    key(35, 0x07, false, 7, 0x16), // 6
    key(36, 0x08, false, 8, 0x1a), // 7
    key(37, 0x09, false, 9, 0x1c), // 8
    key(38, 0x0a, false, 10, 0x19), // 9
    key(39, 0x0b, false, 11, 0x1d), // 0
    key(40, 0x1c, false, 28, 0x24), // Enter
    key(41, 0x01, false, 1, 0x35), // Escape
    key(42, 0x0e, false, 14, 0x33), // Backspace
    key(43, 0x0f, false, 15, 0x30), // Tab
    key(44, 0x39, false, 57, 0x31), // Space
    key(45, 0x0c, false, 12, 0x1b), // Minus
    key(46, 0x0d, false, 13, 0x18), // Equals
    key(47, 0x1a, false, 26, 0x21), // Left bracket
    key(48, 0x1b, false, 27, 0x1e), // Right bracket
    key(49, 0x2b, false, 43, 0x2a), // Backslash
    key(51, 0x27, false, 39, 0x29), // Semicolon
    key(52, 0x28, false, 40, 0x27), // Quote
    key(53, 0x29, false, 41, 0x32), // Backquote
    key(54, 0x33, false, 51, 0x2b), // Comma
    key(55, 0x34, false, 52, 0x2f), // Dot
    key(56, 0x35, false, 53, 0x2c), // Slash
    key(57, 0x3a, false, 58, 0x39), // CapsLock
    key(58, 0x3b, false, 59, 0x7a), // F1
    key(59, 0x3c, false, 60, 0x78), // F2
    key(60, 0x3d, false, 61, 0x63), // F3
    key(61, 0x3e, false, 62, 0x76), // F4
    key(62, 0x3f, false, 63, 0x60), // F5
    key(63, 0x40, false, 64, 0x61), // F6
    key(64, 0x41, false, 65, 0x62), // F7
    key(65, 0x42, false, 66, 0x64), // F8
    key(66, 0x43, false, 67, 0x65), // F9
    key(67, 0x44, false, 68, 0x6d), // F10
    key(68, 0x57, false, 87, 0x67), // F11
    key(69, 0x58, false, 88, 0x6f), // F12
    key(73, 0x52, true, 110, 0x72), // Insert
    key(74, 0x47, true, 102, 0x73), // Home
    key(75, 0x49, true, 104, 0x74), // PageUp
    key(76, 0x53, true, 111, 0x75), // Delete
    key(77, 0x4f, true, 107, 0x77), // End
    key(78, 0x51, true, 109, 0x79), // PageDown
    key(79, 0x4d, true, 106, 0x7c), // Right
    key(80, 0x4b, true, 105, 0x7b), // Left
    key(81, 0x50, true, 108, 0x7d), // Down
    key(82, 0x48, true, 103, 0x7e), // Up
    key(224, 0x1d, false, 29, 0x3b), // Left Ctrl
    key(225, 0x2a, false, 42, 0x38), // Left Shift
    key(226, 0x38, false, 56, 0x3a), // Left Alt
    key(227, 0x5b, true, 125, 0x37), // Left Windows
    key(228, 0x1d, true, 97, 0x3e), // Right Ctrl
    key(229, 0x36, false, 54, 0x3c), // Right Shift
    key(230, 0x38, true, 100, 0x3d), // Right Alt
    key(231, 0x5c, true, 126, 0x36), // Right Windows
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_found() {
        assert!(KEYS.is_sorted_by(|a, b| a.code < b.code));
        assert_eq!(find(4).unwrap().scan, 0x1e);
        assert_eq!(find(231).unwrap(), &key(231, 0x5c, true, 126, 0x36));
        assert_eq!(find(50), None);
    }
}
