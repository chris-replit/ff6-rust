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
        decode_long_exits, decode_map_bg_anim_set, decode_map_event_triggers, decode_map_npcs,
        decode_short_exits, decode_treasures, read_map_anim_tile_frame, read_map_sprite_gfx,
        DecodedMapAssets, LongExit, MapBgAnimSet, MapEventTrigger, MapNpc, MapParallax, MapProp,
        OpeningMarchAssets, ShortExit, TreasureChest, WorldMapRomData,
    },
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::event_vm::EventActor;

// Hardware-aligned VRAM word-address layout for Mode 1 rendering (32K words = 64 KB):
// 0x0000..0x2800: BG1/BG2 4bpp CHR tiles (`MapGfx` banks 0-3, 0x5000 bytes, matches `LoadMapGfx`)
// 0x3000..0x3400: BG3 2bpp font CHR tiles (`small_font.en.2bpp`, 0x0800 bytes)
// 0x4000..0x5000: OBJ 4bpp sprite CHR tiles (`vehicle.4bpp`, 0x2000 bytes)
// 0x6000..0x6400: BG1 tilemap (32x32 words)
// 0x6800..0x6C00: BG2 tilemap (32x32 words)
// 0x7000..0x7400: BG3 tilemap (32x32 words)
pub const VRAM_BG12_CHR: u16 = 0x0000;
pub const VRAM_BG3_CHR: u16 = 0x3000;
pub const VRAM_OBJ_CHR: u16 = 0x4000;
pub const VRAM_BG1_MAP: u16 = 0x6000;
pub const VRAM_BG2_MAP: u16 = 0x6800;
pub const VRAM_BG3_MAP: u16 = 0x7000;

/// Active dialog/caption window rendered on BG3 (stays visible even during BG1/BG2 fades!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogWindow {
    pub dialog_id: u16,
    pub text: String,
    pub revealed_chars: usize,
    #[serde(default)]
    pub page_idx: usize,
    pub wait_for_input: bool,
    pub bottom_window: bool,
    pub frames_shown: u32,
    #[serde(default)]
    pub choice_cursor: u8,
    #[serde(default)]
    pub num_choices: u8,
}

/// Mode 7 Magitek March cutscene state.
/// Exact port of `OpeningLoop` (`reference/ff6disasm/src/cutscene/opening.asm`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mode7MarchState {
    pub active: bool,
    pub frame: u32,
    pub intro_frames: u32,
    pub march_frames: u32,
    pub fade_out_remaining: u8,
    pub m7_center_x: i16,
    pub m7_center_y: i16,
    pub scroll_y: i16,
    pub horizon_y: usize,
    /// Exact Magitek Armor Y coordinates (`$3C`, `$3D`, `$3E` in `opening.asm:175-186`).
    pub armor_y: [i16; 3],
    /// Target ROM CGRAM decoded from `OpeningBGPal1/2/3`, `TownPal1`, `OpeningArmorPal` (`CreateFadePalTask`).
    #[serde(skip)]
    pub target_cgram: Vec<u16>,
    /// Per-scanline 5-bit subtractive `hCOLDATA` fog decoded from `OpeningFixedColorHDMATbl` (`$7E/5C23`).
    #[serde(skip)]
    pub fixed_color_fog: Vec<u8>,
    /// Opening staff credits decoded directly from `CutsceneProg` (`$7E/5D47` `CreditsTextTbl`).
    #[serde(skip)]
    pub rom_credits: Vec<String>,
    /// Opening credits font palette decoded directly from `CutsceneProg` (`$7E/6400` `OpeningFontPal`, 8 BGR555 words).
    #[serde(skip)]
    pub font_pal: [u16; 8],
}

impl Default for Mode7MarchState {
    fn default() -> Self {
        Self {
            active: false,
            frame: 0,
            intro_frames: 0,
            march_frames: 0,
            fade_out_remaining: 0,
            m7_center_x: 0x0100,
            m7_center_y: 0x0080,
            scroll_y: 0,
            horizon_y: 84,
            armor_y: [0xC0, 0x80, 0x90],
            target_cgram: Vec::new(),
            fixed_color_fog: Vec::new(),
            rom_credits: Vec::new(),
            font_pal: [0; 8],
        }
    }
}

impl Mode7MarchState {
    /// Opening Narshe Snowfield staff credit overlay decoded from ROM `CutsceneProg` (`$7E/5D47`).
    /// Starts at frame 240, after the SNES9x frame-205 golden keyframe.
    pub fn opening_credit_line(&self) -> Option<&str> {
        if !self.active || self.frame < 240 {
            return None;
        }
        let idx = ((self.frame - 240) / 90) as usize;
        self.rom_credits.get(idx).map(|s| s.as_str())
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
    #[serde(default)]
    pub target_altitude: f32,
    pub in_airship: bool,
    #[serde(default)]
    pub on_chocobo: bool,
    #[serde(default)]
    pub show_hud: bool,
    pub rom_tilemap_bytes: usize,
    pub rom_tiles_bytes: usize,
    pub rom_airship_bytes: usize,
    #[serde(default)]
    pub rom_chocobo_bytes: usize,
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
            target_altitude: 0.0,
            in_airship: false,
            on_chocobo: false,
            show_hud: false,
            rom_tilemap_bytes: 0,
            rom_tiles_bytes: 0,
            rom_airship_bytes: 0,
            rom_chocobo_bytes: 0,
            rom_data: None,
        }
    }
}

impl WorldMapState {
    /// Decode World of Balance or World of Ruin Mode 7 map, tiles, palette, and Airship gfx directly from `vanilla/ff3.sfc`.
    pub fn load_from_rom(&mut self, rom: &Rom, ppu: &mut SPpu) -> bool {
        if let Ok(wob) = WorldMapRomData::decode(rom, self.world_of_ruin) {
            self.rom_tilemap_bytes = wob.tilemap.len();
            self.rom_tiles_bytes = wob.tiles_gfx.len();
            self.rom_airship_bytes = wob.airship_gfx.len();
            self.rom_chocobo_bytes = wob.chocobo_gfx.len();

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
            let choco_len = wob.chocobo_gfx.len().min(0x1000);
            ppu.upload_vram_bytes(VRAM_OBJ_CHR + 0x0800, &wob.chocobo_gfx[..choco_len]);

            self.rom_data = Some(wob);
            self.active = true;
            true
        } else {
            false
        }
    }

    /// Switch seamlessly between World of Balance (`false`) and World of Ruin (`true`), reloading real ROM Mode 7 data.
    pub fn switch_world(&mut self, rom: &Rom, ppu: &mut SPpu, world_of_ruin: bool) -> bool {
        self.world_of_ruin = world_of_ruin;
        self.load_from_rom(rom, ppu)
    }

