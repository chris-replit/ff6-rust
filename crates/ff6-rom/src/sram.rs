use crate::{Result, RomError};
use serde::{Deserialize, Serialize};

/// Total SNES SRAM size (`$30/6000–$30/7FFF`).
pub const SRAM_TOTAL_SIZE: usize = 0x2000;
/// Each save slot mirrors WRAM `$1600–$1FFF` (`0x0A00` = 2,560 bytes).
pub const SAVE_SLOT_SIZE: usize = 0x0A00;
/// Slot offsets from `SRAMSlotPtrs` (`src/menu/save.asm @155e`).
pub const SAVE_SLOT_OFFSETS: [usize; 3] = [0x0000, 0x0A00, 0x1400];
/// Validation magic word written 4 times at `$30/7FF8..$30/7FFF` (`src/menu/menu_sram.asm`).
pub const SRAM_VALID_MAGIC: u16 = 0xE41B;

/// Compute the 16-bit FF6 save slot checksum (`CalcSaveSlotChecksum` in `src/menu/save.asm @19d1`).
pub fn calc_slot_checksum(slot: &[u8]) -> u16 {
    let mut sum: u16 = 0;
    for &b in &slot[..0x09FE.min(slot.len())] {
        sum = sum.wrapping_add(b as u16);
    }
    sum
}

/// 37-byte character record at `$1600 + i * 37` (`notes/field-ram.txt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SramCharacter {
    pub char_id: u8,
    pub actor_id: u8,
    pub name_raw: [u8; 6],
    pub level: u8,
    pub current_hp: u16,
    pub max_hp: u16,
    pub current_mp: u16,
    pub max_mp: u16,
    pub exp: u32, // 24-bit
    pub status: u8,
    pub status_extra: u8,
    pub battle_cmds: [u8; 4],
    pub vigor: u8,
    pub speed: u8,
    pub stamina: u8,
    pub mag_pwr: u8,
    pub esper: u8,
    pub weapon: u8,
    pub shield: u8,
    pub helmet: u8,
    pub armor: u8,
    pub relic1: u8,
    pub relic2: u8,
}

impl SramCharacter {
    pub fn from_bytes(b: &[u8]) -> Self {
        let mut name_raw = [0u8; 6];
        name_raw.copy_from_slice(&b[2..8]);
        Self {
            char_id: b[0],
            actor_id: b[1],
            name_raw,
            level: b[8],
            current_hp: u16::from_le_bytes([b[9], b[10]]),
            max_hp: u16::from_le_bytes([b[11], b[12]]),
            current_mp: u16::from_le_bytes([b[13], b[14]]),
            max_mp: u16::from_le_bytes([b[15], b[16]]),
            exp: b[17] as u32 | ((b[18] as u32) << 8) | ((b[19] as u32) << 16),
            status: b[20],
            status_extra: b[21],
            battle_cmds: [b[22], b[23], b[24], b[25]],
            vigor: b[26],
            speed: b[27],
            stamina: b[28],
            mag_pwr: b[29],
            esper: b[30],
            weapon: b[31],
            shield: b[32],
            helmet: b[33],
            armor: b[34],
            relic1: b[35],
            relic2: b[36],
        }
    }

    pub fn write_bytes(&self, b: &mut [u8]) {
        b[0] = self.char_id;
        b[1] = self.actor_id;
        b[2..8].copy_from_slice(&self.name_raw);
        b[8] = self.level;
        b[9..11].copy_from_slice(&self.current_hp.to_le_bytes());
        b[11..13].copy_from_slice(&self.max_hp.to_le_bytes());
        b[13..15].copy_from_slice(&self.current_mp.to_le_bytes());
        b[15..17].copy_from_slice(&self.max_mp.to_le_bytes());
        b[17] = (self.exp & 0xFF) as u8;
        b[18] = ((self.exp >> 8) & 0xFF) as u8;
        b[19] = ((self.exp >> 16) & 0xFF) as u8;
        b[20] = self.status;
        b[21] = self.status_extra;
        b[22..26].copy_from_slice(&self.battle_cmds);
        b[26] = self.vigor;
        b[27] = self.speed;
        b[28] = self.stamina;
        b[29] = self.mag_pwr;
        b[30] = self.esper;
        b[31] = self.weapon;
        b[32] = self.shield;
        b[33] = self.helmet;
        b[34] = self.armor;
        b[35] = self.relic1;
        b[36] = self.relic2;
    }
}

