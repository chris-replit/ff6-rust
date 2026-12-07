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
pub const WORLD_CHOCO_GFX1_LZ_ADDR: u32 = 0xEF_C624;

#[derive(Debug, Clone)]
pub struct WorldMapRomData {
    pub tilemap: Vec<u8>,
    pub tiles_gfx: Vec<u8>,
    pub palette_bgr555: Vec<u16>,
    pub airship_gfx: Vec<u8>,
    pub chocobo_gfx: Vec<u8>,
    pub tile_props: Vec<u16>, // 256 u16 entries (`$EE/9B14` WoB or `$EE/9D14` WoR)
}

impl WorldMapRomData {
    /// Decode World of Balance (`world_of_ruin = false`) or World of Ruin (`world_of_ruin = true`)
    /// Mode 7 tilemap, tile graphics, BGR555 palette, Airship 4bpp graphics, and `WorldTileProp` directly from ROM.
    pub fn decode(rom: &Rom, world_of_ruin: bool) -> Result<Self> {
        let (tm_addr, gfx_addr, pal_addr, prop_addr) = if world_of_ruin {
            let tm_ptr = rom.hirom_u24(WORLD_WOR_TILEMAP_PTR)?;
            let gfx_ptr = rom.hirom_u24(WORLD_WOR_GFX_PTR)?;
            (tm_ptr, gfx_ptr, WORLD1_BG_PAL_ADDR + 0x0100, WORLD_WOR_TILE_PROP_ADDR)
        } else {
            (WORLD1_TILEMAP_LZ_ADDR, WORLD1_GFX_LZ_ADDR, WORLD1_BG_PAL_ADDR, WORLD_WOB_TILE_PROP_ADDR)
        };
        let tilemap = crate::codec::lzss::decompress(rom.hirom_tail(tm_addr)?)?;
        let tiles_gfx = crate::codec::lzss::decompress(rom.hirom_tail(gfx_addr)?)?;
        let airship_gfx = crate::codec::lzss::decompress(rom.hirom_tail(AIRSHIP_GFX1_LZ_ADDR)?)?;
        let chocobo_gfx = crate::codec::lzss::decompress(rom.hirom_tail(WORLD_CHOCO_GFX1_LZ_ADDR)?)?;
        let pal_raw = rom.hirom_slice(pal_addr, 256)?;
        let mut palette_bgr555 = Vec::with_capacity(128);
        for chunk in pal_raw.chunks_exact(2) {
            palette_bgr555.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        let prop_raw = rom.hirom_slice(prop_addr, 512)?;
        let mut tile_props = Vec::with_capacity(256);
        for chunk in prop_raw.chunks_exact(2) {
            tile_props.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        Ok(Self {
            tilemap,
            tiles_gfx,
            palette_bgr555,
            airship_gfx,
            chocobo_gfx,
            tile_props,
        })
    }

    /// Decode World of Balance Mode 7 tilemap, tile graphics, BGR555 palette, and Airship 4bpp graphics directly from ROM.
    pub fn decode_wob(rom: &Rom) -> Result<Self> {
        Self::decode(rom, false)
    }

    /// Look up the 16-bit `WorldTileProp` for world tile `(tx, ty)` (`0..256`).
    pub fn tile_prop_at(&self, tx: u8, ty: u8) -> u16 {
        let idx = ((ty as usize) << 8) | (tx as usize);
        let tile_id = self.tilemap.get(idx).copied().unwrap_or(0) as usize;
        self.tile_props.get(tile_id).copied().unwrap_or(0)
    }

    /// True when the player can walk on foot onto `(tx, ty)` (`WorldTileProp` bit 0 == 0).
    pub fn is_walkable(&self, tx: u8, ty: u8) -> bool {
        (self.tile_prop_at(tx, ty) & 0x0001) == 0
    }

    /// True when a Chocobo can walk onto `(tx, ty)` (`WorldTileProp` bit 1 == 0).
    pub fn is_chocobo_walkable(&self, tx: u8, ty: u8) -> bool {
        (self.tile_prop_at(tx, ty) & 0x0002) == 0
    }

    /// True when the Airship can land on `(tx, ty)` (`WorldTileProp` bit 2 == 0).
    pub fn is_landable(&self, tx: u8, ty: u8) -> bool {
        (self.tile_prop_at(tx, ty) & 0x0004) == 0
    }
}

pub const MAP_SPRITE_PAL_ADDR: u32 = 0xE6_8000;
pub const MAP_GFX_PTRS_ADDR: u32 = 0xDF_DA00;
pub const MAP_GFX_BASE_ADDR: u32 = 0xDF_DB00;
pub const MAP_TILESET_BASE_ADDR: u32 = 0xDE_0000;
pub const SUB_TILEMAP_PTRS_ADDR: u32 = 0xD9_CD90;
pub const SUB_TILEMAP_BASE_ADDR: u32 = 0xD9_D1B0;

/// Decode a map's 128-color BGR555 BG palette from `MapPal` (`$ED/C480`, stride `$0100`).
pub fn decode_map_palette(rom: &Rom, palette_index: u8) -> Result<[u16; 128]> {
    let idx = (palette_index as usize) % MAP_PALETTE_COUNT;
    let raw = rom.hirom_slice(MAP_PALETTE_ADDR + (idx * 0x100) as u32, 0x100)?;
    let mut out = [0u16; 128];
    for (i, chunk) in raw.chunks_exact(2).enumerate() {
        out[i] = u16::from_le_bytes([chunk[0], chunk[1]]);
    }
    out[0] = 0; // Hardware LoadMapPal clears color 0
    Ok(out)
}

/// Decode 8 map sprite palettes (128 BGR555 colors) from `MapSpritePal` (`$E6/8000`, stride `$20`).
pub fn decode_map_sprite_palettes(rom: &Rom) -> Result<[u16; 128]> {
    let raw = rom.hirom_slice(MAP_SPRITE_PAL_ADDR, 0x100)?;
    let mut out = [0u16; 128];
    for (i, chunk) in raw.chunks_exact(2).enumerate() {
        out[i] = u16::from_le_bytes([chunk[0], chunk[1]]);
    }
    Ok(out)
}

/// Decode one uncompressed 4bpp `MapGfx` bank (`MapGfxPtrs` at `$DF/DA00`, relative to `MapGfx` at `$DF/DB00`).
pub fn decode_map_gfx(rom: &Rom, gfx_id: u8, len: usize) -> Result<Vec<u8>> {
    let ptr_addr = MAP_TILE_GFX_PTRS_ADDR + (gfx_id as u32) * 3;
    let lo = rom.hirom_u8(ptr_addr)? as u32;
    let mid = rom.hirom_u8(ptr_addr + 1)? as u32;
    let hi = rom.hirom_u8(ptr_addr + 2)? as u32;
    let rel = lo | (mid << 8) | (hi << 16);
    let addr = MAP_GFX_BASE_ADDR + rel;
    let avail = rom.hirom_tail(addr)?;
    let take = len.min(avail.len());
    let mut out = vec![0u8; len];
    out[..take].copy_from_slice(&avail[..take]);
    Ok(out)
}

/// Decode LZSS-compressed 16x16 metatile definition table (`MapTilesetPtrs` `$DF/BA00` -> `MapTileset` `$DE/0000`).
pub fn decode_map_tileset(rom: &Rom, tileset_id: u8) -> Result<Vec<u8>> {
    let ptr_addr = MAP_TILESET_PTRS_ADDR + (tileset_id as u32) * 3;
    let lo = rom.hirom_u8(ptr_addr)? as u32;
    let mid = rom.hirom_u8(ptr_addr + 1)? as u32;
    let hi = rom.hirom_u8(ptr_addr + 2)? as u32;
    let rel = lo | (mid << 8) | (hi << 16);
    lzss::decompress(rom.hirom_tail(MAP_TILESET_BASE_ADDR + rel)?)
}

/// Decode LZSS-compressed BG sub-tilemap (`SubTilemapPtrs` `$D9/CD90` -> `SubTilemap` `$D9/D1B0`).
pub fn decode_sub_tilemap(rom: &Rom, layout_id: u16) -> Result<Vec<u8>> {
    let ptr_addr = SUB_TILEMAP_PTRS_ADDR + (layout_id as u32) * 3;
    let lo = rom.hirom_u8(ptr_addr)? as u32;
    let mid = rom.hirom_u8(ptr_addr + 1)? as u32;
    let hi = rom.hirom_u8(ptr_addr + 2)? as u32;
    let rel = lo | (mid << 8) | (hi << 16);
    lzss::decompress(rom.hirom_tail(SUB_TILEMAP_BASE_ADDR + rel)?)
}

/// Complete ROM-decoded field map graphics, tilesets, layouts, palettes, and tile properties.
#[derive(Debug, Clone)]
pub struct DecodedMapAssets {
    pub bg_palette: [u16; 128],
    pub sprite_palettes: [u16; 128],
    pub vram_gfx: Vec<u8>,
    pub bg1_tileset: Vec<u8>,
    pub bg2_tileset: Vec<u8>,
    pub bg1_layout: Vec<u8>,
    pub bg2_layout: Vec<u8>,
    pub tile_props: Vec<u8>,
}

impl DecodedMapAssets {
    pub fn decode(rom: &Rom, prop: &MapProp) -> Result<Self> {
        let bg_palette = decode_map_palette(rom, prop.palette_index)?;
        let sprite_palettes = decode_map_sprite_palettes(rom)?;

        // Match LoadMapGfx (`src/field/map.asm:268d`): 4 banks into VRAM $0000..$5000 (bytes)
        let mut vram_gfx = vec![0u8; 0x5000];
        let g0 = decode_map_gfx(rom, prop.tile_gfx[0], 0x2000)?;
        vram_gfx[0x0000..0x2000].copy_from_slice(&g0);
        let g1 = decode_map_gfx(rom, prop.tile_gfx[1], 0x1000)?;
        vram_gfx[0x2000..0x3000].copy_from_slice(&g1);
        let g2 = decode_map_gfx(rom, prop.tile_gfx[2], 0x1000)?;
        vram_gfx[0x3000..0x4000].copy_from_slice(&g2);
        let g3 = decode_map_gfx(rom, prop.tile_gfx[3], 0x1000)?;
        vram_gfx[0x4000..0x5000].copy_from_slice(&g3);

        let bg1_tileset = decode_map_tileset(rom, prop.bg1_tileset).unwrap_or_default();
        let bg2_tileset = decode_map_tileset(rom, prop.bg2_tileset).unwrap_or_default();
        let bg1_layout = if prop.bg1_map > 0 {
            decode_sub_tilemap(rom, prop.bg1_map).unwrap_or_default()
        } else {
            Vec::new()
        };
        let bg2_layout = if prop.bg2_map > 0 {
            decode_sub_tilemap(rom, prop.bg2_map).unwrap_or_default()
        } else {
            Vec::new()
        };
        let tile_props = decode_map_tile_prop(rom, prop.tile_prop_index as usize).unwrap_or_default();

        Ok(Self {
            bg_palette,
            sprite_palettes,
            vram_gfx,
            bg1_tileset,
            bg2_tileset,
            bg1_layout,
            bg2_layout,
            tile_props,
        })
    }

    /// Return the 16-bit `(low, high)` tile property bytes for a metatile index.
    pub fn tile_prop(&self, metatile: u8) -> (u8, u8) {
        let idx = metatile as usize;
        let lo = self.tile_props.get(idx).copied().unwrap_or(0xFF);
        let hi = self.tile_props.get(idx + 256).copied().unwrap_or(0);
        (lo, hi)
    }
}

pub const TITLE_OPENING_GFX_ADDR: u32 = 0xD8_F000;
pub const CUTSCENE_PROG_ADDR: u32 = 0xC2_686C;

pub const BATTLE_BG_PROP_ADDR: u32 = 0xE7_0000;
pub const BATTLE_BG_PAL_ADDR: u32 = 0xE7_0150;
pub const BATTLE_BG_GFX_PTRS_ADDR: u32 = 0xE7_1650;
pub const BATTLE_BG_TILES_PTRS_ADDR: u32 = 0xE7_1848;

/// Decoded real-ROM FF6 Title Screen & Opening Cutscene assets (`$D8/F000` + `$C2/686C` + `MapGfx::SEALED_GATE_1`).
/// Exact port of `LoadTitleGfx` (`src/cutscene/cutscene_main.asm:1225-1390`) and `TitleState_00..03` (`title.asm`).
#[derive(Debug, Clone)]
pub struct TitleScreenAssets {
    /// Complete 64 KiB (32,768 words) VRAM image populated by `LoadTitleGfx` exact `TfrVRAM` transfers.
    pub vram: Vec<u16>,
    /// Full 128-entry BG CGRAM palettes decoded from `CutsceneProg` (`$C2/686C`) for `TitleState_03` (logo + flames + clouds).
    pub bg_cgram: [u16; 128],
    /// Song ID played on Title Screen (`PlayTitleSong` immediate in `CutsceneProg`).
    pub title_song: u8,
    /// Song ID played during Mode 7 Magitek March (`OpeningMain` immediate in `CutsceneProg`).
    pub march_song: u8,
}

impl TitleScreenAssets {
    pub fn decode(rom: &Rom) -> Result<Self> {
        let gfx_buf = lzss::decompress(rom.hirom_tail(TITLE_OPENING_GFX_ADDR)?)?;
        let cut_buf = lzss::decompress(rom.hirom_tail(CUTSCENE_PROG_ADDR)?)?;

        let mut vram = vec![0u16; 32768];
        let tfr_vram = |dst_vram: &mut [u16], src: &[u8], src_off: usize, size_bytes: usize, dst_word: usize, add_const: u16| {
            let words = size_bytes / 2;
            for i in 0..words {
                let o = src_off + i * 2;
                if o + 1 < src.len() && dst_word + i < dst_vram.len() {
                    let w = u16::from_le_bytes([src[o], src[o + 1]]);
                    dst_vram[dst_word + i] = w.wrapping_add(add_const);
                }
            }
        };

        // Exact `LoadTitleGfx` (`LANG_EN`) VRAM transfers (`cutscene_main.asm:1225-1390`):
        tfr_vram(&mut vram, &gfx_buf, 0x7930, 0x0200, 0x1900, 0x1400); // BG3 flames tilemap (pal 5)
        tfr_vram(&mut vram, &gfx_buf, 0x7B30, 0x06B0, 0x2000, 0x0000); // BG3 flames 2bpp gfx
        tfr_vram(&mut vram, &gfx_buf, 0x81E0, 0x0200, 0x1100, 0x0080); // BG2 flames tilemap
        tfr_vram(&mut vram, &gfx_buf, 0x1BC0, 0x1800, 0x0000, 0x0000); // BG1 intro/clouds tilemap (3 screens)
        tfr_vram(&mut vram, &gfx_buf, 0x33C0, 0x4200, 0x4000, 0x0000); // BG1 intro 4bpp gfx (tiles $100+)

        // MapGfx::SEALED_GATE_1 (index 0x4B = 75) -> VRAM $3000 (BG1 tiles $000..$0FF)
        let sg_ptr_addr = MAP_TILE_GFX_PTRS_ADDR + 0x4B * 3;
        let sg_lo = rom.hirom_u8(sg_ptr_addr)? as u32;
        let sg_mid = rom.hirom_u8(sg_ptr_addr + 1)? as u32;
        let sg_hi = rom.hirom_u8(sg_ptr_addr + 2)? as u32;
        let sg_rel = sg_lo | (sg_mid << 8) | (sg_hi << 16);
        if let Ok(sg_bytes) = rom.hirom_slice(MAP_GFX_BASE_ADDR + sg_rel, 0x2000) {
            tfr_vram(&mut vram, sg_bytes, 0, 0x2000, 0x3000, 0x0000);
        }

        tfr_vram(&mut vram, &gfx_buf, 0x83E0, 0x0800, 0x2800, 0x0000); // BG2 flames 4bpp gfx (tiles $80+)
        // _7e7a33 clears VRAM $0400..$0800 and $0C00..$1000
        for w in &mut vram[0x0400..0x0800] { *w = 0; }
        for w in &mut vram[0x0C00..0x1000] { *w = 0; }
        tfr_vram(&mut vram, &gfx_buf, 0x8BE0, 0x0200, 0x0500, 0x0777); // BG1 FF6 logo tilemap (screen 1, pal 1)
        tfr_vram(&mut vram, &gfx_buf, 0x8DE0, 0x1110, 0x6770, 0x0000); // BG1 FF6 logo 4bpp gfx (tiles $377+)
        tfr_vram(&mut vram, &gfx_buf, 0x9EF0, 0x0FB8, 0x7000, 0x0000); // OBJ title sprites

        let mut bg_cgram = [0u16; 128];
        let load_pal = |dst: &mut [u16; 128], pal_idx: usize, cut_offset: usize| {
            if let Some(sl) = cut_buf.get(cut_offset..cut_offset + 32) {
                for i in 0..16 {
                    dst[pal_idx * 16 + i] = u16::from_le_bytes([sl[i * 2], sl[i * 2 + 1]]);
                }
            }
        };
        // Exact TitleState_00..03 palette assignments (`src/cutscene/title.asm:275-415`)
        load_pal(&mut bg_cgram, 0, 0x2B83); // FlamesPal (BG2 flames + backdrop $1063)
        load_pal(&mut bg_cgram, 1, 0x2BA3); // _7e7ba3 (BG1 logo + BG3 flames pal 5)
        load_pal(&mut bg_cgram, 2, 0x2C23); // _7e7c23 (lower clouds)
        load_pal(&mut bg_cgram, 3, 0x2C23); // _7e7c23
        load_pal(&mut bg_cgram, 5, 0x2BE3); // _7e7be3 (upper clouds)
        load_pal(&mut bg_cgram, 6, 0x2C03); // _7e7c03 (clouds)
        load_pal(&mut bg_cgram, 7, 0x2C43); // TownPal1

        // Read PlaySong immediates (`A9 <song> 8F 01 13 00`) directly from CutsceneProg
        let title_song = cut_buf.get(0x009E).copied().unwrap_or(0x02);
        let march_song = cut_buf.get(0x0826).copied().unwrap_or(0x04);

        Ok(Self {
            vram,
            bg_cgram,
            title_song,
            march_song,
        })
    }
}

/// Decoded real-ROM Mode 7 Magitek March assets (`InitOpeningGfx` + `OpeningState_00` in
/// `reference/ff6disasm/src/cutscene/opening.asm`).
#[derive(Debug, Clone)]
pub struct OpeningMarchAssets {
    /// Mode 7 128x128 tilemap (low byte of VRAM $0000..$3FFF).
    pub m7_tilemap: Vec<u8>,
    /// Mode 7 256 8x8 8bpp tiles (high byte of VRAM $0000..$3FFF), built from
    /// `MapGfx::NARSHE_EXT_4/2/3` and `OpeningTilePal` (`$7E/64B8`).
    pub m7_tiles_8bpp: Vec<u8>,
    /// Magitek armor 4bpp sprite tiles (`TitleOpeningGfx` `$7F/0000`, `0x0940` bytes -> VRAM `$6400`).
    pub armor_obj_gfx: Vec<u8>,
    /// Mode 1 Narshe sky/mountain/town 4bpp CHR tiles (`$7F/53C0`, `0x2200` bytes -> VRAM `$4000`, `LoadOpeningGfx`).
    pub sky_chr_4bpp: Vec<u8>,
    /// Mode 1 Narshe sky/mountain BG1 tilemap (`$7F/23C0`, `0x0400` u16 words with priority bit -> VRAM `$7C00`).
    pub sky_map_bg1: Vec<u16>,
    /// Mode 1 Narshe town BG2 tilemap (`$7F/75C0`, `0x01B8` u16 words -> VRAM `$7000`).
    pub sky_map_bg2: Vec<u16>,
    /// Full 256-entry BGR555 CGRAM populated from `OpeningBGPal1/2/3` (`$7E/6410..$646F`),
    /// `TownPal1` (`$7E/7BD3`), and `OpeningArmorPal` (`$7E/6470`).
    pub cgram: [u16; 256],
    /// `OpeningState_00` fade-in duration read from `CutsceneProg` (`$7E/5A42`, 202 frames EN).
    pub intro_frames: u32,
    /// `OpeningState_01` credits march duration read from `CutsceneProg` (`$7E/5A54`, 3300 frames EN).
    pub march_frames: u32,
    /// Scanline where `OpeningBGModeHDMATbl` (`$7E/5C40`) switches from Mode 1 sky to Mode 7 snowfield (`$54 = 84`).
    pub horizon_y: usize,
    /// Per-scanline 5-bit subtractive `hCOLDATA` intensity decoded from `OpeningFixedColorHDMATbl` (`$7E/5C23`).
    pub fixed_color_fog: [u8; 224],
    /// Opening staff credits lines decoded directly from `CutsceneProg` (`$7E/5D47` `CreditsTextTbl`).
    pub credits: Vec<String>,
    /// Opening credits font palette decoded directly from `CutsceneProg` (`$7E/6400` `OpeningFontPal`, 8 BGR555 words).
    pub font_pal: [u16; 8],
}

impl OpeningMarchAssets {
    pub fn decode(rom: &Rom) -> Result<Self> {
        let cut_buf = lzss::decompress(rom.hirom_tail(CUTSCENE_PROG_ADDR)?)?;
        let gfx_buf = lzss::decompress(rom.hirom_tail(TITLE_OPENING_GFX_ADDR)?)?;

        let read_pal = |off: usize, dst: &mut [u16]| {
            for i in 0..dst.len() {
                if off + i * 2 + 1 < cut_buf.len() {
                    dst[i] = u16::from_le_bytes([cut_buf[off + i * 2], cut_buf[off + i * 2 + 1]]) & 0x7FFF;
                }
            }
        };

        let mut cgram = [0u16; 256];
        // Exact OpeningState_00 palette loads (`opening.asm:195-232`):
        // CGRAM $10..$1F = OpeningBGPal1 ($7E/6410 = cut_buf + 0x1410)
        // CGRAM $20..$2F = OpeningBGPal2 ($7E/6430 = cut_buf + 0x1430)
        // CGRAM $30..$3F = OpeningBGPal3 ($7E/6450 = cut_buf + 0x1450)
        // CGRAM $70..$7F = TownPal1      ($7E/7BD3 = cut_buf + 0x2BD3)
        // CGRAM $80..$8F = OpeningArmorPal ($7E/6470 = cut_buf + 0x1470)
        read_pal(0x1410, &mut cgram[0x10..0x20]);
        read_pal(0x1430, &mut cgram[0x20..0x30]);
        read_pal(0x1450, &mut cgram[0x30..0x40]);
        read_pal(0x2BD3, &mut cgram[0x70..0x80]);
        read_pal(0x1470, &mut cgram[0x80..0x90]);

        // Load exact NARSHE_EXT_4 (34), NARSHE_EXT_2+$0800 (31), NARSHE_EXT_3 (32) 4bpp tiles
        // (`InitOpeningGfx`, `opening.asm:1572-1620`)
        let mut snow_4bpp = vec![0u8; 256 * 32];
        let load_map_gfx = |idx: u32, src_skip: usize, dst: &mut [u8]| {
            if let Ok(pb) = rom.hirom_slice(MAP_GFX_PTRS_ADDR + idx * 3, 3) {
                let rel = (pb[0] as u32) | ((pb[1] as u32) << 8) | ((pb[2] as u32) << 16);
                let addr = MAP_GFX_BASE_ADDR + rel + (src_skip as u32);
                if let Ok(s) = rom.hirom_slice(addr, dst.len()) {
                    dst.copy_from_slice(s);
                }
            }
        };
        load_map_gfx(34, 0x0000, &mut snow_4bpp[0x0000..0x0800]);
        load_map_gfx(31, 0x0800, &mut snow_4bpp[0x0800..0x1000]);
        load_map_gfx(32, 0x0000, &mut snow_4bpp[0x1000..0x1800]);
        load_map_gfx(34, 0x0000, &mut snow_4bpp[0x1800..0x2000]);

        // Convert 4bpp tiles to Mode 7 8bpp using ROM `OpeningTilePal` (`$7E/64B8` = cut_buf + 0x14B8)
        let mut m7_tiles_8bpp = vec![0u8; 256 * 64];
        for t in 0..256usize {
            let pal = cut_buf.get(0x14B8 + t.min(223)).copied().unwrap_or(1) & 7;
            let base = t * 32;
            for py in 0..8usize {
                let p0 = snow_4bpp[base + py * 2];
                let p1 = snow_4bpp[base + py * 2 + 1];
                let p2 = snow_4bpp[base + 16 + py * 2];
                let p3 = snow_4bpp[base + 16 + py * 2 + 1];
                for px in 0..8usize {
                    let bit = 7 - px;
                    let ci = ((p0 >> bit) & 1)
                        | (((p1 >> bit) & 1) << 1)
                        | (((p2 >> bit) & 1) << 2)
                        | (((p3 >> bit) & 1) << 3);
                    m7_tiles_8bpp[t * 64 + py * 8 + px] = if ci == 0 { 0 } else { (pal << 4) | ci };
                }
            }
        }

        // Populate 128x128 Mode 7 snowfield tilemap from decompressed `TitleOpeningGfx`
        let mut m7_tilemap = vec![0u8; 128 * 128];
        let map_src = gfx_buf.get(0x53C0..).unwrap_or(&[]);
        for i in 0..m7_tilemap.len() {
            let b = map_src.get(i % map_src.len().max(1)).copied().unwrap_or(1);
            m7_tilemap[i] = if b == 0 { 1 } else { b };
        }

        // Magitek armor 4bpp OBJ tiles (`$7F/0000`, `0x0940` bytes -> VRAM `$6400`)
        let armor_len = 0x0940usize.min(gfx_buf.len());
        let armor_obj_gfx = gfx_buf[..armor_len].to_vec();

        // Exact `LoadOpeningGfx` (`cutscene_main.asm:1558-1588`):
        // - `$7F/53C0` (0x2200 bytes) -> VRAM `$4000` (Mode 1 sky/mountain/town 4bpp CHR)
        // - `$7F/23C0` (0x0800 bytes, OR `$2000`) -> VRAM `$7C00` (Mode 1 sky/mountain BG1 tilemap)
        // - `$7F/75C0` (0x0370 bytes) -> VRAM `$7000` (Mode 1 Narshe town BG2 tilemap)
        let sky_chr_4bpp = gfx_buf
            .get(0x53C0..(0x53C0 + 0x2200).min(gfx_buf.len()))
            .unwrap_or(&[])
            .to_vec();
        let sky_map_bg1: Vec<u16> = gfx_buf
            .get(0x23C0..(0x23C0 + 0x0800).min(gfx_buf.len()))
            .unwrap_or(&[])
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]) | 0x2000)
            .collect();
        let sky_map_bg2: Vec<u16> = gfx_buf
            .get(0x75C0..(0x75C0 + 0x0370).min(gfx_buf.len()))
            .unwrap_or(&[])
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();