    /// Current overworld transport mode (`Falcon` in WoR airship, `Blackjack` in WoB airship, `Chocobo`, or `Foot`).
    pub fn vehicle_name(&self) -> &'static str {
        if self.in_airship {
            if self.world_of_ruin { "Falcon" } else { "Blackjack" }
        } else if self.on_chocobo {
            "Chocobo"
        } else {
            "Foot"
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
    /// BG1 scroll position, the game's `$5C` / `$60` (pixels). The registers are derived from it:
    /// `BG1HOFS = $5C - 8`, `BG1VOFS = $60` (`UpdateScrollHDMA`, field/hdma.asm:967-990).
    pub camera_x: f32,
    pub camera_y: f32,
    /// Saved scroll position `$1F66` / `$1F67` (tiles): the party tile limited by
    /// `CalcScrollRange` at a map load (field/scroll.asm:245-285), and the scroll centre tile
    /// `$0541/$0542` when an event battle starts (field/event.asm:1749-1750).
    #[serde(default)]
    pub saved_scroll_tile: [u8; 2],
    /// Map width / height in tiles from the map properties (`$053E` / `$053F`).
    #[serde(default)]
    pub map_size: [u8; 2],
    /// BG2 shift from the map properties (`$0532` / `$0533`, in tiles).
    #[serde(default)]
    pub bg2_shift: [u8; 2],
    /// BG2 scroll multipliers (`$0553` / `$0554`, BG2 pixels per 16 BG1 pixels).
    #[serde(default)]
    pub bg2_mult: [u8; 2],
    /// BG2 event scroll speed (`$054B` / `$054D`, 1/256 pixel per frame).
    #[serde(default)]
    pub bg2_event_speed: [i32; 2],
    /// BG2 scroll accumulated from `bg2_event_speed` since the map was loaded (1/256 pixel).
    #[serde(default)]
    pub bg2_event_scroll: [i32; 2],
    pub party_x: f32,
    pub party_y: f32,
    pub party_facing: u8,
    pub parallax_id: u8,
    pub event_cutscene_active: bool,
    pub party_in_magitek: bool,
    pub fade_level: u8,
    pub fade_accum: u8,
    pub fade_target: u8,
    pub fade_speed: u8,
    pub mosaic_reg: u8, // $2106
    pub dialog: Option<DialogWindow>,
    #[serde(default)]
    pub msg_speed: u8,
    pub mode7_march: Mode7MarchState,
    pub world_map: WorldMapState,
    pub map_palette_id: u8,
    pub battle_bg: u8,
    pub bg2_enabled: bool,
    pub bg3_foreground: bool,
    pub party_layer: u8,
    pub triggers: Vec<MapEventTrigger>,
    pub short_exits: Vec<ShortExit>,
    pub long_exits: Vec<LongExit>,
    pub treasures: Vec<TreasureChest>,
    pub npcs: Vec<MapNpc>,
    pub rom_bg1_tiles: usize,
    pub rom_bg2_tiles: usize,
    pub bg1_high_priority_tiles: usize,
    pub bg2_high_priority_tiles: usize,
    pub bg1_width_tiles: usize,
    pub bg1_height_tiles: usize,
    pub bg2_width_tiles: usize,
    pub bg2_height_tiles: usize,
    #[serde(skip)]
    pub bg1_layout: Vec<u8>,
    #[serde(skip)]
    pub bg1_tileset: Vec<u8>,
    #[serde(skip)]
    pub bg2_layout: Vec<u8>,
    #[serde(skip)]
    pub bg2_tileset: Vec<u8>,
    #[serde(skip)]
    pub tile_props: Vec<u8>,
    #[serde(skip)]
    pub last_bg1_origin: Option<(usize, usize)>,
    #[serde(skip)]
    pub last_bg2_origin: Option<(usize, usize)>,
    pub frame_counter: u32,
    pub loaded_once: bool,
    #[serde(default)]
    pub random_battles: bool,
    #[serde(default)]
    pub encounter_accum: u16,
    #[serde(default)]
    pub bg12_anim_id: u8,
    #[serde(default)]
    pub bg12_anim_counters: [u16; 8],
    #[serde(skip)]
    pub bg12_anim_set: Option<MapBgAnimSet>,
    /// Live character names (indexed by `char_id 0..14`) synced from ROM `CharName` (`$C4/78C0`) + `$7F` renames.
    #[serde(default)]
    pub char_names: Vec<String>,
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
            saved_scroll_tile: [0, 0],
            map_size: [0, 0],
            bg2_shift: [0, 0],
            bg2_mult: [16, 16],
            bg2_event_speed: [0, 0],
            bg2_event_scroll: [0, 0],
            party_x: 128.0,
            party_y: 112.0,
            party_facing: 2,
            parallax_id: 0,
            event_cutscene_active: false,
            party_in_magitek: false,
            fade_level: 15,
            fade_accum: 0xF0,
            fade_target: 15,
            fade_speed: 1,
            mosaic_reg: 0,
            dialog: None,
            msg_speed: 3,
            mode7_march: Mode7MarchState::default(),
            world_map: WorldMapState::default(),
            map_palette_id: 0,
            battle_bg: 0,
            bg2_enabled: true,
            bg3_foreground: false,
            party_layer: 0,
            triggers: Vec::new(),
            short_exits: Vec::new(),
            long_exits: Vec::new(),
            treasures: Vec::new(),
            npcs: Vec::new(),
            rom_bg1_tiles: 0,
            rom_bg2_tiles: 0,
            bg1_high_priority_tiles: 0,
            bg2_high_priority_tiles: 0,
            bg1_width_tiles: 64,
            bg1_height_tiles: 64,
            bg2_width_tiles: 64,
            bg2_height_tiles: 64,
            bg1_layout: Vec::new(),
            bg1_tileset: Vec::new(),
            bg2_layout: Vec::new(),
            bg2_tileset: Vec::new(),
            tile_props: Vec::new(),
            last_bg1_origin: None,
            last_bg2_origin: None,
            frame_counter: 0,
            loaded_once: false,
            random_battles: false,
            encounter_accum: 0,
            bg12_anim_id: 0,
            bg12_anim_counters: [0; 8],
            bg12_anim_set: None,
            char_names: Vec::new(),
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
        self.short_exits = decode_short_exits(rom, map_id).unwrap_or_default();
        self.long_exits = decode_long_exits(rom, map_id).unwrap_or_default();
        self.treasures = decode_treasures(rom, map_id).unwrap_or_default();
        self.npcs = decode_map_npcs(rom, map_id).unwrap_or_default();
        self.party_layer = 0;

        if let Ok(prop) = MapProp::decode(rom, map_id as usize) {
            self.wrap_x = prop.width == 0;
            self.wrap_y = prop.height == 0;
            self.map_size = [prop.width, prop.height];
            self.bg2_shift = [prop.bg2_shift[0] as u8, prop.bg2_shift[1] as u8];
            // InitParallax (field/scroll.asm:121-193): event scroll speed = signed speed byte << 4
            // (1/256 pixel per frame); the multipliers are used as they are.
            let par = MapParallax::decode(rom, prop.parallax_mode as usize)
                .expect("map property parallax mode indexes the MapParallax table");
            self.bg2_mult = [par.bg2_mult_x, par.bg2_mult_y];
            self.bg2_event_speed = [(par.bg2_speed_x as i32) << 4, (par.bg2_speed_y as i32) << 4];
            self.bg2_event_scroll = [0, 0];
            self.bg1_width_tiles = 16usize << (prop.bg1_size[0] & 3);
            self.bg1_height_tiles = 16usize << (prop.bg1_size[1] & 3);
            self.map_width_px = if prop.width == 0 {
                (self.bg1_width_tiles as i32) * 16
            } else {
                (prop.width as i32) * 16
            };
            self.map_height_px = if prop.height == 0 {
                (self.bg1_height_tiles as i32) * 16
            } else {
                (prop.height as i32) * 16
            };
            self.map_palette_id = prop.palette_index;
            self.battle_bg = prop.battle_bg;
            self.parallax_id = prop.parallax_mode;
            self.bg2_enabled = prop.bg2_map != 0;
            self.bg3_foreground = prop.bg3_foreground;
            self.random_battles = prop.random_battles;
            self.encounter_accum = 0;
            self.bg12_anim_id = prop.bg12_anim & 0x1F;
            self.bg12_anim_counters = [0; 8];
            self.bg12_anim_set = if self.bg12_anim_id != 0 {
                decode_map_bg_anim_set(rom, self.bg12_anim_id).ok()
            } else {
                None
            };
            self.center_camera_on(self.party_x, self.party_y);
            self.upload_map_to_ppu(rom, ppu, &prop);
            // Match hardware spawn Z-layer from the spawn tile's MapTileProp
            let (lo, _) = self.tile_prop_at(x as usize, y as usize);
            if (lo & 0x01) == 0 && (lo & 0x02) != 0 {
                self.party_layer = 1;
            }
        } else {
            self.map_width_px = 512;
            self.map_height_px = 512;
            self.wrap_x = false;
            self.wrap_y = false;
            self.center_camera_on(self.party_x, self.party_y);
        }
    }

    /// Limits of the BG1 scroll centre tile, `$062C..$062F` as `(min_x, max_x, min_y, max_y)`.
    /// Port of `CalcScrollRange` (field/scroll.asm:245-267): a map whose width and height are
    /// both zero has no limits; otherwise x is limited to `8..=width-7` and y to `7..=height-7`
    /// (8-bit arithmetic, so a width of 0 with a non-zero height gives a maximum of 249).
    pub fn scroll_range(&self) -> (u8, u8, u8, u8) {
        let [w, h] = self.map_size;
        if w == 0 && h == 0 {
            (0, 0xFF, 0, 0xFF)
        } else {
            (8, w.wrapping_sub(7), 7, h.wrapping_sub(7))
        }
    }

    /// Object position limited to where the scroll centre may be, on one axis (pixels).
    fn scroll_centre(pos: f32, min: u8, max: u8) -> f32 {
        // `UpdateScrollRate` skips the test when the maximum is $FF (field/obj.asm:5441-5444).
        if max == 0xFF || max < min {
            pos
        } else {
            pos.clamp(min as f32 * 16.0, max as f32 * 16.0)
        }
    }

    /// Put the screen where a map load puts it for a party object at pixel `(x, y)`.
    /// `LoadMap` limits the party tile with `CalcScrollRange` to get the centre tile `$0541/$0542`
    /// (field/init.asm:345-348, field/scroll.asm:268-285) and `InitScrollPos` sets
    /// `$5C/$60 = (centre - 7) * 16` (field/map.asm:20-33).
    pub fn center_camera_on(&mut self, x: f32, y: f32) {
        let (min_x, max_x, min_y, max_y) = self.scroll_range();
        self.camera_x = Self::scroll_centre(x, min_x, max_x) - 112.0;
        self.camera_y = Self::scroll_centre(y, min_y, max_y) - 112.0;
        self.saved_scroll_tile = self.scroll_tile();
    }

    /// Scroll centre tile `$0541` / `$0542`. `InitScrollPos` sets `$5C/$60 = (centre - 7) * 16`
    /// (field/map.asm:20-33) and `CalcScrollPos` moves the centre by one each time `$5C/$60`
    /// crosses a 16-pixel boundary (field/map.asm:2154-2190), so it is `$5C / 16 + 7` in 8 bits.
    pub fn scroll_tile(&self) -> [u8; 2] {
        let tile = |cam: f32| ((cam / 16.0).floor() as i32 + 7) as u8;
        [tile(self.camera_x), tile(self.camera_y)]
    }

    /// Scroll with a party object that moved from `(x0, y0)` to `(x1, y1)` while the screen is not
    /// locked. `UpdateScrollRate` (field/obj.asm:5441-5475) gives the screen the party object's
    /// own speed on each axis for as long as its tile stays inside the scroll limits and stops it
    /// outside them, so the screen moves by exactly the part of the step that lies inside them.
    /// It never re-centres: an offset left by an event stays.
    pub fn scroll_with_party(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let (min_x, max_x, min_y, max_y) = self.scroll_range();
        self.camera_x += Self::scroll_centre(x1, min_x, max_x) - Self::scroll_centre(x0, min_x, max_x);
        self.camera_y += Self::scroll_centre(y1, min_y, max_y) - Self::scroll_centre(y0, min_y, max_y);
    }

    /// Screen position of an object at map pixel `(x, y)`: the x of its sprites and the y of its
    /// bottom sprite, `$1E` and `$24` in `DrawObjNoVehicle` (field/obj.asm:1368-1385):
    /// `x - $5C + 8` and `y - $60 - 1`. The top sprite is 16 lines above. For an object in Magitek
    /// armour (`DrawMagitek`, field/obj.asm:1586-1604) the armour's left half is at `x - $5C`
    /// (this x minus 8), its top row at `y - $60 - 25`, its bottom row at `y - $60 - 9` and the
    /// rider at `y - $60 - 31` (this y minus 24, 8 and 30).
    fn obj_screen_pos(&self, x: f32, y: f32) -> (i16, i16) {
        (
            (x.floor() as i32 - self.camera_x.floor() as i32 + 8) as i16,
            (y.floor() as i32 - self.camera_y.floor() as i32 - 1) as i16,
        )
    }

    /// `BG1HOFS` / `BG1VOFS` as `UpdateScrollHDMA` writes them (field/hdma.asm:967-990):
    /// `$5C - 8` and `$60`.
    pub fn bg1_registers(&self) -> (i32, i32) {
        (self.camera_x.floor() as i32 - 8, self.camera_y.floor() as i32)
    }

    /// BG2 scroll position `$64` / `$68`.
    /// `InitScrollPos` (field/map.asm:35-84) sets it to `shift * 16 + multiplier * centre tile - $70`
    /// limited to the BG2 map size, and `CalcParallaxRate` (field/obj.asm:5330-5425) then moves it
    /// by `multiplier / 16` of every BG1 movement, which keeps that relation for fractional
    /// centre positions. The event scroll speed (`$054B/$054D`) is added every frame by
    /// `CalcScrollPos` (field/map.asm:2155).
    pub fn bg2_scroll(&self) -> (i32, i32) {
        let axis = |cam: f32, shift: u8, mult: u8, event: i32, tiles: usize| -> i32 {
            // Centre position in 1/256 pixel; `multiplier / 16` of it is the BG2 movement.
            let centre = ((cam + 112.0) * 256.0).floor() as i64;
            let pos = (shift as i64) * 16 * 256 + centre * (mult as i64) / 16 - 0x70 * 256 + event as i64;
            let mask = (tiles as i64) * 16 - 1;
            (pos.div_euclid(256) & mask) as i32
        };
        (
            axis(self.camera_x, self.bg2_shift[0], self.bg2_mult[0], self.bg2_event_scroll[0], self.bg2_width_tiles),
            axis(self.camera_y, self.bg2_shift[1], self.bg2_mult[1], self.bg2_event_scroll[1], self.bg2_height_tiles),
        )
    }

    /// `BG2HOFS` / `BG2VOFS` (field/hdma.asm:946-960): `$64 - 8` and `$68`.
    pub fn bg2_registers(&self) -> (i32, i32) {
        let (x, y) = self.bg2_scroll();
        (x - 8, y)
    }