/// Complete 2,560-byte (`$1600–$1FFF`) native FF6 save slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSlot {
    pub raw: [u8; SAVE_SLOT_SIZE],
}

impl SaveSlot {
    pub fn new_empty() -> Self {
        Self {
            raw: [0u8; SAVE_SLOT_SIZE],
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != SAVE_SLOT_SIZE {
            return Err(RomError::Sram(format!(
                "invalid save slot size {} (expected {SAVE_SLOT_SIZE})",
                bytes.len()
            )));
        }
        let mut raw = [0u8; SAVE_SLOT_SIZE];
        raw.copy_from_slice(bytes);
        Ok(Self { raw })
    }

    pub fn stored_checksum(&self) -> u16 {
        u16::from_le_bytes([self.raw[0x09FE], self.raw[0x09FF]])
    }

    pub fn computed_checksum(&self) -> u16 {
        calc_slot_checksum(&self.raw)
    }

    pub fn is_checksum_valid(&self) -> bool {
        let sum = self.computed_checksum();
        sum != 0 && sum == self.stored_checksum()
    }

    pub fn update_checksum(&mut self) {
        let sum = self.computed_checksum();
        self.raw[0x09FE..0x0A00].copy_from_slice(&sum.to_le_bytes());
    }

    /// Read character `0..16` (`$1600 + i * 37`).
    pub fn character(&self, idx: usize) -> Option<SramCharacter> {
        if idx >= 16 {
            return None;
        }
        let off = idx * 37;
        Some(SramCharacter::from_bytes(&self.raw[off..off + 37]))
    }

    pub fn set_character(&mut self, idx: usize, ch: &SramCharacter) {
        if idx < 16 {
            let off = idx * 37;
            ch.write_bytes(&mut self.raw[off..off + 37]);
        }
    }

    /// 24-bit Gil at `$1860–$1862` (slot offset `0x0260..0x0263`).
    pub fn gil(&self) -> u32 {
        self.raw[0x0260] as u32
            | ((self.raw[0x0261] as u32) << 8)
            | ((self.raw[0x0262] as u32) << 16)
    }

    pub fn set_gil(&mut self, gil: u32) {
        self.raw[0x0260] = (gil & 0xFF) as u8;
        self.raw[0x0261] = ((gil >> 8) & 0xFF) as u8;
        self.raw[0x0262] = ((gil >> 16) & 0xFF) as u8;
    }

    /// 24-bit step counter at `$1866–$1868` (slot offset `0x0266..0x0269`).
    pub fn steps(&self) -> u32 {
        self.raw[0x0266] as u32
            | ((self.raw[0x0267] as u32) << 8)
            | ((self.raw[0x0268] as u32) << 16)
    }

    /// Current map ID at `$1F64–$1F65` (slot offset `0x0964..0x0966`, low 9 bits).
    pub fn map_id(&self) -> u16 {
        u16::from_le_bytes([self.raw[0x0964], self.raw[0x0965]]) & 0x01FF
    }

    pub fn set_map_id(&mut self, map_id: u16) {
        let old = u16::from_le_bytes([self.raw[0x0964], self.raw[0x0965]]);
        let val = (old & !0x01FF) | (map_id & 0x01FF);
        self.raw[0x0964..0x0966].copy_from_slice(&val.to_le_bytes());
    }

    /// Party tile X/Y at `$1F66`/`$1F67` (slot offset `0x0966`/`0x0967`).
    pub fn party_xy(&self) -> (u8, u8) {
        (self.raw[0x0966], self.raw[0x0967])
    }

    pub fn set_party_xy(&mut self, x: u8, y: u8) {
        self.raw[0x0966] = x;
        self.raw[0x0967] = y;
    }

    /// Treasure chest opened bit space (`$1E40–$1E7F`, slot offset `0x0840..0x0880`, 512 bits).
    pub fn get_treasure_bit(&self, bit: usize) -> bool {
        let byte_idx = 0x0840 + (bit >> 3);
        if byte_idx >= 0x0880 {
            return false;
        }
        (self.raw[byte_idx] & (1 << (bit & 7))) != 0
    }

    pub fn set_treasure_bit(&mut self, bit: usize, value: bool) {
        let byte_idx = 0x0840 + (bit >> 3);
        if byte_idx < 0x0880 {
            if value {
                self.raw[byte_idx] |= 1 << (bit & 7);
            } else {
                self.raw[byte_idx] &= !(1 << (bit & 7));
            }
        }
    }

    /// Event & NPC bit space (`$1E80–$1F5F`, slot offset `0x0880..0x0960`, 1,792 bits).
    pub fn get_event_bit(&self, bit: usize) -> bool {
        let byte_idx = 0x0880 + (bit >> 3);
        if byte_idx >= 0x0960 {
            return false;
        }
        (self.raw[byte_idx] & (1 << (bit & 7))) != 0
    }

    pub fn set_event_bit(&mut self, bit: usize, value: bool) {
        let byte_idx = 0x0880 + (bit >> 3);
        if byte_idx < 0x0960 {
            if value {
                self.raw[byte_idx] |= 1 << (bit & 7);
            } else {
                self.raw[byte_idx] &= !(1 << (bit & 7));
            }
        }
    }

    /// Inventory item IDs (`$1869–$1968`, 256 bytes) & quantities (`$1969–$1A68`, 256 bytes).
    pub fn inventory_slot(&self, idx: usize) -> (u8, u8) {
        (self.raw[0x0269 + idx], self.raw[0x0369 + idx])
    }

    pub fn set_inventory_slot(&mut self, idx: usize, item_id: u8, qty: u8) {
        self.raw[0x0269 + idx] = item_id;
        self.raw[0x0369 + idx] = qty;
    }
}

/// Complete 8 KiB SNES `.srm` battery-backed SRAM file (`$30/6000–$30/7FFF`).
#[derive(Debug, Clone)]
pub struct SramFile {
    pub raw: [u8; SRAM_TOTAL_SIZE],
}

impl SramFile {
    pub fn new_valid() -> Self {
        let mut s = Self {
            raw: [0u8; SRAM_TOTAL_SIZE],
        };
        s.write_validation_signature();
        s
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < SRAM_TOTAL_SIZE {
            return Err(RomError::Sram(format!(
                "SRAM file too small: {} bytes (expected at least {SRAM_TOTAL_SIZE})",
                bytes.len()
            )));
        }
        let mut raw = [0u8; SRAM_TOTAL_SIZE];
        raw.copy_from_slice(&bytes[..SRAM_TOTAL_SIZE]);
        Ok(Self { raw })
    }

