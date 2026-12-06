use crate::{Result, Rom, RomError};
use serde::{Deserialize, Serialize};

pub const MONSTER_PROP_ADDR: u32 = 0xCF_0000;
pub const MONSTER_COUNT: usize = 384;
pub const MONSTER_PROP_SIZE: usize = 32;

pub const MONSTER_ITEMS_ADDR: u32 = 0xCF_3000;
pub const RANDOM_BATTLE_GROUP_ADDR: u32 = 0xCF_4800;
pub const EVENT_BATTLE_GROUP_ADDR: u32 = 0xCF_5000;
pub const WORLD_BATTLE_GROUP_ADDR: u32 = 0xCF_5400;
pub const MAP_BATTLE_GROUP_ADDR: u32 = 0xCF_5600;

pub const BATTLE_PROP_ADDR: u32 = 0xCF_5900;
pub const BATTLE_MONSTERS_ADDR: u32 = 0xCF_6200;
pub const BATTLE_FORMATION_COUNT: usize = 576;

pub const BATTLE_MUSIC_TABLE_ADDR: u32 = 0xC2_BF3B;

pub const ATTACK_PROP_ADDR: u32 = 0xC4_6AC0;
pub const ATTACK_COUNT: usize = 256;
pub const ATTACK_PROP_SIZE: usize = 14;

pub const ATTACK_ANIM_PROP_ADDR: u32 = 0xD0_8000;
pub const ATTACK_ANIM_SCRIPTS_ADDR: u32 = 0xD0_0000;
pub const ATTACK_ANIM_SCRIPTS_LEN: usize = 0x7FB2;
pub const ATTACK_ANIM_SCRIPT_PTRS_ADDR: u32 = 0xD1_EAD8;
pub const ATTACK_ANIM_SCRIPT_COUNT: usize = 660;

pub const MONSTER_AI_PTRS_ADDR: u32 = 0xCF_8400;
pub const MONSTER_AI_SCRIPTS_ADDR: u32 = 0xCF_8700;

pub const CHAR_PROP_ADDR: u32 = 0xED_7CA0;
pub const CHAR_PROP_COUNT: usize = 64;
pub const CHAR_PROP_SIZE: usize = 22;

pub const ITEM_PROP_ADDR: u32 = 0xD8_5000;
pub const ITEM_COUNT: usize = 256;
pub const ITEM_PROP_SIZE: usize = 30;

pub const ESPER_PROP_ADDR: u32 = 0xD8_6E00;
pub const ESPER_COUNT: usize = 27;
pub const ESPER_PROP_SIZE: usize = 11;

pub const LEVEL_UP_EXP_ADDR: u32 = 0xED_8220;
pub const HP_GROWTH_ADDR: u32 = 0xE6_F4A0;
pub const MP_GROWTH_ADDR: u32 = 0xE6_F502;
pub const LEVEL_GROWTH_COUNT: usize = 98;

pub const NATURAL_MAGIC_ADDR: u32 = 0xEC_E3C0;

/// 14-byte `AttackProp` (`$C4/6AC0`, 256 entries covering Magic, Espers, Blitz, Bushido, Lore, Tools, Dance, Magitek, Enemy skills).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttackProp {
    pub id: u8,
    pub targeting: u8,
    pub element: u8,
    pub flags: u32, // 24-bit flags
    pub mp_cost: u8,
    pub spell_power: u8,
    pub misc_flags: u8,
    pub hit_rate: u8,
    pub special_effect: u8,
    pub status12: u16,
    pub status34: u16,
}

impl AttackProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= ATTACK_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "AttackProp",
                index: id,
                count: ATTACK_COUNT,
            });
        }
        let b = rom.hirom_slice(ATTACK_PROP_ADDR + (id * ATTACK_PROP_SIZE) as u32, ATTACK_PROP_SIZE)?;
        Ok(Self {
            id: id as u8,
            targeting: b[0],
            element: b[1],
            flags: b[2] as u32 | ((b[3] as u32) << 8) | ((b[4] as u32) << 16),
            mp_cost: b[5],
            spell_power: b[6],
            misc_flags: b[7],
            hit_rate: b[8],
            special_effect: b[9],
            status12: u16::from_le_bytes([b[10], b[11]]),
            status34: u16::from_le_bytes([b[12], b[13]]),
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..ATTACK_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 14-byte `AttackAnimProp` (`$D0/8000`, 256 entries in FF3 US 1.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttackAnimProp {
    pub id: u8,
    pub gfx1: u8,
    pub gfx2: u8,
    pub pal1: u8,
    pub pal2: u8,
    pub pal3: u8,
    pub delay: u8,
    pub script1: u16,
    pub script2: u16,
    pub script3: u16,
    pub sfx1: u8,
    pub sfx2: u8,
}

impl AttackAnimProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= ATTACK_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "AttackAnimProp",
                index: id,
                count: ATTACK_COUNT,
            });
        }
        let b = rom.hirom_slice(ATTACK_ANIM_PROP_ADDR + (id * 14) as u32, 14)?;
        Ok(Self {
            id: id as u8,
            gfx1: b[0],
            gfx2: b[1],
            pal1: b[2],
            pal2: b[3],
            pal3: b[4],
            delay: b[5],
            script1: u16::from_le_bytes([b[6], b[7]]),
            script2: u16::from_le_bytes([b[8], b[9]]),
            script3: u16::from_le_bytes([b[10], b[11]]),
            sfx1: b[12],
            sfx2: b[13],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..ATTACK_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 32-byte `MonsterProp` (`$CF/0000`, 384 entries, including `init_status`!).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonsterProp {
    pub id: u16,
    pub speed: u8,
    pub attack_power: u8,
    pub hit_rate: u8,
    pub evade: u8,
    pub mblock: u8,
    pub defense: u8,
    pub mag_def: u8,
    pub mag_pwr: u8,
    pub hp: u16,
    pub mp: u16,
    pub exp: u16,
    pub gil: u16,
    pub level: u8,
    pub metamorph_items: u8,
    pub metamorph_rate: u8,
    pub monster_flags: u8,
    /// Byte 19 (`_monster_prop_monster_status`): initial status flags (e.g., Whelk `#256` = `0xDF`).
    pub init_status: u8,
    pub immune_status: [u8; 3],
    pub elem_absorb: u8,
    pub elem_null: u8,
    pub elem_weak: u8,
    pub attack_anim: u8,
    pub apply_status: [u8; 3],
    pub retal_flags: u8,
    pub special_attack: u8,
}

impl MonsterProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= MONSTER_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "MonsterProp",
                index: id,
                count: MONSTER_COUNT,
            });
        }
        let b = rom.hirom_slice(MONSTER_PROP_ADDR + (id * MONSTER_PROP_SIZE) as u32, MONSTER_PROP_SIZE)?;
        Ok(Self {
            id: id as u16,
            speed: b[0],
            attack_power: b[1],
            hit_rate: b[2],
            evade: b[3],
            mblock: b[4],
            defense: b[5],
            mag_def: b[6],
            mag_pwr: b[7],
            hp: u16::from_le_bytes([b[8], b[9]]),
            mp: u16::from_le_bytes([b[10], b[11]]),
            exp: u16::from_le_bytes([b[12], b[13]]),
            gil: u16::from_le_bytes([b[14], b[15]]),
            level: b[16],
            metamorph_items: b[17] & 0x1F,
            metamorph_rate: b[17] >> 5,
            monster_flags: b[18],
            init_status: b[19],
            immune_status: [b[20], b[21], b[22]],
            elem_absorb: b[23],
            elem_null: b[24],
            elem_weak: b[25],
            attack_anim: b[26],
            apply_status: [b[27], b[28], b[29]],
            retal_flags: b[30],
            special_attack: b[31],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..MONSTER_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 4-byte `MonsterItems` (`$CF/3000`, 384 entries: 2 steal slots + 2 drop slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonsterItems {
    pub steal_rare: u8,
    pub steal_common: u8,
    pub drop_rare: u8,
    pub drop_common: u8,
}

impl MonsterItems {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= MONSTER_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "MonsterItems",
                index: id,
                count: MONSTER_COUNT,
            });
        }
        let b = rom.hirom_slice(MONSTER_ITEMS_ADDR + (id * 4) as u32, 4)?;
        Ok(Self {
            steal_rare: b[0],
            steal_common: b[1],
            drop_rare: b[2],
            drop_common: b[3],
        })
    }
}