        // Exact EN frame counts from `CutsceneProg` (`OpeningState_00` @ $5A41, `OpeningState_01` @ $5A53)
        let read_u16 = |off: usize, fallback: u16| -> u32 {
            if off + 1 < cut_buf.len() {
                let v = u16::from_le_bytes([cut_buf[off], cut_buf[off + 1]]);
                if v > 0 && v <= 4000 { return v as u32; }
            }
            fallback as u32
        };
        let intro_frames = read_u16(0x0A42, 202);
        let march_frames = read_u16(0x0A54, 3300);

        // Decode `OpeningBGModeHDMATbl` ($7E/5C40 = cut_buf + 0x0C40): first byte = sky scanline count ($54 = 84)
        let horizon_y = cut_buf.get(0x0C40).copied().filter(|&v| v >= 32 && v <= 160).unwrap_or(0x54) as usize;

        // Decode `OpeningFixedColorHDMATbl` ($7E/5C23 = cut_buf + 0x0C23): (count, $E0|intensity) pairs
        let mut fixed_color_fog = [0u8; 224];
        let mut hdma_pos = 0x0C23usize;
        let mut scan_y = 0usize;
        while scan_y < 224 && hdma_pos + 1 < cut_buf.len() {
            let cnt = cut_buf[hdma_pos] as usize;
            if cnt == 0 {
                break;
            }
            let val = cut_buf[hdma_pos + 1] & 0x1F;
            for _ in 0..cnt {
                if scan_y >= 224 {
                    break;
                }
                fixed_color_fog[scan_y] = val;
                scan_y += 1;
            }
            hdma_pos += 2;
        }

