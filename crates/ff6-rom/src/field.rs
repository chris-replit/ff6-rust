use crate::codec::lzss;
use crate::{Result, Rom, RomError};
use serde::{Deserialize, Serialize};

pub const MAP_PROP_ADDR: u32 = 0xED_8F00;
pub const MAP_COUNT: usize = 416; // 0x1A0
pub const MAP_PROP_SIZE: usize = 33;

pub const MAP_PARALLAX_ADDR: u32 = 0xC0_FE40;
pub const MAP_PARALLAX_COUNT: usize = 21; // $C0/FE40-$C0/FEE7 (168 bytes = 21 * 8)

pub const MAP_TILE_PROP_PTRS_ADDR: u32 = 0xD9_CD10;
pub const MAP_TILE_PROP_BASE_ADDR: u32 = 0xD9_A800;

pub const MAP_TILESET_PTRS_ADDR: u32 = 0xDF_BA00;
pub const MAP_TILE_GFX_PTRS_ADDR: u32 = 0xDF_DA00;
pub const MAP_PALETTE_ADDR: u32 = 0xED_C480;
pub const MAP_PALETTE_COUNT: usize = 48;

pub const MAP_INIT_EVENT_ADDR: u32 = 0xD1_FA00;
pub const MAP_NPC_PROP_PTRS_ADDR: u32 = 0xC4_1A10;
pub const EVENT_TRIGGER_PTRS_ADDR: u32 = 0xC4_0000;
pub const TREASURE_PROP_PTRS_ADDR: u32 = 0xED_82F4;
pub const TREASURE_PROP_DATA_ADDR: u32 = 0xED_8634;
pub const SHORT_ENTRANCE_PTRS_ADDR: u32 = 0xDF_BB00;
pub const LONG_ENTRANCE_PTRS_ADDR: u32 = 0xED_F480;

pub const INIT_NPC_SWITCH_ADDR: u32 = 0xC0_E0A0;
pub const INIT_NPC_SWITCH_LEN: usize = 128;

pub const SPRITE_TOP_HFLIP_ADDR: u32 = 0xC0_CD3A;
pub const SPRITE_BTM_HFLIP_ADDR: u32 = 0xC0_CDBA;
pub const SPRITE_TILE_OFFSETS_ADDR: u32 = 0xC0_CE3A;
pub const SPRITE_FRAME_COUNT: usize = 58; // 0x3A

pub const SHOP_PROP_ADDR: u32 = 0xC4_7AC0;
pub const SHOP_COUNT: usize = 128;
pub const SHOP_PROP_SIZE: usize = 9;

pub const WORLD_WOB_TILEMAP_PTR: u32 = 0xEE_B20F;
pub const WORLD_WOR_TILEMAP_PTR: u32 = 0xEE_B224;
pub const WORLD_WOB_GFX_PTR: u32 = 0xEE_B212;
pub const WORLD_WOR_GFX_PTR: u32 = 0xEE_B21E;
pub const WORLD_PALETTE_ADDR: u32 = 0xD2_EB00;
pub const WORLD_WOB_TILE_PROP_ADDR: u32 = 0xEE_9B14;
pub const WORLD_WOR_TILE_PROP_ADDR: u32 = 0xEE_9D14;