/// 4-byte `BattleProp` (`$CF/5900`, 576 formations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleProp {
    pub id: u16,
    /// Flags word XORed with `0x00F0` as performed by `LoadBattleProp` (`init_2.asm @3133`).
    pub flags: u16,
    pub aux_flags: u16,
    pub battle_event_id: u8,
    pub has_battle_event: bool,
    pub no_escape: bool,
    pub no_fanfare: bool,
    pub music_index: u8,
}

impl BattleProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= BATTLE_FORMATION_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "BattleProp",
                index: id,
                count: BATTLE_FORMATION_COUNT,
            });
        }
        let b = rom.hirom_slice(BATTLE_PROP_ADDR + (id * 4) as u32, 4)?;
        let flags = u16::from_le_bytes([b[0], b[1]]) ^ 0x00F0;
        let aux_flags = u16::from_le_bytes([b[2], b[3]]);
        Ok(Self {
            id: id as u16,
            flags,
            aux_flags,
            battle_event_id: b[2],
            has_battle_event: (b[1] & 0x80) != 0,
            no_escape: (flags & 0x0001) != 0,
            no_fanfare: (b[3] & 0x02) != 0,
            music_index: (b[3] >> 2) & 0x07,
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..BATTLE_FORMATION_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 15-byte `BattleMonsters` (`$CF/6200`, 576 formations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleFormation {
    pub id: u16,
    pub vram_layout: u8,
    pub present_mask: u8,
    pub monster_ids: [u16; 6],
    pub positions: [(u8, u8); 6],
    pub boss_mask: u8,
}

impl BattleFormation {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= BATTLE_FORMATION_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "BattleMonsters",
                index: id,
                count: BATTLE_FORMATION_COUNT,
            });
        }
        let b = rom.hirom_slice(BATTLE_MONSTERS_ADDR + (id * 15) as u32, 15)?;
        let msb = b[14];
        let mut monster_ids = [0u16; 6];
        let mut positions = [(0u8, 0u8); 6];
        for i in 0..6 {
            let hi = ((msb >> i) & 1) as u16;
            monster_ids[i] = (b[2 + i] as u16) | (hi << 8);
            let xy = b[8 + i];
            positions[i] = ((xy >> 4) * 8, (xy & 0x0F) * 8);
        }
        Ok(Self {
            id: id as u16,
            vram_layout: b[0],
            present_mask: b[1],
            monster_ids,
            positions,
            boss_mask: msb >> 6,
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..BATTLE_FORMATION_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

pub fn read_battle_music_table(rom: &Rom) -> Result<[u8; 8]> {
    let b = rom.hirom_slice(BATTLE_MUSIC_TABLE_ADDR, 8)?;
    let mut out = [0u8; 8];
    out.copy_from_slice(b);
    Ok(out)
}

pub fn read_random_battle_group(rom: &Rom, pack_id: usize) -> Result<[u16; 4]> {
    if pack_id >= 256 {
        return Err(RomError::IndexOutOfRange {
            table: "RandomBattleGroup",
            index: pack_id,
            count: 256,
        });
    }
    let b = rom.hirom_slice(RANDOM_BATTLE_GROUP_ADDR + (pack_id * 8) as u32, 8)?;
    Ok([
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
    ])
}

pub fn read_event_battle_group(rom: &Rom, pack_id: usize) -> Result<(u16, u16)> {
    if pack_id >= 256 {
        return Err(RomError::IndexOutOfRange {
            table: "EventBattleGroup",
            index: pack_id,
            count: 256,
        });
    }
    let b = rom.hirom_slice(EVENT_BATTLE_GROUP_ADDR + (pack_id * 4) as u32, 4)?;
    Ok((u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]])))
}

/// 22-byte `CharProp` (`$ED/7CA0`, 64 entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharProp {
    pub id: u8,
    pub hp: u8,
    pub mp: u8,
    pub cmds: [u8; 4],
    pub vigor: u8,
    pub speed: u8,
    pub stamina: u8,
    pub mag_pwr: u8,
    pub bat_pwr: u8,
    pub defense: u8,
    pub mag_def: u8,
    pub evade: u8,
    pub mblock: u8,
    pub weapon: u8,
    pub shield: u8,
    pub helmet: u8,
    pub armor: u8,
    pub relic1: u8,
    pub relic2: u8,
    pub flags: u8,
}