    /// Return the real ROM `MapTileProp` `(low, high)` bytes at metatile `(tx, ty)`.
    /// Check if tile `(tx, ty)` matches a real ROM `ShortExit` (`$DF/BB00`) or `LongExit` (`$ED/F480`).
    pub fn check_exit(&self, tx: u8, ty: u8) -> Option<(u16, u8, u8, u8)> {
        if let Some(ex) = self.short_exits.iter().find(|e| e.x == tx && e.y == ty) {
            return Some((ex.dest_map, ex.dest_x, ex.dest_y, ex.dest_facing));
        }
        if let Some(ex) = self.long_exits.iter().find(|e| e.contains(tx, ty)) {
            return Some((ex.dest_map, ex.dest_x, ex.dest_y, ex.dest_facing));
        }
        None
    }

    /// Tile immediately in front of the player based on `party_facing` (0=up, 1=right, 2=down, 3=left).
    pub fn facing_tile(&self) -> (u8, u8) {
        let tx = (self.party_x / 16.0).round() as i32;
        let ty = (self.party_y / 16.0).round() as i32;
        let (dx, dy) = match self.party_facing {
            0 => (0, -1),
            1 => (1, 0),
            2 => (0, 1),
            _ => (-1, 0),
        };
        ((tx + dx).clamp(0, 255) as u8, (ty + dy).clamp(0, 255) as u8)
    }

    pub fn tile_prop_at(&self, tx: usize, ty: usize) -> (u8, u8) {
        if self.bg1_layout.is_empty() || self.tile_props.is_empty() {
            return (0x03, 0);
        }
        let w = self.bg1_width_tiles.max(1);
        let h = self.bg1_height_tiles.max(1);
        let idx = (ty % h) * w + (tx % w);
        let metatile = self.bg1_layout.get(idx).copied().unwrap_or(0) as usize;
        let lo = self.tile_props.get(metatile).copied().unwrap_or(0x03);
        let hi = self.tile_props.get(metatile + 256).copied().unwrap_or(0);
        (lo, hi)
    }

    /// Real ROM `MapTileProp` passability check for the party's current Z-layer (`party_layer`: 0=lower, 1=upper),
    /// plus NPC tile-occupancy blocking (`$7E/2000` object map).
    /// Bit 0 = lower Z passable, Bit 1 = upper Z passable, Bit 2 = bridge/layer transition.
    pub fn is_tile_passable(&self, tx: usize, ty: usize) -> bool {
        if self.npcs.iter().any(|n| n.x as usize == tx && n.y as usize == ty) {
            return false;
        }
        let (lo, _hi) = self.tile_prop_at(tx, ty);
        if (lo & 0x04) != 0 {
            return true; // Bridge / Z-layer transition tile
        }
        if self.party_layer == 0 {
            (lo & 0x01) != 0
        } else {
            (lo & 0x02) != 0
        }
    }

    /// Return the vertical tile delta (`-1`, `0`, or `+1`) when stepping horizontally (`dx = -1` or `+1`)
    /// on a diagonal stair tile (`TileProp` byte 2 bits 0..2: `1` = left-up/right-down, `2` = right-up/left-down).
    pub fn stair_y_delta(&self, tx: usize, ty: usize, dx: i32) -> i32 {
        if dx == 0 {
            return 0;
        }
        let (_lo, hi) = self.tile_prop_at(tx, ty);
        match hi & 0x07 {
            1 => if dx < 0 { -1 } else { 1 },
            2 => if dx > 0 { -1 } else { 1 },
            _ => 0,
        }
    }

    /// Patch a rectangular block of metatiles on BG1 (`layer=0`) or BG2 (`layer=1`) for Event VM `$73`/`$74`.
    pub fn patch_map_tiles(
        &mut self,
        ppu: &mut SPpu,
        layer: u8,
        x: u8,
        y: u8,
        width: u8,
        height: u8,
        tiles: &[u8],
        refresh_now: bool,
    ) {
        let (layout, map_w, map_h) = match layer {
            0 => (&mut self.bg1_layout, self.bg1_width_tiles.max(1), self.bg1_height_tiles.max(1)),
            1 => (&mut self.bg2_layout, self.bg2_width_tiles.max(1), self.bg2_height_tiles.max(1)),
            _ => return,
        };
        if layout.is_empty() {
            return;
        }
        let w = width as usize;
        let h = height as usize;
        for dy in 0..h {
            for dx in 0..w {
                let Some(&mt) = tiles.get(dy * w + dx) else {
                    break;
                };
                let tx = ((x as usize) + dx) % map_w;
                let ty = ((y as usize) + dy) % map_h;
                if let Some(cell) = layout.get_mut(ty * map_w + tx) {
                    *cell = mt;
                }
            }
        }
        if refresh_now {
            self.refresh_bg_tilemaps(ppu);
        }
    }

    /// Force-refresh BG1 and BG2 VRAM tilemaps after `$73` or `$75` map data changes.
    pub fn refresh_bg_tilemaps(&mut self, ppu: &mut SPpu) {
        self.last_bg1_origin = None;
        self.last_bg2_origin = None;
        if !self.bg1_layout.is_empty() && self.bg1_tileset.len() >= 0x800 {
            let (hofs, vofs) = self.bg1_registers();
            let ox1 = hofs.div_euclid(16).rem_euclid(self.bg1_width_tiles.max(1) as i32) as usize;
            let oy1 = vofs.div_euclid(16).rem_euclid(self.bg1_height_tiles.max(1) as i32) as usize;
            Self::upload_bg_layer_from_rom(
                ppu,
                VRAM_BG1_MAP,
                &self.bg1_layout,
                &self.bg1_tileset,
                self.bg1_width_tiles,
                self.bg1_height_tiles,
                ox1,
                oy1,
            );
            self.last_bg1_origin = Some((ox1, oy1));
        }
        if self.bg2_enabled && !self.bg2_layout.is_empty() && self.bg2_tileset.len() >= 0x800 {
            let ox2 = (ppu.bg[1].hofs).div_euclid(16).rem_euclid(self.bg2_width_tiles.max(1) as i32) as usize;
            let oy2 = (ppu.bg[1].vofs).div_euclid(16).rem_euclid(self.bg2_height_tiles.max(1) as i32) as usize;
            Self::upload_bg_layer_from_rom(
                ppu,
                VRAM_BG2_MAP,
                &self.bg2_layout,
                &self.bg2_tileset,
                self.bg2_width_tiles,
                self.bg2_height_tiles,
                ox2,
                oy2,
            );
            self.last_bg2_origin = Some((ox2, oy2));
        }
    }

    /// Start the Mode 7 Magitek March using real ROM World of Balance Mode 7 tiles, tilemap, and palette.
    /// Exact port of `InitOpening` + `InitOpeningGfx` + `InitOpeningMode7Vars` (`opening.asm:46, 676, 1570`).
    pub fn start_mode7_march(&mut self, rom: &Rom, ppu: &mut SPpu) {
        if let Ok(assets) = OpeningMarchAssets::decode(rom) {
            self.mode7_march = Mode7MarchState {
                active: true,
                frame: 0,
                intro_frames: assets.intro_frames,
                march_frames: assets.march_frames,
                fade_out_remaining: 0,
                m7_center_x: 0x0100, // InitOpeningMode7Vars: $3f = $0100
                m7_center_y: 0x0080, // InitOpeningMode7Vars: $41 = $0080
                scroll_y: 0,         // InitOpeningMode7Vars: $27 = $0000
                horizon_y: assets.horizon_y, // OpeningBGModeHDMATbl ($7E/5C40): $54 = 84
                armor_y: [0xC0, 0x80, 0x90], // OpeningState_00: $3c=$c0, $3d=$80, $3e=$90
                target_cgram: assets.cgram.to_vec(),
                fixed_color_fog: assets.fixed_color_fog.to_vec(),
                rom_credits: assets.credits,
                font_pal: assets.font_pal,
            };
            // OpeningState_00 starts from BlackPal and fades in via CreateFadePalTask (`opening.asm:148-235`)
            ppu.cgram.fill(0);
            // Upload exact Mode 7 tilemap (low byte) & 8bpp Narshe snow tiles (high byte) to VRAM $0000..$3FFF
            for i in 0..(128 * 128) {
                let lo = assets.m7_tilemap[i] as u16;
                let hi = assets.m7_tiles_8bpp[i] as u16;
                ppu.vram[i] = lo | (hi << 8);
            }
            // Upload exact Magitek Armor 4bpp OBJ tiles ($7F/0000 -> VRAM $6400, `LoadOpeningGfx`)
            ppu.upload_vram_bytes(0x6400, &assets.armor_obj_gfx);
            // Upload exact Mode 1 Narshe sky/mountain/town CHR & tilemaps (`LoadOpeningGfx`, `cutscene_main.asm:1558-1588`)
            ppu.upload_vram_bytes(0x4000, &assets.sky_chr_4bpp);
            for (i, &w) in assets.sky_map_bg1.iter().enumerate().take(1024) {
                ppu.vram[0x7C00 + i] = w;
            }
            for (i, &w) in assets.sky_map_bg2.iter().enumerate().take(1024) {
                ppu.vram[0x7000 + i] = w;
            }
        }
    }

    /// Exact port of `OpeningLoop` Start-button exit (`opening.asm:116-127`, 15-frame fade-out `_7e55a0`).
    pub fn request_skip_mode7_march(&mut self) {
        if self.mode7_march.active && self.mode7_march.fade_out_remaining == 0 {
            self.mode7_march.fade_out_remaining = 15;
        }
    }

