use crate::{Result, Rom};

/// Expand 15-bit SNES BGR555 (`0bbbbbgggggrrrrr`) to 8-bit RGBA using true full-range scaling.
#[inline]
pub const fn bgr555_to_rgba(word: u16) -> [u8; 4] {
    let r5 = (word & 0x1F) as u8;
    let g5 = ((word >> 5) & 0x1F) as u8;
    let b5 = ((word >> 10) & 0x1F) as u8;
    let r = (r5 << 3) | (r5 >> 2);
    let g = (g5 << 3) | (g5 >> 2);
    let b = (b5 << 3) | (b5 >> 2);
    [r, g, b, 255]
}

/// Decode a slice of little-endian BGR555 palette words into RGBA colors.
pub fn decode_palette_rgba(bytes: &[u8]) -> Vec<[u8; 4]> {
    bytes
        .chunks_exact(2)
        .map(|c| bgr555_to_rgba(u16::from_le_bytes([c[0], c[1]])))
        .collect()
}

/// Decode a single 8x8 1bpp tile (8 bytes) into 64 palette indices (0..=1).
pub fn decode_tile_1bpp(tile: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for y in 0..8 {
        let p0 = tile[y];
        for x in 0..8 {
            let shift = 7 - x;
            out[y * 8 + x] = (p0 >> shift) & 1;
        }
    }
    out
}

/// Decode a single 8x8 2bpp SNES planar tile (16 bytes) into 64 palette indices (0..=3).
pub fn decode_tile_2bpp(tile: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for y in 0..8 {
        let p0 = tile[y * 2];
        let p1 = tile[y * 2 + 1];
        for x in 0..8 {
            let shift = 7 - x;
            let b0 = (p0 >> shift) & 1;
            let b1 = (p1 >> shift) & 1;
            out[y * 8 + x] = b0 | (b1 << 1);
        }
    }
    out
}

/// Decode a single 8x8 3bpp SNES planar tile (24 bytes: 2bpp interleaved + plane 2) into 64 indices (0..=7).
pub fn decode_tile_3bpp(tile: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for y in 0..8 {
        let p0 = tile[y * 2];
        let p1 = tile[y * 2 + 1];
        let p2 = tile[16 + y];
        for x in 0..8 {
            let shift = 7 - x;
            let b0 = (p0 >> shift) & 1;
            let b1 = (p1 >> shift) & 1;
            let b2 = (p2 >> shift) & 1;
            out[y * 8 + x] = b0 | (b1 << 1) | (b2 << 2);
        }
    }
    out
}

/// Decode a single 8x8 4bpp SNES planar tile (32 bytes: two interleaved 2bpp halves) into 64 indices (0..=15).
pub fn decode_tile_4bpp(tile: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for y in 0..8 {
        let p0 = tile[y * 2];
        let p1 = tile[y * 2 + 1];
        let p2 = tile[16 + y * 2];
        let p3 = tile[16 + y * 2 + 1];
        for x in 0..8 {
            let shift = 7 - x;
            let b0 = (p0 >> shift) & 1;
            let b1 = (p1 >> shift) & 1;
            let b2 = (p2 >> shift) & 1;
            let b3 = (p3 >> shift) & 1;
            out[y * 8 + x] = b0 | (b1 << 1) | (b2 << 2) | (b3 << 3);
        }
    }
    out
}

/// Decode monster stencil-compressed tiles into a grid of 8x8 tiles (either 8x8=64 tiles or 16x16=256 tiles).
/// Each `1` bit (MSB-first per byte) in `stencil` consumes the next 3bpp or 4bpp tile from `tile_stream`.
pub fn decode_monster_stencil(
    stencil: &[u8],
    tile_stream: &[u8],
    is_large_16x16: bool,
    is_3bpp: bool,
) -> (usize, usize, Vec<u8>) {
    let grid_tiles = if is_large_16x16 { 16 } else { 8 };
    let width = grid_tiles * 8;
    let height = grid_tiles * 8;
    let mut pixels = vec![0u8; width * height];
    let tile_bytes = if is_3bpp { 24 } else { 32 };
    let mut stream_off = 0usize;

    for ty in 0..grid_tiles {
        for tx in 0..grid_tiles {
            let bit_idx = ty * grid_tiles + tx;
            let byte_idx = bit_idx / 8;
            let bit_mask = 0x80u8 >> (bit_idx % 8);
            if byte_idx < stencil.len() && (stencil[byte_idx] & bit_mask) != 0 {
                if stream_off + tile_bytes <= tile_stream.len() {
                    let tile = if is_3bpp {
                        decode_tile_3bpp(&tile_stream[stream_off..stream_off + 24])
                    } else {
                        decode_tile_4bpp(&tile_stream[stream_off..stream_off + 32])
                    };
                    stream_off += tile_bytes;
                    for py in 0..8 {
                        let dst_row = (ty * 8 + py) * width + tx * 8;
                        pixels[dst_row..dst_row + 8].copy_from_slice(&tile[py * 8..py * 8 + 8]);
                    }
                }
            }
        }
    }

    (width, height, pixels)
}