impl CharProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= CHAR_PROP_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "CharProp",
                index: id,
                count: CHAR_PROP_COUNT,
            });
        }
        let b = rom.hirom_slice(CHAR_PROP_ADDR + (id * CHAR_PROP_SIZE) as u32, CHAR_PROP_SIZE)?;
        Ok(Self {
            id: id as u8,
            hp: b[0],
            mp: b[1],
            cmds: [b[2], b[3], b[4], b[5]],
            vigor: b[6],
            speed: b[7],
            stamina: b[8],
            mag_pwr: b[9],
            bat_pwr: b[10],
            defense: b[11],
            mag_def: b[12],
            evade: b[13],
            mblock: b[14],
            weapon: b[15],
            shield: b[16],
            helmet: b[17],
            armor: b[18],
            relic1: b[19],
            relic2: b[20],
            flags: b[21],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..CHAR_PROP_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 30-byte `ItemProp` (`$D8/5000`, 256 entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemProp {
    pub id: u8,
    pub item_type: u8,
    pub usage: u8,
    pub equip_chars: u16,
    pub spell_rate: u8,
    pub spell_learned: u8,
    pub field_effect: u8,
    pub immune_status: u16,
    pub equip_status_hi: u8,
    pub relic_effects: [u8; 5],
    pub targeting: u8,
    pub elem_attack: u8,
    pub stat_bonuses_1: u8,
    pub stat_bonuses_2: u8,
    pub spell_cast: u8,
    pub item_flags: u8,
    pub power: u8,
    pub hit_rate_or_mdef: u8,
    pub elem_absorb: u8,
    pub elem_null: u8,
    pub elem_weak: u8,
    pub equip_status_lo: u8,
    pub evade_mblock: u8,
    pub special: u8,
    pub price: u16,
}

impl ItemProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= ITEM_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "ItemProp",
                index: id,
                count: ITEM_COUNT,
            });
        }
        let b = rom.hirom_slice(ITEM_PROP_ADDR + (id * ITEM_PROP_SIZE) as u32, ITEM_PROP_SIZE)?;
        Ok(Self {
            id: id as u8,
            item_type: b[0] & 0x07,
            usage: b[0] & 0xF8,
            equip_chars: u16::from_le_bytes([b[1], b[2]]),
            spell_rate: b[3],
            spell_learned: b[4],
            field_effect: b[5],
            immune_status: u16::from_le_bytes([b[6], b[7]]),
            equip_status_hi: b[8],
            relic_effects: [b[9], b[10], b[11], b[12], b[13]],
            targeting: b[14],
            elem_attack: b[15],
            stat_bonuses_1: b[16],
            stat_bonuses_2: b[17],
            spell_cast: b[18],
            item_flags: b[19],
            power: b[20],
            hit_rate_or_mdef: b[21],
            elem_absorb: b[22],
            elem_null: b[23],
            elem_weak: b[24],
            equip_status_lo: b[25],
            evade_mblock: b[26],
            special: b[27],
            price: u16::from_le_bytes([b[28], b[29]]),
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..ITEM_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 11-byte `EsperProp` (`$D8/6E00`, 27 entries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EsperProp {
    pub id: u8,
    pub spells: [(u8, u8); 5], // (rate, spell_id)
    pub level_bonus: u8,
}

impl EsperProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= ESPER_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "EsperProp",
                index: id,
                count: ESPER_COUNT,
            });
        }
        let b = rom.hirom_slice(ESPER_PROP_ADDR + (id * ESPER_PROP_SIZE) as u32, ESPER_PROP_SIZE)?;
        Ok(Self {
            id: id as u8,
            spells: [
                (b[0], b[1]),
                (b[2], b[3]),
                (b[4], b[5]),
                (b[6], b[7]),
                (b[8], b[9]),
            ],
            level_bonus: b[10],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..ESPER_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

pub fn read_level_up_tables(rom: &Rom) -> Result<(Vec<u16>, Vec<u8>, Vec<u8>)> {
    let exp_raw = rom.hirom_slice(LEVEL_UP_EXP_ADDR, LEVEL_GROWTH_COUNT * 2)?;
    let exp = exp_raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let hp = rom.hirom_slice(HP_GROWTH_ADDR, LEVEL_GROWTH_COUNT)?.to_vec();
    let mp = rom.hirom_slice(MP_GROWTH_ADDR, LEVEL_GROWTH_COUNT)?.to_vec();
    Ok((exp, hp, mp))
}

pub fn read_natural_magic(rom: &Rom) -> Result<([(u8, u8); 16], [(u8, u8); 16])> {
    let b = rom.hirom_slice(NATURAL_MAGIC_ADDR, 64)?;
    let mut terra = [(0u8, 0u8); 16];
    let mut celes = [(0u8, 0u8); 16];
    for i in 0..16 {
        terra[i] = (b[i * 2], b[i * 2 + 1]);
        celes[i] = (b[32 + i * 2], b[32 + i * 2 + 1]);
    }
    Ok((terra, celes))
}

/// Exact Monster AI command byte lengths from `AICmdSizeTbl` (`src/battle/ai_cmd.asm`) for `$F0..=$FF`.
pub const AI_CMD_SIZES: [usize; 16] = [4, 2, 4, 3, 4, 4, 4, 2, 3, 4, 4, 3, 4, 1, 1, 1];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonsterAiOp {
    Attack(u8),
    RandomAttack([u8; 3]),            // $F0 a b c
    SetTarget(u8),                    // $F1 target
    ChangeFormation(u8, u8, u8),      // $F2 a b c
    DisplayMessage(u8, u8),           // $F3 a b
    UseCommand(u8, u8, u8),           // $F4 a b c
    ChangeEnemies(u8, u8, u8),        // $F5 a b c
    UseItem(u8, u8, u8),              // $F6 a b c
    BattleEvent(u8),                  // $F7 event_id
    ModifyVar(u8, u8),                // $F8 var val
    ModifyBits(u8, u8, u8),           // $F9 op var bits
    Animation(u8, u8, u8),            // $FA a b c
    Misc(u8, u8),                     // $FB a b
    Condition(u8, u8, u8),            // $FC cond arg1 arg2
    WaitTurn,                         // $FD
    EndIfOrSection,                   // $FE
    EndScript,                        // $FF
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonsterAiScript {
    pub monster_id: u16,
    pub main: Vec<MonsterAiOp>,
    pub counter: Vec<MonsterAiOp>,
}

/// `BattleEventScriptPtrs` (`$D0/9800`, 33 scripts) and `BattleEventScript` (`$D0/9842`, Bank `$D0`).
pub const BATTLE_EVENT_PTRS_ADDR: u32 = 0xD0_9800;
pub const BATTLE_EVENT_COUNT: usize = 33;

/// Decode a raw Battle Event script bytecode slice from Bank `$D0` (`$D0/9800` ptrs) up to terminator `$FF`.
pub fn decode_battle_event_script(rom: &Rom, script_id: usize) -> Result<Vec<u8>> {
    if script_id >= BATTLE_EVENT_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "BattleEventScript",
            index: script_id,
            count: BATTLE_EVENT_COUNT,
        });
    }
    let ptr = rom.hirom_u16(BATTLE_EVENT_PTRS_ADDR + (script_id as u32) * 2)? as u32;
    let addr = 0xD0_0000 | ptr;
    let slice = rom.hirom_slice(addr, 256)?;
    let end = slice.iter().position(|&b| b == 0xFF).map(|i| i + 1).unwrap_or(slice.len());
    Ok(slice[..end].to_vec())
}