/// 33-byte `MapProp` (`$ED/8F00`, 416 maps), verified against `notes/field-ram.txt` ($0520..$0540).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapProp {
    pub id: u16,
    pub name_index: u8,
    pub layer_flags: u8,
    pub battle_bg: u8,
    pub bg3_foreground: bool,
    pub tile_prop_index: u8,
    pub random_battles: bool,
    pub window_mask_mode: u8,
    pub bg1_tileset: u8,
    pub bg2_tileset: u8,
    pub bg3_gfx: u8,
    pub tile_gfx: [u8; 4],
    pub bg1_map: u16,
    pub bg2_map: u16,
    pub bg3_map: u16,
    pub sprite_overlay: u8,
    pub bg2_shift: [i8; 2],
    pub bg3_shift: [i8; 2],
    pub parallax_mode: u8,
    pub bg1_size: [u8; 2],
    pub bg2_size: [u8; 2],
    pub bg3_size: [u8; 2],
    pub palette_index: u8,
    pub palette_anim: u8,
    pub bg12_anim: u8,
    pub bg3_anim: u8,
    pub song: u8,
    /// `0` means horizontal wrapping (independent of `height`!).
    pub width: u8,
    /// `0` means vertical wrapping (independent of `width`!).
    pub height: u8,
    pub color_math_mode: u8,
}

impl MapProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= MAP_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "MapProp",
                index: id,
                count: MAP_COUNT,
            });
        }
        let b = rom.hirom_slice(MAP_PROP_ADDR + (id * MAP_PROP_SIZE) as u32, MAP_PROP_SIZE)?;

        // Bytes 7..=12 (6 bytes = 48 bits): aaaaaaab bbbbbbcc ccccdddd dddeeeee eeffffff fggggggg
        let w48: u64 = (b[7] as u64)
            | ((b[8] as u64) << 8)
            | ((b[9] as u64) << 16)
            | ((b[10] as u64) << 24)
            | ((b[11] as u64) << 32)
            | ((b[12] as u64) << 40);
        let tile_gfx_0 = (w48 & 0x7F) as u8;
        let tile_gfx_1 = ((w48 >> 7) & 0x7F) as u8;
        let tile_gfx_2 = ((w48 >> 14) & 0x7F) as u8;
        let tile_gfx_3 = ((w48 >> 21) & 0x7F) as u8;
        let bg3_gfx = ((w48 >> 28) & 0x3F) as u8;
        let bg1_tileset = ((w48 >> 34) & 0x7F) as u8;
        let bg2_tileset = ((w48 >> 41) & 0x7F) as u8;

        // Bytes 13..=16 (4 bytes = 32 bits): --cccccc ccccbbbb bbbbbbaa aaaaaaaa
        let w32 = u32::from_le_bytes([b[13], b[14], b[15], b[16]]);
        let bg1_map = (w32 & 0x03FF) as u16;
        let bg2_map = ((w32 >> 10) & 0x03FF) as u16;
        let bg3_map = ((w32 >> 20) & 0x03FF) as u16;

        Ok(Self {
            id: id as u16,
            name_index: b[0],
            layer_flags: b[1],
            battle_bg: b[2] & 0x7F,
            bg3_foreground: (b[2] & 0x80) != 0,
            tile_prop_index: b[4],
            random_battles: (b[5] & 0x80) != 0,
            window_mask_mode: b[6] & 0x03,
            bg1_tileset,
            bg2_tileset,
            bg3_gfx,
            tile_gfx: [tile_gfx_0, tile_gfx_1, tile_gfx_2, tile_gfx_3],
            bg1_map,
            bg2_map,
            bg3_map,
            sprite_overlay: b[17],
            bg2_shift: [b[18] as i8, b[19] as i8],
            bg3_shift: [b[20] as i8, b[21] as i8],
            parallax_mode: b[22],
            bg1_size: [(b[23] >> 6) & 3, (b[23] >> 4) & 3],
            bg2_size: [(b[23] >> 2) & 3, b[23] & 3],
            bg3_size: [(b[24] >> 6) & 3, (b[24] >> 4) & 3],
            palette_index: b[25],
            palette_anim: b[26],
            bg12_anim: b[27] & 0x1F,
            bg3_anim: (b[27] >> 5) & 0x07,
            song: b[28],
            width: b[30],
            height: b[31],
            color_math_mode: b[32],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..MAP_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 8-byte `map_parallax.bin` entry (`$C0/FE40–$C0/FEE7`, 21 modes), verified against `src/data/map_parallax.mac`.
/// Multipliers are in units of 1/16 (`16` = 1.0x, `8` = 0.5x, `0` = fixed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapParallax {
    pub mode: u8,
    pub bg2_speed_x: i8,
    pub bg2_speed_y: i8,
    pub bg3_speed_x: i8,
    pub bg3_speed_y: i8,
    pub bg2_mult_x: u8,
    pub bg2_mult_y: u8,
    pub bg3_mult_x: u8,
    pub bg3_mult_y: u8,
}

impl MapParallax {
    pub fn decode(rom: &Rom, mode: usize) -> Result<Self> {
        if mode >= MAP_PARALLAX_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "MapParallax",
                index: mode,
                count: MAP_PARALLAX_COUNT,
            });
        }
        let b = rom.hirom_slice(MAP_PARALLAX_ADDR + (mode * 8) as u32, 8)?;
        Ok(Self {
            mode: mode as u8,
            bg2_speed_x: b[0] as i8,
            bg2_speed_y: b[1] as i8,
            bg3_speed_x: b[2] as i8,
            bg3_speed_y: b[3] as i8,
            bg2_mult_x: b[4],
            bg2_mult_y: b[5],
            bg3_mult_x: b[6],
            bg3_mult_y: b[7],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..MAP_PARALLAX_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// 9-byte `ShopProp` (`$C4/7AC0`, 128 shops).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShopProp {
    pub id: u8,
    pub shop_type: u8,
    pub price_mod: u8,
    pub items: [u8; 8],
}

impl ShopProp {
    pub fn decode(rom: &Rom, id: usize) -> Result<Self> {
        if id >= SHOP_COUNT {
            return Err(RomError::IndexOutOfRange {
                table: "ShopProp",
                index: id,
                count: SHOP_COUNT,
            });
        }
        let b = rom.hirom_slice(SHOP_PROP_ADDR + (id * SHOP_PROP_SIZE) as u32, SHOP_PROP_SIZE)?;
        Ok(Self {
            id: id as u8,
            shop_type: b[0] & 0x07,
            price_mod: b[0] >> 3,
            items: [b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8]],
        })
    }

    pub fn decode_all(rom: &Rom) -> Result<Vec<Self>> {
        (0..SHOP_COUNT).map(|i| Self::decode(rom, i)).collect()
    }
}