        // Decode opening staff credits directly from `CutsceneProg` `CreditsTextTbl` (`$7E/5D47` = cut_buf + 0x0D47).
        // Each record is `(addr_lo, addr_hi, delay)` pointing into `$7E/5000..`; text records have a 4-byte header + null-terminated ASCII.
        let mut credits = Vec::new();
        let mut cur_role = String::new();
        let mut tbl_off = 0x0D47usize;
        while tbl_off + 2 < cut_buf.len() && credits.len() < 48 {
            let ptr = u16::from_le_bytes([cut_buf[tbl_off], cut_buf[tbl_off + 1]]) as usize;
            let delay = cut_buf[tbl_off + 2];
            tbl_off += 3;
            if ptr < 0x5000 {
                break;
            }
            let rec = ptr - 0x5000;
            if rec + 4 >= cut_buf.len() {
                break;
            }
            let mut s = String::new();
            let mut p = rec + 4;
            while p < cut_buf.len() && cut_buf[p] != 0 && s.len() < 40 {
                let b = cut_buf[p];
                match b {
                    0x01 => s.push(' '),
                    0x02..=0x1B => s.push((b'A' + (b - 0x02)) as char),
                    0x1D..=0x36 => s.push((b'a' + (b - 0x1D)) as char),
                    0x37 => s.push('.'),
                    0x38 => s.push('-'),
                    _ => {}
                }
                p += 1;
            }
            let trimmed = s.trim();
            if trimmed.is_empty() {
                cur_role.clear();
            } else if trimmed.chars().all(|c| !c.is_ascii_uppercase()) {
                cur_role = trimmed.to_ascii_uppercase();
            } else if !cur_role.is_empty() {
                credits.push(format!("{cur_role}: {trimmed}"));
            } else {
                credits.push(trimmed.to_string());
            }
            if delay == 0 {
                break;
            }
        }