/// Decode one of the 384 `MonsterAI` scripts (`$CF/8400` ptrs, `$CF/8700` base).
pub fn decode_monster_ai(rom: &Rom, monster_id: usize) -> Result<MonsterAiScript> {
    if monster_id >= MONSTER_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "MonsterAI",
            index: monster_id,
            count: MONSTER_COUNT,
        });
    }
    let ptr = rom.hirom_u16(MONSTER_AI_PTRS_ADDR + (monster_id * 2) as u32)? as u32;
    let tail = rom.hirom_tail(MONSTER_AI_SCRIPTS_ADDR + ptr)?;

    let mut pos = 0usize;
    let mut main = Vec::new();
    let mut counter = Vec::new();
    let mut in_counter = false;

    while pos < tail.len() {
        let op = tail[pos];
        if op < 0xF0 {
            let inst = MonsterAiOp::Attack(op);
            if in_counter { counter.push(inst); } else { main.push(inst); }
            pos += 1;
            continue;
        }
        let size = AI_CMD_SIZES[(op - 0xF0) as usize];
        if pos + size > tail.len() {
            break;
        }
        let inst = match op {
            0xF0 => MonsterAiOp::RandomAttack([tail[pos + 1], tail[pos + 2], tail[pos + 3]]),
            0xF1 => MonsterAiOp::SetTarget(tail[pos + 1]),
            0xF2 => MonsterAiOp::ChangeFormation(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xF3 => MonsterAiOp::DisplayMessage(tail[pos + 1], tail[pos + 2]),
            0xF4 => MonsterAiOp::UseCommand(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xF5 => MonsterAiOp::ChangeEnemies(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xF6 => MonsterAiOp::UseItem(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xF7 => MonsterAiOp::BattleEvent(tail[pos + 1]),
            0xF8 => MonsterAiOp::ModifyVar(tail[pos + 1], tail[pos + 2]),
            0xF9 => MonsterAiOp::ModifyBits(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xFA => MonsterAiOp::Animation(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xFB => MonsterAiOp::Misc(tail[pos + 1], tail[pos + 2]),
            0xFC => MonsterAiOp::Condition(tail[pos + 1], tail[pos + 2], tail[pos + 3]),
            0xFD => MonsterAiOp::WaitTurn,
            0xFE => MonsterAiOp::EndIfOrSection,
            0xFF => {
                pos += 1;
                if !in_counter {
                    main.push(MonsterAiOp::EndScript);
                    in_counter = true;
                    continue;
                } else {
                    counter.push(MonsterAiOp::EndScript);
                    break;
                }
            }
            _ => unreachable!(),
        };
        if in_counter { counter.push(inst); } else { main.push(inst); }
        pos += size;
    }

    Ok(MonsterAiScript {
        monster_id: monster_id as u16,
        main,
        counter,
    })
}

/// Decoded Battle Animation script instruction (`$D0/0000`, 660 scripts via `$D1/EAD8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnimInstruction {
    pub offset: u16,
    pub opcode: u8,
    pub args: Vec<u8>,
}

/// Exact byte length (excluding opcode byte) for `$80 xx` extended animation opcodes (`src/btlgfx/anim_cmd.asm`).
fn anim_cmd_80_arg_len(sub: u8) -> usize {
    match sub {
        0x1A | 0x26..=0x29 | 0x2B | 0x2C | 0x31 | 0x33 | 0x39 | 0x3A | 0x40 | 0x43 | 0x46 | 0x47
        | 0x4B | 0x50 | 0x51 | 0x55 | 0x58 | 0x59 | 0x5F | 0x63 | 0x72 | 0x73 | 0x76 | 0x7D
        | 0x82 | 0x85 | 0x89 => 2, // sub + 1 byte
        0x2D => 3, // sub + 2 bytes (jump_battle_type)
        0x2E => 4, // sub + 3 bytes (move_xy)
        0x32 => 3, // sub + 2 bytes (jump_dir)
        0x3E => 2, // mainscreen_layers
        0x41 => 4, // mode7_move / zoom
        0x45 | 0x57 => 2, // window
        0x5E => 2, // mode7_rotate
        0x8C..=0xFF => 2, // sfx pan + sfx id (SFX_PAN::pan >= $80 or similar)
        _ => 1,    // just sub byte
    }
}

/// Decode one of the 660 `AttackAnimScripts` from `$D0/0000` using pointer table `$D1/EAD8`.
pub fn decode_attack_anim_script(rom: &Rom, script_id: usize) -> Result<Vec<AnimInstruction>> {
    if script_id >= ATTACK_ANIM_SCRIPT_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "AttackAnimScripts",
            index: script_id,
            count: ATTACK_ANIM_SCRIPT_COUNT,
        });
    }
    let rel_ptr = rom.hirom_u16(ATTACK_ANIM_SCRIPT_PTRS_ADDR + (script_id * 2) as u32)? as usize;
    let buf = rom.hirom_slice(ATTACK_ANIM_SCRIPTS_ADDR, ATTACK_ANIM_SCRIPTS_LEN)?;
    if rel_ptr >= buf.len() {
        return Ok(Vec::new());
    }

    let mut pos = rel_ptr;
    let mut out = Vec::new();
    let max_ops = 512;

    while pos < buf.len() && out.len() < max_ops {
        let start = pos;
        let op = buf[pos];
        pos += 1;

        if op < 0x80 {
            // Frame index
            out.push(AnimInstruction {
                offset: start as u16,
                opcode: op,
                args: Vec::new(),
            });
            continue;
        }

        if op == 0xFF {
            out.push(AnimInstruction {
                offset: start as u16,
                opcode: op,
                args: Vec::new(),
            });
            break;
        }

        let arg_len = match op {
            0x80 => {
                if pos < buf.len() {
                    anim_cmd_80_arg_len(buf[pos])
                } else {
                    0
                }
            }
            0x81 | 0x82 | 0x9E | 0xBF | 0xD2 | 0xD8 | 0xDA | 0xDD | 0xE0 | 0xFA => 2,
            0x83..=0x84 | 0x86..=0x89 | 0x8B | 0x8E | 0x90 | 0x92 | 0x93 | 0x96..=0x99 | 0x9B
            | 0x9F..=0xA2 | 0xBD | 0xC1 | 0xC4 | 0xC6 | 0xC8..=0xCB | 0xD0 | 0xD1 | 0xD5 | 0xD7
            | 0xD9 | 0xE1..=0xE3 | 0xE5 | 0xE6 | 0xEC..=0xEE | 0xF1 | 0xF4 | 0xF9 => 1,
            0xC7 => {
                // Event anim subcommand
                if pos < buf.len() {
                    match buf[pos] {
                        0x0A..=0x0E => 2, // sound/show_char/sparkle
                        _ => 1,
                    }
                } else {
                    0
                }
            }
            0xA5 | 0xA6 | 0xA9 | 0xAC | 0xAD | 0xAF..=0xBC | 0xBE | 0xD4 | 0xD6 | 0xEA => 2,
            _ => 0,
        };

        let end = (pos + arg_len).min(buf.len());
        let args = buf[pos..end].to_vec();
        pos = end;
        out.push(AnimInstruction {
            offset: start as u16,
            opcode: op,
            args,
        });
    }

    Ok(out)
}

pub const MONSTER_NAME_ADDR: u32 = 0xCF_C050;
pub const MONSTER_NAME_LEN: usize = 10;
pub const MAGIC_NAME_ADDR: u32 = 0xE6_F567;
pub const MAGIC_NAME_LEN: usize = 7;
pub const ITEM_NAME_ADDR: u32 = 0xD2_B300;
pub const ITEM_NAME_LEN: usize = 13;
pub const ESPER_NAME_ADDR: u32 = 0xE6_F6E1;
pub const ESPER_NAME_LEN: usize = 8;
pub const BATTLE_CMD_NAME_ADDR: u32 = 0xD8_CEA0;
pub const BATTLE_CMD_NAME_LEN: usize = 7;
pub const BATTLE_MAGIC_POINTS_ADDR: u32 = 0xDF_B400;
pub const BATTLE_GROUPS_ADDR: u32 = 0xCF_4800;
pub const BLITZ_CODE_ADDR: u32 = 0xC4_7A40;
pub const BUSHIDO_LEVEL_TBL_ADDR: u32 = 0xE6_F490;
pub const BLITZ_LEVEL_TBL_ADDR: u32 = 0xE6_F498;
pub const ATTACK_PAL_ADDR: u32 = 0xD2_6000;
pub const ATTACK_GFX_3BPP_ADDR: u32 = 0xD3_0000;
pub const ATTACK_GFX_PROP_ADDR: u32 = 0xD4_D000;
pub const ATTACK_GFX_2BPP_ADDR: u32 = 0xD8_7000;
pub const CHAR_POSE_TILE_TBL_ADDR: u32 = 0xC2_C745;
pub const CHAR_PAL_TBL_ADDR: u32 = 0xC2_CE2B;
pub const CHAR_GFX_PTRS_ADDR: u32 = 0xC2_CE43;
pub const BATTLE_CHAR_PAL_ADDR: u32 = 0xED_6300;
pub const PORTRAIT_GFX_ADDR: u32 = 0xED_1D00;
pub const PORTRAIT_PAL_ADDR: u32 = 0xED_5860;
pub const WEAPON_ANIM_PROP_ADDR: u32 = 0xEC_E400;
pub const MONSTER_GFX_PROP_ADDR: u32 = 0xD2_7000;
pub const MONSTER_PAL_ADDR: u32 = 0xD2_7820;
pub const MONSTER_STENCIL_SMALL_ADDR: u32 = 0xD2_A824;
pub const MONSTER_STENCIL_LARGE_ADDR: u32 = 0xD2_AC24;
pub const MONSTER_GFX_BASE_ADDR: u32 = 0xE9_7000;

/// Decode a monster's real English name from `MonsterName` (`$CF/C050`, 10 bytes per entry).
pub fn decode_monster_name(rom: &Rom, monster_id: usize) -> Result<String> {
    let raw = rom.hirom_slice(
        MONSTER_NAME_ADDR + (monster_id * MONSTER_NAME_LEN) as u32,
        MONSTER_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Decode a Magic spell's real English name from `MagicName` (`$E6/F567`, 7 bytes per entry, byte 0 = icon).
pub fn decode_magic_name(rom: &Rom, spell_id: usize) -> Result<String> {
    if spell_id >= 54 {
        return Err(RomError::IndexOutOfRange {
            table: "MagicName",
            index: spell_id,
            count: 54,
        });
    }
    let raw = rom.hirom_slice(
        MAGIC_NAME_ADDR + (spell_id * MAGIC_NAME_LEN) as u32,
        MAGIC_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(&raw[1..]))
}

/// Decode an item's real English name from `ItemName` (`$D2/B300`, 13 bytes per entry, byte 0 = icon).
pub fn decode_item_name(rom: &Rom, item_id: usize) -> Result<String> {
    if item_id >= ITEM_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "ItemName",
            index: item_id,
            count: ITEM_COUNT,
        });
    }
    let raw = rom.hirom_slice(
        ITEM_NAME_ADDR + (item_id * ITEM_NAME_LEN) as u32,
        ITEM_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(&raw[1..]))
}

/// Decode the 4 random-encounter formation IDs for a field map via `MapBattleGroup` (`$CF/5600`)
/// and `BattleGroups` (`$CF/4800`, 4 u16 LE entries with weights 5/16, 5/16, 5/16, 1/16).
pub fn decode_map_encounter_formations(rom: &Rom, map_id: u16) -> Result<[u16; 4]> {
    let grp = rom.hirom_u8(MAP_BATTLE_GROUP_ADDR + (map_id as u32))? as u32;
    let b = rom.hirom_slice(BATTLE_GROUPS_ADDR + grp * 8, 8)?;
    Ok([
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
    ])
}

/// Decode the 4 random-encounter formation IDs for a World Map tile `(tx, ty)` (`0..256`)
/// via `WorldBattleGroup` (`$CF/5400`, 8×8 sectors × 4 terrain slots for WoB `0..64` and WoR `64..128`)
/// and `BattleGroups` (`$CF/4800`).
pub fn decode_world_encounter_formations(
    rom: &Rom,
    world_of_ruin: bool,
    tx: u8,
    ty: u8,
    terrain: u8,
) -> Result<[u16; 4]> {
    let sector = ((ty as usize >> 5) * 8 + (tx as usize >> 5)) + if world_of_ruin { 64 } else { 0 };
    let grp = rom.hirom_u8(WORLD_BATTLE_GROUP_ADDR + (sector * 4 + (terrain as usize & 3)) as u32)? as u32;
    let b = rom.hirom_slice(BATTLE_GROUPS_ADDR + grp * 8, 8)?;
    Ok([
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
    ])
}