/// Decompress LZSS `MapTileProp` by index (using 2-byte ptrs at `$D9/CD10`, base `$D9/A800`).
pub fn decode_map_tile_prop(rom: &Rom, index: usize) -> Result<Vec<u8>> {
    let ptr = rom.hirom_u16(MAP_TILE_PROP_PTRS_ADDR + (index * 2) as u32)? as u32;
    let tail = rom.hirom_tail(MAP_TILE_PROP_BASE_ADDR + ptr)?;
    lzss::decompress(tail)
}

/// Read 24-bit map init event offset (relative to `$CA/0000`) for `map_id`.
pub fn read_map_init_event(rom: &Rom, map_id: usize) -> Result<u32> {
    if map_id >= MAP_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "MapInitEvent",
            index: map_id,
            count: MAP_COUNT,
        });
    }
    rom.hirom_u24(MAP_INIT_EVENT_ADDR + (map_id * 3) as u32)
}

/// Read 128-byte initial NPC visibility switch bitset (`$C0/E0A0`, 1,024 bits -> `$1EE0–$1F5F`).
pub fn read_init_npc_switches(rom: &Rom) -> Result<[u8; INIT_NPC_SWITCH_LEN]> {
    let b = rom.hirom_slice(INIT_NPC_SWITCH_ADDR, INIT_NPC_SWITCH_LEN)?;
    let mut out = [0u8; INIT_NPC_SWITCH_LEN];
    out.copy_from_slice(b);
    Ok(out)
}

