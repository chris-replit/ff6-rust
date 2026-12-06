use crate::codec::gfx::decode_tile_2bpp;
use crate::{Result, Rom};

pub const LARGE_FONT_WIDTHS_ADDR: u32 = 0xC4_8FC0;
pub const LARGE_FONT_GFX_ADDR: u32 = 0xC4_90C0;
pub const SMALL_FONT_GFX_ADDR: u32 = 0xC4_7FC0;
/// English small font 2bpp tiles start at tile 0x80 (`$C4/87C0`, 128 tiles = 2048 bytes).
pub const SMALL_FONT_EN_GFX_ADDR: u32 = 0xC4_87C0;
pub const SMALL_FONT_GFX_LEN: usize = 0x1000; // $C4/7FC0-$C4/8FBF = 256 2bpp tiles (4096 bytes)
/// ROM English DTE (Dual Tile Encoding) table (`DTETbl` in `src/text/dlg.asm`, 128 x 2 bytes = 256 bytes).
pub const DTE_TABLE_ADDR: u32 = 0xC0_DFA0;

/// Decode the 128-entry DTE byte-pair table directly from ROM `$C0/DFA0` (`DTETbl`).
pub fn decode_dte_table(rom: &Rom) -> Result<[[u8; 2]; 128]> {
    let raw = rom.hirom_slice(DTE_TABLE_ADDR, 256)?;
    let mut table = [[0u8; 2]; 128];
    for i in 0..128 {
        table[i] = [raw[i * 2], raw[i * 2 + 1]];
    }
    Ok(table)
}

/// Verified English dialog single-byte glyph encoding (`0x20..=0x7F` font tile indices).
pub const DIALOG_EN_TABLE: [&str; 96] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
    "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "a", "b", "c", "d", "e", "f",
    "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v",
    "w", "x", "y", "z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "!", "?",
    "/", ":", "\"", "'", "-", ".", ",", "…", ";", "#", "+", "(", ")", "%", "~", "*",
    "@", "♬", "=", "“", "", "", "{holy}", "×", "{lightning}", "{wind}", "{earth}", "{ice}",
    "{fire}", "{water}", "{poison}", " ",
];

const CHAR_NAME_ESCAPES: [&str; 14] = [
    "{terra}", "{locke}", "{cyan}", "{shadow}", "{edgar}", "{sabin}", "{celes}",
    "{strago}", "{relm}", "{setzer}", "{mog}", "{gau}", "{gogo}", "{umaro}",
];

