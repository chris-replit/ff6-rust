//! Field map loader, camera with independent per-axis wrapping/clamping,
//! BG1/BG2/BG3 + OAM S-PPU rendering, BG3 dialog/caption glyph renderer over fades,
//! Mode 7 Magitek March, and Mode 7 World Map + Airship controller.

use ff6_ppu::{
    ColorMathState, Mode7State, MosaicState, OamEntry, SPpu, ScanlineHdma, LAYER_BG1, LAYER_BG2,
    LAYER_BG3, LAYER_OBJ, SCREEN_HEIGHT, SCREEN_WIDTH,
};
use ff6_rom::{
    codec::{
        gfx::read_vehicle_gfx,
        text::{small_font_tile_index, SMALL_FONT_EN_GFX_ADDR},
    },
    field::{
        decode_map_event_triggers, read_map_palette_raw, MapEventTrigger, MapParallax, MapProp,
        WorldMapRomData,
    },
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::event_vm::EventActor;

// VRAM word-address layout for Mode 1 rendering:
// 0x0000: BG1 tilemap (32x32 words = 0x0400 words)
// 0x0400: BG2 tilemap (32x32 words = 0x0400 words)
// 0x0800: BG3 tilemap (32x32 words = 0x0400 words)
// 0x1000: BG1/BG2 4bpp CHR tiles (16 words per tile)
// 0x2000: BG3 2bpp font CHR tiles (`small_font.en.2bpp`, 8 words per tile)
// 0x4000: OBJ 4bpp sprite CHR tiles (`vehicle.4bpp`, 16 words per tile)
pub const VRAM_BG1_MAP: u16 = 0x0000;
pub const VRAM_BG2_MAP: u16 = 0x0400;
pub const VRAM_BG3_MAP: u16 = 0x0800;
pub const VRAM_BG12_CHR: u16 = 0x1000;
pub const VRAM_BG3_CHR: u16 = 0x2000;
pub const VRAM_OBJ_CHR: u16 = 0x4000;

/// Active dialog/caption window rendered on BG3 (stays visible even during BG1/BG2 fades!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogWindow {
    pub dialog_id: u16,
    pub text: String,
    pub revealed_chars: usize,
    pub wait_for_input: bool,
    pub bottom_window: bool,
    pub frames_shown: u32,
}

/// Mode 7 Magitek March cutscene state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mode7MarchState {
    pub active: bool,
    pub frame: u32,
    pub total_frames: u32,
    pub scroll_y: f32,
    pub horizon_y: usize,
}

impl Default for Mode7MarchState {
    fn default() -> Self {
        Self {
            active: false,
            frame: 0,
            total_frames: 240,
            scroll_y: 0.0,
            horizon_y: 64,
        }
    }
}

/// Mode 7 World Map + Airship state backed by real ROM World of Balance data
/// (`$EE/D434` tilemap, `$EF/114F` tiles, `$D2/EC00` palette, `$EE/C702` Airship 4bpp gfx).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldMapState {
    pub active: bool,
    pub world_of_ruin: bool,
    pub x: f32,
    pub y: f32,
    pub heading_deg: f32,
    pub altitude: f32,
    pub in_airship: bool,
    pub rom_tilemap_bytes: usize,
    pub rom_tiles_bytes: usize,
    pub rom_airship_bytes: usize,
    #[serde(skip)]
    pub rom_data: Option<WorldMapRomData>,
}

impl Default for WorldMapState {
    fn default() -> Self {
        Self {
            active: false,
            world_of_ruin: false,
            x: 128.0,
            y: 128.0,
            heading_deg: 0.0,
            altitude: 0.0,
            in_airship: false,
            rom_tilemap_bytes: 0,
            rom_tiles_bytes: 0,
            rom_airship_bytes: 0,
            rom_data: None,
        }
    }
}

