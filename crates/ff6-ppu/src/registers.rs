use serde::{Deserialize, Serialize};

pub const SCREEN_WIDTH: usize = 256;
pub const SCREEN_HEIGHT: usize = 224;
pub const FRAMEBUFFER_LEN: usize = SCREEN_WIDTH * SCREEN_HEIGHT * 4;

/// Layer enable bitmask matching SNES `$212C` (`TM`) and `$212D` (`TS`).
pub const LAYER_BG1: u8 = 0x01;
pub const LAYER_BG2: u8 = 0x02;
pub const LAYER_BG3: u8 = 0x04;
pub const LAYER_BG4: u8 = 0x08;
pub const LAYER_OBJ: u8 = 0x10;

/// Per-BG tilemap and CHR configuration (`$2107–$210C`, `$210D–$2114`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BgLayerConfig {
    /// Tilemap base address in VRAM words (0..32768).
    pub map_base: u16,
    /// CHR tile data base address in VRAM words (0..32768).
    pub chr_base: u16,
    /// Tilemap width in screens (`0` = 32 tiles / 256px, `1` = 64 tiles / 512px).
    pub map_wide: bool,
    /// Tilemap height in screens (`0` = 32 tiles / 256px, `1` = 64 tiles / 512px).
    pub map_tall: bool,
    /// `true` = 16x16 tiles, `false` = 8x8 tiles.
    pub large_tiles: bool,
    /// Hardware horizontal scroll (10-bit / wrapped).
    pub hofs: i32,
    /// Hardware vertical scroll (10-bit / wrapped).
    pub vofs: i32,
}

/// Mode 7 affine matrix & scroll registers (`$211A–$2120`, `$210D–$210E`).
/// Matrix elements `a, b, c, d` are 8.8 signed fixed-point (`256` = 1.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode7State {
    pub a: i16,
    pub b: i16,
    pub c: i16,
    pub d: i16,
    pub center_x: i16,
    pub center_y: i16,
    pub hofs: i16,
    pub vofs: i16,
    /// `$211A` M7SEL: bit 7 = no-wrap, bit 6 = fill-with-tile-0, bit 1 = vflip, bit 0 = hflip.
    pub sel: u8,
}

impl Default for Mode7State {
    fn default() -> Self {
        Self {
            a: 256,
            b: 0,
            c: 0,
            d: 256,
            center_x: 128,
            center_y: 112,
            hofs: 0,
            vofs: 0,
            sel: 0,
        }
    }
}

/// Hardware Color Math configuration (`$2130` CGWSEL, `$2131` CGADSUB, `$2132` COLDATA).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorMathState {
    /// `$2130` bit 1: `true` = add/sub subscreen, `false` = add/sub fixed color.
    pub add_subscreen: bool,
    /// `$2131` bit 7: `true` = subtract, `false` = add.
    pub subtract: bool,
    /// `$2131` bit 6: `true` = halve result (`(a ± b) / 2`).
    pub half: bool,
    /// `$2131` bits 0..5: which main-screen layers participate (`LAYER_BG1..OBJ`, bit 5 = backdrop).
    pub enable_mask: u8,
    /// `$2132` 5-bit BGR fixed color `(r, g, b)` each `0..=31`.
    pub fixed_r: u8,
    pub fixed_g: u8,
    pub fixed_b: u8,
}

/// Hardware Mosaic register (`$2106`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MosaicState {
    /// Block size in pixels minus 1 (`0` = 1x1 off, `15` = 16x16 max).
    pub size: u8,
    /// Layer enable bits (`LAYER_BG1..LAYER_BG4`).
    pub enable_mask: u8,
}

impl MosaicState {
    pub fn from_reg(val: u8) -> Self {
        Self {
            size: (val >> 4) & 0x0F,
            enable_mask: val & 0x0F,
        }
    }

    pub fn block_size(&self) -> usize {
        (self.size as usize) + 1
    }
}

/// OAM sprite entry (128 sprites max).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OamEntry {
    pub x: i16,
    pub y: i16,
    pub tile: u16,
    /// Sprite palette `0..=7` (maps to CGRAM `128 + palette * 16`).
    pub palette: u8,
    /// Priority `0..=3`.
    pub priority: u8,
    pub hflip: bool,
    pub vflip: bool,
    pub large: bool,
    pub visible: bool,
}

/// Per-scanline HDMA override applied before rendering scanline `y` (`0..224`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanlineHdma {
    pub bg_hofs: [Option<i32>; 4],
    pub bg_vofs: [Option<i32>; 4],
    pub fixed_color: Option<(u8, u8, u8)>,
    pub brightness: Option<u8>,
    pub mode7: Option<Mode7State>,
    pub window_clip: Option<(u8, u8)>, // optional (left, right) inclusive clip
    pub cgram_write: Option<(u8, u16)>, // HDMA $2121/$2122 per-scanline CGRAM override (index, bgr555)
    pub bg_mode: Option<u8>,            // HDMA $2105 BGMODE mid-frame switch (e.g. Mode 1 sky -> Mode 7 snow)
    /// HDMA `$2107..$210A`: tilemap word address of each BG on this scanline.
    pub bg_map_base: [Option<u16>; 4],
    /// HDMA `$212C/$212D`: main and sub screen layers on this scanline.
    pub layers: Option<(u8, u8)>,
    /// HDMA `$2130/$2131`: CGWSEL and CGADSUB on this scanline.
    pub color_math: Option<(u8, u8)>,
    /// HDMA `$2106`: mosaic on this scanline.
    pub mosaic: Option<MosaicState>,
}