/// Decode a null-terminated DTE-encoded English dialog byte sequence using ROM `DTETbl` (`$C0/DFA0`).
pub fn decode_dialog_en(rom: &Rom, bytes: &[u8]) -> String {
    let dte_raw = rom.hirom_slice(DTE_TABLE_ADDR, 256).ok();
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            0x00 => break,
            0x01 => out.push_str("{n}"),
            0x02..=0x0F => out.push_str(CHAR_NAME_ESCAPES[(b - 0x02) as usize]),
            0x10 => out.push_str("{pause}"),
            0x11 => {
                if i < bytes.len() {
                    let arg = bytes[i];
                    i += 1;
                    out.push_str(&format!("{{wait:{arg}}}"));
                }
            }
            0x12 => out.push_str("{page}"),
            0x13 => out.push_str("{page}"),
            0x14 => {
                if i < bytes.len() {
                    let n = bytes[i];
                    i += 1;
                    out.push_str(&format!("{{tab:{n}}}"));
                }
            }
            0x15 => out.push_str("{choice}"),
            0x16 => {
                if i < bytes.len() {
                    let arg = bytes[i];
                    i += 1;
                    out.push_str(&format!("{{16:{arg:02X}}}"));
                }
            }
            0x17..=0x1F => out.push_str(&format!("{{ctrl:{b:02X}}}")),
            0x20..=0x7F => out.push_str(DIALOG_EN_TABLE[(b - 0x20) as usize]),
            0x80..=0xFF => {
                if let Some(tbl) = dte_raw {
                    let idx = ((b - 0x80) as usize) * 2;
                    for &ch in &[tbl[idx], tbl[idx + 1]] {
                        if (0x20..=0x7F).contains(&ch) {
                            out.push_str(DIALOG_EN_TABLE[(ch - 0x20) as usize]);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Decode fixed-length menu/name text (non-DTE, `0x80..=0xFF` mapped as `0x80..0x99 = A..Z`, `0x9A..0xB3 = a..z`, `0xB4..0xBD = 0..9`, `0xFF = space`).
pub fn decode_fixed_text_en(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            0x00 | 0xFF => out.push(' '),
            0x80..=0x99 => out.push((b'A' + (b - 0x80)) as char),
            0x9A..=0xB3 => out.push((b'a' + (b - 0x9A)) as char),
            0xB4..=0xBD => out.push((b'0' + (b - 0xB4)) as char),
            0xBE => out.push('!'),
            0xBF => out.push('?'),
            0xC0 => out.push('/'),
            0xC1 => out.push(':'),
            0xC2 => out.push('"'),
            0xC3 => out.push('\''),
            0xC4 => out.push('-'),
            0xC5 => out.push('.'),
            0xC6 => out.push(','),
            0xC7 => out.push('…'),
            0xC8 => out.push(';'),
            0xC9 => out.push('#'),
            0xCA => out.push('+'),
            0xCB => out.push('('),
            0xCC => out.push(')'),
            0xCD => out.push('%'),
            0xCE => out.push('~'),
            0xCF => out.push('*'),
            0xFE => out.push(' '),
            _ => {}
        }
    }
    out.trim_end().to_string()
}

/// Verified `small_font.en.2bpp` (`$C4/87C0–$C4/8FBF`) ASCII/Unicode character to ROM tile index map.
///
/// Exact verified ROM tile order at `$C4/87C0`:
/// - `A..Z` = `0x00..=0x19`
/// - `a..z` = `0x1A..=0x33`
/// - `0..9` = `0x34..=0x3D`
/// - Punctuation: `!` (`0x3E`), `?` (`0x3F`), `/` (`0x40`), `:` (`0x41`), `"` (`0x42`), `'` (`0x43`),
///   `-` (`0x44`), `.` (`0x45`), `,` (`0x46`), `…` (`0x47`), `;` (`0x48`), `#` (`0x49`), `+` (`0x4A`),
///   `(` (`0x4B`), `)` (`0x4C`), `%` (`0x4D`), `~` (`0x4E`).
pub const fn small_font_tile_index(ch: char) -> Option<u8> {
    match ch {
        'A'..='Z' => Some((ch as u8) - b'A'),
        'a'..='z' => Some(0x1A + ((ch as u8) - b'a')),
        '0'..='9' => Some(0x34 + ((ch as u8) - b'0')),
        '!' => Some(0x3E),
        '?' => Some(0x3F),
        '/' => Some(0x40),
        ':' => Some(0x41),
        '"' => Some(0x42),
        '\'' => Some(0x43),
        '-' => Some(0x44),
        '.' => Some(0x45),
        ',' => Some(0x46),
        '…' => Some(0x47),
        ';' => Some(0x48),
        '#' => Some(0x49),
        '+' => Some(0x4A),
        '(' => Some(0x4B),
        ')' => Some(0x4C),
        '%' => Some(0x4D),
        '~' => Some(0x4E),
        '>' => Some(0x4A),
        _ => None,
    }
}

/// Decoded 8x8 2bpp tile for a character in `small_font.en.2bpp` (`$C4/87C0`).
pub fn decode_small_font_glyph(rom: &Rom, ch: char) -> Result<Option<[u8; 64]>> {
    let Some(idx) = small_font_tile_index(ch) else {
        return Ok(None);
    };
    let tile_bytes = rom.hirom_slice(SMALL_FONT_EN_GFX_ADDR + (idx as u32) * 16, 16)?;
    Ok(Some(decode_tile_2bpp(tile_bytes)))
}

/// Map a Unicode character to its ROM English large proportional dialog font code (`0x20..=0x7F`).
pub fn large_font_code(ch: char) -> Option<u8> {
    match ch {
        'A'..='Z' => Some(0x20 + (ch as u8 - b'A')),
        'a'..='z' => Some(0x3A + (ch as u8 - b'a')),
        '0'..='9' => Some(0x54 + (ch as u8 - b'0')),
        '!' => Some(0x5E),
        '?' => Some(0x5F),
        '/' => Some(0x60),
        ':' => Some(0x61),
        '"' | '”' => Some(0x62),
        '\'' | '’' => Some(0x63),
        '-' | '—' => Some(0x64),
        '.' => Some(0x65),
        ',' => Some(0x66),
        '…' => Some(0x67),
        ';' => Some(0x68),
        '#' => Some(0x69),
        '+' => Some(0x6A),
        '(' => Some(0x6B),
        ')' => Some(0x6C),
        '%' => Some(0x6D),
        '~' => Some(0x6E),
        '*' => Some(0x6F),
        '@' => Some(0x70),
        '=' => Some(0x72),
        '“' => Some(0x73),
        '×' => Some(0x77),
        ' ' => Some(0x7F),
        _ => None,
    }
}

/// Large proportional dialog font glyph (1bpp 16x11, 22 bytes/glyph) + proportional width.
#[derive(Debug, Clone)]
pub struct LargeFontGlyph {
    pub code: u8,
    pub width: u8,
    /// 11 rows of 16-bit big-endian bitmasks (MSB = leftmost pixel).
    pub rows: [u16; 11],
}

pub fn decode_large_font_glyph(rom: &Rom, code: u8) -> Result<LargeFontGlyph> {
    let width = rom.hirom_u8(LARGE_FONT_WIDTHS_ADDR + code as u32)?;
    let mut rows = [0u16; 11];
    if code >= 0x20 {
        let glyph_idx = (code - 0x20) as u32;
        let bytes = rom.hirom_slice(LARGE_FONT_GFX_ADDR + glyph_idx * 22, 22)?;
        for y in 0..11 {
            rows[y] = u16::from_le_bytes([bytes[y * 2], bytes[y * 2 + 1]]) << 4;
        }
    }
    Ok(LargeFontGlyph { code, width, rows })
}