    pub fn is_valid(&self) -> bool {
        for off in [0x1FF8, 0x1FFA, 0x1FFC, 0x1FFE] {
            if u16::from_le_bytes([self.raw[off], self.raw[off + 1]]) == SRAM_VALID_MAGIC {
                return true;
            }
        }
        false
    }

    pub fn write_validation_signature(&mut self) {
        let bytes = SRAM_VALID_MAGIC.to_le_bytes();
        for off in [0x1FF8, 0x1FFA, 0x1FFC, 0x1FFE] {
            self.raw[off..off + 2].copy_from_slice(&bytes);
        }
    }

    /// Load save slot `1..=3`.
    pub fn load_slot(&self, slot_1based: usize) -> Result<SaveSlot> {
        if !(1..=3).contains(&slot_1based) {
            return Err(RomError::Sram(format!("slot {slot_1based} out of range 1..=3")));
        }
        let off = SAVE_SLOT_OFFSETS[slot_1based - 1];
        SaveSlot::from_bytes(&self.raw[off..off + SAVE_SLOT_SIZE])
    }

    /// Save slot `1..=3`, updating its checksum, last-saved slot (`$30/7FF0`), and SRAM signature.
    pub fn save_slot(&mut self, slot_1based: usize, slot: &mut SaveSlot) -> Result<()> {
        if !(1..=3).contains(&slot_1based) {
            return Err(RomError::Sram(format!("slot {slot_1based} out of range 1..=3")));
        }
        slot.update_checksum();
        let off = SAVE_SLOT_OFFSETS[slot_1based - 1];
        self.raw[off..off + SAVE_SLOT_SIZE].copy_from_slice(&slot.raw);
        self.raw[0x1FF0] = slot_1based as u8;
        self.write_validation_signature();
        Ok(())
    }
}