/// Decoded real ROM 40x40 (5x5 tile) character portrait (`PortraitGfx` `$ED/1D00` + `PortraitPal` `$ED/5860`).
/// Tiles are already de-interleaved into row-major 5x5 order using `PORTRAIT_OAM_LAYOUT`.
#[derive(Debug, Clone)]
pub struct PortraitAsset {
    pub char_id: u8,
    pub portrait_id: u8,
    pub palette: [u16; 16],
    pub tiles_4bpp: [[u8; 32]; 25],
}

/// Decode a character's real ROM 40x40 portrait (25 4bpp tiles in row-major 5x5 order + 16-color BGR555 palette).
pub fn decode_character_portrait(rom: &Rom, char_id: u8) -> Result<PortraitAsset> {
    let pid = crate::codec::gfx::character_portrait_index(char_id).min(18);
    let gfx_raw = rom.hirom_slice(PORTRAIT_GFX_ADDR + (pid as u32) * 800, 800)?;
    let pal_raw = rom.hirom_slice(PORTRAIT_PAL_ADDR + (pid as u32) * 32, 32)?;
    let mut palette = [0u16; 16];
    for c in 0..16 {
        palette[c] = u16::from_le_bytes([pal_raw[c * 2], pal_raw[c * 2 + 1]]);
    }
    palette[0] = 0; // Transparent OBJ color 0

    let mut tiles_4bpp = [[0u8; 32]; 25];
    for ty in 0..5 {
        for tx in 0..5 {
            let src_idx = crate::codec::gfx::PORTRAIT_OAM_LAYOUT[ty][tx];
            tiles_4bpp[ty * 5 + tx].copy_from_slice(&gfx_raw[src_idx * 32..(src_idx + 1) * 32]);
        }
    }
    Ok(PortraitAsset {
        char_id,
        portrait_id: pid as u8,
        palette,
        tiles_4bpp,
    })
}

/// Decoded real ROM weapon swing animation asset from `WeaponAnimProp` (`$EC/E400`) -> `AttackGfxProp` (`$D4/D000`) & `AttackPal` (`$D2/6000`).
#[derive(Debug, Clone)]
pub struct WeaponVfxAsset {
    pub weapon_id: u8,
    pub r_script: u8,
    pub weapon_pal: u8,
    pub hit_script: u8,
    pub hit_pal: u8,
    pub sfx: u8,
    pub palette: [u16; 8],
    pub tiles_4bpp: Vec<[u8; 32]>,
}

/// Decode real ROM weapon swing tiles (converted losslessly to 4bpp OBJ format) and `AttackPal` palette for `weapon_id` (`0..=92`).
pub fn decode_weapon_vfx_asset(rom: &Rom, weapon_id: u8) -> Result<WeaponVfxAsset> {
    let wid = weapon_id.min(92);
    let w = rom.hirom_slice(WEAPON_ANIM_PROP_ADDR + (wid as u32) * 8, 8)?;
    let r_script = w[0];
    let weapon_pal = w[2];
    let hit_script = w[3];
    let hit_pal = w[4];
    let sfx = w[6];

    let gp = rom.hirom_slice(ATTACK_GFX_PROP_ADDR + (r_script as u32) * 6, 6)?;
    let is_2bpp = (gp[0] & 0x80) != 0;
    let tile_off = (((gp[0] & 0x40) as u32) << 2) | (gp[1] as u32);

    let pal_raw = rom.hirom_slice(ATTACK_PAL_ADDR + (weapon_pal as u32) * 16, 16)?;
    let mut palette = [0u16; 8];
    for c in 0..8 {
        palette[c] = u16::from_le_bytes([pal_raw[c * 2], pal_raw[c * 2 + 1]]);
    }
    palette[0] = 0;

    let mut tiles_4bpp = Vec::with_capacity(8);
    if is_2bpp {
        let base = ATTACK_GFX_2BPP_ADDR + tile_off * 256;
        let raw = rom.hirom_slice(base, 8 * 16)?;
        for t in 0..8 {
            let mut tile = [0u8; 32];
            tile[..16].copy_from_slice(&raw[t * 16..(t + 1) * 16]);
            tiles_4bpp.push(tile);
        }
    } else {
        let base = ATTACK_GFX_3BPP_ADDR + tile_off * 384;
        let raw = rom.hirom_slice(base, 8 * 24)?;
        for t in 0..8 {
            let src = &raw[t * 24..(t + 1) * 24];
            let mut tile = [0u8; 32];
            tile[..16].copy_from_slice(&src[..16]);
            for row in 0..8 {
                tile[16 + row * 2] = src[16 + row];
                tile[16 + row * 2 + 1] = 0;
            }
            tiles_4bpp.push(tile);
        }
    }

    Ok(WeaponVfxAsset {
        weapon_id: wid,
        r_script,
        weapon_pal,
        hit_script,
        hit_pal,
        sfx,
        palette,
        tiles_4bpp,
    })
}

/// Decode a character's 16-color BGR555 battle palette from `CharPalTbl` (`$C2/CE2B`) -> `BattleCharPal` (`$ED/6300`).
pub fn decode_battle_char_palette(rom: &Rom, char_id: u8) -> Result<[u16; 16]> {
    let cid = (char_id as u32).min(23);
    let pal_idx = rom.hirom_slice(CHAR_PAL_TBL_ADDR + cid, 1)?[0] as u32;
    let raw = rom.hirom_slice(BATTLE_CHAR_PAL_ADDR + pal_idx * 32, 32)?;
    let mut out = [0u16; 16];
    for c in 0..16 {
        out[c] = u16::from_le_bytes([raw[c * 2], raw[c * 2 + 1]]);
    }
    out[0] = 0; // Transparent OBJ color 0
    Ok(out)
}

/// Decode the 8 4bpp tiles (32 bytes each) for a character's battle pose (`0..32`) directly from
/// `CharGfxPtrs` (`$C2/CE43`) and the `_c2c745` pose tile-offset table (`$C2/C745`).
/// Poses include: 0=DEAD_HORZ, 4=IDLE, 8/9=CASTING, 17..19=FIGHTING, 20=NEAR_FATAL, 21=READY, 22=HIT, 26/27=VICTORY.
pub fn decode_battle_char_pose(rom: &Rom, char_id: u8, pose_id: u8) -> Result<[[u8; 32]; 8]> {
    let cid = (char_id as u32).min(23);
    let pid = (pose_id as u32) & 31;
    let ptr_bytes = rom.hirom_slice(CHAR_GFX_PTRS_ADDR + cid * 3, 3)?;
    let base_addr =
        (ptr_bytes[0] as u32) | ((ptr_bytes[1] as u32) << 8) | ((ptr_bytes[2] as u32) << 16);
    let tbl = rom.hirom_slice(CHAR_POSE_TILE_TBL_ADDR + pid * 16, 16)?;
    let mut tiles = [[0u8; 32]; 8];
    for i in 0..8 {
        let off = u16::from_le_bytes([tbl[i * 2], tbl[i * 2 + 1]]);
        if off != 0xFFFF {
            let src = rom.hirom_slice(base_addr + (off as u32), 32)?;
            tiles[i].copy_from_slice(src);
        }
    }
    Ok(tiles)
}

/// Decoded real ROM spell/attack animation graphics (`AttackGfx2bpp` `$D8/7000` or `AttackGfx3bpp` `$D3/0000`)
/// and 8-color BGR555 palette (`AttackPal` `$D2/6000`) referenced via `AttackAnimProp` & `AttackGfxProp` (`$D4/D000`).
#[derive(Debug, Clone)]
pub struct AttackGfxAsset {
    pub attack_id: u8,
    pub gfx_id: u8,
    pub pal_id: u8,
    pub is_2bpp: bool,
    pub num_frames: u8,
    pub frame_w: u8,
    pub frame_h: u8,
    pub palette: [u16; 8],
    pub tiles_4bpp: Vec<[u8; 32]>,
}