/// Verified 40x40 (5x5 tile) SNES 16x16 OAM portrait interleave map.
pub const PORTRAIT_OAM_LAYOUT: [[usize; 5]; 5] = [
    [0, 1, 2, 3, 8],
    [16, 17, 18, 19, 9],
    [4, 5, 6, 7, 10],
    [20, 21, 22, 23, 11],
    [13, 14, 15, 24, 12],
];

/// Resolve character ID to portrait index (Character 15 Vicks uses Imperial Soldier portrait 14).
#[inline]
pub const fn character_portrait_index(char_id: u8) -> usize {
    if char_id == 15 {
        14
    } else {
        char_id as usize
    }
}

/// Decode a 40x40 (25-tile, 800-byte 4bpp) portrait using the verified OAM interleave layout.
pub fn decode_portrait_40x40(tile_data: &[u8]) -> [u8; 40 * 40] {
    let mut out = [0u8; 40 * 40];
    for ty in 0..5 {
        for tx in 0..5 {
            let tile_idx = PORTRAIT_OAM_LAYOUT[ty][tx];
            let off = tile_idx * 32;
            if off + 32 <= tile_data.len() {
                let tile = decode_tile_4bpp(&tile_data[off..off + 32]);
                for py in 0..8 {
                    let dst = (ty * 8 + py) * 40 + tx * 8;
                    out[dst..dst + 8].copy_from_slice(&tile[py * 8..py * 8 + 8]);
                }
            }
        }
    }
    out
}

/// `vehicle.4bpp` HiROM range (`$D8/3000–$D8/4FFF`, 8,192 bytes = 256 4bpp tiles).
pub const VEHICLE_GFX_ADDR: u32 = 0xD8_3000;
pub const VEHICLE_GFX_LEN: usize = 0x2000;

/// Verified Magitek Armor 32x32 (4x4 tile) directional tile bases in `vehicle.4bpp`.
pub const MAGITEK_UP_TILES: [usize; 3] = [0, 16, 32];
pub const MAGITEK_DOWN_TILES: [usize; 3] = [48, 64, 80];
pub const MAGITEK_LEFT_STAND_TILE: usize = 168;
pub const MAGITEK_LEFT_WALK_TILES: [usize; 2] = [96, 112];

/// Read raw `vehicle.4bpp` 4bpp tile bank from ROM.
pub fn read_vehicle_gfx(rom: &Rom) -> Result<&[u8]> {
    rom.hirom_slice(VEHICLE_GFX_ADDR, VEHICLE_GFX_LEN)
}

/// Decode a 32x32 (4x4 tile) vehicle frame starting at `base_tile` in `vehicle.4bpp`.
pub fn decode_vehicle_32x32(vehicle_gfx: &[u8], base_tile: usize, hflip: bool) -> [u8; 32 * 32] {
    let mut out = [0u8; 32 * 32];
    for ty in 0..4 {
        for tx in 0..4 {
            let tile_idx = base_tile + ty * 4 + tx;
            let off = tile_idx * 32;
            if off + 32 <= vehicle_gfx.len() {
                let tile = decode_tile_4bpp(&vehicle_gfx[off..off + 32]);
                for py in 0..8 {
                    for px in 0..8 {
                        let sx = tx * 8 + px;
                        let dx = if hflip { 31 - sx } else { sx };
                        let dy = ty * 8 + py;
                        out[dy * 32 + dx] = tile[py * 8 + px];
                    }
                }
            }
        }
    }
    out
}