    fn upload_map_to_ppu(&mut self, rom: &Rom, ppu: &mut SPpu, prop: &MapProp) {
        ppu.vram.fill(0);
        self.rom_bg1_tiles = 0;
        self.rom_bg2_tiles = 0;
        self.bg1_high_priority_tiles = 0;
        self.bg2_high_priority_tiles = 0;

        if let Ok(assets) = DecodedMapAssets::decode(rom, prop) {
            // 1. Upload REAL ROM 128-color BGR555 MapPal (`$ED/C480`) into CGRAM 0..128
            ppu.cgram[..128].copy_from_slice(&assets.bg_palette);
            ppu.cgram[0] = 0x0000; // Hardware backdrop color 0 is black on field maps

            // 2. Upload REAL ROM MapSpritePal (`$E6/8000`) into CGRAM 128..256 (ZERO hardcoded sprite palette!)
            ppu.cgram[128..256].copy_from_slice(&assets.sprite_palettes);

            // 3. Upload REAL ROM 4bpp MapGfx (`$DF/DB00`, 4 banks = 0x5000 bytes) into VRAM_BG12_CHR
            ppu.upload_vram_bytes(VRAM_BG12_CHR, &assets.vram_gfx);

            // 4. Expand REAL ROM BG1 SubTilemap + MapTileset into 32x32 VRAM_BG1_MAP with real per-tile priority
            let bg1_w = 16usize << (prop.bg1_size[0] & 3);
            let bg1_h = 16usize << (prop.bg1_size[1] & 3);
            let bg2_w = 16usize << (prop.bg2_size[0] & 3);
            let bg2_h = 16usize << (prop.bg2_size[1] & 3);
            self.bg2_width_tiles = bg2_w;
            self.bg2_height_tiles = bg2_h;
            let (bg1_hofs, bg1_vofs) = self.bg1_registers();
            let bg1_ox = bg1_hofs.div_euclid(16).rem_euclid(bg1_w as i32) as usize;
            let bg1_oy = bg1_vofs.div_euclid(16).rem_euclid(bg1_h as i32) as usize;
            let (n1, p1) = Self::upload_bg_layer_from_rom(
                ppu,
                VRAM_BG1_MAP,
                &assets.bg1_layout,
                &assets.bg1_tileset,
                bg1_w,
                bg1_h,
                bg1_ox,
                bg1_oy,
            );
            self.rom_bg1_tiles = n1;
            self.bg1_high_priority_tiles = p1;

            // 5. Expand REAL ROM BG2 SubTilemap + MapTileset into 32x32 VRAM_BG2_MAP at the BG2 scroll origin
            let (bg2_hofs, bg2_vofs) = self.bg2_registers();
            let bg2_ox = bg2_hofs.div_euclid(16).rem_euclid(bg2_w as i32) as usize;
            let bg2_oy = bg2_vofs.div_euclid(16).rem_euclid(bg2_h as i32) as usize;
            let (n2, p2) = Self::upload_bg_layer_from_rom(
                ppu,
                VRAM_BG2_MAP,
                &assets.bg2_layout,
                &assets.bg2_tileset,
                bg2_w,
                bg2_h,
                bg2_ox,
                bg2_oy,
            );
            self.rom_bg2_tiles = n2;
            self.bg2_high_priority_tiles = p2;

            self.bg1_layout = assets.bg1_layout;
            self.bg1_tileset = assets.bg1_tileset;
            self.bg2_layout = assets.bg2_layout;
            self.bg2_tileset = assets.bg2_tileset;
            self.tile_props = assets.tile_props;
            self.last_bg1_origin = Some((bg1_ox, bg1_oy));
            self.last_bg2_origin = Some((bg2_ox, bg2_oy));
        }

        // 6. Upload REAL ROM `small_font.en.2bpp` (`$C4/87C0`, 128 tiles = 2048 bytes) to VRAM_BG3_CHR
        if let Ok(font_bytes) = rom.hirom_slice(SMALL_FONT_EN_GFX_ADDR, 0x0800) {
            ppu.upload_vram_bytes(VRAM_BG3_CHR, font_bytes);
        }

        // 7. Upload REAL ROM `vehicle.4bpp` (`$D8/3000`, Magitek Armor!) to VRAM_OBJ_CHR tiles 0..64,
        //    and REAL ROM `MapSpriteGfx` (`$C0/D0F2` + `$C0/D23C`, character/NPC sprites) to tiles 64..256!
        if let Ok(veh_bytes) = read_vehicle_gfx(rom) {
            let len = veh_bytes.len().min(0x0800); // 64 tiles = 0x0800 bytes
            ppu.upload_vram_bytes(VRAM_OBJ_CHR, &veh_bytes[..len]);
        }
        // Preload real ROM field character sprite sheets (Terra=0, Locke=1, Cyan=2, Shadow=3, Edgar=4, Sabin=5,
        // Celes=6, Strago=7, Relm=8, Setzer=9, Mog=10, Gau=11, Gogo=12, Umaro=13, Vicks=14, Wedge=15, Guards=16..23)
        // Each slot gets 8 tiles (256 bytes = 128 VRAM words) starting at VRAM_OBJ_CHR + 0x0400 (tile 64)
        for char_idx in 0..24u8 {
            if let Ok(tiles) = read_map_sprite_gfx(rom, char_idx, 8) {
                let word_addr = VRAM_OBJ_CHR + 0x0400 + (char_idx as u16) * 128;
                ppu.upload_vram_bytes(word_addr, &tiles);
            }
        }

        // 8. Upload initial frame of real ROM animated BG1/BG2 tile banks (`MapBGAnimProp` / `MapAnimGfx`) to VRAM `$2800`
        self.upload_bg_anim_tiles(rom, ppu);
    }

    /// Upload the current animated BG1/BG2 tile frames (`MapBGAnimProp` `$C0/91FF` + `MapAnimGfx` `$E6/0000`)
    /// into VRAM `$2800..$2A00` (8 slots × 4 tiles × 32 bytes), matching `TfrBGAnimGfx` (`anim.asm:467`).
    pub fn upload_bg_anim_tiles(&self, rom: &Rom, ppu: &mut SPpu) {
        let Some(ref set) = self.bg12_anim_set else {
            return;
        };
        for (slot_idx, slot) in set.slots.iter().enumerate().take(8) {
            let frame_idx = ((self.bg12_anim_counters[slot_idx] >> 9) & 3) as usize;
            let byte_off = slot.frame_offsets[frame_idx];
            if let Ok(bytes) = read_map_anim_tile_frame(rom, byte_off) {
                let vram_word = 0x2800u16 + (slot_idx as u16) * 0x40;
                ppu.upload_vram_bytes(vram_word, bytes);
            }
        }
    }

    /// Expand a 16x16 ROM `SubTilemap` + 2048-byte `MapTileset` into a 32x32 8x8 SNES BG tilemap in VRAM,
    /// preserving real tile indices, BGR555 palette indices, H/V flip, and per-tile priority bits (`0x2000`).
    fn upload_bg_layer_from_rom(
        ppu: &mut SPpu,
        vram_map_base: u16,
        layout: &[u8],
        tileset: &[u8],
        map_w: usize,
        map_h: usize,
        origin_mx: usize,
        origin_my: usize,
    ) -> (usize, usize) {
        if layout.is_empty() || tileset.len() < 0x800 {
            for i in 0..1024usize {
                ppu.vram[(vram_map_base as usize) + i] = 0;
            }
            return (0, 0);
        }
        let mut tiles_written = 0usize;
        let mut high_prio = 0usize;
        for my in 0..16usize {
            for mx in 0..16usize {
                let sx = (origin_mx + mx) % map_w.max(1);
                let sy = (origin_my + my) % map_h.max(1);
                let mt = layout.get(sy * map_w + sx).copied().unwrap_or(0) as usize;

                // 4 quadrants of the 16x16 metatile: TL(0), TR(1), BL(2), BR(3)
                for q in 0..4usize {
                    let tile_lo = tileset[q * 0x100 + mt] as u16;
                    let attr = tileset[0x400 + q * 0x100 + mt] as u16;
                    let tile_idx = tile_lo | ((attr & 0x03) << 8);
                    let pal = (attr >> 2) & 0x07;
                    let prio = (attr >> 5) & 0x01;
                    let hflip = (attr >> 6) & 0x01;
                    let vflip = (attr >> 7) & 0x01;
                    let entry = (tile_idx & 0x03FF)
                        | (pal << 10)
                        | (prio << 13)
                        | (hflip << 14)
                        | (vflip << 15);
                    let tx = ((origin_mx + mx) & 15) * 2 + (q & 1);
                    let ty = ((origin_my + my) & 15) * 2 + (q >> 1);
                    ppu.vram[(vram_map_base as usize) + ty * 32 + tx] = entry;
                    tiles_written += 1;
                    if prio != 0 {
                        high_prio += 1;
                    }
                }
            }
        }
        (tiles_written, high_prio)
    }

    pub fn tick(&mut self) -> (bool, bool) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
        // Advance real ROM BG1/BG2 animated tile bank counters on even frames (`TfrBGAnimGfx` in `reset.asm:332`)
        if (self.frame_counter & 1) == 0 {
            if let Some(ref set) = self.bg12_anim_set {
                for (i, slot) in set.slots.iter().enumerate().take(8) {
                    self.bg12_anim_counters[i] = self.bg12_anim_counters[i].wrapping_add(slot.speed);
                }
            }
        }
        // `CalcScrollPos` (field/map.asm:2155) adds the event scroll speed to the BG2 position every frame.
        self.bg2_event_scroll[0] += self.bg2_event_speed[0];
        self.bg2_event_scroll[1] += self.bg2_event_speed[1];
        let mut fade_finished = false;
        let target_accum = self.fade_target.min(15) << 4;
        if self.fade_accum != target_accum {
            let step = self.fade_speed.max(1);
            if self.fade_accum < target_accum {
                self.fade_accum = self.fade_accum.saturating_add(step).min(target_accum);
            } else {
                self.fade_accum = self.fade_accum.saturating_sub(step).max(target_accum);
            }
            self.fade_level = self.fade_accum >> 4;
            if self.fade_accum == target_accum {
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
            // Exact `scroll_task_open` (`opening.asm:435`): dec $41 / dec $27 every 4th frame
            if (self.mode7_march.frame & 3) == 0 {
                self.mode7_march.m7_center_y = self.mode7_march.m7_center_y.wrapping_sub(1);
                self.mode7_march.scroll_y = self.mode7_march.scroll_y.wrapping_sub(1);
            }
            // Exact `ArmorMoveTask` (`opening.asm:243-286`): armors march north into formation
            let targets = [0x5Ai16, 0x28, 0x2D];
            let delays = [1u32, 10, 7];
            for i in 0..3 {
                if self.mode7_march.frame >= delays[i] && self.mode7_march.armor_y[i] > targets[i] && (self.mode7_march.frame & 1) == 0 {
                    self.mode7_march.armor_y[i] -= 1;
                }
            }
            let total = self.mode7_march.intro_frames + self.mode7_march.march_frames;
            if self.mode7_march.fade_out_remaining > 0 {
                self.mode7_march.fade_out_remaining -= 1;
                if self.mode7_march.fade_out_remaining == 0 {
                    self.mode7_march.active = false;
                    mode7_finished = true;
                }
            } else if self.mode7_march.frame >= total {
                self.mode7_march.fade_out_remaining = 15;
            }
        }

        (fade_finished, mode7_finished)
    }