/// Read 256-byte (8x16 BGR555) map palette by index (`$ED/C480`, 48 palettes).
pub fn read_map_palette_raw(rom: &Rom, index: usize) -> Result<&[u8]> {
    if index >= MAP_PALETTE_COUNT {
        return Err(RomError::IndexOutOfRange {
            table: "MapPalette",
            index,
            count: MAP_PALETTE_COUNT,
        });
    }
    rom.hirom_slice(MAP_PALETTE_ADDR + (index * 256) as u32, 256)
}

/// Decoded ROM Map Event Trigger (`EventTriggerPtrs` at `$C4/0000`, 5 bytes each `[x, y, ptr24]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapEventTrigger {
    pub x: u8,
    pub y: u8,
    /// 24-bit offset relative to `$CA/0000` (Bank `$CA..$CC`).
    pub event_offset: u32,
}

/// Decode all `MapEventTrigger` entries for `map_id` directly from ROM `$C4/0000`.
pub fn decode_map_event_triggers(rom: &Rom, map_id: u16) -> Result<Vec<MapEventTrigger>> {
    let idx = map_id as u32;
    let start_off = rom.hirom_u16(EVENT_TRIGGER_PTRS_ADDR + idx * 2)? as u32;
    let end_off = rom.hirom_u16(EVENT_TRIGGER_PTRS_ADDR + (idx + 1) * 2)? as u32;
    let mut out = Vec::new();
    if end_off <= start_off {
        return Ok(out);
    }
    let mut cur = start_off;
    while cur + 5 <= end_off {
        let addr = EVENT_TRIGGER_PTRS_ADDR + cur;
        let x = rom.hirom_u8(addr)?;
        let y = rom.hirom_u8(addr + 1)?;
        let lo = rom.hirom_u8(addr + 2)? as u32;
        let mid = rom.hirom_u8(addr + 3)? as u32;
        let hi = rom.hirom_u8(addr + 4)? as u32;
        let event_offset = lo | (mid << 8) | (hi << 16);
        out.push(MapEventTrigger { x, y, event_offset });
        cur += 5;
    }
    Ok(out)
}

/// Real ROM World of Balance Mode 7 map, tiles, palette, and Airship graphics.
pub const WORLD1_BG_PAL_ADDR: u32 = 0xD2_EC00;
pub const WORLD1_TILEMAP_LZ_ADDR: u32 = 0xEE_D434;
pub const WORLD1_GFX_LZ_ADDR: u32 = 0xEF_114F;
pub const AIRSHIP_GFX1_LZ_ADDR: u32 = 0xEE_C702;

#[derive(Debug, Clone)]
pub struct WorldMapRomData {
    pub tilemap: Vec<u8>,
    pub tiles_gfx: Vec<u8>,
    pub palette_bgr555: Vec<u16>,
    pub airship_gfx: Vec<u8>,
}

impl WorldMapRomData {
    /// Decode World of Balance Mode 7 tilemap, tile graphics, BGR555 palette, and Airship 4bpp graphics directly from ROM.
    pub fn decode_wob(rom: &Rom) -> Result<Self> {
        let tilemap = crate::codec::lzss::decompress(rom.hirom_tail(WORLD1_TILEMAP_LZ_ADDR)?)?;
        let tiles_gfx = crate::codec::lzss::decompress(rom.hirom_tail(WORLD1_GFX_LZ_ADDR)?)?;
        let airship_gfx = crate::codec::lzss::decompress(rom.hirom_tail(AIRSHIP_GFX1_LZ_ADDR)?)?;
        let pal_raw = rom.hirom_slice(WORLD1_BG_PAL_ADDR, 256)?;
        let mut palette_bgr555 = Vec::with_capacity(128);
        for chunk in pal_raw.chunks_exact(2) {
            palette_bgr555.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        Ok(Self {
            tilemap,
            tiles_gfx,
            palette_bgr555,
            airship_gfx,
        })
    }
}