/// Decode real ROM spell/attack animation tiles (converted losslessly to 4bpp OBJ format) and `AttackPal` BGR555 palette.
pub fn decode_attack_vfx_asset(rom: &Rom, attack_id: usize) -> Result<AttackGfxAsset> {
    let anim = AttackAnimProp::decode(rom, attack_id)?;
    let gfx_id = if anim.gfx2 != 0 && anim.gfx2 != 0xFF {
        anim.gfx2
    } else {
        anim.gfx1
    };
    let pal_id = if anim.pal2 != 0 && anim.pal2 != 0xFF {
        anim.pal2
    } else {
        anim.pal1
    };
    let gp = rom.hirom_slice(ATTACK_GFX_PROP_ADDR + (gfx_id as u32) * 6, 6)?;
    let is_2bpp = (gp[0] & 0x80) != 0;
    let num_frames = (gp[0] & 0x3F).max(1);
    let tile_off = (((gp[0] & 0x40) as u32) << 2) | (gp[1] as u32);
    let frame_w = gp[4].max(1);
    let frame_h = gp[5].max(1);

    let pal_raw = rom.hirom_slice(ATTACK_PAL_ADDR + (pal_id as u32) * 16, 16)?;
    let mut palette = [0u16; 8];
    for c in 0..8 {
        palette[c] = u16::from_le_bytes([pal_raw[c * 2], pal_raw[c * 2 + 1]]);
    }
    palette[0] = 0; // Color 0 is transparent on SNES OBJ

    let mut tiles_4bpp = Vec::with_capacity(16);
    if is_2bpp {
        let base = ATTACK_GFX_2BPP_ADDR + tile_off * 256;
        let raw = rom.hirom_slice(base, 16 * 16)?;
        for t in 0..16 {
            let mut tile = [0u8; 32];
            tile[..16].copy_from_slice(&raw[t * 16..(t + 1) * 16]);
            tiles_4bpp.push(tile);
        }
    } else {
        let base = ATTACK_GFX_3BPP_ADDR + tile_off * 384;
        let raw = rom.hirom_slice(base, 16 * 24)?;
        for t in 0..16 {
            let src = &raw[t * 24..(t + 1) * 24];
            let mut tile = [0u8; 32];
            tile[..16].copy_from_slice(&src[..16]); // bitplanes 0 & 1
            for row in 0..8 {
                tile[16 + row * 2] = src[16 + row]; // bitplane 2
                tile[16 + row * 2 + 1] = 0;         // bitplane 3 = 0
            }
            tiles_4bpp.push(tile);
        }
    }

    Ok(AttackGfxAsset {
        attack_id: attack_id as u8,
        gfx_id,
        pal_id,
        is_2bpp,
        num_frames,
        frame_w,
        frame_h,
        palette,
        tiles_4bpp,
    })
}

/// Decode all 8 authentic FF6 Blitz input sequences from `BlitzCode` (`$C4/7A40`, 12 bytes per entry).
/// Returns the button codes (`BLITZ_CODE::*`) excluding the trailing `A_BUTTON` (`1`) terminator.
pub fn decode_blitz_codes(rom: &Rom) -> Result<[Vec<u8>; 8]> {
    let raw = rom.hirom_slice(BLITZ_CODE_ADDR, 8 * 12)?;
    let mut out: [Vec<u8>; 8] = Default::default();
    for i in 0..8 {
        let row = &raw[i * 12..(i + 1) * 12];
        let total = (row[11] / 2) as usize;
        let seq_len = total.saturating_sub(1).min(10);
        out[i] = row[..seq_len].to_vec();
    }
    Ok(out)
}

/// Decode the 8 SwdTech / Bushido unlock levels from `BushidoLevelTbl` (`$E6/F490`).
pub fn decode_bushido_levels(rom: &Rom) -> Result<[u8; 8]> {
    let raw = rom.hirom_slice(BUSHIDO_LEVEL_TBL_ADDR, 8)?;
    let mut out = [1u8; 8];
    out.copy_from_slice(raw);
    Ok(out)
}

/// Decode the 8 Blitz unlock levels from `BlitzLevelTbl` (`$E6/F498`).
pub fn decode_blitz_levels(rom: &Rom) -> Result<[u8; 8]> {
    let raw = rom.hirom_slice(BLITZ_LEVEL_TBL_ADDR, 8)?;
    let mut out = [1u8; 8];
    out.copy_from_slice(raw);
    Ok(out)
}

/// Read the cumulative EXP required to reach `next_level` (`2..=99`) from `LevelUpExp` (`$ED/8220`, u16 * 8).
pub fn read_level_up_exp(rom: &Rom, current_level: u8) -> Result<u32> {
    let idx = (current_level.clamp(1, 98) - 1) as u32;
    let raw = rom.hirom_u16(LEVEL_UP_EXP_ADDR + idx * 2)? as u32;
    Ok(raw * 8)
}

/// Read HP growth delta on leveling up from `HpGrowth` (`$E6/F4A0`).
pub fn read_hp_growth(rom: &Rom, new_level: u8) -> Result<u8> {
    let idx = (new_level.clamp(2, 99) - 2) as u32;
    rom.hirom_u8(HP_GROWTH_ADDR + idx)
}

/// Read MP growth delta on leveling up from `MpGrowth` (`$E6/F502`).
pub fn read_mp_growth(rom: &Rom, new_level: u8) -> Result<u8> {
    let idx = (new_level.clamp(2, 99) - 2) as u32;
    rom.hirom_u8(MP_GROWTH_ADDR + idx)
}