    pub fn render(&mut self, rom: &Rom, ppu: &mut SPpu, fb: &mut [u8], actors: &[EventActor]) {
        ppu.clear_oam();
        ppu.clear_hdma();

        if self.mode7_march.active || self.world_map.active {
            self.render_mode7(rom, ppu, fb);
            return;
        }

        ppu.bg_mode = 1;
        ppu.bg3_top_priority = true;
        ppu.obj_chr_base = VRAM_OBJ_CHR;
        // Real SNES field OAM uses 8x8 small sprites (for 16x24 characters/NPCs) and 16x16 large sprites (for 32x32 Magitek Armor).
        ppu.obj_small_size = 8;
        ppu.obj_large_size = 16;

        ppu.bg[0].map_base = VRAM_BG1_MAP;
        ppu.bg[0].chr_base = VRAM_BG12_CHR;
        (ppu.bg[0].hofs, ppu.bg[0].vofs) = self.bg1_registers();

        ppu.bg[1].map_base = VRAM_BG2_MAP;
        ppu.bg[1].chr_base = VRAM_BG12_CHR;
        (ppu.bg[1].hofs, ppu.bg[1].vofs) = self.bg2_registers();

        // Stream visible 16x16 metatiles into 32x32 VRAM ring buffers when scroll origin changes (`UpdateBG1`/`UpdateBG2`)
        if !self.bg1_layout.is_empty() && self.bg1_tileset.len() >= 0x800 {
            let ox1 = ppu.bg[0].hofs.div_euclid(16).rem_euclid(self.bg1_width_tiles.max(1) as i32) as usize;
            let oy1 = ppu.bg[0].vofs.div_euclid(16).rem_euclid(self.bg1_height_tiles.max(1) as i32) as usize;
            if self.last_bg1_origin != Some((ox1, oy1)) {
                Self::upload_bg_layer_from_rom(
                    ppu,
                    VRAM_BG1_MAP,
                    &self.bg1_layout,
                    &self.bg1_tileset,
                    self.bg1_width_tiles,
                    self.bg1_height_tiles,
                    ox1,
                    oy1,
                );
                self.last_bg1_origin = Some((ox1, oy1));
            }
        }
        if self.bg2_enabled && !self.bg2_layout.is_empty() && self.bg2_tileset.len() >= 0x800 {
            let ox2 = ppu.bg[1].hofs.div_euclid(16).rem_euclid(self.bg2_width_tiles.max(1) as i32) as usize;
            let oy2 = ppu.bg[1].vofs.div_euclid(16).rem_euclid(self.bg2_height_tiles.max(1) as i32) as usize;
            if self.last_bg2_origin != Some((ox2, oy2)) {
                Self::upload_bg_layer_from_rom(
                    ppu,
                    VRAM_BG2_MAP,
                    &self.bg2_layout,
                    &self.bg2_tileset,
                    self.bg2_width_tiles,
                    self.bg2_height_tiles,
                    ox2,
                    oy2,
                );
                self.last_bg2_origin = Some((ox2, oy2));
            }
        }

        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;

        // Refresh real ROM animated BG1/BG2 tile banks in VRAM `$2800..$2A00` (`TfrBGAnimGfx`)
        if self.bg12_anim_id != 0 {
            self.upload_bg_anim_tiles(rom, ppu);
        }

        // Exact SNES FF6 field HDMA top/bottom overscan blanking (0..7, 215..224)
        // and Window 1 horizontal overscan mask ($2126 = 0x08, $2127 = 0xF7)
        for y in 0..7 {
            ppu.hdma[y].brightness = Some(0);
        }
        for y in 7..215 {
            ppu.hdma[y].window_clip = Some((8, 247));
        }
        for y in 215..224 {
            ppu.hdma[y].brightness = Some(0);
        }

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

        // Populate OAM sprites using real ROM `MapSpriteGfx` (16x24) or `vehicle.4bpp` (32x32 Magitek Armor)
        let mut oam_idx = 0usize;
        let veh_gfx = read_vehicle_gfx(rom).ok();
        let mut veh_uploaded = false;
        let mut actor_slot = 0u16;
        let mut party_actor_drawn = false;
        for actor in actors.iter().filter(|a| a.visible && a.id < 0x30).take(16) {
            let (sx, sy) = self.obj_screen_pos(actor.x, actor.y);
            if sx > -24 && sx < SCREEN_WIDTH as i16 + 24 && sy > -24 && sy < SCREEN_HEIGHT as i16 + 24 {
                if actor.id == 0 {
                    party_actor_drawn = true;
                }
                let veh_kind = (actor.vehicle >> 5) & 3;
                let in_magitek = veh_kind == 2 || actor.vehicle == 2;
                if in_magitek {
                    // 32x32 Magitek Armor (`vehicle.4bpp`, palette 7) + 16x16 rider sprite on top (`obj.asm:1581-1758`)
                    if oam_idx + 8 <= 128 {
                        if let Some(veh) = veh_gfx {
                            if !veh_uploaded {
                                let len = veh.len().min(0x2000);
                                ppu.upload_vram_bytes(VRAM_OBJ_CHR, &veh[..len]);
                                veh_uploaded = true;
                            }
                            // DrawMagitek (field/obj.asm:1688-1707): the frame comes from the x position
                            // while the object moves horizontally and from the y position otherwise;
                            // frame = (pos >> 3) & 3 and the rider is one line lower on odd frames.
                            let anim_pos = if actor.step_dx != 0.0 { actor.x } else { actor.y };
                            let walk_frame = (((anim_pos.floor() as i32 & 0xFF) >> 3) & 3) as u8;
                            let bob = (walk_frame & 1) as i16;
                            // Draw 16x16 pilot head+shoulders first (lower OAM index = higher priority on SNES)
                            let (rider_pose, rider_hflip) = field_walk_pose_id(actor.facing & 3, 0);
                            let rider_tile_base = 0x170u16 + actor_slot * 8;
                            if let Ok(pose_tiles) =
                                ff6_rom::battle::decode_battle_char_pose(rom, actor.sprite_id.min(23), rider_pose)
                            {
                                for (t, bytes) in pose_tiles.iter().enumerate() {
                                    ppu.upload_vram_bytes(
                                        VRAM_OBJ_CHR + (rider_tile_base + t as u16) * 16,
                                        bytes,
                                    );
                                }
                                let rider_layout = if rider_hflip {
                                    [(3, 0, 0), (2, 8, 0), (5, 0, 8), (4, 8, 8)]
                                } else {
                                    [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8)]
                                };
                                for (t, ox, oy) in rider_layout {
                                    ppu.oam[oam_idx] = OamEntry {
                                        x: sx + ox,
                                        y: sy - 30 + bob + oy,
                                        tile: rider_tile_base + t,
                                        palette: actor.palette & 7,
                                        priority: 2,
                                        hflip: rider_hflip,
                                        vflip: false,
                                        large: false,
                                        visible: true,
                                    };
                                    oam_idx += 1;
                                }
                                actor_slot = actor_slot.saturating_add(1);
                            }
                            let quads = magitek_quads(actor.facing & 3, walk_frame);
                            for (tile, hflip, ox, oy) in quads {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: sx - 8 + ox,
                                    y: sy - 24 + oy,
                                    tile,
                                    palette: 7, // Exact `DrawMagitek` palette 7 (`$2FAC` bits 11-9 = 7)
                                    priority: 2,
                                    hflip,
                                    vflip: false,
                                    large: true,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                        }
                    }
                } else if oam_idx + 6 <= 128 {
                    let walk_step = ((actor.x.abs() + actor.y.abs()) as u32 / 6) as u8;
                    let (pose_id, hflip) = field_walk_pose_id(actor.facing & 3, walk_step);
                    let tile_base = 0x170u16 + actor_slot * 8;
                    if actor.sprite_id < 24 {
                        if let Ok(pose_tiles) = ff6_rom::battle::decode_battle_char_pose(rom, actor.sprite_id, pose_id) {
                            for (t, bytes) in pose_tiles.iter().enumerate() {
                                ppu.upload_vram_bytes(VRAM_OBJ_CHR + (tile_base + t as u16) * 16, bytes);
                            }
                            let layout = if hflip {
                                [(3, 0, 0), (2, 8, 0), (5, 0, 8), (4, 8, 8), (7, 0, 16), (6, 8, 16)]
                            } else {
                                [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8), (6, 0, 16), (7, 8, 16)]
                            };
                            for (t, ox, oy) in layout {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: sx + ox,
                                    y: (sy - 16) + oy,
                                    tile: tile_base + t,
                                    palette: actor.palette & 7,
                                    priority: 2,
                                    hflip,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                            actor_slot = actor_slot.saturating_add(1);
                        }
                    } else if let Ok(raw) = ff6_rom::field::read_map_sprite_gfx(rom, actor.sprite_id, 6) {
                        if raw.len() >= 6 * 32 {
                            ppu.upload_vram_bytes(VRAM_OBJ_CHR + tile_base * 16, &raw[..6 * 32]);
                            let layout = if hflip {
                                [(1, 0, 0), (0, 8, 0), (3, 0, 8), (2, 8, 8), (5, 0, 16), (4, 8, 16)]
                            } else {
                                [(0, 0, 0), (1, 8, 0), (2, 0, 8), (3, 8, 8), (4, 0, 16), (5, 8, 16)]
                            };
                            for (t, ox, oy) in layout {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: sx + ox,
                                    y: (sy - 16) + oy,
                                    tile: tile_base + t,
                                    palette: actor.palette & 7,
                                    priority: 2,
                                    hflip,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                            actor_slot = actor_slot.saturating_add(1);
                        }
                    }
                }
            }
        }
        // Always draw the interactive party leader when the player has control (even after battle or map transitions).
        if !self.event_cutscene_active && self.fade_level > 0 && !party_actor_drawn {
            let (sx, sy) = self.obj_screen_pos(self.party_x, self.party_y);
            if self.party_in_magitek {
                if let Some(veh) = veh_gfx {
                    if !veh_uploaded {
                        let len = veh.len().min(0x2000);
                        ppu.upload_vram_bytes(VRAM_OBJ_CHR, &veh[..len]);
                        veh_uploaded = true;
                    }
                    let walk_frame = (((self.party_x.abs() + self.party_y.abs()) as u32 / 8) & 3) as u8;
                    let bob = (walk_frame & 1) as i16;
                    // Draw Terra (pilot 0) 16x16 upper body on top of the Magitek Armor cockpit
                    let (rider_pose, rider_hflip) = field_walk_pose_id(self.party_facing & 3, 0);
                    if let Ok(pose_tiles) = ff6_rom::battle::decode_battle_char_pose(rom, 0, rider_pose) {
                        let tile_base = 0x100u16;
                        for (t, bytes) in pose_tiles.iter().enumerate() {
                            ppu.upload_vram_bytes(VRAM_OBJ_CHR + (tile_base + t as u16) * 16, bytes);
                        }
                        let rider_layout = if rider_hflip {
                            [(3, 0, 0), (2, 8, 0), (5, 0, 8), (4, 8, 8)]
                        } else {
                            [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8)]
                        };
                        for (t, ox, oy) in rider_layout {
                            if oam_idx < 128 {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: (sx + ox).clamp(-16, 256),
                                    y: (sy - 30 + bob + oy).clamp(-16, 224),
                                    tile: tile_base + t,
                                    palette: 2, // Terra field sprite palette (green hair + purple cloak)
                                    priority: 2,
                                    hflip: rider_hflip,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                        }
                    }
                    let quads = magitek_quads(self.party_facing & 3, walk_frame);
                    for (tile, hflip, ox, oy) in quads {
                        if oam_idx < 128 {
                            ppu.oam[oam_idx] = OamEntry {
                                x: (sx - 8 + ox).clamp(-16, 256),
                                y: (sy - 24 + oy).clamp(-16, 224),
                                tile,
                                palette: 7, // Exact `DrawMagitek` palette 7
                                priority: 2,
                                hflip,
                                vflip: false,
                                large: true,
                                visible: true,
                            };
                            oam_idx += 1;
                        }
                    }
                }
            } else {
                let walk_step = ((self.party_x.abs() + self.party_y.abs()) as u32 / 6) as u8;
                let (pose_id, hflip) = field_walk_pose_id(self.party_facing, walk_step);
                if let Ok(pose_tiles) = ff6_rom::battle::decode_battle_char_pose(rom, 0, pose_id) {
                    let tile_base = 0x100u16;
                    for (t, bytes) in pose_tiles.iter().enumerate() {
                        ppu.upload_vram_bytes(VRAM_OBJ_CHR + (tile_base + t as u16) * 16, bytes);
                    }
                    let bx = sx;
                    let by = sy - 16;
                    let layout = if hflip {
                        [(3, 0, 0), (2, 8, 0), (5, 0, 8), (4, 8, 8), (7, 0, 16), (6, 8, 16)]
                    } else {
                        [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8), (6, 0, 16), (7, 8, 16)]
                    };
                    for (t, ox, oy) in layout {
                        ppu.oam[oam_idx] = OamEntry {
                            x: bx + ox,
                            y: by + oy,
                            tile: tile_base + t,
                            palette: 0,
                            priority: 2,
                            hflip,
                            vflip: false,
                            large: false,
                            visible: true,
                        };
                        oam_idx += 1;
                    }
                }
            }
        }
        // Render real ROM map NPCs (`MapNpcPtrs`, $C4/1A10) filtered by real ROM `InitNPCSwitch` ($C0/E0A0).
        // Suppress map NPCs during the Map 20 opening narration pan so no townsperson peeks behind the prologue text.
        if self.fade_level > 0 && !(self.map_id == 20 && self.event_cutscene_active) {
            let _ = veh_uploaded;
            let init_npc_switches = rom.hirom_slice(0xC0_E0A0, 128).ok();
            for (npc_i, npc) in self.npcs.iter().take(12).enumerate() {
                if oam_idx + 6 > 128 || (npc.x == 0 && npc.y == 0) {
                    continue;
                }
                if let Some(sw) = init_npc_switches {
                    let bit = npc.switch_bit as usize;
                    if bit < 1024 && (sw[bit >> 3] & (1u8 << (bit & 7))) == 0 {
                        continue;
                    }
                }
                let (sx, sy) = self.obj_screen_pos(npc.x as f32 * 16.0, npc.y as f32 * 16.0);
                if sx > -16 && sx < SCREEN_WIDTH as i16 + 16 && sy > -16 && sy < SCREEN_HEIGHT as i16 + 16 {
                    let (pose_id, hflip) = field_walk_pose_id(npc.facing & 3, 0);
                    let tile_base = 0x108u16 + (npc_i as u16) * 8;
                    if npc.sprite_id < 24 {
                        if let Ok(pose_tiles) = ff6_rom::battle::decode_battle_char_pose(rom, npc.sprite_id, pose_id) {
                            for (t, bytes) in pose_tiles.iter().enumerate() {
                                ppu.upload_vram_bytes(VRAM_OBJ_CHR + (tile_base + t as u16) * 16, bytes);
                            }
                            let layout = if hflip {
                                [(3, 0, 0), (2, 8, 0), (5, 0, 8), (4, 8, 8), (7, 0, 16), (6, 8, 16)]
                            } else {
                                [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8), (6, 0, 16), (7, 8, 16)]
                            };
                            for (t, ox, oy) in layout {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: sx + ox,
                                    y: (sy - 16) + oy,
                                    tile: tile_base + t,
                                    palette: npc.palette & 7,
                                    priority: 2,
                                    hflip,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                        }
                    } else if let Ok(raw) = ff6_rom::field::read_map_sprite_gfx(rom, npc.sprite_id, 6) {
                        if raw.len() >= 6 * 32 {
                            ppu.upload_vram_bytes(VRAM_OBJ_CHR + tile_base * 16, &raw[..6 * 32]);
                            let layout = if hflip {
                                [(1, 0, 0), (0, 8, 0), (3, 0, 8), (2, 8, 8), (5, 0, 16), (4, 8, 16)]
                            } else {
                                [(0, 0, 0), (1, 8, 0), (2, 0, 8), (3, 8, 8), (4, 0, 16), (5, 8, 16)]
                            };
                            for (t, ox, oy) in layout {
                                ppu.oam[oam_idx] = OamEntry {
                                    x: sx + ox,
                                    y: (sy - 16) + oy,
                                    tile: tile_base + t,
                                    palette: npc.palette & 7,
                                    priority: 2,
                                    hflip,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_idx += 1;
                            }
                        }
                    }
                }
            }
        }

        // Clear and draw BG3 dialog / caption text using real ROM `small_font.en.2bpp`
        clear_bg3(ppu);
        let saved_bg3_pal = [ppu.cgram[1], ppu.cgram[2], ppu.cgram[3]];
        if let Some(dlg) = &self.dialog {
            let row_start: usize = if dlg.bottom_window { 21 } else { 10 };
            let wrap_width = if dlg.bottom_window { 28 } else { 30 };
            let pages = split_dialog_pages(&dlg.text);
            let page_raw = pages.get(dlg.page_idx).map(|s| s.as_str()).unwrap_or("");
            let formatted = format_dialog_for_display(page_raw, wrap_width, &self.char_names);
            let visible: String = formatted.chars().take(dlg.revealed_chars).collect();
            // Always ensure crisp white text (color 3) with black outline (color 1) for both captions and dialog
            ppu.cgram[1] = 0x0000;
            ppu.cgram[3] = 0x7FFF;
            if dlg.bottom_window && self.fade_level > 0 {
                ppu.cgram[2] = 0x4800; // FF6 royal blue window backdrop
                // Upload opaque royal-blue-backed copy of `small_font.en.2bpp` at BG3 tiles 0x80..0xFF
                // (replaces transparent color 0 with color 2 so ZERO map pixels bleed behind dialog letters)
                if let Ok(font) = rom.hirom_slice(ff6_rom::codec::text::SMALL_FONT_EN_GFX_ADDR, 0x0800) {
                    let mut opaque_font = [0u8; 0x0800];
                    for i in (0..0x0800).step_by(2) {
                        let p0 = font[i];
                        let p1 = font[i + 1];
                        let transparent = !(p0 | p1);
                        opaque_font[i] = p0;
                        opaque_font[i + 1] = p1 | transparent; // transparent (0) -> color 2 (plane1=1, plane0=0)
                    }
                    ppu.upload_vram_bytes(VRAM_BG3_CHR + 0x80 * 8, &opaque_font);
                }
                // Upload real ROM `WindowGfx` (`$ED/0000`, style 0 tiles 0,16,17,19,20,21,24,25,27) converted to 2bpp onto BG3
                if let Ok(border_tiles) = ff6_rom::field::decode_window_border_2bpp(rom, 0, 2, 1, 3) {
                    for (i, tile) in border_tiles.iter().enumerate() {
                        ppu.upload_vram_bytes(VRAM_BG3_CHR + (0xF4 + i as u16) * 8, tile);
                    }
                }
                let map_base = VRAM_BG3_MAP as usize;
                let y_from = row_start.saturating_sub(1);
                let y_to = (row_start + 5).min(26);
                // Derive the dialog window HDMA gradient directly from ROM `WindowPal` (`$ED/1C00`) style 0
                let wpal0 = ff6_rom::field::read_window_pal(rom, 0).unwrap_or([0; 16]);
                let base_r = ((wpal0[6] & 0x1F) as i32 + 6).clamp(0, 31);
                let base_g = (((wpal0[6] >> 5) & 0x1F) as i32 + 6).clamp(0, 31);
                let base_b = (((wpal0[6] >> 10) & 0x1F) as i32 + 5).clamp(0, 31);
                let min_b = (((wpal0[7] >> 10) & 0x1F) as i32 - 11).clamp(0, 31);
                let grad_top = y_from * 8;
                let grad_bot = ((y_to + 1) * 8).min(SCREEN_HEIGHT);
                for y in grad_top..grad_bot {
                    let step = (y.saturating_sub(grad_top + 2) / 3) as i32;
                    let r = (base_r - step).clamp(0, base_r) as u16;
                    let g = (base_g - step).clamp(0, base_g) as u16;
                    let b = (base_b - step).clamp(min_b, base_b) as u16;
                    ppu.hdma[y].cgram_write = Some((2, r | (g << 5) | (b << 10)));
                }
                for y in y_from..=y_to {
                    for x in 1..31usize {
                        let tid: u16 = if y == y_from && x == 1 {
                            0x00F5 // TL
                        } else if y == y_from && x == 30 {
                            0x00F7 // TR
                        } else if y == y_to && x == 1 {
                            0x00FA // BL
                        } else if y == y_to && x == 30 {
                            0x00FC // BR
                        } else if y == y_from {
                            0x00F6 // Top
                        } else if y == y_to {
                            0x00FB // Bottom
                        } else if x == 1 {
                            0x00F8 // Left
                        } else if x == 30 {
                            0x00F9 // Right
                        } else {
                            0x00F4 // Interior fill
                        };
                        ppu.vram[map_base + y * 32 + x] = 0x2000 | tid;
                    }
                }
                // Rasterize proportional 12px VWF dialog text from ROM `LargeFontGfx` ($C4/90C0) + `FontWidthTbl` ($C4/8FC0)
                // directly into BG3 2bpp tiles 0x00..=0x8B (28x5 tiles = 224x40 px), matching SNES `DrawDlgText`.
                render_vwf_dialog_to_bg3(rom, ppu, 2, row_start, &visible, 2, 1, 3);
            } else {
                // Prologue/caption overlay without window frame: proportional VWF on transparent background
                render_vwf_dialog_to_bg3(rom, ppu, 2, row_start, &visible, 0, 1, 3);
            }
        }

        ppu.render_frame(fb);
        ppu.cgram[1] = saved_bg3_pal[0];
        ppu.cgram[2] = saved_bg3_pal[1];
        ppu.cgram[3] = saved_bg3_pal[2];
    }

    fn render_mode7(&self, rom: &Rom, ppu: &mut SPpu, fb: &mut [u8]) {
        ppu.bg_mode = 7;
        ppu.tm = LAYER_BG1 | LAYER_OBJ;
        if self.mode7_march.active {
            // Exact `OpeningState_00` `CreateFadePalTask` (`opening.asm:218-243`):
            // fades each 5-bit BGR555 channel from BlackPal up to target_cgram via clamped subtraction.
            ppu.brightness = if self.mode7_march.fade_out_remaining > 0 {
                self.mode7_march.fade_out_remaining.min(15)
            } else {
                15
            };
            let intro = self.mode7_march.intro_frames.max(1);
            let sub5: i32 = if self.mode7_march.frame < intro {
                // During OpeningState_00 (0..202), fade from sub=31 down to sub=0
                ((intro - self.mode7_march.frame) * 31 / intro) as i32
            } else {
                0
            };
            if self.mode7_march.target_cgram.len() == 256 {
                for (i, &c) in self.mode7_march.target_cgram.iter().enumerate() {
                    let r = ((c & 0x1F) as i32 - sub5).max(0) as u16;
                    let g = (((c >> 5) & 0x1F) as i32 - sub5).max(0) as u16;
                    let b = (((c >> 10) & 0x1F) as i32 - sub5).max(0) as u16;
                    ppu.cgram[i] = r | (g << 5) | (b << 10);
                }
            }
            ppu.obj_chr_base = 0x6400; // LoadOpeningGfx: Magitek armor OBJ tiles at VRAM $6400
            let horizon_y = self.mode7_march.horizon_y;
            let cx = self.mode7_march.m7_center_x;
            let cy = self.mode7_march.m7_center_y;
            let vofs = self.mode7_march.scroll_y;
            // Exact Mode 7 perspective HDMA (`InitOpeningMode7Vars` + `UpdateMode7Vars_ext`)
            ppu.mode7 = Mode7State {
                a: 512,
                b: 0,
                c: 0,
                d: 512,
                center_x: cx,
                center_y: cy,
                hofs: cx - 128,
                vofs,
                sel: 0,
            };
            // Exact `InitOpeningHDMA` (`OpeningBGModeHDMATbl`: scanlines 0..horizon_y = Mode 1 Narshe sky/mountains,
            // scanlines horizon_y..224 = Mode 7 snowfield + `OpeningFixedColorHDMATbl` $7E/5C23 fog!)
            ppu.bg_mode = 1;
            ppu.bg3_top_priority = true;
            ppu.tm = LAYER_BG1 | LAYER_BG2 | LAYER_OBJ;
            ppu.bg[0].map_base = 0x7C00;
            ppu.bg[0].chr_base = 0x4000;
            ppu.bg[0].hofs = 0;
            ppu.bg[0].vofs = 0;
            ppu.bg[1].map_base = 0x7000;
            ppu.bg[1].chr_base = 0x4000;
            ppu.bg[1].hofs = 0;
            ppu.bg[1].vofs = 0;
            ppu.color_math.add_subscreen = false;
            ppu.color_math.subtract = true;
            ppu.color_math.half = false;
            ppu.color_math.enable_mask = LAYER_BG1;
            for y in 0..SCREEN_HEIGHT {
                if y < horizon_y {
                    ppu.hdma[y] = ScanlineHdma {
                        bg_mode: Some(1),
                        fixed_color: Some((0, 0, 0)),
                        ..Default::default()
                    };
                } else {
                    let dy = (y - horizon_y + 12) as i32;
                    let scale = (16384 / dy).clamp(96, 1536) as i16;
                    let fog = self.mode7_march.fixed_color_fog.get(y).copied().unwrap_or(0);
                    ppu.hdma[y] = ScanlineHdma {
                        bg_mode: Some(7),
                        mode7: Some(Mode7State {
                            a: scale,
                            b: 0,
                            c: 0,
                            d: scale,
                            center_x: cx,
                            center_y: cy,
                            hofs: cx - 128,
                            vofs: vofs.wrapping_add((y as i16) - (horizon_y as i16)),
                            sel: 0,
                        }),
                        fixed_color: Some((fog, fog, fog)),
                        ..Default::default()
                    };
                }
            }
            // Exact Magitek Armor OAM positions (`$39/$3A/$3B` = `$68, $48, $78`; `$3C/$3D/$3E` = `armor_y`)
            let armor_x = [0x68i16, 0x48, 0x78];
            for i in 0..3 {
                ppu.oam[i] = OamEntry {
                    x: armor_x[i],
                    y: self.mode7_march.armor_y[i],
                    tile: (i as u16) * 2,
                    palette: 0, // OpeningArmorPal at CGRAM $80..$8F
                    priority: 3,
                    hflip: false,
                    vflip: false,
                    large: true,
                    visible: true,
                };
            }
        } else if self.world_map.active {
            ppu.brightness = 15;
            ppu.obj_chr_base = VRAM_OBJ_CHR;
            let scroll_x = self.world_map.x as i16;
            let scroll_y = self.world_map.y as i16;
            let alt = self.world_map.altitude.clamp(0.0, 48.0);
            let horizon_y = (48.0 + alt * 0.5) as usize;
            let rad = self.world_map.heading_deg.to_radians();
            let cos_h = rad.cos();
            let sin_h = rad.sin();
            ppu.mode7 = Mode7State {
                a: (256.0 * cos_h) as i16,
                b: (256.0 * -sin_h) as i16,
                c: (256.0 * sin_h) as i16,
                d: (256.0 * cos_h) as i16,
                center_x: scroll_x,
                center_y: scroll_y,
                hofs: scroll_x,
                vofs: scroll_y,
                sel: 0,
            };
            // WoB crisp blue sky vs WoR apocalyptic crimson-amber sky horizon gradient
            let alt_scale_num = 4096.0 + alt * 48.0;
            for y in 0..SCREEN_HEIGHT {
                let sky_col = if y < horizon_y {
                    let t = (y * 255) / horizon_y.max(1);
                    if self.world_map.world_of_ruin {
                        Some(((96 + (t / 2)).min(255) as u8, (32 + (t / 4)).min(255) as u8, (24 + (t / 6)).min(255) as u8))
                    } else {
                        Some(((32 + (t / 3)).min(255) as u8, (88 + (t / 2)).min(255) as u8, (184 + (t / 4)).min(255) as u8))
                    }
                } else {
                    None
                };
                let depth = (y.saturating_sub(horizon_y) + 16) as f32;
                let scale = (alt_scale_num / depth).clamp(64.0, 1024.0);
                ppu.hdma[y] = ScanlineHdma {
                    fixed_color: sky_col,
                    mode7: Some(Mode7State {
                        a: (scale * cos_h) as i16,
                        b: (scale * -sin_h) as i16,
                        c: (scale * sin_h) as i16,
                        d: (scale * cos_h) as i16,
                        center_x: scroll_x,
                        center_y: scroll_y,
                        hofs: scroll_x,
                        vofs: scroll_y.wrapping_add(y as i16),
                        sel: 0,
                    }),
                    ..Default::default()
                };
            }
            let choco_frame = (((self.world_map.x.abs() + self.world_map.y.abs()) as u32) & 3) as u16;
            let sprite_y = if self.world_map.in_airship {
                (112.0 - alt * 0.45) as i16
            } else {
                112
            };
            ppu.oam[0] = OamEntry {
                x: 120,
                y: sprite_y,
                tile: if self.world_map.on_chocobo { 128 + choco_frame * 2 } else { 0 },
                palette: if self.world_map.world_of_ruin && self.world_map.in_airship { 1 } else { 0 },
                priority: 3,
                hflip: false,
                vflip: false,
                large: true,
                visible: true,
            };
        }

        ppu.render_frame(fb);
        // Composite real ROM Mode 7 opening credits (`CutsceneProg` $7E/5D47 + `OpeningFontPal` $7E/6400)
        // using ROM `LargeFontGfx` with authentic 15-frame fade-in/out (starts at frame 240, preserving frame-205 golden).
        if self.mode7_march.active {
            if let Some(credit) = self.mode7_march.opening_credit_line() {
                let phase = (self.mode7_march.frame - 240) % 90;
                let alpha = if phase < 15 {
                    (phase as f32) / 15.0
                } else if phase >= 75 {
                    ((90 - phase) as f32) / 15.0
                } else {
                    1.0
                };
                if alpha > 0.01 {
                    let bgr_to_rgb = |c: u16| -> (u8, u8, u8) {
                        let r = (((c & 0x1F) * 255) / 31) as u8;
                        let g = ((((c >> 5) & 0x1F) * 255) / 31) as u8;
                        let b = ((((c >> 10) & 0x1F) * 255) / 31) as u8;
                        (r, g, b)
                    };
                    let name_fg = bgr_to_rgb(if self.mode7_march.font_pal[1] != 0 {
                        self.mode7_march.font_pal[1]
                    } else {
                        0x7FFF
                    });
                    let name_sh = bgr_to_rgb(self.mode7_march.font_pal[3]);
                    let role_fg = bgr_to_rgb(if self.mode7_march.font_pal[5] != 0 {
                        self.mode7_march.font_pal[5]
                    } else {
                        0x739C
                    });
                    let role_sh = bgr_to_rgb(self.mode7_march.font_pal[7]);
                    if let Some((role, name)) = credit.split_once(": ") {
                        composite_vwf_centered(rom, fb, &role.to_ascii_lowercase(), 26, role_fg, role_sh, alpha);
                        composite_vwf_centered(rom, fb, name, 42, name_fg, name_sh, alpha);
                    } else {
                        composite_vwf_centered(rom, fb, credit, 34, name_fg, name_sh, alpha);
                    }
                }
            }
        }
    }
}

/// Rasterize proportional 12px VWF text from ROM `LargeFontGfx` ($C4/90C0) + `FontWidthTbl` ($C4/8FC0)
/// into a 28x5 tile (224x40 px) BG3 2bpp canvas at tiles `0x00..=0x8B`.
fn render_vwf_dialog_to_bg3(
    rom: &Rom,
    ppu: &mut SPpu,
    col_start: usize,
    row_start: usize,
    text: &str,
    bg_idx: u8,
    shadow_idx: u8,
    fg_idx: u8,
) {
    const COLS: usize = 28;
    const ROWS: usize = 5;
    const W: usize = COLS * 8;
    const H: usize = ROWS * 8;
    let mut canvas = vec![bg_idx; W * H];

    // Measure & wrap lines by exact ROM pixel width (<= 220px per line, up to 3 lines at 13px pitch)
    let mut lines: Vec<String> = Vec::new();
    for raw_line in text.split('\n') {
        let mut cur = String::new();
        let mut cur_w = 0usize;
        for word in raw_line.split(' ') {
            let word_w: usize = word
                .chars()
                .map(|ch| {
                    ff6_rom::codec::text::large_font_code(ch)
                        .and_then(|c| ff6_rom::codec::text::decode_large_font_glyph(rom, c).ok())
                        .map(|g| g.width.max(3) as usize)
                        .unwrap_or(5)
                })
                .sum();
            let space_w = if cur.is_empty() { 0 } else { 4 };
            if !cur.is_empty() && cur_w + space_w + word_w > W - 4 {
                lines.push(cur);
                cur = word.to_string();
                cur_w = word_w;
            } else {
                if !cur.is_empty() {
                    cur.push(' ');
                    cur_w += 4;
                }
                cur.push_str(word);
                cur_w += word_w;
            }
        }
        lines.push(cur);
    }

    for (li, line) in lines.iter().take(3).enumerate() {
        let mut pen_x = 2usize;
        let base_y = 2 + li * 12;
        for ch in line.chars() {
            if ch == ' ' {
                pen_x += 4;
                continue;
            }
            let Some(code) = ff6_rom::codec::text::large_font_code(ch) else {
                pen_x += 4;
                continue;
            };
            let Ok(glyph) = ff6_rom::codec::text::decode_large_font_glyph(rom, code) else {
                continue;
            };
            let adv = glyph.width.max(3) as usize;
            if pen_x + adv > W {
                break;
            }
            // Drop shadow (+1, +1)
            for gy in 0..11usize {
                let row_bits = glyph.rows[gy];
                let sy = base_y + gy + 1;
                if sy >= H {
                    continue;
                }
                for gx in 0..16usize {
                    if (row_bits & (0x8000 >> gx)) != 0 {
                        let sx = pen_x + gx + 1;
                        if sx < W {
                            canvas[sy * W + sx] = shadow_idx;
                        }
                    }
                }
            }
            // Foreground
            for gy in 0..11usize {
                let row_bits = glyph.rows[gy];
                let py = base_y + gy;
                if py >= H {
                    continue;
                }
                for gx in 0..16usize {
                    if (row_bits & (0x8000 >> gx)) != 0 {
                        let px = pen_x + gx;
                        if px < W {
                            canvas[py * W + px] = fg_idx;
                        }
                    }
                }
            }
            pen_x += adv;
        }
    }

    // Pack 224x40 canvas into 140 SNES 2bpp tiles and upload to VRAM_BG3_CHR tiles 0x00..=0x8B
    let map_base = VRAM_BG3_MAP as usize;
    for tr in 0..ROWS {
        for tc in 0..COLS {
            let tid = (tr * COLS + tc) as u16;
            let mut tile = [0u8; 16];
            for py in 0..8usize {
                let mut p0 = 0u8;
                let mut p1 = 0u8;
                for px in 0..8usize {
                    let v = canvas[(tr * 8 + py) * W + (tc * 8 + px)];
                    let bit = 7 - px;
                    if (v & 1) != 0 {
                        p0 |= 1 << bit;
                    }
                    if (v & 2) != 0 {
                        p1 |= 1 << bit;
                    }
                }
                tile[py * 2] = p0;
                tile[py * 2 + 1] = p1;
            }
            ppu.upload_vram_bytes(VRAM_BG3_CHR + tid * 8, &tile);
            let dst_y = row_start + tr;
            let dst_x = col_start + tc;
            if dst_y < 28 && dst_x < 32 {
                ppu.vram[map_base + dst_y * 32 + dst_x] = 0x2000 | tid;
            }
        }
    }
}

/// Composite centered ROM `LargeFontGfx` text with alpha fade directly onto RGBA8888 framebuffer.
fn composite_vwf_centered(
    rom: &Rom,
    fb: &mut [u8],
    text: &str,
    base_y: usize,
    fg: (u8, u8, u8),
    sh: (u8, u8, u8),
    alpha: f32,
) {
    let glyphs: Vec<(Option<ff6_rom::codec::text::LargeFontGlyph>, usize)> = text
        .chars()
        .map(|ch| {
            if ch == ' ' {
                (None, 5)
            } else if let Some(code) = ff6_rom::codec::text::large_font_code(ch) {
                if let Ok(g) = ff6_rom::codec::text::decode_large_font_glyph(rom, code) {
                    let w = g.width.max(3) as usize;
                    (Some(g), w)
                } else {
                    (None, 4)
                }
            } else {
                (None, 4)
            }
        })
        .collect();
    let total_w: usize = glyphs.iter().map(|(_, w)| *w).sum();
    let mut pen_x = SCREEN_WIDTH.saturating_sub(total_w) / 2;
    let blend = |fb: &mut [u8], x: usize, y: usize, col: (u8, u8, u8)| {
        if x >= SCREEN_WIDTH || y >= SCREEN_HEIGHT {
            return;
        }
        let idx = (y * SCREEN_WIDTH + x) * 4;
        if idx + 3 >= fb.len() {
            return;
        }
        let inv = 1.0 - alpha;
        fb[idx] = (fb[idx] as f32 * inv + col.0 as f32 * alpha) as u8;
        fb[idx + 1] = (fb[idx + 1] as f32 * inv + col.1 as f32 * alpha) as u8;
        fb[idx + 2] = (fb[idx + 2] as f32 * inv + col.2 as f32 * alpha) as u8;
        fb[idx + 3] = 255;
    };
    for (glyph_opt, adv) in glyphs {
        if let Some(g) = glyph_opt {
            for gy in 0..11usize {
                let row_bits = g.rows[gy];
                for gx in 0..16usize {
                    if (row_bits & (0x8000 >> gx)) != 0 {
                        blend(fb, pen_x + gx + 1, base_y + gy + 1, sh);
                    }
                }
            }
            for gy in 0..11usize {
                let row_bits = g.rows[gy];
                for gx in 0..16usize {
                    if (row_bits & (0x8000 >> gx)) != 0 {
                        blend(fb, pen_x + gx, base_y + gy, fg);
                    }
                }
            }
        }
        pen_x += adv;
    }
}

/// Map field facing (`0=up, 1=right, 2=down, 3=left`) and walk-cycle step (`0..3`)
/// to the exact `_c2c745` (`$C2/C745`) pose ID and horizontal-flip flag.
pub fn field_walk_pose_id(facing: u8, walk_step: u8) -> (u8, bool) {
    let phase = match walk_step & 3 {
        1 => 1,
        3 => 2,
        _ => 0,
    };
    match facing & 3 {
        0 => (14 + phase, false), // WALKING_UP_1..3
        1 => (4 + phase, true),   // WALKING_FORWARD_1..3 flipped right
        2 => (1 + phase, false),  // WALKING_DOWN_1..3
        _ => (4 + phase, false),  // WALKING_FORWARD_1..3 facing left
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

/// Strip FF6 dialog control tags (`{n}`, `{tab:N}`, `{wait:N}`, `{page}`, `{pause}`, `{terra}`, etc.)
/// into clean display lines wrapped on word boundaries at `max_width` columns.
/// Split a decoded FF6 dialog string on real `{page}` opcodes into individual pages.
pub fn split_dialog_pages(raw: &str) -> Vec<String> {
    let pages: Vec<String> = raw
        .split("{page}")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if pages.is_empty() {
        vec![String::new()]
    } else {
        pages
    }
}

pub fn format_dialog_for_display(raw: &str, max_width: usize, char_names: &[String]) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let resolve_char = |cid: usize, default: &str| -> String {
        char_names
            .get(cid)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| default.to_string())
    };
    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '}' {
                    break;
                }
                tag.push(tc);
            }
            match tag.as_str() {
                "n" => cleaned.push('\n'),
                "terra" => cleaned.push_str(&resolve_char(0, "TERRA")),
                "locke" => cleaned.push_str(&resolve_char(1, "LOCKE")),
                "cyan" => cleaned.push_str(&resolve_char(2, "CYAN")),
                "shadow" => cleaned.push_str(&resolve_char(3, "SHADOW")),
                "edgar" => cleaned.push_str(&resolve_char(4, "EDGAR")),
                "sabin" => cleaned.push_str(&resolve_char(5, "SABIN")),
                "celes" => cleaned.push_str(&resolve_char(6, "CELES")),
                "strago" => cleaned.push_str(&resolve_char(7, "STRAGO")),
                "relm" => cleaned.push_str(&resolve_char(8, "RELM")),
                "setzer" => cleaned.push_str(&resolve_char(9, "SETZER")),
                "mog" => cleaned.push_str(&resolve_char(10, "MOG")),
                "gau" => cleaned.push_str(&resolve_char(11, "GAU")),
                "gogo" => cleaned.push_str(&resolve_char(12, "GOGO")),
                "umaro" => cleaned.push_str(&resolve_char(13, "UMARO")),
                _ => {
                    // Strip {wait:...}, {tab:...}, {page}, {pause}, {choice}, {ctrl:...}, etc.
                }
            }
        } else {
            cleaned.push(ch);
        }
    }

    let cleaned = cleaned
        .trim()
        .trim_end_matches('"')
        .trim_end()
        .replace("  ", " ")
        .replace("  ", " ");
    // Reflow soft single `{n}` line breaks (authored for FF6's proportional VWF width) into continuous
    // paragraphs before word-wrapping to `max_width`, while preserving speaker headers (`NAME:`) and blank lines.
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();
    for raw_line in cleaned.split('\n') {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
            continue;
        }
        let is_speaker_header = trimmed.ends_with(':') && trimmed.len() <= 14;
        let starts_with_speaker = trimmed
            .find(':')
            .map(|idx| idx >= 2 && idx <= 12 && trimmed[..idx].chars().all(|c| c.is_ascii_uppercase() || c == ' '))
            .unwrap_or(false);
        if is_speaker_header {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
            paragraphs.push(trimmed.to_string());
        } else if starts_with_speaker {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
            current.push_str(trimmed);
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(trimmed);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }

    let mut out = String::with_capacity(cleaned.len());
    for (pi, para) in paragraphs.iter().enumerate() {
        if pi > 0 {
            out.push('\n');
        }
        let mut col = 0usize;
        for word in para.split_whitespace() {
            let wlen = word.chars().count();
            if col > 0 && col + 1 + wlen > max_width {
                out.push('\n');
                col = 0;
            } else if col > 0 {
                out.push(' ');
                col += 1;
            }
            out.push_str(word);
            col += wlen;
        }
    }
    out
}