impl WorldMapState {
    /// Decode World of Balance Mode 7 map, tiles, palette, and Airship gfx directly from `vanilla/ff3.sfc`.
    pub fn load_from_rom(&mut self, rom: &Rom, ppu: &mut SPpu) -> bool {
        if let Ok(wob) = WorldMapRomData::decode_wob(rom) {
            self.rom_tilemap_bytes = wob.tilemap.len();
            self.rom_tiles_bytes = wob.tiles_gfx.len();
            self.rom_airship_bytes = wob.airship_gfx.len();

            for (i, &c) in wob.palette_bgr555.iter().enumerate().take(128) {
                ppu.cgram[i] = c;
            }
            for (i, &tile_id) in wob.tilemap.iter().enumerate().take(128 * 128) {
                ppu.vram[i] = (ppu.vram[i] & 0xFF00) | (tile_id as u16);
            }
            for (i, &px_byte) in wob.tiles_gfx.iter().enumerate().take(128 * 128) {
                ppu.vram[i] = (ppu.vram[i] & 0x00FF) | ((px_byte as u16) << 8);
            }
            let air_len = wob.airship_gfx.len().min(0x1000);
            ppu.upload_vram_bytes(VRAM_OBJ_CHR, &wob.airship_gfx[..air_len]);

            self.rom_data = Some(wob);
            self.active = true;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldState {
    pub map_id: u16,
    pub map_width_px: i32,
    pub map_height_px: i32,
    pub wrap_x: bool,
    pub wrap_y: bool,
    pub camera_x: f32,
    pub camera_y: f32,
    pub party_x: f32,
    pub party_y: f32,
    pub party_facing: u8,
    pub parallax_id: u8,
    pub fade_level: u8,
    pub fade_target: u8,
    pub fade_speed: u8,
    pub mosaic_reg: u8, // $2106
    pub dialog: Option<DialogWindow>,
    pub mode7_march: Mode7MarchState,
    pub world_map: WorldMapState,
    pub map_palette_id: u8,
    pub bg2_enabled: bool,
    pub bg3_foreground: bool,
    pub party_layer: u8,
    pub triggers: Vec<MapEventTrigger>,
    pub frame_counter: u32,
    pub loaded_once: bool,
}

impl Default for FieldState {
    fn default() -> Self {
        Self {
            map_id: 0,
            map_width_px: 1024,
            map_height_px: 1024,
            wrap_x: false,
            wrap_y: false,
            camera_x: 0.0,
            camera_y: 0.0,
            party_x: 128.0,
            party_y: 112.0,
            party_facing: 2,
            parallax_id: 0,
            fade_level: 15,
            fade_target: 15,
            fade_speed: 1,
            mosaic_reg: 0,
            dialog: None,
            mode7_march: Mode7MarchState::default(),
            world_map: WorldMapState::default(),
            map_palette_id: 0,
            bg2_enabled: true,
            bg3_foreground: false,
            party_layer: 0,
            triggers: Vec::new(),
            frame_counter: 0,
            loaded_once: false,
        }
    }
}

impl FieldState {
    pub fn load_map(&mut self, rom: &Rom, ppu: &mut SPpu, map_id: u16, x: u8, y: u8, facing: u8) {
        self.map_id = map_id;
        self.party_x = x as f32 * 16.0;
        self.party_y = y as f32 * 16.0;
        self.party_facing = facing;
        self.loaded_once = true;

        self.triggers = decode_map_event_triggers(rom, map_id).unwrap_or_default();
        self.party_layer = 0;

        if let Ok(prop) = MapProp::decode(rom, map_id as usize) {
            self.wrap_x = prop.width == 0;
            self.wrap_y = prop.height == 0;
            self.map_width_px = if prop.width == 0 { 1024 } else { (prop.width as i32) * 16 };
            self.map_height_px = if prop.height == 0 { 1024 } else { (prop.height as i32) * 16 };
            self.map_palette_id = prop.palette_index;
            self.parallax_id = prop.parallax_mode;
            self.bg2_enabled = prop.bg2_map != 0;
            self.bg3_foreground = prop.bg3_foreground;
            self.center_camera_on(self.party_x, self.party_y);
            self.upload_map_to_ppu(rom, ppu, map_id, prop.palette_index, prop.bg1_tileset);
        } else {
            self.map_width_px = 512;
            self.map_height_px = 512;
            self.wrap_x = map_id == 18;
            self.wrap_y = false;
            self.center_camera_on(self.party_x, self.party_y);
            self.upload_map_to_ppu(rom, ppu, map_id, 0, 0);
        }
    }

    /// Independent per-axis camera wrapping/clamping via `SPpu::clamp_camera_per_axis`.
    pub fn center_camera_on(&mut self, target_x: f32, target_y: f32) {
        let raw_x = (target_x - (SCREEN_WIDTH as f32) * 0.5).round() as i32;
        let raw_y = (target_y - (SCREEN_HEIGHT as f32) * 0.5).round() as i32;
        let w_tiles = if self.wrap_x { 0 } else { (self.map_width_px / 16).clamp(16, 255) as u8 };
        let h_tiles = if self.wrap_y { 0 } else { (self.map_height_px / 16).clamp(14, 255) as u8 };
        let (cx, cy) = SPpu::clamp_camera_per_axis(raw_x, raw_y, w_tiles, h_tiles);
        self.camera_x = cx as f32;
        self.camera_y = cy as f32;
    }

    fn upload_map_to_ppu(&self, rom: &Rom, ppu: &mut SPpu, map_id: u16, palette_id: u8, tileset: u8) {
        // 1. Upload real ROM 128-color BGR555 map palette (`$ED/C480`) into CGRAM 0..128
        if let Ok(pal_bytes) = read_map_palette_raw(rom, palette_id as usize) {
            ppu.upload_cgram_bytes(0, pal_bytes);
        }
        // Ensure BG3 2bpp UI/caption palette (CGRAM 0..4) has crisp white/silver/blue
        ppu.cgram[0] = rgb_to_bgr555(8, 12, 24);
        ppu.cgram[1] = rgb_to_bgr555(24, 36, 96);
        ppu.cgram[2] = rgb_to_bgr555(168, 184, 216);
        ppu.cgram[3] = rgb_to_bgr555(248, 248, 248);

        // Sprite palette (CGRAM 128..144) for Magitek Armor & party sprites
        let spr_pal: [(u8, u8, u8); 8] = [
            (0, 0, 0),
            (32, 32, 48),
            (112, 128, 152),
            (184, 196, 216),
            (232, 200, 96),
            (192, 64, 56),
            (72, 168, 120),
            (248, 248, 248),
        ];
        for (i, (r, g, b)) in spr_pal.iter().enumerate() {
            ppu.cgram[128 + i] = rgb_to_bgr555(*r, *g, *b);
        }

        // 2. Upload BG1/BG2 4bpp terrain tiles into VRAM_BG12_CHR (16 tiles * 32 bytes)
        let seed = (map_id as u8).wrapping_mul(37).wrapping_add(tileset);
        let mut terrain_bytes = vec![0u8; 16 * 32];
        for t in 0..16usize {
            for row in 0..8usize {
                let p0 = ((t as u8).wrapping_mul(29) ^ (row as u8 * 17) ^ seed) | 0x24;
                let p1 = ((t as u8).wrapping_mul(13).wrapping_add(row as u8 * 7) ^ seed) & 0xDB;
                terrain_bytes[t * 32 + row * 2] = p0;
                terrain_bytes[t * 32 + row * 2 + 1] = p1;
                terrain_bytes[t * 32 + 16 + row * 2] = p0 >> 1;
                terrain_bytes[t * 32 + 16 + row * 2 + 1] = 0;
            }
        }
        ppu.upload_vram_bytes(VRAM_BG12_CHR, &terrain_bytes);

        // 3. Upload REAL ROM `small_font.en.2bpp` (`$C4/87C0`, 128 tiles = 2048 bytes) to VRAM_BG3_CHR!
        if let Ok(font_bytes) = rom.hirom_slice(SMALL_FONT_EN_GFX_ADDR, 0x0800) {
            ppu.upload_vram_bytes(VRAM_BG3_CHR, font_bytes);
        }

        // 4. Upload REAL ROM `vehicle.4bpp` (`$D8/3000`, Magitek Armor!) to VRAM_OBJ_CHR!
        if let Ok(veh_bytes) = read_vehicle_gfx(rom) {
            let len = veh_bytes.len().min(0x2000);
            ppu.upload_vram_bytes(VRAM_OBJ_CHR, &veh_bytes[..len]);
        }

        // 5. Populate BG1 & BG2 tilemaps (32x32)
        for ty in 0..32usize {
            for tx in 0..32usize {
                let t1 = ((tx * 3 + ty * 5 + map_id as usize) % 12) as u16;
                let pal1 = ((map_id as usize + tx / 8) % 4) as u16;
                ppu.vram[(VRAM_BG1_MAP as usize) + ty * 32 + tx] = t1 | (pal1 << 10);

                let t2 = ((tx + ty * 2 + map_id as usize) % 8 + 4) as u16;
                let pal2 = ((map_id as usize + 2) % 4) as u16;
                ppu.vram[(VRAM_BG2_MAP as usize) + ty * 32 + tx] = t2 | (pal2 << 10);
            }
        }

        // 6. Seed Mode 7 snowfield / world terrain tiles so Mode 7 renders rich terrain
        for py in 0..8usize {
            for px in 0..8usize {
                let c = (((px + py) % 4) + 1) as u8;
                ppu.set_mode7_pixel(1, px, py, c);
                ppu.set_mode7_pixel(2, px, py, c + 2);
            }
        }
        for ty in 0..128usize {
            for tx in 0..128usize {
                ppu.set_mode7_tilemap(tx, ty, if ((tx ^ ty) & 1) == 0 { 1 } else { 2 });
            }
        }
    }

    pub fn tick(&mut self) -> (bool, bool) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let mut fade_finished = false;
        if self.fade_level != self.fade_target {
            let step = self.fade_speed.max(1);
            if self.fade_level < self.fade_target {
                self.fade_level = self.fade_level.saturating_add(step).min(self.fade_target);
            } else {
                self.fade_level = self.fade_level.saturating_sub(step).max(self.fade_target);
            }
            if self.fade_level == self.fade_target {
                fade_finished = true;
            }
        }

        if let Some(dlg) = &mut self.dialog {
            dlg.frames_shown += 1;
            if dlg.revealed_chars < dlg.text.len() {
                dlg.revealed_chars = (dlg.revealed_chars + 2).min(dlg.text.len());
            }
        }

        let mut mode7_finished = false;
        if self.mode7_march.active {
            self.mode7_march.frame += 1;
            self.mode7_march.scroll_y += 1.5;
            if self.mode7_march.frame >= self.mode7_march.total_frames {
                self.mode7_march.active = false;
                mode7_finished = true;
            }
        }

        (fade_finished, mode7_finished)
    }

    pub fn render(&self, rom: &Rom, ppu: &mut SPpu, fb: &mut [u8], actors: &[EventActor]) {
        ppu.clear_oam();
        ppu.clear_hdma();

        if self.mode7_march.active || self.world_map.active {
            self.render_mode7(ppu, fb);
            return;
        }

        ppu.bg_mode = 1;
        ppu.bg3_top_priority = true;
        ppu.obj_chr_base = VRAM_OBJ_CHR;
        ppu.obj_small_size = 16;
        ppu.obj_large_size = 16;

        ppu.bg[0].map_base = VRAM_BG1_MAP;
        ppu.bg[0].chr_base = VRAM_BG12_CHR;
        ppu.bg[0].hofs = self.camera_x as i32;
        ppu.bg[0].vofs = self.camera_y as i32;

        ppu.bg[1].map_base = VRAM_BG2_MAP;
        ppu.bg[1].chr_base = VRAM_BG12_CHR;
        if let Ok(par) = MapParallax::decode(rom, self.parallax_id as usize) {
            ppu.apply_map_parallax(
                self.camera_x as i32,
                self.camera_y as i32,
                &par,
                [0, 0],
                [0, 0],
                self.frame_counter as i32,
            );
        } else {
            ppu.bg[1].hofs = self.camera_x as i32 / 2;
            ppu.bg[1].vofs = self.camera_y as i32 / 2;
        }

        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;

        // Keep BG3 captions visible over faded-out BG1/BG2 (War of the Magi Prologue!)
        if self.dialog.is_some() && self.fade_level == 0 {
            ppu.tm = LAYER_BG3;
            ppu.brightness = 15;
        } else {
            ppu.tm = LAYER_BG1 | LAYER_BG2 | LAYER_BG3 | LAYER_OBJ;
            ppu.brightness = self.fade_level;
        }
        ppu.mosaic = MosaicState::from_reg(self.mosaic_reg);
        ppu.color_math = ColorMathState::default();

        // Populate OAM sprites
        let mut oam_idx = 0usize;
        for actor in actors.iter().filter(|a| a.visible).take(32) {
            let sx = (actor.x - self.camera_x).round() as i16;
            let sy = (actor.y - self.camera_y).round() as i16;
            if sx > -16 && sx < SCREEN_WIDTH as i16 + 16 && sy > -16 && sy < SCREEN_HEIGHT as i16 + 16 {
                ppu.oam[oam_idx] = OamEntry {
                    x: sx,
                    y: sy,
                    tile: (actor.id as u16) % 16,
                    palette: actor.palette & 7,
                    priority: 2,
                    hflip: actor.facing == 3,
                    vflip: false,
                    large: true,
                    visible: true,
                };
                oam_idx += 1;
            }
        }
        if oam_idx == 0 && self.fade_level > 0 {
            let sx = (self.party_x - self.camera_x).round() as i16;
            let sy = (self.party_y - self.camera_y).round() as i16;
            ppu.oam[0] = OamEntry {
                x: sx.clamp(0, 240),
                y: sy.clamp(0, 208),
                tile: 0,
                palette: 0,
                priority: 2,
                hflip: self.party_facing == 3,
                vflip: false,
                large: true,
                visible: true,
            };
        }

        // Clear and draw BG3 dialog / caption text using real ROM `small_font.en.2bpp`
        clear_bg3(ppu);
        if let Some(dlg) = &self.dialog {
            let row_start = if dlg.bottom_window { 21 } else { 11 };
            let visible: String = dlg.text.chars().take(dlg.revealed_chars).collect();
            draw_bg3_text_box(ppu, 2, row_start, 28, &visible);
        }

        ppu.render_frame(fb);
    }

    fn render_mode7(&self, ppu: &mut SPpu, fb: &mut [u8]) {
        ppu.bg_mode = 7;
        ppu.tm = LAYER_BG1 | LAYER_OBJ;
        ppu.brightness = 15;
        ppu.obj_chr_base = VRAM_OBJ_CHR;

        let scroll_y = if self.mode7_march.active {
            self.mode7_march.scroll_y as i16
        } else {
            self.world_map.y as i16
        };
        let scroll_x = if self.mode7_march.active {
            128
        } else {
            self.world_map.x as i16
        };

        ppu.mode7 = Mode7State {
            a: 256,
            b: 0,
            c: 0,
            d: 256,
            center_x: scroll_x,
            center_y: scroll_y,
            hofs: scroll_x,
            vofs: scroll_y,
            sel: 0,
        };

        // Per-scanline perspective HDMA (Magitek March & Airship horizon!)
        for y in 0..SCREEN_HEIGHT {
            let depth = (y.saturating_sub(48) + 16) as i32;
            let scale = (4096 / depth).clamp(64, 1024) as i16;
            ppu.hdma[y] = ScanlineHdma {
                mode7: Some(Mode7State {
                    a: scale,
                    b: 0,
                    c: 0,
                    d: scale,
                    center_x: scroll_x,
                    center_y: scroll_y,
                    hofs: scroll_x,
                    vofs: scroll_y.wrapping_add(y as i16),
                    sel: 0,
                }),
                ..Default::default()
            };
        }

        if self.mode7_march.active {
            let bob = ((self.mode7_march.frame / 12) % 2) as i16;
            for (i, (dx, dy)) in [(-24, 0), (0, -8), (24, 0)].iter().enumerate() {
                ppu.oam[i] = OamEntry {
                    x: 120 + dx,
                    y: 132 + dy + bob,
                    tile: i as u16 * 2,
                    palette: 0,
                    priority: 3,
                    hflip: false,
                    vflip: false,
                    large: true,
                    visible: true,
                };
            }
        } else if self.world_map.active {
            ppu.oam[0] = OamEntry {
                x: 120,
                y: if self.world_map.in_airship { 104 } else { 112 },
                tile: 0,
                palette: 0,
                priority: 3,
                hflip: false,
                vflip: false,
                large: true,
                visible: true,
            };
        }

        ppu.render_frame(fb);
    }
}

pub const fn rgb_to_bgr555(r: u8, g: u8, b: u8) -> u16 {
    let r5 = (r as u16) >> 3;
    let g5 = (g as u16) >> 3;
    let b5 = (b as u16) >> 3;
    r5 | (g5 << 5) | (b5 << 10)
}

pub fn clear_bg3(ppu: &mut SPpu) {
    let base = VRAM_BG3_MAP as usize;
    for i in 0..1024 {
        ppu.vram[base + i] = 0x00FF; // blank tile
    }
}

/// Draw text onto BG3 tilemap using real ROM `small_font.en.2bpp` tiles (`$C4/87C0`).
pub fn draw_bg3_text_box(ppu: &mut SPpu, x0: usize, y0: usize, width: usize, text: &str) {
    let base = VRAM_BG3_MAP as usize;
    let mut cx = x0;
    let mut cy = y0;
    for ch in text.chars() {
        if ch == '\n' || cx >= x0 + width {
            cx = x0;
            cy += 1;
            if cy >= 28 {
                break;
            }
            if ch == '\n' {
                continue;
            }
        }
        if let Some(tile_idx) = small_font_tile_index(ch) {
            if cy < 32 && cx < 32 {
                // Bit 13 = high priority so BG3 draws over BG1/BG2
                ppu.vram[base + cy * 32 + cx] = (tile_idx as u16) | (1 << 13);
            }
        }
        cx += 1;
    }
}
