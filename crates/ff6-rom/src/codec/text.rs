use crate::codec::gfx::decode_tile_2bpp;
use crate::{Result, Rom};

pub const LARGE_FONT_WIDTHS_ADDR: u32 = 0xC4_8FC0;
pub const LARGE_FONT_GFX_ADDR: u32 = 0xC4_90C0;
pub const SMALL_FONT_GFX_ADDR: u32 = 0xC4_7FC0;
/// English small font 2bpp tiles start at tile 0x80 (`$C4/87C0`, 128 tiles = 2048 bytes).
pub const SMALL_FONT_EN_GFX_ADDR: u32 = 0xC4_87C0;
pub const SMALL_FONT_GFX_LEN: usize = 0x1000; // $C4/7FC0-$C4/8FBF = 256 2bpp tiles (4096 bytes)

/// Verified English DTE (Dual Tile Encoding) table for bytes `0x80..=0xFF` (`tools/char_table/dte.json`).
pub const DTE_TABLE: [&str; 128] = [
    "e ", " t", ": ", "th", "t ", "he", "s ", "er", " a", "re", "in", "ou", "d ", " w", " s", "an",
    "o ", " h", " o", "r ", "n ", "at", "to", " i", ", ", "ve", "ng", "ha", " m", "Th", "st", "on",
    "yo", " b", "me", "y ", "en", "it", "ar", "ll", "ea", "I ", "ed", " f", " y", "hi", "is", "es",
    "or", "l ", " c", "ne", "'s", "nd", "le", "se", " I", "a ", "te", " l", "pe", "as", "ur", "u ",
    "al", " p", "g ", "om", " d", "f ", " g", "ow", "rs", "be", "ro", "us", "ri", "wa", "we", "Wh",
    "et", " r", "nt", "m ", "ma", "I'", "li", "ho", "of", "Yo", "h ", " n", "ee", "de", "so", "gh",
    "ca", "ra", "n'", "ta", "ut", "el", "! ", "fo", "ti", "We", "lo", "e!", "ld", "no", "ac", "ce",
    "k ", " u", "oo", "ke", "ay", "w ", "!!", "ag", "il", "ly", "co", ". ", "ch", "go", "ge", "e…",
];

/// Verified English dialog single-byte table for bytes `0x20..=0x7F` (`tools/char_table/dialog_en.json`).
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

/// Decode a null-terminated DTE-encoded English dialog byte sequence into readable text with control escapes.
pub fn decode_dialog_en(bytes: &[u8]) -> String {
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
            0x80..=0xFF => out.push_str(DTE_TABLE[(b - 0x80) as usize]),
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

/// Verified `small_font.en.2bpp` (`$C4/7FC0–$C4/8FBF`) ASCII/Unicode character to ROM tile index map.
///
/// Exact verified mapping (Section 1.7 of dossier):
/// - `0..9` = `0x00..=0x09`
/// - `A..Z` = `0x0A..=0x23`
/// - `a..z` = `0x24..=0x3D`
/// - Punctuation: `!` (`0x3E`), `?` (`0x3F`), `/` (`0x40`), `:` (`0x41`), `"` (`0x42`), `'` (`0x43`),
///   `-` (`0x44`), `.` (`0x45`), `,` (`0x46`), `…` (`0x47`), `;` (`0x48`), `#` (`0x49`), `+` (`0x4A`),
///   `(` (`0x4B`), `)` (`0x4C`), `%` (`0x4D`), `~` (`0x4E`).
pub const fn small_font_tile_index(ch: char) -> Option<u8> {
    match ch {
        '0'..='9' => Some((ch as u8) - b'0'),
        'A'..='Z' => Some(0x0A + ((ch as u8) - b'A')),
        'a'..='z' => Some(0x24 + ((ch as u8) - b'a')),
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
            rows[y] = u16::from_be_bytes([bytes[y * 2], bytes[y * 2 + 1]]);
        }
    }
    Ok(LargeFontGlyph { code, width, rows })
}