/// Draw text onto BG3 tilemap using real ROM `small_font.en.2bpp` tiles (`$C4/87C0`).
pub fn draw_bg3_text_box(ppu: &mut SPpu, x0: usize, y0: usize, width: usize, text: &str) {
    draw_bg3_text_box_offset(ppu, x0, y0, width, text, 0);
}

/// Draw text onto BG3 tilemap with an optional tile bank offset (e.g. `0x80` for opaque-blue dialog font).
pub fn draw_bg3_text_box_offset(ppu: &mut SPpu, x0: usize, y0: usize, width: usize, text: &str, tile_offset: u16) {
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
                ppu.vram[base + cy * 32 + cx] = ((tile_idx as u16) + tile_offset) | (1 << 13);
            }
        }
        cx += 1;
    }
}

/// Exact SNES `DrawMagitek` 2x2 16x16 OAM tile formation (`reference/ff6disasm/src/field/obj.asm:1733-1758`).
/// Returns `[(tile, hflip, dx, dy); 4]` for `(facing & 3)` in `{0=Up, 1=Right, 2=Down, 3=Left}` and `walk_frame & 3`.
fn magitek_quads(facing: u8, walk_frame: u8) -> [(u16, bool, i16, i16); 4] {
    const TL: [[u16; 4]; 4] = [
        [0x2FAC, 0x2FC0, 0x2FAC, 0x2FC4], // Up
        [0x6FCA, 0x6FE2, 0x6FCA, 0x6FEA], // Right
        [0x2FA0, 0x2FA4, 0x2FA0, 0x2FA8], // Down
        [0x2FC8, 0x2FE0, 0x2FC8, 0x2FE8], // Left
    ];
    const TR: [[u16; 4]; 4] = [
        [0x6FAC, 0x6FC4, 0x6FAC, 0x6FC0], // Up
        [0x6FC8, 0x6FE0, 0x6FC8, 0x6FE8], // Right
        [0x6FA0, 0x6FA8, 0x6FA0, 0x6FA4], // Down
        [0x2FCA, 0x2FE2, 0x2FCA, 0x2FEA], // Left
    ];
    const BL: [[u16; 4]; 4] = [
        [0x2FAE, 0x2FC2, 0x2FAE, 0x2FC6], // Up
        [0x6FCE, 0x6FE6, 0x6FCE, 0x6FEE], // Right
        [0x2FA2, 0x2FA6, 0x2FA2, 0x2FAA], // Down
        [0x2FCC, 0x2FE4, 0x2FCC, 0x2FEC], // Left
    ];
    const BR: [[u16; 4]; 4] = [
        [0x6FAE, 0x6FC6, 0x6FAE, 0x6FC2], // Up
        [0x6FCC, 0x6FE4, 0x6FCC, 0x6FEC], // Right
        [0x6FA2, 0x6FAA, 0x6FA2, 0x6FA6], // Down
        [0x2FCE, 0x2FE6, 0x2FCE, 0x2FEE], // Left
    ];
    let d = (facing & 3) as usize;
    let f = (walk_frame & 3) as usize;
    let decode = |w: u16, ox: i16, oy: i16| (((w & 0xFF).saturating_sub(0x20)), (w & 0x4000) != 0, ox, oy);
    [
        decode(TL[d][f], 0, 0),
        decode(TR[d][f], 16, 0),
        decode(BL[d][f], 0, 16),
        decode(BR[d][f], 16, 16),
    ]
}