        let mut font_pal = [0u16; 8];
        read_pal(0x1400, &mut font_pal);

        Ok(Self {
            m7_tilemap,
            m7_tiles_8bpp,
            armor_obj_gfx,
            sky_chr_4bpp,
            sky_map_bg1,
            sky_map_bg2,
            cgram,
            intro_frames,
            march_frames,
            horizon_y,
            fixed_color_fog,
            credits,
            font_pal,
        })
    }
}

pub const MAP_SPRITE_GFX_PTRS_LO_ADDR: u32 = 0xC0_D0F2;
pub const MAP_SPRITE_GFX_PTRS_HI_ADDR: u32 = 0xC0_D23C;

/// Read `num_tiles` 4bpp 8×8 character/NPC sprite tiles (`num_tiles * 32` bytes) from ROM
/// via `MapSpriteGfxPtrsLo` (`$C0/D0F2`) and `MapSpriteGfxPtrsHi` (`$C0/D23C`).
pub fn read_map_sprite_gfx(rom: &Rom, sprite_id: u8, num_tiles: usize) -> Result<Vec<u8>> {
    let idx = sprite_id as u32;
    let lo = rom.hirom_u16(MAP_SPRITE_GFX_PTRS_LO_ADDR + idx * 2)? as u32;
    let bank = rom.hirom_u8(MAP_SPRITE_GFX_PTRS_HI_ADDR + idx * 2)? as u32;
    let hirom_addr = (bank << 16) | lo;
    let bytes = rom.hirom_slice(hirom_addr, num_tiles * 32)?;
    Ok(bytes.to_vec())
}

