pub mod battle;
pub mod codec;
pub mod field;
pub mod sound;
pub mod sram;

use std::path::Path;
use thiserror::Error;

pub const EXPECTED_ROM_SIZE: usize = 3 * 1024 * 1024; // 3,145,728 bytes (24 Mbit HiROM)
pub const CRC32_FF3_US_1_0: u32 = 0xA27F_1C7A;
pub const CRC32_FF3_US_1_1: u32 = 0xC0FA_0464;
pub const CRC32_FF6_JP: u32 = 0x45EF_5AC8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomVersion {
    Ff3Us10,
    Ff3Us11,
    Ff6Jp,
    UnknownEn,
    UnknownJp,
}

#[derive(Debug, Error)]
pub enum RomError {
    #[error("I/O error reading ROM: {0}")]
    Io(#[from] std::io::Error),
    #[error("ROM size {actual} bytes is invalid (expected {EXPECTED_ROM_SIZE} bytes unheadered)")]
    InvalidSize { actual: usize },
    #[error("ROM header does not match Final Fantasy III/VI (CRC32 0x{crc32:08X})")]
    UnrecognizedRom { crc32: u32 },
    #[error("Invalid HiROM address ${addr:06X}")]
    InvalidHiRomAddress { addr: u32 },
    #[error("Out-of-bounds ROM read at file offset 0x{offset:06X} (len {len}, rom size {rom_len})")]
    OutOfBounds {
        offset: usize,
        len: usize,
        rom_len: usize,
    },
    #[error("LZSS decompression error: {0}")]
    Lzss(String),
    #[error("Invalid index {index} (count {count}) in {table}")]
    IndexOutOfRange {
        table: &'static str,
        index: usize,
        count: usize,
    },
    #[error("SRAM error: {0}")]
    Sram(String),
}

pub type Result<T> = std::result::Result<T, RomError>;

/// Compute IEEE 802.3 CRC32 (polynomial 0xEDB88320).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Strip optional 512-byte SMC copier header.
pub fn strip_smc_header(raw: &[u8]) -> &[u8] {
    if raw.len() % 1024 == 512 {
        &raw[512..]
    } else {
        raw
    }
}

/// Translate SNES HiROM 24-bit address to unheadered ROM file offset.
pub fn hirom_to_file(snes_addr: u32) -> Result<usize> {
    let bank = (snes_addr >> 16) & 0xFF;
    let offset = snes_addr & 0xFFFF;
    if bank >= 0xC0 {
        Ok((snes_addr - 0xC0_0000) as usize)
    } else if (0x40..=0x7D).contains(&bank) {
        Ok((((bank & 0x3F) << 16) | offset) as usize)
    } else if (bank <= 0x3F || (0x80..=0xBF).contains(&bank)) && offset >= 0x8000 {
        Ok((((bank & 0x3F) << 16) | offset) as usize)
    } else {
        Err(RomError::InvalidHiRomAddress { addr: snes_addr })
    }
}

/// Zero-copy view over an unheadered Final Fantasy VI HiROM image.
#[derive(Debug, Clone)]
pub struct Rom {
    data: Vec<u8>,
    crc: u32,
    version: RomVersion,
    had_smc_header: bool,
}

impl Rom {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let raw = std::fs::read(path)?;
        Self::from_bytes(&raw)
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        let had_smc_header = raw.len() % 1024 == 512;
        let stripped = strip_smc_header(raw);
        if stripped.len() != EXPECTED_ROM_SIZE {
            return Err(RomError::InvalidSize {
                actual: stripped.len(),
            });
        }
        let crc = crc32(stripped);
        let version = match crc {
            CRC32_FF3_US_1_0 => RomVersion::Ff3Us10,
            CRC32_FF3_US_1_1 => RomVersion::Ff3Us11,
            CRC32_FF6_JP => RomVersion::Ff6Jp,
            _ => {
                // Fallback internal HiROM header check at 0x00FFC0
                let title = &stripped[0xFFC0..0xFFC0 + 21];
                let region = stripped[0xFFD9];
                if title.starts_with(b"FINAL FANTASY 3") || title.starts_with(b"FINAL FANTASY 6") {
                    if region == 0x00 {
                        RomVersion::UnknownJp
                    } else {
                        RomVersion::UnknownEn
                    }
                } else {
                    return Err(RomError::UnrecognizedRom { crc32: crc });
                }
            }
        };
        Ok(Self {
            data: stripped.to_vec(),
            crc,
            version,
            had_smc_header,
        })
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[inline]
    pub fn crc32(&self) -> u32 {
        self.crc
    }

    #[inline]
    pub fn version(&self) -> RomVersion {
        self.version
    }

    #[inline]
    pub fn had_smc_header(&self) -> bool {
        self.had_smc_header
    }

    pub fn slice(&self, offset: usize, len: usize) -> Result<&[u8]> {
        let end = offset
            .checked_add(len)
            .ok_or(RomError::OutOfBounds {
                offset,
                len,
                rom_len: self.data.len(),
            })?;
        if end > self.data.len() {
            return Err(RomError::OutOfBounds {
                offset,
                len,
                rom_len: self.data.len(),
            });
        }
        Ok(&self.data[offset..end])
    }

    pub fn hirom_slice(&self, snes_addr: u32, len: usize) -> Result<&[u8]> {
        let off = hirom_to_file(snes_addr)?;
        self.slice(off, len)
    }

    pub fn hirom_tail(&self, snes_addr: u32) -> Result<&[u8]> {
        let off = hirom_to_file(snes_addr)?;
        if off > self.data.len() {
            return Err(RomError::OutOfBounds {
                offset: off,
                len: 0,
                rom_len: self.data.len(),
            });
        }
        Ok(&self.data[off..])
    }

    pub fn read_u8(&self, offset: usize) -> Result<u8> {
        Ok(self.slice(offset, 1)?[0])
    }

    pub fn read_u16(&self, offset: usize) -> Result<u16> {
        let b = self.slice(offset, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u24(&self, offset: usize) -> Result<u32> {
        let b = self.slice(offset, 3)?;
        Ok(b[0] as u32 | ((b[1] as u32) << 8) | ((b[2] as u32) << 16))
    }

    pub fn hirom_u8(&self, snes_addr: u32) -> Result<u8> {
        let off = hirom_to_file(snes_addr)?;
        self.read_u8(off)
    }

    pub fn hirom_u16(&self, snes_addr: u32) -> Result<u16> {
        let off = hirom_to_file(snes_addr)?;
        self.read_u16(off)
    }

    pub fn hirom_u24(&self, snes_addr: u32) -> Result<u32> {
        let off = hirom_to_file(snes_addr)?;
        self.read_u24(off)
    }
}