/// Decode an Esper's real English name from `EsperName` (`$E6/F6E1`, 8 bytes per entry).
pub fn decode_esper_name(rom: &Rom, esper_id: usize) -> Result<String> {
    if esper_id >= ESPER_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "EsperName",
            index: esper_id,
            count: ESPER_COUNT,
        });
    }
    let raw = rom.hirom_slice(
        ESPER_NAME_ADDR + (esper_id * ESPER_NAME_LEN) as u32,
        ESPER_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Decode a battle command's real English name from `BattleCmdName` (`$D8/CEA0`, 7 bytes/entry).
pub fn decode_battle_cmd_name(rom: &Rom, cmd_id: usize) -> Result<String> {
    if cmd_id >= 32 {
        return Err(RomError::IndexOutOfRange {
            table: "BattleCmdName",
            index: cmd_id,
            count: 32,
        });
    }
    let raw = rom.hirom_slice(
        BATTLE_CMD_NAME_ADDR + (cmd_id * BATTLE_CMD_NAME_LEN) as u32,
        BATTLE_CMD_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Read the Magic Points (AP) rewarded by winning `formation_id` (`BattleMagicPoints`, `$DF/B400`).
pub fn read_battle_magic_points(rom: &Rom, formation_id: u16) -> Result<u8> {
    rom.hirom_u8(BATTLE_MAGIC_POINTS_ADDR + (formation_id as u32))
}

/// Read a 6-byte character name from ROM `CharName` (`$C4/78C0`).
pub fn read_char_name(rom: &Rom, name_id: usize) -> Result<String> {
    let raw = rom.hirom_slice(0xC4_78C0 + (name_id * 6) as u32, 6)?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Compute exact SNES `EventCmd_40` (`InitMaxHP` / `InitMaxMP`) starting `(level, max_hp, max_mp)`
/// from ROM `CharProp`, `CharLevelModTbl` (`[0, +2, +5, -3]`), `LevelUpHP` (`$E6/F4A0`), and `LevelUpMP` (`$E6/F502`).
pub fn compute_init_hp_mp(rom: &Rom, prop: &CharProp, avg_level: u8) -> (u8, i32, i32) {
    const LEVEL_MODS: [i16; 4] = [0, 2, 5, -3];
    let mod_idx = ((prop.flags >> 2) & 3) as usize;
    let level = ((avg_level as i16) + LEVEL_MODS[mod_idx]).clamp(1, 99) as u8;
    let mut max_hp = prop.hp as i32;
    let mut max_mp = prop.mp as i32;
    for lvl in 2..=level {
        if let Ok(dhp) = read_hp_growth(rom, lvl) {
            max_hp += dhp as i32;
        }
        if let Ok(dmp) = read_mp_growth(rom, lvl) {
            max_mp += dmp as i32;
        }
    }
    (level, max_hp.max(1), max_mp.max(0))
}

/// Read exact SNES battle party slot `(x, y)` from ROM `CharYOffsetTbl` (`$C2/CF03`) and
/// `CharXAngleTbl` (`$C2/CF17`) using the exact `CalcCharXPos` perspective-triangle formula (`btlgfx/sprite.asm:2822`).
pub fn read_char_battle_pos(rom: &Rom, battle_type: usize, slot: usize, back_row: bool) -> (i16, i16) {
    let bt = battle_type.min(3);
    let s = slot.min(3);
    let y = rom.hirom_u8(0xC2_CF03 + (bt * 4 + s) as u32).unwrap_or(68 + (s as u8) * 18) as i32;
    let mut angle = rom
        .hirom_u16(0xC2_CF17 + (bt * 8 + s * 2) as u32)
        .unwrap_or(0x0170) as i32;
    if back_row {
        angle += if angle >= 0x0100 { 0x0018 } else { -0x0018 };
    }
    let delta = (angle & 0x01FF) - 0x0100;
    let x = (((y + 0x68) * delta) >> 8) + 0x78;
    (x as i16, y as i16)
}

/// Decoded ROM monster battle graphics (`MonsterGfxProp` + `MonsterGfx` + `MonsterPal` + `MonsterStencil`).
#[derive(Debug, Clone)]
pub struct MonsterGfxData {
    pub is_large: bool,
    pub is_3bpp: bool,
    pub grid_dim: usize, // 8 (64x64) or 16 (128x128)
    pub palette: [u16; 16],
    /// Stencil-active tiles in `(grid_x, grid_y, snes_4bpp_32_bytes)` order.
    pub tiles: Vec<(u8, u8, [u8; 32])>,
}

/// Decode a monster's real ROM battle sprite tiles and 16-color BGR555 palette.
pub fn decode_monster_gfx(rom: &Rom, monster_id: usize) -> Result<MonsterGfxData> {
    let p = rom.hirom_slice(MONSTER_GFX_PROP_ADDR + (monster_id * 5) as u32, 5)?;
    let gfx_word = u16::from_le_bytes([p[0], p[1]]);
    let pal_word = u16::from_be_bytes([p[2], p[3]]); // `.dbyt` big-endian in ff6disasm
    let stencil_id = p[4] as usize;

    let is_3bpp = (gfx_word & 0x8000) != 0;
    let gfx_offset = ((gfx_word & 0x7FFF) as u32) << 3;
    let is_large = (pal_word & 0x8000) != 0;
    let pal_offset = ((pal_word & 0x03FF) as u32) << 4;

    let mut palette = [0u16; 16];
    let pal_bytes = rom.hirom_slice(MONSTER_PAL_ADDR + pal_offset, 32)?;
    for i in 0..16 {
        palette[i] = u16::from_le_bytes([pal_bytes[i * 2], pal_bytes[i * 2 + 1]]) & 0x7FFF;
    }
    palette[0] = 0; // Color 0 is transparent

    let (grid_dim, stencil_bytes) = if is_large {
        (16usize, rom.hirom_slice(MONSTER_STENCIL_LARGE_ADDR + (stencil_id * 32) as u32, 32)?)
    } else {
        (8usize, rom.hirom_slice(MONSTER_STENCIL_SMALL_ADDR + (stencil_id * 8) as u32, 8)?)
    };

    let bytes_per_tile = if is_3bpp { 24usize } else { 32usize };
    let mut cursor = MONSTER_GFX_BASE_ADDR + gfx_offset;
    let mut tiles = Vec::new();

    for ty in 0..grid_dim {
        for tx in 0..grid_dim {
            let bit_index = ty * grid_dim + tx;
            let byte = stencil_bytes[bit_index / 8];
            let bit = 7 - (bit_index & 7);
            if ((byte >> bit) & 1) == 0 {
                continue;
            }
            let raw = rom.hirom_slice(cursor, bytes_per_tile)?;
            cursor += bytes_per_tile as u32;
            let mut tile_4bpp = [0u8; 32];
            if is_3bpp {
                // Convert SNES 3bpp (16 bytes planes 0/1 + 8 bytes plane 2) to SNES 4bpp (plane 3 = 0)
                tile_4bpp[0..16].copy_from_slice(&raw[0..16]);
                for row in 0..8 {
                    tile_4bpp[16 + row * 2] = raw[16 + row];
                    tile_4bpp[16 + row * 2 + 1] = 0;
                }
            } else {
                tile_4bpp.copy_from_slice(raw);
            }
            tiles.push((tx as u8, ty as u8, tile_4bpp));
        }
    }

    Ok(MonsterGfxData {
        is_large,
        is_3bpp,
        grid_dim,
        palette,
        tiles,
    })
}

/// Real ROM `MonsterGfxProp` base index for the 27 summoned Espers (`384 = Ramuh .. 410 = Phoenix`).
pub const ESPER_MONSTER_GFX_BASE: usize = 384;
/// Real ROM `PetrifyPal` (`$C2/CFEC`): 12 BGR555 colors for petrified party sprites.
pub const PETRIFY_PAL_ADDR: u32 = 0xC2_CFEC;
/// Real ROM `FrozenPal` (`$C2/D004`): 11 BGR555 colors for frozen party sprites.
pub const FROZEN_PAL_ADDR: u32 = 0xC2_D004;
/// Real ROM `StatusGfx` (`$D2/E000`): LZSS-compressed 4bpp battle status & damage digit sheet (`$7F/A400`).
pub const STATUS_GFX_LZ_ADDR: u32 = 0xD2_E000;
/// Real ROM `DmgNumBounceTbl` (`$C2/CF93`): 65-byte Y-offset bounce curve for battle damage numerals.
pub const DMG_NUM_BOUNCE_TBL_ADDR: u32 = 0xC2_CF93;
/// Real ROM `battle_font_pal` (`$ED/62C0`): 4-color battle font & numeral palettes (damage white / heal green).
pub const BATTLE_FONT_PAL_ADDR: u32 = 0xED_62C0;

/// Decode a summoned Esper's real ROM battle sprite tiles and 16-color BGR555 palette (`MonsterGfxProp[384 + esper_id]`).
pub fn decode_esper_gfx(rom: &Rom, esper_id: u8) -> Result<MonsterGfxData> {
    decode_monster_gfx(rom, ESPER_MONSTER_GFX_BASE + (esper_id as usize).min(26))
}

/// Decode a real ROM 11/12-color status override palette (`PetrifyPal` `$C2/CFEC` or `FrozenPal` `$C2/D004`).
pub fn decode_status_palette(rom: &Rom, addr: u32, color_count: usize) -> Result<[u16; 16]> {
    let mut pal = [0u16; 16];
    let n = color_count.min(15);
    for i in 0..n {
        pal[i + 1] = rom.hirom_u16(addr + (i as u32) * 2)?;
    }
    Ok(pal)
}

/// Real ROM battle damage numeral 4bpp sprite tiles (`0..=9` + `MISS`) and `DmgNumBounceTbl` physics curve.
#[derive(Debug, Clone)]
pub struct BattleDamageDigitsGfx {
    pub digits: [[u8; 32]; 10],
    pub miss: [[u8; 32]; 2],
    pub bounce_tbl: [u8; 65],
    pub damage_pal: [u16; 16],
    pub heal_pal: [u16; 16],
}

/// Decode the real ROM battle damage digits (`StatusGfx` `$D2/E000`, offsets `+0x1800` MISS and `+0x1840..+0x1980` `0..9`),
/// the 65-frame bounce table (`DmgNumBounceTbl` `$C2/CF93`), and damage/heal palettes (`$ED/62C0`).
pub fn decode_battle_damage_digits(rom: &Rom) -> Result<BattleDamageDigitsGfx> {
    let tail = rom.hirom_tail(STATUS_GFX_LZ_ADDR)?;
    let decomp = crate::codec::lzss::decompress(tail)?;
    let mut miss = [[0u8; 32]; 2];
    if decomp.len() >= 0x1840 {
        miss[0].copy_from_slice(&decomp[0x1800..0x1820]);
        miss[1].copy_from_slice(&decomp[0x1820..0x1840]);
    }
    let mut digits = [[0u8; 32]; 10];
    for d in 0..10 {
        let off = 0x1840 + d * 32;
        if off + 32 <= decomp.len() {
            digits[d].copy_from_slice(&decomp[off..off + 32]);
        }
    }
    let mut bounce_tbl = [0u8; 65];
    let bslice = rom.hirom_slice(DMG_NUM_BOUNCE_TBL_ADDR, 65)?;
    bounce_tbl.copy_from_slice(bslice);

    // Build 16-color OBJ palettes from battle_font_pal ($ED/62C0):
    // Words 20..23 = white damage (transparent, dark shadow, mid gray, pure white)
    // Words 24..27 = green heal (transparent, dark shadow, mid gray, bright green)
    let mut damage_pal = [0u16; 16];
    let mut heal_pal = [0u16; 16];
    let white_c = rom.hirom_u16(BATTLE_FONT_PAL_ADDR + 23 * 2).unwrap_or(0x7FFF);
    let green_c = rom.hirom_u16(BATTLE_FONT_PAL_ADDR + 27 * 2).unwrap_or(0x03E0);
    let shadow_c = rom.hirom_u16(BATTLE_FONT_PAL_ADDR + 21 * 2).unwrap_or(0x4210);
    let mid_c = rom.hirom_u16(BATTLE_FONT_PAL_ADDR + 22 * 2).unwrap_or(0x5294);
    // StatusGfx 4bpp digits use color indices 1 (outline/black), 2 (shadow), 3 (foreground), and 15 (white/highlight)
    damage_pal[1] = 0x0421; // crisp near-black outline
    damage_pal[2] = shadow_c;
    damage_pal[3] = white_c;
    damage_pal[4] = mid_c;
    for i in 5..16 {
        damage_pal[i] = white_c;
    }
    heal_pal[1] = 0x0421;
    heal_pal[2] = shadow_c;
    heal_pal[3] = green_c;
    heal_pal[4] = mid_c;
    for i in 5..16 {
        heal_pal[i] = green_c;
    }

    Ok(BattleDamageDigitsGfx {
        digits,
        miss,
        bounce_tbl,
        damage_pal,
        heal_pal,
    })
}

pub const MONSTER_CONTROL_ADDR: u32 = 0xCF_3D00;
pub const MONSTER_SKETCH_ADDR: u32 = 0xCF_4300;
pub const MONSTER_RAGE_ADDR: u32 = 0xCF_4600;
pub const DANCE_PROP_ADDR: u32 = 0xCF_FE80;
pub const DANCE_BG_ADDR: u32 = 0xD1_F9AB;
pub const BATTLE_BG_DANCE_ADDR: u32 = 0xED_8E5B;

/// Decode a monster's 4 Control command attacks from `MonsterControl` (`$CF/3D00`, 4 bytes per monster).
pub fn decode_monster_control(rom: &Rom, monster_id: usize) -> Result<[u8; 4]> {
    let idx = monster_id.min(MONSTER_COUNT - 1);
    let b = rom.hirom_slice(MONSTER_CONTROL_ADDR + (idx as u32) * 4, 4)?;
    Ok([b[0], b[1], b[2], b[3]])
}

/// Decode a monster's 2 Sketch attacks from `MonsterSketch` (`$CF/4300`, 2 bytes per monster: [rare 25%, common 75%]).
pub fn decode_monster_sketch(rom: &Rom, monster_id: usize) -> Result<[u8; 2]> {
    let idx = monster_id.min(MONSTER_COUNT - 1);
    let b = rom.hirom_slice(MONSTER_SKETCH_ADDR + (idx as u32) * 2, 2)?;
    Ok([b[0], b[1]])
}

/// Decode a monster's 2 Rage attacks from `MonsterRage` (`$CF/4600`, 2 bytes per monster: [Battle, Special]).
pub fn decode_monster_rage(rom: &Rom, monster_id: usize) -> Result<[u8; 2]> {
    let idx = monster_id.min(255);
    let b = rom.hirom_slice(MONSTER_RAGE_ADDR + (idx as u32) * 2, 2)?;
    Ok([b[0], b[1]])
}

/// Decode the 4 attacks for Mog's Dance `0..=7` from `DanceProp` (`$CF/FE80`, weights 7/16, 5/16, 3/16, 1/16).
pub fn decode_dance_prop(rom: &Rom, dance_id: usize) -> Result<[u8; 4]> {
    let idx = dance_id.min(7);
    let b = rom.hirom_slice(DANCE_PROP_ADDR + (idx as u32) * 4, 4)?;
    Ok([b[0], b[1], b[2], b[3]])
}

/// Decode the terrain Battle BG ID associated with Mog's Dance `0..=7` from `DanceBG` (`$D1/F9AB`).
pub fn decode_dance_bg(rom: &Rom, dance_id: usize) -> Result<u8> {
    rom.hirom_u8(DANCE_BG_ADDR + (dance_id.min(7) as u32))
}

/// Map a Battle BG ID (`0..=55`) to Mog's default terrain Dance (`0..=7`) via `BattleBGDance` (`$ED/8E5B`).
pub fn decode_battle_bg_dance(rom: &Rom, bg_id: usize) -> Result<u8> {
    rom.hirom_u8(BATTLE_BG_DANCE_ADDR + (bg_id.min(55) as u32))
}

pub const BUSHIDO_NAME_ADDR: u32 = 0xCF_3C40;
pub const BUSHIDO_NAME_LEN: usize = 12;
pub const ATTACK_NAME_ADDR: u32 = 0xE6_F7B9;
pub const ATTACK_NAME_LEN: usize = 10;
pub const ATTACK_MSG_PTRS_ADDR: u32 = 0xD1_F7A0;
pub const SLOT_ATTACK_TBL_ADDR: u32 = 0xC2_4E4A;

/// Decode Cyan's SwdTech/Bushido name (`0..8`) from ROM `BushidoName` (`$CF/3C40`, 12 bytes/entry).
pub fn decode_bushido_name(rom: &Rom, bushido_id: usize) -> Result<String> {
    let idx = bushido_id.min(7);
    let raw = rom.hirom_slice(
        BUSHIDO_NAME_ADDR + (idx * BUSHIDO_NAME_LEN) as u32,
        BUSHIDO_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Decode a special attack name (Blitz, MagiTek, Lore, etc., `attack_id >= 0x51`) from ROM
/// `AttackName` (`$E6/F7B9`, 10 bytes/entry, indexed by `attack_id - 0x51`).
pub fn decode_attack_name(rom: &Rom, attack_id: usize) -> Result<String> {
    if attack_id < 0x51 {
        return decode_magic_name(rom, attack_id);
    }
    let idx = (attack_id - 0x51).min(174);
    let raw = rom.hirom_slice(
        ATTACK_NAME_ADDR + (idx * ATTACK_NAME_LEN) as u32,
        ATTACK_NAME_LEN,
    )?;
    Ok(crate::codec::text::decode_fixed_text_en(raw))
}

/// Decode Setzer's 8-entry Slot attack table directly from ROM `SlotAttackTbl` (`$C2/4E4A`).
pub fn read_slot_attack_table(rom: &Rom) -> Result<[u8; 8]> {
    let b = rom.hirom_slice(SLOT_ATTACK_TBL_ADDR, 8)?;
    let mut out = [0u8; 8];
    out.copy_from_slice(b);
    Ok(out)
}

/// Decode a battle status/victory message from ROM `AttackMsg` (`$D1/F000`, pointers at `$D1/F7A0`),
/// substituting optional `<10>` / `<11>` numeric arguments (e.g. EXP / GP).
pub fn decode_attack_msg(rom: &Rom, msg_id: usize, num_arg: Option<u32>) -> Result<String> {
    let ptr = rom.hirom_u16(ATTACK_MSG_PTRS_ADDR + (msg_id as u32) * 2)? as u32;
    let addr = 0xD1_0000 | ptr;
    let slice = rom.hirom_slice(addr, 64)?;
    let mut out = String::new();
    for &b in slice {
        match b {
            0x00 | 0x07 => break,
            0x10 | 0x11 => {
                if let Some(n) = num_arg {
                    out.push_str(&n.to_string());
                }
            }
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
            0xCB => out.push('('),
            0xCC => out.push(')'),
            0xFE | 0xFF => out.push(' '),
            _ => {}
        }
    }
    Ok(out.trim().to_string())
}