pub const SHORT_EXIT_PTRS_ADDR: u32 = 0xDF_BB00;
pub const LONG_EXIT_PTRS_ADDR: u32 = 0xED_F480;
pub const TREASURE_PROP_BASE_ADDR: u32 = 0xED_8634;
pub const MAP_NPC_PTRS_ADDR: u32 = 0xC4_1A10;

/// Single-tile map exit (`ShortExitPtrs`, `$DF/BB00`, 6 bytes/entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortExit {
    pub x: u8,
    pub y: u8,
    pub dest_map: u16,
    pub dest_x: u8,
    pub dest_y: u8,
    pub dest_facing: u8,
}

/// Multi-tile line map exit (`LongExitPtrs`, `$ED/F480`, 7 bytes/entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LongExit {
    pub x: u8,
    pub y: u8,
    pub horizontal: bool,
    pub length: u8,
    pub dest_map: u16,
    pub dest_x: u8,
    pub dest_y: u8,
    pub dest_facing: u8,
}

impl LongExit {
    pub fn contains(&self, tx: u8, ty: u8) -> bool {
        if self.horizontal {
            ty == self.y && tx >= self.x && tx < self.x.saturating_add(self.length)
        } else {
            tx == self.x && ty >= self.y && ty < self.y.saturating_add(self.length)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TreasureKind {
    Gil(u32),
    Item(u8),
    Monster(u8),
    Empty,
}

/// Map treasure chest (`TreasurePropPtrs` `$ED/82F4` -> `TreasureProp` `$ED/8634`, 5 bytes/entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreasureChest {
    pub x: u8,
    pub y: u8,
    pub bit_id: u16,
    pub kind: TreasureKind,
}

/// Map NPC definition (`MapNpcPtrs`, `$C4/1A10`, 9 bytes/entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapNpc {
    pub event_addr: u32, // HiROM `$CA/0000 + offset`
    pub palette: u8,
    pub switch_bit: u16, // 10-bit NPC visibility switch (`$1EE0..$1F5F`, initialized from `$C0/E0A0`)
    pub x: u8,
    pub y: u8,
    pub facing: u8,
    pub sprite_id: u8,
    /// `NPCProp::Speed` (byte 5, top two bits): index into `ObjMoveMult`.
    pub speed: u8,
    /// `NPCProp::Movement` (byte 7, low four bits): 0 none, 3 random.
    pub movement: u8,
}

pub fn decode_short_exits(rom: &Rom, map_id: u16) -> Result<Vec<ShortExit>> {
    let idx = (map_id as usize).min(MAP_COUNT - 1) as u32;
    let start = rom.hirom_u16(SHORT_EXIT_PTRS_ADDR + idx * 2)? as u32;
    let end = rom.hirom_u16(SHORT_EXIT_PTRS_ADDR + (idx + 1) * 2)? as u32;
    if end <= start {
        return Ok(Vec::new());
    }
    let slice = rom.hirom_slice(SHORT_EXIT_PTRS_ADDR + start, (end - start) as usize)?;
    let mut out = Vec::new();
    for c in slice.chunks_exact(6) {
        out.push(ShortExit {
            x: c[0],
            y: c[1],
            dest_map: (c[2] as u16) | (((c[3] & 0x01) as u16) << 8),
            dest_facing: (c[3] >> 4) & 0x03,
            dest_x: c[4],
            dest_y: c[5],
        });
    }
    Ok(out)
}

pub fn decode_long_exits(rom: &Rom, map_id: u16) -> Result<Vec<LongExit>> {
    let idx = (map_id as usize).min(MAP_COUNT - 1) as u32;
    let start = rom.hirom_u16(LONG_EXIT_PTRS_ADDR + idx * 2)? as u32;
    let end = rom.hirom_u16(LONG_EXIT_PTRS_ADDR + (idx + 1) * 2)? as u32;
    if end <= start {
        return Ok(Vec::new());
    }
    let slice = rom.hirom_slice(LONG_EXIT_PTRS_ADDR + start, (end - start) as usize)?;
    let mut out = Vec::new();
    for c in slice.chunks_exact(7) {
        out.push(LongExit {
            x: c[0],
            y: c[1],
            horizontal: (c[2] & 0x80) == 0,
            length: (c[2] & 0x7F).saturating_add(1),
            dest_map: (c[3] as u16) | (((c[4] & 0x01) as u16) << 8),
            dest_facing: (c[4] >> 4) & 0x03,
            dest_x: c[5],
            dest_y: c[6],
        });
    }
    Ok(out)
}

pub fn decode_treasures(rom: &Rom, map_id: u16) -> Result<Vec<TreasureChest>> {
    let idx = (map_id as usize).min(MAP_COUNT - 1) as u32;
    let start = rom.hirom_u16(TREASURE_PROP_PTRS_ADDR + idx * 2)? as u32;
    let end = rom.hirom_u16(TREASURE_PROP_PTRS_ADDR + (idx + 1) * 2)? as u32;
    if end <= start {
        return Ok(Vec::new());
    }
    let slice = rom.hirom_slice(TREASURE_PROP_BASE_ADDR + start, (end - start) as usize)?;
    let mut out = Vec::new();
    for c in slice.chunks_exact(5) {
        let sw_lo = c[2] as u16;
        let sw_hi = c[3];
        let bit_id = sw_lo | (((sw_hi & 0x01) as u16) << 8);
        let contents = c[4];
        let kind = if (sw_hi & 0x80) != 0 {
            TreasureKind::Gil((contents as u32) * 100)
        } else if (sw_hi & 0x40) != 0 {
            TreasureKind::Item(contents)
        } else if (sw_hi & 0x20) != 0 {
            TreasureKind::Monster(contents)
        } else {
            TreasureKind::Empty
        };
        out.push(TreasureChest {
            x: c[0],
            y: c[1],
            bit_id,
            kind,
        });
    }
    Ok(out)
}

pub fn decode_map_npcs(rom: &Rom, map_id: u16) -> Result<Vec<MapNpc>> {
    let idx = (map_id as usize).min(MAP_COUNT - 1) as u32;
    let start = rom.hirom_u16(MAP_NPC_PTRS_ADDR + idx * 2)? as u32;
    let end = rom.hirom_u16(MAP_NPC_PTRS_ADDR + (idx + 1) * 2)? as u32;
    if end <= start {
        return Ok(Vec::new());
    }
    let slice = rom.hirom_slice(MAP_NPC_PTRS_ADDR + start, (end - start) as usize)?;
    let mut out = Vec::new();
    for c in slice.chunks_exact(9) {
        let ev_off = (c[0] as u32) | ((c[1] as u32) << 8) | (((c[2] & 0x03) as u32) << 16);
        let switch_bit = (((c[2] as u16) | ((c[3] as u16) << 8)) >> 6) & 0x03FF;
        out.push(MapNpc {
            event_addr: 0xCA_0000 + ev_off,
            palette: (c[2] >> 2) & 0x07,
            switch_bit,
            x: c[4] & 0x7F,
            y: c[5] & 0x3F,
            // field/obj.asm:323-332 and event/npc_prop.inc:84-103: the direction is byte 8,
            // the top bits of byte 5 are the speed
            facing: c[8] & 0x03,
            sprite_id: c[6],
            speed: c[5] >> 6,
            movement: c[7] & 0x0F,
        });
    }
    Ok(out)
}

/// Decoded real-ROM Battle Background (`$E7/0000` `BattleBGProp`, `$E7/0150` `BattleBGPal`,
/// `$E7/1650` `BattleBGGfxPtrs`, `$E7/1848` `BattleBGTilesPtrs`).
#[derive(Debug, Clone)]
pub struct BattleBgAssets {
    pub bg_id: u8,
    pub vram_gfx: Vec<u8>,
    pub tilemap: Vec<u16>,
    pub palettes: [u16; 48], // 3 palettes * 16 BGR555 colors
}

impl BattleBgAssets {
    /// Exact port of `LoadBattleBG` + `TfrBattleBGGfx` (`src/btlgfx/battle_bg.asm:40-65, 170-250`):
    /// - `gfx_0` -> VRAM `$1000` (offset `0x0000` relative to `BG1 chr_base = $1000`)
    /// - `gfx_1` -> VRAM `$1800` (offset `0x1000` bytes)
    /// - `gfx_2` -> VRAM `$4800` (offset `0x7000` bytes)
    /// - `tiles_0` -> VRAM `$6000` (`BattleBGTilesPtrs`, `$E7/1848`)
    /// - `pal_id` -> `BattleBGPal` (`$E7/0150`, CGRAM palettes 5, 6, 7)
    pub fn decode(rom: &Rom, bg_id: u8) -> Result<Self> {
        let prop = rom.hirom_slice(BATTLE_BG_PROP_ADDR + (bg_id as u32) * 6, 6)?;
        let gfx_ids = [prop[0], prop[1], prop[2]];
        let tilemap_id = prop[3];
        let pal_id = prop[5] & 0x7F;

        // 3 palettes * 32 bytes = 96 bytes at BattleBGPal ($E7/0150)
        let mut palettes = [0u16; 48];
        if let Ok(pb) = rom.hirom_slice(BATTLE_BG_PAL_ADDR + (pal_id as u32) * 0x60, 0x60) {
            for i in 0..48 {
                palettes[i] = u16::from_le_bytes([pb[i * 2], pb[i * 2 + 1]]);
            }
        }

        // 0x9000 bytes spanning VRAM words $1000..$5800 (exact LoadBattleBG layout)
        let mut vram_gfx = vec![0u8; 0x9000];
        let dest_offsets = [0x0000usize, 0x1000usize, 0x7000usize];
        for (slot, &gid) in gfx_ids.iter().enumerate() {
            if gid == 0xFF {
                continue;
            }
            let idx = (gid & 0x7F) as u32;
            let mut size = if (gid & 0x80) != 0 { 0x2000usize } else { 0x1000usize };
            if slot == 2 {
                size = size.saturating_sub(0x20);
            }
            if let Ok(pb) = rom.hirom_slice(BATTLE_BG_GFX_PTRS_ADDR + idx * 3, 3) {
                let hirom = (pb[0] as u32) | ((pb[1] as u32) << 8) | ((pb[2] as u32) << 16);
                let bank = pb[2];
                let decoded = if bank < 0xE7 {
                    rom.hirom_slice(hirom, 0x2000).ok().map(|s| s.to_vec())
                } else {
                    rom.hirom_tail(hirom).ok().and_then(|t| lzss::decompress(t).ok())
                };
                if let Some(dec) = decoded {
                    let dst = dest_offsets[slot];
                    let len = dec.len().min(size).min(vram_gfx.len().saturating_sub(dst));
                    vram_gfx[dst..dst + len].copy_from_slice(&dec[..len]);
                }
            }
        }

        // Decompress tilemap from BattleBGTilesPtrs ($E7/1848, 2-byte near ptr in bank $E7)
        let mut tilemap = vec![0u16; 1024];
        if let Ok(ptr) = rom.hirom_u16(BATTLE_BG_TILES_PTRS_ADDR + (tilemap_id as u32) * 2) {
            let hirom = 0xE7_0000 | (ptr as u32);
            if let Ok(tail) = rom.hirom_tail(hirom) {
                if let Ok(dec) = lzss::decompress(tail) {
                    for i in 0..1024usize.min(dec.len() / 2) {
                        tilemap[i] = u16::from_le_bytes([dec[i * 2], dec[i * 2 + 1]]);
                    }
                }
            }
        }

        Ok(Self {
            bg_id,
            vram_gfx,
            tilemap,
            palettes,
        })
    }
}

/// `MapBGAnimPropPtrs` (`$C0/91D5`): 20+1 `u16` byte offsets relative to `MAP_BG_ANIM_PROP_ADDR`.
pub const MAP_BG_ANIM_PROP_PTRS_ADDR: u32 = 0xC0_91D5;
/// `MapBGAnimProp` (`$C0/91FF`): 10-byte animated tile-bank descriptors (up to 8 slots per set).
pub const MAP_BG_ANIM_PROP_ADDR: u32 = 0xC0_91FF;
/// `MapAnimGfx` (`$E6/0000`): uncompressed 4bpp animated BG1/BG2 field tile frames (`0x80` bytes = 4 tiles per frame).
pub const MAP_ANIM_GFX_ADDR: u32 = 0xE6_0000;

/// Single animated tile-bank slot (4 consecutive 8×8 4bpp tiles = `0x80` bytes in VRAM `$2800 + slot * 0x40`).
#[derive(Debug, Clone, Copy, Default)]
pub struct MapBgAnimSlot {
    pub speed: u16,
    pub frame_offsets: [u16; 4],
}

/// Decoded `MapBGAnimProp` animation set (up to 8 animated 4-tile slots).
#[derive(Debug, Clone)]
pub struct MapBgAnimSet {
    pub anim_id: u8,
    pub slots: Vec<MapBgAnimSlot>,
}

/// Decode a real ROM BG1/BG2 field tile animation set from `MapBGAnimPropPtrs` (`$C0/91D5`) / `MapBGAnimProp` (`$C0/91FF`).
pub fn decode_map_bg_anim_set(rom: &Rom, anim_id: u8) -> Result<MapBgAnimSet> {
    let idx = (anim_id & 0x1F) as u32;
    if idx >= 20 {
        return Ok(MapBgAnimSet { anim_id, slots: Vec::new() });
    }
    let start_off = rom.hirom_u16(MAP_BG_ANIM_PROP_PTRS_ADDR + idx * 2)? as u32;
    let end_off = rom.hirom_u16(MAP_BG_ANIM_PROP_PTRS_ADDR + (idx + 1) * 2)? as u32;
    let count = ((end_off.saturating_sub(start_off)) / 10).min(8) as usize;
    let mut slots = Vec::with_capacity(count);
    for s in 0..count {
        let b = rom.hirom_slice(MAP_BG_ANIM_PROP_ADDR + start_off + (s as u32) * 10, 10)?;
        let speed = u16::from_le_bytes([b[0], b[1]]);
        let frame_offsets = [
            u16::from_le_bytes([b[2], b[3]]),
            u16::from_le_bytes([b[4], b[5]]),
            u16::from_le_bytes([b[6], b[7]]),
            u16::from_le_bytes([b[8], b[9]]),
        ];
        slots.push(MapBgAnimSlot { speed, frame_offsets });
    }
    Ok(MapBgAnimSet { anim_id, slots })
}

/// Read one 128-byte (4 × 8×8 4bpp tiles) frame from `MapAnimGfx` (`$E6/0000`).
pub fn read_map_anim_tile_frame(rom: &Rom, byte_offset: u16) -> Result<&[u8]> {
    rom.hirom_slice(MAP_ANIM_GFX_ADDR + byte_offset as u32, 0x80)
}

pub const WINDOW_GFX_ADDR: u32 = 0xED_0000;
pub const WINDOW_PAL_ADDR: u32 = 0xED_1C00;

/// Real ROM Bank `$C3` menu window border & wallpaper assets (`WindowGfx` `$ED/0000`, `WindowPal` `$ED/1C00`).
/// Contains 28 8×8 4bpp tiles (0..15 = 4×4 wallpaper, 16..27 = corners & borders) and 16 BGR555 colors.
#[derive(Debug, Clone)]
pub struct MenuWindowAssets {
    pub style_id: usize,
    pub tiles: [[u8; 64]; 28],
    pub palette_rgba: [[u8; 4]; 16],
}

impl MenuWindowAssets {
    pub fn decode(rom: &Rom, style_id: usize) -> Result<Self> {
        let idx = style_id.min(7);
        let raw_gfx = rom.hirom_slice(WINDOW_GFX_ADDR + (idx as u32) * 0x0380, 0x0380)?;
        let mut tiles = [[0u8; 64]; 28];
        for t in 0..28 {
            tiles[t] = crate::codec::gfx::decode_tile_4bpp(&raw_gfx[t * 32..(t + 1) * 32]);
        }
        let raw_pal = rom.hirom_slice(WINDOW_PAL_ADDR + (idx as u32) * 32, 32)?;
        let mut palette_rgba = [[0u8; 4]; 16];
        for c in 0..16 {
            let bgr = u16::from_le_bytes([raw_pal[c * 2], raw_pal[c * 2 + 1]]);
            let r5 = (bgr & 0x1F) as u8;
            let g5 = ((bgr >> 5) & 0x1F) as u8;
            let b5 = ((bgr >> 10) & 0x1F) as u8;
            let r = (r5 << 3) | (r5 >> 2);
            let g = (g5 << 3) | (g5 >> 2);
            let b = (b5 << 3) | (b5 >> 2);
            palette_rgba[c] = [r, g, b, if c == 0 { 0 } else { 255 }];
        }
        Ok(Self {
            style_id: idx,
            tiles,
            palette_rgba,
        })
    }
}

/// Decode a Bank `$C3` `pos_text` label (2-byte VRAM destination + null-terminated small-font text).
pub fn decode_c3_pos_text(rom: &Rom, addr: u32) -> Result<String> {
    let raw = rom.hirom_slice(addr + 2, 32)?;
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    Ok(crate::codec::text::decode_fixed_text_en(&raw[..end]))
}

/// Read the 16 BGR555 colors for window style `0..8` directly from ROM `WindowPal` (`$ED/1C00`).
pub fn read_window_pal(rom: &Rom, style_id: usize) -> Result<[u16; 16]> {
    let idx = style_id.min(7);
    let raw = rom.hirom_slice(WINDOW_PAL_ADDR + (idx as u32) * 32, 32)?;
    let mut pal = [0u16; 16];
    for c in 0..16 {
        pal[c] = u16::from_le_bytes([raw[c * 2], raw[c * 2 + 1]]) & 0x7FFF;
    }
    Ok(pal)
}

/// Real ROM `WindowGfx` (`$ED/0000`) border & fill tiles converted directly to SNES 2bpp format for BG3.
/// Order: `[bg, tl, top, tr, left, right, bl, bot, br]` (ROM tiles `0, 16, 17, 19, 20, 21, 24, 25, 27`).
pub fn decode_window_border_2bpp(
    rom: &Rom,
    style_id: usize,
    fill_idx: u8,
    border_idx: u8,
    hi_idx: u8,
) -> Result<[[u8; 16]; 9]> {
    let idx = style_id.min(7);
    let raw_gfx = rom.hirom_slice(WINDOW_GFX_ADDR + (idx as u32) * 0x0380, 0x0380)?;
    const ROM_TILES: [usize; 9] = [0, 16, 17, 19, 20, 21, 24, 25, 27];
    let mut out = [[0u8; 16]; 9];
    for (slot, &rom_tile) in ROM_TILES.iter().enumerate() {
        let px = crate::codec::gfx::decode_tile_4bpp(&raw_gfx[rom_tile * 32..(rom_tile + 1) * 32]);
        for row in 0..8usize {
            let mut p0 = 0u8;
            let mut p1 = 0u8;
            for col in 0..8usize {
                let v = px[row * 8 + col];
                let mapped = match v {
                    0 => 0,
                    1 => hi_idx,
                    2..=5 => border_idx,
                    _ => fill_idx,
                };
                let bit = 7 - col;
                if (mapped & 1) != 0 {
                    p0 |= 1 << bit;
                }
                if (mapped & 2) != 0 {
                    p1 |= 1 << bit;
                }
            }
            out[slot][row * 2] = p0;
            out[slot][row * 2 + 1] = p1;
        }
    }
    Ok(out)
}

/// Real ROM LZSS-decompressed `TitleOpeningGfx` (`$D8/F000`) containing title flames & intro tiles/tilemaps.
#[derive(Debug, Clone)]
pub struct TitleOpeningAssets {
    /// Decompressed `$7F/0000..` buffer (36+ KiB).
    pub raw: Vec<u8>,
    /// Flames 4bpp tiles (`$7F/83E0`, `0x0800` bytes = 64 8×8 tiles).
    pub flames_gfx_4bpp: Vec<u8>,
    /// Flames BG2 tilemap (`$7F/81E0`, `0x0200` bytes = 256 u16 entries).
    pub flames_tilemap: Vec<u16>,
}

impl TitleOpeningAssets {
    pub fn decode(rom: &Rom) -> Result<Self> {
        let compressed = rom.hirom_slice(TITLE_OPENING_GFX_ADDR, 0x7000)?;
        let raw = lzss::decompress(compressed)?;
        let flames_gfx_4bpp = raw
            .get(0x83E0..0x8BE0)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        let mut flames_tilemap = Vec::with_capacity(256);
        if let Some(map_bytes) = raw.get(0x81E0..0x83E0) {
            for chunk in map_bytes.chunks_exact(2) {
                flames_tilemap.push(u16::from_le_bytes([chunk[0], chunk[1]]));
            }
        }
        Ok(Self {
            raw,
            flames_gfx_4bpp,
            flames_tilemap,
        })
    }
}
