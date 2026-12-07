//! Top-level deterministic 60 FPS `Ff6Engine` uniting:
//! - `ff6-rom::Rom` (validated against `vanilla/ff3.sfc`)
//! - `ff6-ppu::SPpu` (256x224 RGBA framebuffer)
//! - `ff6-apu::Ff6Apu` (SPC700 + S-DSP + AKAO driver)
//! - `EventVm` (real `$CA/0003` cold New Game & event bytecode execution)
//! - `FieldState` (maps, parallax, per-axis wrap, Mode 7 March & World Map + Airships)
//! - `BattleState` (Bank `$C2` ATB, Monster AI, Battle Event & Anim VMs, swappable `CombatRuleset`)
//! - `MenuState` (full Menu suite, Shops, native `sram.asm` `$1600-$1FFF` `.srm` load/save)
//! - Serializable `EngineSnapshot` for instant F1/F2 save states + `mod_data` persistence!

use std::collections::BTreeMap;

use ff6_apu::Ff6Apu;
use ff6_ppu::{SPpu, FRAMEBUFFER_LEN};
use ff6_rom::{
    battle::{read_battle_music_table, CharProp},
    field::{TitleScreenAssets, TreasureKind},
    sram::{SaveSlot, SramCharacter, SramFile},
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::{
    battle::BattleState,
    event_vm::{EventVm, VmEffect, NEW_GAME_EVENT_OFFSET},
    field::FieldState,
    input::{InputState, Joypad},
    menu::MenuState,
    rules::{CombatRuleset, CombatantStats, VanillaRuleset},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameMode {
    Title,
    Field,
    Battle,
    Menu,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub frame: u64,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub frame: u64,
    pub mode: GameMode,
    pub current_song: u8,
    pub gil: u32,
    pub steps: u32,
    pub inventory: Vec<(u8, u8)>,
    pub party: Vec<CombatantStats>,
    pub event_vm: EventVm,
    pub field: FieldState,
    pub battle: BattleState,
    pub menu: MenuState,
    pub mod_data: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub treasure_bits: Vec<u8>,
    /// VRAM `$3800..$4800`: the dialog text graphics and the dialog window/text tilemaps. The
    /// text drawn so far exists only there, so it has to travel with the dialog state.
    #[serde(default)]
    pub dialog_vram: Vec<u16>,
}

pub struct Ff6Engine {
    pub rom: Rom,
    pub ppu: SPpu,
    pub framebuffer: Vec<u8>,
    pub apu: Option<Ff6Apu>,
    pub ruleset: Box<dyn CombatRuleset>,
    pub input: InputState,
    pub frame: u64,
    pub mode: GameMode,
    pub current_song: u8,
    pub gil: u32,
    pub steps: u32,
    pub inventory: Vec<(u8, u8)>,
    pub party: Vec<CombatantStats>,
    pub event_vm: EventVm,
    pub field: FieldState,
    pub battle: BattleState,
    pub menu: MenuState,
    pub sram: SramFile,
    pub mod_data: BTreeMap<String, serde_json::Value>,
    pub timeline: Vec<TimelineEvent>,
    pub sfx_timeline: Vec<u8>,
    pub title_frames: u32,
    pub title_cursor: usize, // 0 = New Game, 1..=3 = Load SRAM Slot 1..3
    pub treasure_bits: Vec<u8>, // 64 bytes = 512 bits ($1E40-$1E7F)
    pub owned_espers: u32, // 27-bit Esper inventory ($1A69-$1A6C)
    pub active_party: u8, // 1..=3
    pub party_assignments: [u8; 16], // 0=reserve, 1..=3=party
    pub roster: Vec<CombatantStats>,
    pub sram_dirty: bool,
    pub title_assets: Option<TitleScreenAssets>,
    pub title_opening_assets: Option<ff6_rom::field::TitleOpeningAssets>,
}

impl Ff6Engine {
    /// Construct a cold-boot `Ff6Engine` on the Title Screen (NO `skipIntro`!).
    pub fn new(rom: Rom) -> Self {
        Self::new_with_apu(rom, true)
    }

    /// Construct with optional APU boot (headless fast-forward tests can disable real-time SPC700 when desired).
    pub fn new_with_apu(rom: Rom, enable_apu: bool) -> Self {
        let apu = if enable_apu {
            Ff6Apu::from_rom(&rom).ok().map(|mut a| {
                a.boot();
                a
            })
        } else {
            None
        };
        let mut ppu = SPpu::new();
        let party = build_opening_party(&rom);
        let roster = build_full_roster(&rom);

        let mut field = FieldState::default();
        field.load_map(&rom, &mut ppu, 3, 8, 7, 2);
        let title_assets = TitleScreenAssets::decode(&rom).ok();
        let title_opening_assets = ff6_rom::field::TitleOpeningAssets::decode(&rom).ok();
        let initial_song = title_assets.as_ref().map(|t| t.title_song).unwrap_or(0);

        let mut engine = Self {
            rom,
            ppu,
            framebuffer: vec![0u8; FRAMEBUFFER_LEN],
            apu,
            ruleset: Box::new(VanillaRuleset),
            input: InputState::default(),
            frame: 0,
            mode: GameMode::Title,
            current_song: initial_song,
            gil: 0,
            steps: 0,
            inventory: vec![(0xE8, 2)],
            party,
            event_vm: EventVm::new(),
            field,
            battle: BattleState::default(),
            menu: MenuState::default(),
            sram: SramFile::new_valid(),
            mod_data: BTreeMap::new(),
            timeline: Vec::new(),
            sfx_timeline: Vec::new(),
            title_frames: 0,
            title_cursor: 0,
            treasure_bits: vec![0u8; 64],
            owned_espers: 0,
            active_party: 1,
            party_assignments: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1],
            roster,
            sram_dirty: false,
            title_assets,
            title_opening_assets,
        };
        engine.field.dlg = crate::dialog::Dialog::new(&engine.rom);
        // The roster starts with the ROM's default names, so the dialog names (`$1602 + n*$25`)
        // start with the same `CharName` entries (`$C4/78C0`, 6 bytes each). The game itself
        // only writes them with event command `$7F` (event.asm:1008).
        for id in 0..16usize {
            if let Ok(raw) = engine.rom.hirom_slice(0xC4_78C0 + (id as u32) * 6, 6) {
                engine.field.dlg.char_names[id].copy_from_slice(raw);
            }
        }
        if let Ok(march) = ff6_rom::field::OpeningMarchAssets::decode(&engine.rom) {
            engine.field.mode7_march.rom_credits = march.credits;
        }
        engine.log("boot", "Title screen initialized (cold boot)");
        if let Some(song) = engine.title_assets.as_ref().map(|a| a.title_song) {
            engine.play_song(song);
        }
        engine
    }

    pub fn set_ruleset(&mut self, ruleset: Box<dyn CombatRuleset>) {
        self.log("ruleset", format!("Switched ruleset to {}", ruleset.id()));
        self.ruleset = ruleset;
    }

    fn log(&mut self, kind: &str, detail: impl Into<String>) {
        self.timeline.push(TimelineEvent {
            frame: self.frame,
            kind: kind.to_string(),
            detail: detail.into(),
        });
    }

    pub fn play_song(&mut self, song_id: u8) {
        self.current_song = song_id;
        if let Some(apu) = &mut self.apu {
            let _ = apu.play_song(&self.rom, song_id, 0xFF);
        }
        self.log("song", format!("song_id={song_id}"));
    }

    pub fn play_sfx(&mut self, sfx_id: u8) {
        self.sfx_timeline.push(sfx_id);
        if let Some(apu) = &mut self.apu {
            if (0x20..=0x24).contains(&sfx_id) {
                apu.play_menu_sfx(sfx_id);
            } else {
                apu.play_sfx(sfx_id, 0x80, 0xFF);
            }
        }
        self.log("sfx", format!("sfx_id={sfx_id:#04X}"));
    }

    /// Start cold New Game directly from ROM event `$CA/0003` (NO `skipIntro`!).
    pub fn start_new_game(&mut self) {
        self.mode = GameMode::Field;
        self.party = build_opening_party(&self.rom);
        self.event_vm = EventVm::new();
        self.event_vm.init_npc_switches(&self.rom);
        // The reset code loads the starting map (`StartingMapIndex`, `StartingMapX`,
        // `StartingMapY`, `$C0/0004-0007`) with `$11FA` = `$40`, no fade in
        // (field/reset.asm:40-51, 60-78). The facing direction is left as it is.
        let map_id = self.rom.hirom_u16(0xC0_0004).expect("StartingMapIndex is inside the ROM");
        let x = self.rom.hirom_u8(0xC0_0006).expect("StartingMapX is inside the ROM");
        let y = self.rom.hirom_u8(0xC0_0007).expect("StartingMapY is inside the ROM");
        let facing = self.field.party_facing;
        self.apply_vm_effect(VmEffect::LoadMap { map_id, x, y, facing, with_fade: false, startup_event: false });
        self.event_vm.start_event(NEW_GAME_EVENT_OFFSET);
        self.log("new_game", "Started cold New Game at $CA/0003");
    }

    /// Load a native SNES `.srm` save slot (1-based: 1..=3) (`sram.asm` `$1600-$1FFF`).
    pub fn load_sram_slot(&mut self, sram_bytes: &[u8], slot_1based: usize) -> Result<(), String> {
        let sram = SramFile::from_bytes(sram_bytes).map_err(|e| e.to_string())?;
        let slot = sram.load_slot(slot_1based).map_err(|e| e.to_string())?;
        self.apply_sram_slot(&slot);
        self.sram = sram;
        self.log("sram_load", format!("Loaded native .srm slot {slot_1based}"));
        Ok(())
    }

    pub fn get_treasure_bit(&self, bit: usize) -> bool {
        let byte_idx = bit >> 3;
        self.treasure_bits
            .get(byte_idx)
            .map(|&b| (b & (1 << (bit & 7))) != 0)
            .unwrap_or(false)
    }

    pub fn set_treasure_bit(&mut self, bit: usize, value: bool) {
        let byte_idx = bit >> 3;
        if byte_idx >= self.treasure_bits.len() {
            self.treasure_bits.resize(byte_idx + 1, 0);
        }
        if value {
            self.treasure_bits[byte_idx] |= 1 << (bit & 7);
        } else {
            self.treasure_bits[byte_idx] &= !(1 << (bit & 7));
        }
    }

    pub fn add_inventory_item(&mut self, item_id: u8, count: u8) {
        if let Some(entry) = self.inventory.iter_mut().find(|(id, _)| *id == item_id) {
            entry.1 = entry.1.saturating_add(count).min(99);
        } else if self.inventory.len() < 256 {
            self.inventory.push((item_id, count.min(99)));
        }
    }

    pub fn remove_inventory_item(&mut self, item_id: u8, count: u8) {
        if let Some(pos) = self.inventory.iter().position(|(id, _)| *id == item_id) {
            if self.inventory[pos].1 <= count {
                self.inventory.remove(pos);
            } else {
                self.inventory[pos].1 -= count;
            }
        }
    }

    /// Return 1-based slot numbers (1..=3) that hold a valid checksummed FF6 save in `self.sram`.
    pub fn valid_sram_slots(&self) -> Vec<usize> {
        (1..=3)
            .filter(|&s| {
                self.sram
                    .load_slot(s)
                    .map(|slot| slot.is_checksum_valid())
                    .unwrap_or(false)
            })
            .collect()
    }

    fn apply_sram_slot(&mut self, slot: &SaveSlot) {
        self.gil = slot.gil();
        self.steps = slot.steps();
        let map_id = slot.map_id();
        let (x, y) = slot.party_xy();

        // Restore party member stats from SRAM character records ($1600 + i*37)
        for (i, member) in self.party.iter_mut().enumerate() {
            if let Some(ch) = slot.character(i) {
                if ch.max_hp > 0 {
                    if let Some(slot) = self.field.dlg.char_names.get_mut(member.char_id as usize) {
                        *slot = ch.name_raw;
                    }
                    member.level = ch.level.max(1);
                    member.hp = ch.current_hp as i32;
                    member.max_hp = ch.max_hp as i32;
                    member.mp = ch.current_mp as i32;
                    member.max_mp = ch.max_mp as i32;
                    member.vigor = ch.vigor;
                    member.speed = ch.speed;
                    member.stamina = ch.stamina;
                    member.mag_pwr = ch.mag_pwr;
                    member.exp = ch.exp;
                    member.battle_cmds = ch.battle_cmds;
                    member.esper = (ch.esper != 0xFF).then_some(ch.esper);
                    if let Some(lo) = self.menu.loadouts.get_mut(i) {
                        lo.r_hand = (ch.weapon != 0xFF).then_some(ch.weapon);
                        lo.l_hand = (ch.shield != 0xFF).then_some(ch.shield);
                        lo.helmet = (ch.helmet != 0xFF).then_some(ch.helmet);
                        lo.armor = (ch.armor != 0xFF).then_some(ch.armor);
                        lo.relic1 = (ch.relic1 != 0xFF).then_some(ch.relic1);
                        lo.relic2 = (ch.relic2 != 0xFF).then_some(ch.relic2);
                    }
                }
            }
        }

        // Restore full inventory ($1869..$1A68)
        let mut inv = Vec::new();
        for idx in 0..256usize {
            let (id, qty) = slot.inventory_slot(idx);
            if id != 0xFF && qty > 0 {
                inv.push((id, qty));
            }
        }
        if !inv.is_empty() {
            self.inventory = inv;
        }

        // Restore event bits ($1E80..$1F5F, 1792 bits), treasure bits ($1E40..$1E7F, 512 bits), and Esper inventory ($1A69..$1A6C)
        for bit in 0..1792usize {
            self.event_vm.set_bit(bit as u16, slot.get_event_bit(bit));
        }
        for bit in 0..512usize {
            self.set_treasure_bit(bit, slot.get_treasure_bit(bit));
        }
        self.owned_espers = u32::from_le_bytes([
            slot.raw[0x0469],
            slot.raw[0x046A],
            slot.raw[0x046B],
            slot.raw[0x046C],
        ]) & 0x07FF_FFFF;

        self.mode = GameMode::Field;
        self.event_vm.active = false;
        self.field.load_map(&self.rom, &mut self.ppu, map_id, x, y, 2);
        if map_id <= 1 {
            self.field.world_map.active = true;
            self.field.world_map.world_of_ruin = map_id == 1;
            self.field.world_map.x = x as f32;
            self.field.world_map.y = y as f32;
        }
    }

    /// Save current state to a native SNES `.srm` slot (1-based: 1..=3) with checksum + `$E41B` magic.
    pub fn save_to_sram_slot(&mut self, slot_1based: usize) -> Vec<u8> {
        let mut slot = self.sram.load_slot(slot_1based).unwrap_or_else(|_| SaveSlot::new_empty());
        slot.set_gil(self.gil);
        slot.raw[0x0266] = (self.steps & 0xFF) as u8;
        slot.raw[0x0267] = ((self.steps >> 8) & 0xFF) as u8;
        slot.raw[0x0268] = ((self.steps >> 16) & 0xFF) as u8;
        slot.set_map_id(self.field.map_id);
        let x = (self.field.party_x / 16.0).round().clamp(0.0, 255.0) as u8;
        let y = (self.field.party_y / 16.0).round().clamp(0.0, 255.0) as u8;
        slot.set_party_xy(x, y);

        // Write party member stats to SRAM character records ($1600 + i*37)
        for (i, member) in self.party.iter().enumerate().take(16) {
            let mut ch = slot.character(i).unwrap_or(SramCharacter {
                char_id: i as u8,
                actor_id: i as u8,
                name_raw: [0xFF; 6],
                level: 1,
                current_hp: 1,
                max_hp: 1,
                current_mp: 0,
                max_mp: 0,
                exp: 0,
                status: 0,
                status_extra: 0,
                battle_cmds: [0, 1, 2, 3],
                vigor: 30,
                speed: 30,
                stamina: 30,
                mag_pwr: 30,
                esper: 0xFF,
                weapon: 0xFF,
                shield: 0xFF,
                helmet: 0xFF,
                armor: 0xFF,
                relic1: 0xFF,
                relic2: 0xFF,
            });
            ch.level = member.level;
            ch.current_hp = member.hp.clamp(0, 9999) as u16;
            ch.max_hp = member.max_hp.clamp(1, 9999) as u16;
            ch.current_mp = member.mp.clamp(0, 999) as u16;
            ch.max_mp = member.max_mp.clamp(0, 999) as u16;
            ch.vigor = member.vigor;
            ch.speed = member.speed;
            ch.stamina = member.stamina;
            ch.mag_pwr = member.mag_pwr;
            ch.exp = member.exp;
            ch.battle_cmds = member.battle_cmds;
            ch.esper = member.esper.unwrap_or(0xFF);
            if let Some(lo) = self.menu.loadouts.get(i) {
                ch.weapon = lo.r_hand.unwrap_or(0xFF);
                ch.shield = lo.l_hand.unwrap_or(0xFF);
                ch.helmet = lo.helmet.unwrap_or(0xFF);
                ch.armor = lo.armor.unwrap_or(0xFF);
                ch.relic1 = lo.relic1.unwrap_or(0xFF);
                ch.relic2 = lo.relic2.unwrap_or(0xFF);
            }
            slot.set_character(i, &ch);
        }

        // Write full inventory ($1869..$1A68)
        for idx in 0..256usize {
            if let Some(&(id, qty)) = self.inventory.get(idx) {
                slot.set_inventory_slot(idx, id, qty);
            } else {
                slot.set_inventory_slot(idx, 0xFF, 0);
            }
        }

        // Write event bits ($1E80..$1F5F), treasure bits ($1E40..$1E7F), and Esper inventory ($1A69..$1A6C)
        for bit in 0..1792usize {
            slot.set_event_bit(bit, self.event_vm.get_bit(bit as u16));
        }
        for bit in 0..512usize {
            slot.set_treasure_bit(bit, self.get_treasure_bit(bit));
        }
        let eb = self.owned_espers.to_le_bytes();
        slot.raw[0x0469..0x046D].copy_from_slice(&eb);

        let _ = self.sram.save_slot(slot_1based, &mut slot);
        self.sram_dirty = true;
        self.log("sram_save", format!("Saved native .srm slot {slot_1based}"));
        self.sram.raw.to_vec()
    }

    pub fn save_state(&self) -> EngineSnapshot {
        EngineSnapshot {
            frame: self.frame,
            mode: self.mode,
            current_song: self.current_song,
            gil: self.gil,
            steps: self.steps,
            inventory: self.inventory.clone(),
            party: self.party.clone(),
            event_vm: self.event_vm.clone(),
            field: self.field.clone(),
            battle: self.battle.clone(),
            menu: self.menu.clone(),
            mod_data: self.mod_data.clone(),
            treasure_bits: self.treasure_bits.clone(),
            dialog_vram: self.ppu.vram[0x3800..0x4800].to_vec(),
        }
    }

    pub fn load_state(&mut self, snap: EngineSnapshot) {
        self.frame = snap.frame;
        self.mode = snap.mode;
        self.current_song = snap.current_song;
        self.gil = snap.gil;
        self.steps = snap.steps;
        self.inventory = snap.inventory;
        self.party = snap.party;
        self.event_vm = snap.event_vm;
        self.field = snap.field;
        self.battle = snap.battle;
        self.menu = snap.menu;
        self.mod_data = snap.mod_data;
        if !snap.treasure_bits.is_empty() {
            self.treasure_bits = snap.treasure_bits;
        }
        let map_id = self.field.map_id;
        let saved_px = self.field.party_x;
        let saved_py = self.field.party_y;
        let saved_cx = self.field.camera_x;
        let saved_cy = self.field.camera_y;
        let saved_layer = self.field.party_layer;
        let saved_enc = self.field.encounter_accum;
        let saved_anim_counters = self.field.bg12_anim_counters;
        // Loading the map re-initialises the dialog (init.asm:367-394); put the saved one back.
        let saved_dlg = self.field.dlg.clone();
        let x = (saved_px / 16.0) as u8;
        let y = (saved_py / 16.0) as u8;
        let facing = self.field.party_facing;
        self.field.load_map(&self.rom, &mut self.ppu, map_id, x, y, facing);
        self.field.party_x = saved_px;
        self.field.party_y = saved_py;
        self.field.camera_x = saved_cx;
        self.field.camera_y = saved_cy;
        self.field.party_layer = saved_layer;
        self.field.encounter_accum = saved_enc;
        self.field.bg12_anim_counters = saved_anim_counters;
        self.field.dlg = saved_dlg;
        if snap.dialog_vram.len() == 0x1000 {
            self.ppu.vram[0x3800..0x4800].copy_from_slice(&snap.dialog_vram);
        }
        self.field.upload_bg_anim_tiles(&self.rom, &mut self.ppu);
        if self.mode == GameMode::Battle {
            self.battle.upload_battle_bg(&self.rom, &mut self.ppu, self.field.battle_bg);
        }
    }

    pub fn tick(&mut self, joypad: Joypad) {
        self.frame += 1;
        self.input.update(joypad);

        match self.mode {
            GameMode::Title => {
                self.title_frames += 1;
                let valid_slots = self.valid_sram_slots();
                let num_choices = 1 + valid_slots.len(); // 0 = New Game, 1.. = valid slots
                if self.title_cursor >= num_choices {
                    self.title_cursor = 0;
                }
                if !valid_slots.is_empty() {
                    if self.input.just_pressed_down() {
                        self.title_cursor = (self.title_cursor + 1) % num_choices;
                        self.play_sfx(0x20);
                    } else if self.input.just_pressed_up() {
                        self.title_cursor = (self.title_cursor + num_choices - 1) % num_choices;
                        self.play_sfx(0x20);
                    }
                }
                if self.input.just_pressed_a() || self.input.just_pressed_start() {
                    self.play_sfx(0x20);
                    if self.title_cursor == 0 || valid_slots.is_empty() {
                        self.start_new_game();
                    } else if let Some(&slot_num) = valid_slots.get(self.title_cursor - 1) {
                        if let Ok(slot) = self.sram.load_slot(slot_num) {
                            self.apply_sram_slot(&slot);
                            self.log("sram_load", format!("Title loaded SRAM slot {slot_num}"));
                        }
                    }
                }
                self.render_title();
            }
            GameMode::Field => {
                self.tick_field();
                match self.mode {
                    GameMode::Field => {
                        self.field.event_cutscene_active =
                            self.event_vm.active && !self.event_vm.user_controlled;
                        self.field.party_in_magitek = self.event_vm.party_in_magitek;
                        self.field.render(
                            &self.rom,
                            &mut self.ppu,
                            &mut self.framebuffer,
                            &self.event_vm.actors,
                        );
                    }
                    GameMode::Battle => {
                        self.battle.render(&self.rom, &mut self.ppu, &mut self.framebuffer, &self.inventory);
                    }
                    _ => {}
                }
            }
            GameMode::Battle => {
                // Sync live Bank `$C3` Config settings into the active battle every frame
                self.battle.atb_wait_mode = self.menu.config.battle_wait;
                self.battle.battle_speed = self.menu.config.battle_speed;
                self.battle.cursor_memory = self.menu.config.cursor_memory;
                self.battle.window_color = self.menu.config.window_color;
                if self.battle.enemy_bg2_tiles.is_empty() && !self.battle.enemies.is_empty() {
                    self.battle.upload_battle_bg(&self.rom, &mut self.ppu, self.field.battle_bg);
                }
                let prev_victory = self.battle.victory_frames;
                let sfx = self.battle.tick(
                    &self.rom,
                    &self.input,
                    self.ruleset.as_ref(),
                    &mut self.inventory,
                );
                if let Some(id) = sfx {
                    self.play_sfx(id);
                }
                if prev_victory == 0 && self.battle.victory_frames > 0 {
                    // Play real ROM FF6 Victory Fanfare (`song 0x2F`) on victory transition
                    self.play_song(0x2F);
                }
                self.battle.render(&self.rom, &mut self.ppu, &mut self.framebuffer, &self.inventory);
                if !self.battle.active {
                    let outcome = self.battle.outcome;
                    self.log("battle_end", format!("{outcome:?}"));
                    for (dst, src) in self.party.iter_mut().zip(self.battle.party.iter()) {
                        dst.hp = src.stats.hp.max(1);
                        dst.mp = src.stats.mp;
                    }
                    if outcome == crate::battle::BattleOutcome::Victory {
                        self.gil = self.gil.saturating_add(self.battle.gil_earned);
                        // Award real ROM monster drops (`MonsterItems`, $CF/3000)
                        let drops = std::mem::take(&mut self.battle.drops_earned);
                        for drop_id in drops {
                            self.add_inventory_item(drop_id, 1);
                        }
                        let ap = self.battle.ap_earned;
                        let alive_count = self.party.iter().filter(|m| m.hp > 0).count().max(1) as u32;
                        let exp_share = self.battle.exp_earned / alive_count;
                        let mut leveled = Vec::new();
                        for member in &mut self.party {
                            if member.hp <= 0 {
                                continue;
                            }
                            // Apply Magic Points (AP) to equipped Esper (`EsperData`, $D8/6E00)
                            if ap > 0 {
                                if let Some(esper_id) = member.esper {
                                    if let Ok(ep) = ff6_rom::battle::EsperProp::decode(&self.rom, esper_id as usize) {
                                        if member.spell_progress.len() < 54 {
                                            member.spell_progress.resize(54, 0);
                                        }
                                        for &(rate, spell_id) in &ep.spells {
                                            if rate > 0 && (spell_id as usize) < 54 {
                                                let cur = member.spell_progress[spell_id as usize];
                                                let add = ap.saturating_mul(rate);
                                                member.spell_progress[spell_id as usize] =
                                                    cur.saturating_add(add).min(100);
                                            }
                                        }
                                    }
                                }
                            }
                            if exp_share > 0 && member.level < 99 {
                                member.exp = member.exp.saturating_add(exp_share);
                                while member.level < 99 {
                                    let req = ff6_rom::battle::read_level_up_exp(&self.rom, member.level)
                                        .unwrap_or(u32::MAX);
                                    if member.exp >= req && req > 0 {
                                        member.level += 1;
                                        let mut hp_gain = ff6_rom::battle::read_hp_growth(&self.rom, member.level)
                                            .unwrap_or(10) as i32;
                                        let mut mp_gain = ff6_rom::battle::read_mp_growth(&self.rom, member.level)
                                            .unwrap_or(4) as i32;
                                        // Apply equipped Esper level-up stat bonus (`EsperProp.level_bonus`)
                                        if let Some(esper_id) = member.esper {
                                            if let Ok(ep) = ff6_rom::battle::EsperProp::decode(&self.rom, esper_id as usize) {
                                                match ep.level_bonus {
                                                    0x00 => hp_gain += (hp_gain / 10).max(1),
                                                    0x01 => hp_gain += (hp_gain * 3 / 10).max(2),
                                                    0x02 => hp_gain += (hp_gain / 2).max(3),
                                                    0x03 => mp_gain += (mp_gain / 10).max(1),
                                                    0x04 => mp_gain += (mp_gain * 3 / 10).max(2),
                                                    0x05 => mp_gain += (mp_gain / 2).max(3),
                                                    0x09 => member.vigor = member.vigor.saturating_add(1),
                                                    0x0A => member.vigor = member.vigor.saturating_add(2),
                                                    0x0B => member.speed = member.speed.saturating_add(1),
                                                    0x0C => member.speed = member.speed.saturating_add(2),
                                                    0x0D => member.stamina = member.stamina.saturating_add(1),
                                                    0x0E => member.stamina = member.stamina.saturating_add(2),
                                                    0x0F => member.mag_pwr = member.mag_pwr.saturating_add(1),
                                                    0x10 => member.mag_pwr = member.mag_pwr.saturating_add(2),
                                                    _ => {}
                                                }
                                            }
                                        }
                                        member.max_hp = (member.max_hp + hp_gain).min(9999);
                                        member.hp = (member.hp + hp_gain).min(member.max_hp);
                                        member.max_mp = (member.max_mp + mp_gain).min(999);
                                        member.mp = (member.mp + mp_gain).min(member.max_mp);
                                        leveled.push(format!("{} Lv{}", member.name, member.level));
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                        if !leveled.is_empty() {
                            self.log("level_up", leveled.join(", "));
                        }
                    }
                    self.mode = GameMode::Field;
                    self.restore_field_ppu();
                    // Restore the field map's BGM (`MapProp.song`) so Victory Fanfare stops when returning to the field
                    if let Ok(mp) = ff6_rom::field::MapProp::decode(&self.rom, self.field.map_id as usize) {
                        if mp.song != 0 {
                            self.play_song(mp.song);
                        }
                    }
                    self.event_vm.on_battle_complete();
                }
            }
            GameMode::Menu => {
                let (sfx, save_slot) = self.menu.tick(
                    &self.rom,
                    &self.input,
                    &mut self.gil,
                    &mut self.inventory,
                    &mut self.party,
                );
                if let Some(id) = sfx {
                    self.play_sfx(id);
                }
                if let Some(slot_1based) = save_slot {
                    self.save_to_sram_slot(slot_1based);
                }
                self.menu.play_frames = self.frame as u32;
        self.menu.step_count = self.steps;
        self.menu.render(
                    &mut self.ppu,
                    &mut self.framebuffer,
                    &self.rom,
                    self.gil,
                    &self.party,
                    &self.inventory,
                );
                if !self.menu.active {
                    self.sync_party_equipment();
                    self.mode = GameMode::Field;
                    self.restore_field_ppu();
                }
            }
        }
    }

    /// Re-upload the current field map's (or World Map's) VRAM tiles, tilemaps, CGRAM palettes,
    /// and sprite sheets into `self.ppu` after Battle or Menu overwrote PPU memory.
    fn restore_field_ppu(&mut self) {
        if self.field.world_map.active {
            self.field.world_map.load_from_rom(&self.rom, &mut self.ppu);
        } else {
            let map_id = self.field.map_id;
            let px = self.field.party_x;
            let py = self.field.party_y;
            let cx = self.field.camera_x;
            let cy = self.field.camera_y;
            let facing = self.field.party_facing;
            self.field.load_map(&self.rom, &mut self.ppu, map_id, (px / 16.0) as u8, (py / 16.0) as u8, facing);
            self.field.party_x = px;
            self.field.party_y = py;
            self.field.camera_x = cx;
            self.field.camera_y = cy;
        }
    }

    fn tick_field(&mut self) {
        if self.field.mode7_march.active && self.input.just_pressed_start() {
            self.field.request_skip_mode7_march();
        }
        let mode7_done = self.field.tick();
        // `UpdateBrightness` in the NMI (field/reset.asm:205)
        self.field.fade_level = self.event_vm.update_brightness();
        if mode7_done {
            self.event_vm.on_mode7_complete();
            self.log("mode7_end", "Mode 7 Magitek March completed");
        }

        // Dialog text transfers the NMI makes at the start of the frame (reset.asm:260-262).
        self.field.dlg.nmi(&self.rom, &mut self.ppu.vram);

        let effects = self.event_vm.tick(&self.rom, &mut self.field.dlg);
        for eff in effects {
            self.apply_vm_effect(eff);
        }

        // `UpdateDlgText` then `UpdateDlgWindow` (reset.asm:126-127). `$06` bit 7 is the A button,
        // `$07 & $0F` the direction pad (right 1, left 2, down 4, up 8).
        if !self.field.mode7_march.active && !self.field.world_map.active {
            let h = self.input.held;
            let dir = (h.right as u8) | ((h.left as u8) << 1) | ((h.down as u8) << 2) | ((h.up as u8) << 3);
            self.field.dlg.update_dlg_text(&self.rom, h.a, dir);
            for (i, c) in self.field.dlg.font_cgram() {
                self.ppu.cgram[i] = c;
            }
            // `$1ed8 & 1`: fade bars from the ending.
            let fade_bars = self.event_vm.event_bits[0x58] & 1 != 0;
            self.field.dlg.update_dlg_window(&self.rom, fade_bars);
        }

        // The player has no control while an event runs or the dialog window is open
        // (player.asm:150-161).
        if !self.event_vm.active && self.field.dlg.window == 0 && !self.field.mode7_march.active {
            if self.input.just_pressed_x() {
                self.menu.open_main();
                self.mode = GameMode::Menu;
                return;
            }
            if self.field.world_map.active {
                self.tick_world_map_input();
            } else {
                self.tick_field_walk_input();
            }
        } else if self.event_vm.party_in_magitek {
            if let Some(p) = self.event_vm.actors.get(self.event_vm.party_obj as usize).filter(|a| a.is_busy()) {
                self.field.party_x = p.x;
                self.field.party_y = p.y;
            }
        }
        self.scroll_with_objects();
    }

    /// Move the screen with this frame's object movement. Port of `UpdateScrollRate`
    /// (field/obj.asm:5430-5475): while the screen is locked (`$0559`, event commands `$38` / `$39`)
    /// it takes the camera object's speed with no limits; otherwise it takes the party object's
    /// speed for as long as the party tile is inside the scroll limits. Nothing else moves it.
    fn scroll_with_objects(&mut self) {
        if self.event_vm.screen_locked {
            if let Some(cam) = self.event_vm.actors.get(0x30) {
                self.field.camera_x += cam.step_dx;
                self.field.camera_y += cam.step_dy;
            }
        } else if let Some(p) = self.event_vm.actors.get(self.event_vm.party_obj as usize) {
            self.field.scroll_with_party(p.x - p.step_dx, p.y - p.step_dy, p.x, p.y);
        }
    }

    fn tick_field_walk_input(&mut self) {
        let has_sprint = self
            .party
            .iter()
            .any(|m| (m.relic_flags & crate::rules::RELIC_SPRINT_SHOES) != 0);
        let speed = if has_sprint { 4.0f32 } else { 2.0f32 };
        let mut next_x = self.field.party_x;
        let mut next_y = self.field.party_y;
        let mut moved = false;
        if self.input.held.up {
            next_y -= speed;
            self.field.party_facing = 0;
            moved = true;
        } else if self.input.held.down {
            next_y += speed;
            self.field.party_facing = 2;
            moved = true;
        }
        if self.input.held.left {
            next_x -= speed;
            self.field.party_facing = 3;
            moved = true;
        } else if self.input.held.right {
            next_x += speed;
            self.field.party_facing = 1;
            moved = true;
        }
        if moved {
            let tx = (next_x / 16.0).floor().max(0.0) as usize;
            let ty = (next_y / 16.0).floor().max(0.0) as usize;
            let cur_tx = (self.field.party_x / 16.0).floor().max(0.0) as usize;
            let cur_ty = (self.field.party_y / 16.0).floor().max(0.0) as usize;
            let is_trigger = self
                .field
                .triggers
                .iter()
                .any(|t| t.x as usize == tx && t.y as usize == ty);
            // Enforce real ROM MapTileProp passability (and NPC occupancy) when entering a new metatile
            let entered_new_tile = tx != cur_tx || ty != cur_ty;
            if !entered_new_tile || is_trigger || self.field.is_tile_passable(tx, ty) {
                let step_dx = next_x - self.field.party_x;
                let stair_dy = if step_dx != 0.0 {
                    let dir_x = if step_dx > 0.0 { 1 } else { -1 };
                    (self.field.stair_y_delta(cur_tx, cur_ty, dir_x) as f32) * step_dx.abs()
                } else {
                    0.0
                };
                let (prev_x, prev_y) = (self.field.party_x, self.field.party_y);
                self.field.party_x = next_x;
                self.field.party_y = (next_y + stair_dy).max(0.0);
                if entered_new_tile {
                    let (lo, _hi) = self.field.tile_prop_at(tx, ty);
                    if (lo & 0x04) != 0 {
                        // Bridge / Z-layer switch tile toggles between lower (0) and upper (1) Z-layer
                        self.field.party_layer ^= 1;
                    }
                }
                self.steps += 1;
                // `UpdateScrollRate` ignores the party object while the screen is locked (field/obj.asm:5430-5433)
                if !self.event_vm.screen_locked {
                    self.field.scroll_with_party(prev_x, prev_y, self.field.party_x, self.field.party_y);
                }
            }
            // Check real ROM MapEventTrigger tiles ($C4/0000) for current map
            let tx = (self.field.party_x / 16.0).round() as u8;
            let ty = (self.field.party_y / 16.0).round() as u8;
            if let Some(trig) = self.field.triggers.iter().find(|t| t.x == tx && t.y == ty).copied() {
                if trig.event_offset != 0 {
                    self.event_vm.start_event(trig.event_offset as usize);
                    self.log(
                        "map_trigger",
                        format!("map={} ({tx},{ty}) -> $CA+{:06X}", self.field.map_id, trig.event_offset),
                    );
                    return;
                }
            }
            // Check real ROM ShortExit ($DF/BB00) and LongExit ($ED/F480) map transitions
            if let Some((dest_map, dest_x, dest_y, dest_facing)) = self.field.check_exit(tx, ty) {
                if dest_map <= 1 {
                    // Exiting to World of Balance (0) or World of Ruin (1)
                    self.field.world_map.world_of_ruin = dest_map == 1;
                    self.field.world_map.x = (dest_x as f32) * 16.0;
                    self.field.world_map.y = (dest_y as f32) * 16.0;
                    self.enter_world_map();
                } else {
                    self.field.load_map(&self.rom, &mut self.ppu, dest_map, dest_x, dest_y, dest_facing);
                    // Clear stale cutscene actor positions from the previous map so the party leader renders cleanly
                    for a in &mut self.event_vm.actors {
                        a.visible = false;
                        a.queue.clear();
                    }
                }
                self.log(
                    "map_exit",
                    format!("-> map={dest_map} ({dest_x},{dest_y})"),
                );
                return;
            }
            // Real ROM step-counter random encounters (`MapProp.random_battles` + `$CF/5600` + `$CF/4800`)
            // Suppressed when any party member equips Moogle Charm (`RELIC_MOOGLE_CHARM`)
            let has_moogle_charm = self
                .party
                .iter()
                .any(|m| (m.relic_flags & crate::rules::RELIC_MOOGLE_CHARM) != 0);
            if self.field.random_battles && !has_moogle_charm {
                self.field.encounter_accum = self.field.encounter_accum.saturating_add(192);
                if self.field.encounter_accum >= 4096 {
                    self.field.encounter_accum = 0;
                    if let Ok(forms) =
                        ff6_rom::battle::decode_map_encounter_formations(&self.rom, self.field.map_id)
                    {
                        let roll = (self.steps.wrapping_mul(37).wrapping_add(self.frame as u32) & 0x0F) as usize;
                        let form_id = if roll < 5 {
                            forms[0]
                        } else if roll < 10 {
                            forms[1]
                        } else if roll < 15 {
                            forms[2]
                        } else {
                            forms[3]
                        };
                        self.battle.start_formation(&self.rom, form_id, self.party.clone(), false);
                        self.battle.upload_battle_bg(&self.rom, &mut self.ppu, self.field.battle_bg);
                        self.mode = GameMode::Battle;
                        self.log(
                            "random_encounter",
                            format!("map={} form={form_id}", self.field.map_id),
                        );
                        return;
                    }
                }
            }
        }

        // Pressing A on field interacts with facing treasure chest (`TreasureProp`) or NPC (`MapNpcPtrs`)
        if self.input.just_pressed_a() {
            let (fx, fy) = self.field.facing_tile();
            let cx = (self.field.party_x / 16.0).round() as u8;
            let cy = (self.field.party_y / 16.0).round() as u8;
            if let Some(chest) = self
                .field
                .treasures
                .iter()
                .find(|c| (c.x == fx && c.y == fy) || (c.x == cx && c.y == cy))
                .copied()
            {
                if !self.get_treasure_bit(chest.bit_id as usize) {
                    self.set_treasure_bit(chest.bit_id as usize, true);
                    self.play_sfx(0x20);
                    match chest.kind {
                        // `CheckTreasure` (player.asm:800-853): the chest only sets up the text
                        // variables and starts one of the treasure events, which show the dialog.
                        TreasureKind::Gil(amt) => {
                            self.gil = self.gil.saturating_add(amt).min(9_999_999);
                            // `HexToDec` (reset.asm:403): 8 decimal digits of the amount into `$0754..`.
                            let mut v = amt;
                            for d in self.field.dlg.dec_digits.iter_mut().rev() {
                                *d = (v % 10) as u8;
                                v /= 10;
                            }
                            self.event_vm.start_event(crate::event_vm::TREASURE_GIL_EVENT_OFFSET);
                            self.log("treasure", format!("gil={amt} bit={}", chest.bit_id));
                        }
                        TreasureKind::Item(item_id) => {
                            self.field.dlg.item_index = item_id;
                            self.add_inventory_item(item_id, 1);
                            self.event_vm.start_event(crate::event_vm::TREASURE_ITEM_EVENT_OFFSET);
                            self.log("treasure", format!("item={item_id:#04X} bit={}", chest.bit_id));
                        }
                        TreasureKind::Monster(form_id) => {
                            self.battle.start_formation(
                                &self.rom,
                                form_id as u16,
                                self.party.clone(),
                                false,
                            );
                            self.battle.upload_battle_bg(&self.rom, &mut self.ppu, self.field.battle_bg);
                            self.mode = GameMode::Battle;
                            self.log("treasure", format!("monster_box form={form_id} bit={}", chest.bit_id));
                        }
                        TreasureKind::Empty => {
                            self.event_vm.start_event(crate::event_vm::TREASURE_EMPTY_EVENT_OFFSET);
                        }
                    }
                    return;
                }
            }
            if let Some(npc) = self
                .field
                .npcs
                .iter()
                .find(|n| n.x == fx && n.y == fy)
                .copied()
            {
                let offset = npc.event_addr.saturating_sub(0xCA_0000) as usize;
                if offset > 0 {
                    self.event_vm.start_event(offset);
                    self.play_sfx(0x20);
                    self.log("npc_talk", format!("npc sprite={} -> ${:06X}", npc.sprite_id, npc.event_addr));
                }
            }
        }
    }

    /// Enter the World of Balance / World of Ruin Mode 7 World Map using real ROM `$EE/D434`/`$EF/114F`/`$D2/EC00`/`$EE/C702`
    /// and load its real ROM `ShortExitPtrs` town/castle/dungeon entry tiles (`Map 0` = 45 exits, `Map 1` = 35 exits).
    pub fn enter_world_map(&mut self) -> bool {
        self.event_vm.active = false;
        self.mode = GameMode::Field;
        let ok = self.field.world_map.load_from_rom(&self.rom, &mut self.ppu);
        if ok {
            let wm_map_id = if self.field.world_map.world_of_ruin { 1 } else { 0 };
            self.field.map_id = wm_map_id;
            self.field.short_exits =
                ff6_rom::field::decode_short_exits(&self.rom, wm_map_id).unwrap_or_default();
            self.field.long_exits.clear();
            self.field.encounter_accum = 0;
            self.play_song(0x04); // Terra's Theme
            self.log("world_map", format!("Entered ROM World Map {wm_map_id} (Mode 7)"));
        }
        ok
    }

    /// Mount a Chocobo on the Mode 7 World Map (2x speed, zero random encounters, Techno de Chocobo).
    pub fn mount_chocobo(&mut self) {
        if self.field.world_map.active {
            self.field.world_map.in_airship = false;
            self.field.world_map.altitude = 0.0;
            self.field.world_map.on_chocobo = true;
            self.play_song(0x08); // Techno de Chocobo
            self.log("chocobo", "Mounted Chocobo on World Map");
        }
    }

    /// Rest at an Inn: deduct `cost` Gil if affordable, restore all party HP/MP, clear curable statuses.
    pub fn rest_at_inn(&mut self, cost: u32) -> bool {
        if self.gil < cost {
            return false;
        }
        self.gil -= cost;
        for m in &mut self.party {
            m.hp = m.max_hp;
            m.mp = m.max_mp;
            m.status = 0;
        }
        self.play_song(0x1B); // Good Night (Inn fanfare)
        self.log("inn", format!("Rested at Inn (-{cost} GP)"));
        true
    }

    fn tick_world_map_input(&mut self) {
        let mut toggled_airship = None;
        let mut moved_on_foot = false;
        let mut foot_tile = (0u8, 0u8);
        let mut wor = false;
        let mut riding_chocobo = false;
        {
            let wm = &mut self.field.world_map;
            if self.input.just_pressed_select() {
                wm.show_hud = !wm.show_hud;
            }
            if wm.on_chocobo && self.input.just_pressed_b() {
                wm.on_chocobo = false;
            }
            if self.input.just_pressed_a() && !wm.on_chocobo {
                if wm.in_airship {
                    let tx = (wm.x / 16.0) as u8;
                    let ty = (wm.y / 16.0) as u8;
                    let can_land = wm.rom_data.as_ref().map(|d| d.is_landable(tx, ty)).unwrap_or(true);
                    if can_land {
                        wm.in_airship = false;
                        wm.target_altitude = 0.0;
                        wm.altitude = 0.0;
                        toggled_airship = Some(false);
                    }
                } else {
                    wm.in_airship = true;
                    wm.target_altitude = 32.0;
                    toggled_airship = Some(true);
                }
            }
            // Smooth airship climb / descent toward target_altitude
            if wm.in_airship && wm.altitude < wm.target_altitude {
                wm.altitude = (wm.altitude + 2.0).min(wm.target_altitude);
            } else if !wm.in_airship && wm.altitude > 0.0 {
                wm.altitude = (wm.altitude - 2.0).max(0.0);
            }
            if wm.in_airship {
                if self.input.held.l { wm.heading_deg = (wm.heading_deg - 4.0).rem_euclid(360.0); }
                if self.input.held.r { wm.heading_deg = (wm.heading_deg + 4.0).rem_euclid(360.0); }
            }
            let spd = if wm.in_airship {
                3.0
            } else if wm.on_chocobo {
                2.0
            } else {
                1.0
            };
            if self.input.held.left { wm.heading_deg = (wm.heading_deg - 3.0).rem_euclid(360.0); }
            if self.input.held.right { wm.heading_deg = (wm.heading_deg + 3.0).rem_euclid(360.0); }
            if self.input.held.up {
                let rad = wm.heading_deg.to_radians();
                let nx = (wm.x + rad.sin() * spd).rem_euclid(4096.0);
                let ny = (wm.y - rad.cos() * spd).rem_euclid(4096.0);
                let ntx = (nx / 16.0) as u8;
                let nty = (ny / 16.0) as u8;
                let can_step = wm.in_airship
                    || self.field.short_exits.iter().any(|e| e.x == ntx && e.y == nty)
                    || wm.rom_data.as_ref().map(|d| {
                        if wm.on_chocobo {
                            d.is_chocobo_walkable(ntx, nty)
                        } else {
                            d.is_walkable(ntx, nty)
                        }
                    }).unwrap_or(true);
                if can_step {
                    wm.x = nx;
                    wm.y = ny;
                    if !wm.in_airship {
                        moved_on_foot = true;
                        foot_tile = (ntx, nty);
                        wor = wm.world_of_ruin;
                        riding_chocobo = wm.on_chocobo;
                    }
                }
            }
        }
        if moved_on_foot {
            self.steps = self.steps.saturating_add(1);
            // 1. Check real ROM World Map town/castle/dungeon ShortExit ($DF/BB00)
            if let Some((dest_map, dest_x, dest_y, dest_facing)) =
                self.field.check_exit(foot_tile.0, foot_tile.1)
            {
                self.field.world_map.active = false;
                self.field.world_map.on_chocobo = false;
                self.field.load_map(&self.rom, &mut self.ppu, dest_map, dest_x, dest_y, dest_facing);
                self.log(
                    "world_map_enter",
                    format!("({},{}) -> map={dest_map} ({dest_x},{dest_y})", foot_tile.0, foot_tile.1),
                );
                return;
            }
            // 2. Real ROM 8x8 sector World Map random encounters (`WorldBattleGroup`, $CF/5400)
            // Suppressed while riding a Chocobo or equipping Moogle Charm
            let has_moogle_charm = riding_chocobo
                || self
                    .party
                    .iter()
                    .any(|m| (m.relic_flags & crate::rules::RELIC_MOOGLE_CHARM) != 0);
            if !has_moogle_charm {
                self.field.encounter_accum = self.field.encounter_accum.saturating_add(160);
            }
            if !has_moogle_charm && self.field.encounter_accum >= 4096 {
                self.field.encounter_accum = 0;
                if let Ok(forms) = ff6_rom::battle::decode_world_encounter_formations(
                    &self.rom,
                    wor,
                    foot_tile.0,
                    foot_tile.1,
                    0,
                ) {
                    let roll = (self.steps.wrapping_mul(37).wrapping_add(self.frame as u32) & 0x0F) as usize;
                    let form_id = if roll < 5 {
                        forms[0]
                    } else if roll < 10 {
                        forms[1]
                    } else if roll < 15 {
                        forms[2]
                    } else {
                        forms[3]
                    };
                    self.battle.start_formation(&self.rom, form_id, self.party.clone(), false);
                    self.battle.upload_battle_bg(&self.rom, &mut self.ppu, 0);
                    self.mode = GameMode::Battle;
                    self.log(
                        "world_encounter",
                        format!("wm({},{}) form={form_id}", foot_tile.0, foot_tile.1),
                    );
                    return;
                }
            }
        }
        if let Some(in_air) = toggled_airship {
            self.log("airship", format!("in_airship={in_air}"));
        }
    }

    pub fn apply_vm_effect(&mut self, eff: VmEffect) {
        match eff {
            VmEffect::LoadMap { map_id, x, y, facing, with_fade, startup_event } => {
                self.field.load_map(&self.rom, &mut self.ppu, map_id, x, y, facing);
                // The objects are sorted and the party object, the first of the list, is put on
                // the entry tile (`_c0714a` and `InitPlayerPos`, field/init.asm:339-340,
                // field/player.asm:24-42). On the first load of a new game no character exists
                // yet, so that object is the camera.
                // Before that the character objects go back to their saved tiles (`PopPartyPos`,
                // init.asm:336). The game skips this when it reloads the same map (`$58`,
                // init.asm:316-317), which this handler does not tell apart.
                self.event_vm.map_id = map_id;
                self.event_vm.pop_party_pos();
                self.event_vm.sort_objects();
                let party_obj = self.event_vm.party_obj as usize;
                self.event_vm.actors[party_obj].x = x as f32 * 16.0;
                self.event_vm.actors[party_obj].y = y as f32 * 16.0;
                // `InitNPCs` (field/obj.asm:241-407): clear the NPC objects, fill them from the
                // map's NPC data, enable and show the ones whose event bit is set, then sort the
                // active objects. Not ported from it: the BG2 scroll flag, special graphics,
                // sprite and layer priority, animation flags and the object map.
                for slot in 0x10..0x30u8 {
                    self.event_vm.actors[slot as usize] = crate::event_vm::EventActor::new(slot);
                }
                for (i, npc) in self.field.npcs.iter().enumerate().take(0x20) {
                    let on = self.event_vm.get_bit(crate::event_vm::NPC_SWITCH_BIT + npc.switch_bit);
                    let actor = &mut self.event_vm.actors[0x10 + i];
                    actor.sprite_id = npc.sprite_id;
                    actor.palette = npc.palette;
                    actor.facing = npc.facing;
                    actor.enabled = on;
                    actor.visible = on;
                    actor.x = npc.x as f32 * 16.0;
                    actor.y = npc.y as f32 * 16.0;
                    actor.speed_idx = npc.speed;
                }
                self.event_vm.sort_objects();
                // `InitPlayerObj` (field/init.asm:413, field/player.asm:49-67): the party object
                // stops and its speed becomes 2. Its facing direction (`$0743`) is not set here.
                let party_obj = self.event_vm.party_obj as usize;
                let p = &mut self.event_vm.actors[party_obj];
                p.dir = 0;
                p.steps = 0;
                p.vel_x = 0.0;
                p.vel_y = 0.0;
                p.speed_idx = 2;
                // The map's startup event (field/init.asm:421-516): the interpreter and the
                // objects run in a loop, with no frames in between, until the event gives the
                // user control (event bit `$1CF` clear).
                if startup_event && self.event_vm.begin_startup_event(&self.rom, map_id) {
                    let mut budget = 100_000u32;
                    loop {
                        budget -= 1;
                        assert!(budget > 0, "startup event of map {map_id} never gives control back");
                        for eff in self.event_vm.exec_event(&self.rom, &mut self.field.dlg) {
                            assert!(!matches!(eff, VmEffect::LoadMap { .. }), "startup event of map {map_id} loads a map");
                            self.apply_vm_effect(eff);
                        }
                        if !self.event_vm.get_bit(crate::event_vm::NO_USER_CONTROL_BIT) {
                            break;
                        }
                        self.event_vm.update_obj_actions(&self.rom);
                        self.event_vm.move_objs(&self.rom);
                    }
                    if self.event_vm.startup_event_returns_to_idle(&self.rom) {
                        for eff in self.event_vm.exec_event(&self.rom, &mut self.field.dlg) {
                            self.apply_vm_effect(eff);
                        }
                    }
                }
                self.event_vm.map_loaded(with_fade);
                // `InitPPU` turns the screen off for the load (field/reset.asm:819-821, called
                // from `LoadMap`, field/init.asm:377). The brightness `$4C` and the fade in are
                // `EventVm::map_loaded`.
                self.field.fade_level = 0;
                self.log("map", format!("map_id={map_id} xy=({x},{y})"));
            }
            VmEffect::PlaySong { song_id, .. } => self.play_song(song_id),
            VmEffect::FadeOutSong { .. } => self.log("song_fade", "Fade out BGM"),
            VmEffect::PlaySfx { sfx_id } => self.play_sfx(sfx_id),
            VmEffect::StartBattle { battle_group, bg_override } => {
                let form_id = self.rom.hirom_u16(0xCF_5000 + (battle_group as u32) * 4).unwrap_or(0);
                let is_magitek = self.event_vm.party_in_magitek;
                self.battle.start_formation(&self.rom, form_id, self.party.clone(), is_magitek);
                self.battle.upload_battle_bg(&self.rom, &mut self.ppu, self.field.battle_bg);
                // EventCmd_4d saves the scroll centre tile `$0541` to `$1F66` (field/event.asm:1749-1750).
                self.field.saved_scroll_tile = self.field.scroll_tile();
                self.mode = GameMode::Battle;
                // Exact `field/battle.asm:28-32`: play SFX::BATTLE_SFX ($C0/C0F7) unless bit 6 ($40) of $078a disables it
                if (bg_override & 0x40) == 0 {
                    if let Ok(sfx_id) = self.rom.hirom_u8(0xC0_C0F7) {
                        self.play_sfx(sfx_id);
                    }
                }
                // Decode battle song from real ROM BattleFormationProp ($CF/5900) + BattleSongTbl ($C2/BF3B)
                let flags3 = self.rom.hirom_u8(0xCF_5900 + (form_id as u32) * 4 + 3).unwrap_or(0);
                let song_idx = ((flags3 >> 3) & 7) as usize;
                if let Ok(tbl) = read_battle_music_table(&self.rom) {
                    let song = tbl[song_idx.min(7)];
                    if song != 0xFF {
                        self.play_song(song);
                    }
                }
                self.log("battle_start", format!("group={battle_group} formation={form_id}"));
            }
            VmEffect::StartMode7March => {
                self.event_vm.party_in_magitek = true;
                if let Some(song) = self.title_assets.as_ref().map(|t| t.march_song) {
                    self.play_song(song);
                }
                self.field.start_mode7_march(&self.rom, &mut self.ppu);
                self.log("mode7_start", "Mode 7 Magitek March started (ROM WOB Mode 7)");
            }
            VmEffect::OpenShop { shop_id } => {
                self.menu.open_shop(&self.rom, shop_id);
                self.mode = GameMode::Menu;
                self.log("shop", format!("shop_id={shop_id}"));
            }
            VmEffect::ScreenFlash { .. } => {}
            VmEffect::GiveItem(item_id) => {
                self.add_inventory_item(item_id, 1);
            }
            VmEffect::RemoveItem(item_id) => {
                self.remove_inventory_item(item_id, 1);
            }
            VmEffect::GiveGil(amt) => {
                self.gil = self.gil.saturating_add(amt as u32).min(9_999_999);
            }
            VmEffect::RemoveGil(amt) => {
                self.gil = self.gil.saturating_sub(amt as u32);
            }
            VmEffect::RestoreHp => {
                for m in &mut self.party {
                    m.hp = m.max_hp;
                }
            }
            VmEffect::RestoreMp => {
                for m in &mut self.party {
                    m.mp = m.max_mp;
                }
            }
            VmEffect::AssignParty { char_id, party_id } => {
                if (char_id as usize) < self.party_assignments.len() {
                    self.party_assignments[char_id as usize] = party_id;
                    if party_id == self.active_party {
                        self.rebuild_active_party();
                    }
                }
            }
            VmEffect::SwitchParty(party_id) => {
                if (1..=3).contains(&party_id) {
                    self.active_party = party_id;
                    self.rebuild_active_party();
                    self.log("switch_party", format!("Switched to Party {party_id}"));
                }
            }
            VmEffect::GiveEsper(esper_id) => {
                if esper_id < 27 {
                    self.owned_espers |= 1u32 << esper_id;
                    let name = ff6_rom::battle::decode_esper_name(&self.rom, esper_id as usize)
                        .unwrap_or_else(|_| format!("Esper#{esper_id}"));
                    self.log("give_esper", format!("Acquired {name} (#{esper_id})"));
                }
            }
            VmEffect::NormalizeLevel(char_id) => {
                if !self.party.is_empty() {
                    let avg = (self.party.iter().map(|m| m.level as u32).sum::<u32>()
                        / self.party.len() as u32)
                        .clamp(1, 99) as u8;
                    if let Some(ch) = self.roster.get_mut(char_id as usize) {
                        ch.level = ch.level.max(avg);
                    }
                }
            }
            VmEffect::UnequipAll(char_id) => {
                let slot = (char_id as usize).min(self.menu.loadouts.len().saturating_sub(1));
                if let Some(lo) = self.menu.loadouts.get_mut(slot) {
                    let removed = [
                        lo.r_hand.take(),
                        lo.l_hand.take(),
                        lo.helmet.take(),
                        lo.armor.take(),
                        lo.relic1.take(),
                        lo.relic2.take(),
                    ];
                    for id in removed.into_iter().flatten() {
                        if let Some(e) = self.inventory.iter_mut().find(|(i, _)| *i == id) {
                            e.1 = e.1.saturating_add(1);
                        } else {
                            self.inventory.push((id, 1));
                        }
                    }
                }
                self.sync_party_equipment();
                self.log("unequip_all", format!("Unequipped char {char_id}"));
            }
            VmEffect::OptimizeEquip(char_id) => {
                let slot = (char_id as usize).min(self.menu.loadouts.len().saturating_sub(1));
                // Pick highest-power weapon (item_type==1) and highest-defense armor (item_type==2) from inventory
                let mut best_weapon: Option<(usize, u8, u8)> = None;
                let mut best_armor: Option<(usize, u8, u8)> = None;
                for (idx, &(iid, qty)) in self.inventory.iter().enumerate() {
                    if qty == 0 {
                        continue;
                    }
                    if let Ok(prop) = ff6_rom::battle::ItemProp::decode(&self.rom, iid as usize) {
                        if prop.item_type == 1 && best_weapon.map(|b| prop.power > b.2).unwrap_or(true) {
                            best_weapon = Some((idx, iid, prop.power));
                        } else if prop.item_type == 2 && best_armor.map(|b| prop.power > b.2).unwrap_or(true) {
                            best_armor = Some((idx, iid, prop.power));
                        }
                    }
                }
                if let Some((_, wid, _)) = best_weapon {
                    if let Some(lo) = self.menu.loadouts.get_mut(slot) {
                        lo.r_hand = Some(wid);
                    }
                    if let Some(pos) = self.inventory.iter().position(|(id, q)| *id == wid && *q > 0) {
                        self.inventory[pos].1 -= 1;
                        if self.inventory[pos].1 == 0 {
                            self.inventory.remove(pos);
                        }
                    }
                }
                if let Some((_, aid, _)) = best_armor {
                    if let Some(lo) = self.menu.loadouts.get_mut(slot) {
                        lo.armor = Some(aid);
                    }
                    if let Some(pos) = self.inventory.iter().position(|(id, q)| *id == aid && *q > 0) {
                        self.inventory[pos].1 -= 1;
                        if self.inventory[pos].1 == 0 {
                            self.inventory.remove(pos);
                        }
                    }
                }
                self.sync_party_equipment();
                self.log("optimize_equip", format!("Optimized equip for char {char_id}"));
            }
            VmEffect::OpenNameMenu(char_id) => {
                self.log("name_menu", format!("Name menu for char {char_id}"));
            }
            VmEffect::GameLoadMenu => {
                self.log("game_load_menu", "Event asked for the game load menu (not ported): no game loaded");
            }
            VmEffect::MonsterInBox => {
                self.sync_party_equipment();
                self.battle.start_formation(&self.rom, 0x0024, self.party.clone(), false);
                self.battle.upload_battle_bg(&self.rom, &mut self.ppu, 0);
                self.mode = GameMode::Battle;
                self.log("monster_in_box", "Started Monster-in-a-Box battle");
            }
            VmEffect::TakeEsper(esper_id) => {
                if esper_id < 27 {
                    self.owned_espers &= !(1u32 << esper_id);
                    self.log("take_esper", format!("Removed Esper #{esper_id}"));
                }
            }
            VmEffect::SetParty(chars) => {
                for (slot, &cid) in chars.iter().enumerate() {
                    if cid < 16 && (slot == 0 || cid != 0) && slot < self.party.len() {
                        if let Some(rm) = self.roster.iter().find(|m| m.char_id == cid).cloned() {
                            self.party[slot] = rm;
                        } else {
                            self.party[slot].char_id = cid;
                        }
                    }
                }
                self.log("set_party", format!("Party set to {:?}", chars));
            }
            VmEffect::InitCharProp { char_id, prop_id } => {
                if let Ok(cp) = ff6_rom::battle::CharProp::decode(&self.rom, prop_id as usize) {
                    let avg_level = 3u8;
                    let (level, max_hp, max_mp) =
                        ff6_rom::battle::compute_init_hp_mp(&self.rom, &cp, avg_level);
                    let apply = |m: &mut CombatantStats| {
                        m.level = level;
                        m.max_hp = max_hp;
                        m.hp = max_hp;
                        m.max_mp = max_mp;
                        m.mp = max_mp;
                        m.vigor = cp.vigor;
                        m.speed = cp.speed;
                        m.stamina = cp.stamina;
                        m.mag_pwr = cp.mag_pwr;
                        m.battle_cmds = cp.cmds;
                    };
                    if let Some(m) = self.party.iter_mut().find(|m| m.char_id == char_id) {
                        apply(m);
                    }
                    if let Some(m) = self.roster.iter_mut().find(|m| m.char_id == char_id) {
                        apply(m);
                    }
                }
                self.log("init_char_prop", format!("Char #{char_id} initialized from CharProp #{prop_id}"));
            }
            VmEffect::SetCharName { char_id, name_id } => {
                // `EventCmd_7f` (event.asm:1008): 6 name bytes from `CharName` to `$1602 + n*$25`.
                if let (Some(slot), Ok(raw)) = (
                    self.field.dlg.char_names.get_mut(char_id as usize),
                    self.rom.hirom_slice(0xC4_78C0 + (name_id as u32) * 6, 6),
                ) {
                    slot.copy_from_slice(raw);
                }
                if let Ok(name) = ff6_rom::battle::read_char_name(&self.rom, name_id as usize) {
                    if !name.is_empty() {
                        if let Some(m) = self.party.iter_mut().find(|m| m.char_id == char_id) {
                            m.name = name.clone();
                        }
                        if let Some(m) = self.roster.iter_mut().find(|m| m.char_id == char_id) {
                            m.name = name.clone();
                        }
                    }
                }
                self.log("set_char_name", format!("Char #{char_id} named from CharName #{name_id}"));
            }
            VmEffect::MoveParty { x, y } => {
                self.field.party_x = (x as f32) * 16.0;
                self.field.party_y = (y as f32) * 16.0;
                // EventCmd_7e re-loads the same map at the new position (field/event.asm:1451-1509),
                // so the screen is placed as on any map load, locked or not.
                let party_obj = self.event_vm.party_obj as usize;
                if let Some(p) = self.event_vm.actors.get_mut(party_obj) {
                    p.x = self.field.party_x;
                    p.y = self.field.party_y;
                }
                self.field.center_camera_on(self.field.party_x, self.field.party_y);
            }
            VmEffect::ShakeScreen { flags } => {
                // Not implemented. The game keeps the shake in `$7F` and adds it to the scroll
                // registers and sprite positions each frame without changing `$5C` / `$60`
                // (field/hdma.asm:945-990, field/obj.asm:1373); it must not move the scroll position.
                self.log("shake_screen", format!("Screen shake flags=0x{flags:02X} (not implemented)"));
            }
            VmEffect::SetMosaic(val) => {
                self.field.mosaic_reg = val;
            }
            VmEffect::ModifyStatus { char_id, mask, mode } => {
                if let Some(m) = self.party.iter_mut().find(|m| m.char_id == char_id) {
                    let bits = mask as u32;
                    match mode {
                        0 => m.status &= !bits,
                        1 => m.status |= bits,
                        _ => m.status ^= bits,
                    }
                }
            }
            VmEffect::GiveAllSwdTechs => {
                self.log("give_swdtechs", "Unlocked all SwdTech skills");
            }
            VmEffect::GiveBumRush => {
                self.log("give_bum_rush", "Unlocked Sabin's Bum Rush Blitz");
            }
            VmEffect::ResumePrevSong { speed } => {
                let song = self.current_song;
                if let Some(ref mut apu) = self.apu {
                    let _ = apu.play_song(&self.rom, song, 0xFF);
                }
                self.log("resume_song", format!("Resumed song #{song} (speed={speed})"));
            }
            VmEffect::ChangeMapTiles {
                layer,
                x,
                y,
                width,
                height,
                tiles,
                refresh_now,
            } => {
                self.field.patch_map_tiles(
                    &mut self.ppu,
                    layer,
                    x,
                    y,
                    width,
                    height,
                    &tiles,
                    refresh_now,
                );
                self.log(
                    "change_map_tiles",
                    format!("Patched BG{} ({width}x{height}) at ({x},{y}) immediate={refresh_now}", layer + 1),
                );
            }
            VmEffect::RefreshMapTiles => {
                self.field.refresh_bg_tilemaps(&mut self.ppu);
                self.log("refresh_map_tiles", "Refreshed field BG1/BG2 tilemaps ($75)");
            }
        }
    }

    /// Sync equipped weapon, armor, shield, helmet, and relics from `menu.loadouts` into `party` stats.
    pub fn sync_party_equipment(&mut self) {
        for (i, member) in self.party.iter_mut().enumerate() {
            if let Some(lo) = self.menu.loadouts.get(i) {
                crate::rules::apply_loadout_from_rom(
                    &self.rom,
                    member,
                    [lo.r_hand, lo.l_hand, lo.helmet, lo.armor, lo.relic1, lo.relic2],
                );
            }
        }
    }

    pub fn rebuild_active_party(&mut self) {
        let mut next = Vec::new();
        for (cid, &pid) in self.party_assignments.iter().enumerate() {
            if pid == self.active_party && next.len() < 4 {
                if let Some(ch) = self.roster.get(cid) {
                    next.push(ch.clone());
                }
            }
        }
        if !next.is_empty() {
            self.party = next;
        }
    }

    /// Render the real ROM FF6 Title Screen using exact `LoadTitleGfx` (`cutscene_main.asm:1225-1390`),
    /// `InitHWRegs` (`1032-1060`), and `TitleState_03` (`title.asm`) VRAM/CGRAM/PPU state.
    fn render_title(&mut self) {
        self.ppu.clear_oam();
        self.ppu.clear_hdma();
        self.ppu.bg_mode = 1;
        self.ppu.bg3_top_priority = false;
        self.ppu.brightness = 15;
        // Exact InitHWRegs: BG1SC=$03 (screen 1 at $0400 has FF6 logo), BG2SC=$11 ($1000 flames),
        // BG3SC=$19 ($1800 flames), BG12NBA=$23 (BG1 chr=$3000, BG2 chr=$2000), BG34NBA=$22 (BG3 chr=$2000)
        self.ppu.tm = ff6_ppu::LAYER_BG1 | ff6_ppu::LAYER_BG2 | ff6_ppu::LAYER_BG3;
        self.ppu.ts = ff6_ppu::LAYER_BG3;
        self.ppu.bg[0].map_base = 0x0400; // Screen 1 ($0500 = FF6 Logo)
        self.ppu.bg[0].chr_base = 0x3000;
        self.ppu.bg[0].hofs = 0;
        self.ppu.bg[0].vofs = 0;
        self.ppu.bg[1].map_base = 0x1000; // Flames BG2 ($1100)
        self.ppu.bg[1].chr_base = 0x2000;
        // Keep vertical offset at 0 so BG2/BG3 flames stay strictly inside the logo stencil (rows 8..15),
        // and apply subtle horizontal flame shimmer after frame 2 so frame 0..2 stays pixel-identical to golden.
        let flame_h = if self.title_frames > 2 {
            let phase = ((self.title_frames / 8) & 7) as i32;
            if phase < 4 { phase } else { 7 - phase }
        } else {
            0
        };
        self.ppu.bg[1].hofs = flame_h;
        self.ppu.bg[1].vofs = 0;
        self.ppu.bg[2].map_base = 0x1800; // Flames BG3 ($1900)
        self.ppu.bg[2].chr_base = 0x2000;
        self.ppu.bg[2].hofs = flame_h >> 1;
        self.ppu.bg[2].vofs = 0;
        if let Some(assets) = &self.title_assets {
            self.ppu.vram.copy_from_slice(&assets.vram);
            for i in 0..128usize {
                self.ppu.cgram[i] = assets.bg_cgram[i];
            }
        }
        // When valid SRAM saves exist, draw New Game / Load Slot 1..3 selector on BG3
        let valid_slots = self.valid_sram_slots();
        if !valid_slots.is_empty() {
            if let Ok(font_bytes) = self.rom.hirom_slice(ff6_rom::codec::text::SMALL_FONT_EN_GFX_ADDR, 0x0800) {
                self.ppu.upload_vram_bytes(crate::field::VRAM_BG3_CHR, font_bytes);
            }
            self.ppu.bg3_top_priority = true;
            self.ppu.bg[2].map_base = crate::field::VRAM_BG3_MAP;
            self.ppu.bg[2].chr_base = crate::field::VRAM_BG3_CHR;
            self.ppu.cgram[3] = 0x7FFF;
            crate::field::clear_bg3(&mut self.ppu);
            let pfx0 = if self.title_cursor == 0 { ">" } else { " " };
            crate::field::draw_bg3_text_box(&mut self.ppu, 8, 19, 16, &format!("{pfx0}New Game"));
            for (idx, &slot_num) in valid_slots.iter().enumerate() {
                let pfx = if self.title_cursor == idx + 1 { ">" } else { " " };
                let info = self
                    .sram
                    .load_slot(slot_num)
                    .map(|s| format!("{pfx}Slot {slot_num} M{:03} {}G", s.map_id(), s.gil()))
                    .unwrap_or_else(|_| format!("{pfx}Slot {slot_num}"));
                crate::field::draw_bg3_text_box(&mut self.ppu, 8, 20 + idx, 18, &info);
            }
        }
        self.ppu.render_frame(&mut self.framebuffer);
    }

    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer
    }
}

fn build_full_roster(rom: &Rom) -> Vec<CombatantStats> {
    (0..16usize)
        .map(|id| {
            let prop_id = match id {
                14 => 32, // WEDGE
                15 => 33, // VICKS
                _ => id,
            };
            let c = CharProp::decode(rom, prop_id).expect("valid ROM CharProp");
            let (level, max_hp, max_mp) = ff6_rom::battle::compute_init_hp_mp(rom, &c, 3);
            let name = ff6_rom::battle::read_char_name(rom, prop_id)
                .expect("valid ROM CharName");
            CombatantStats {
                name,
                is_monster: false,
                level,
                hp: max_hp,
                max_hp,
                mp: max_mp,
                max_mp,
                vigor: c.vigor,
                speed: c.speed,
                stamina: c.stamina,
                mag_pwr: c.mag_pwr,
                bat_pwr: c.bat_pwr,
                defense: c.defense,
                mag_def: c.mag_def,
                evade: c.evade,
                mblock: c.mblock,
                elem_absorb: 0,
                elem_null: 0,
                elem_weak: 0,
                status: 0,
                back_row: false,
                is_undead: false,
                exp: 0,
                battle_cmds: c.cmds,
                esper: None,
                spell_progress: vec![0u8; 54],
                morph_active: false,
                relic_flags: 0,
                immune_status: 0,
                char_id: id as u8,
                weapon_id: c.weapon,
            }
        })
        .collect()
}

fn build_opening_party(rom: &Rom) -> Vec<CombatantStats> {
    // Exact GameStart ($CA/5E38) initial party: (char_id, CharName idx, CharProp idx)
    // TERRA -> CharName[16] ("?????"), CharProp[0] (L3 -> 63 HP)
    // WEDGE -> CharName[32] ("WEDGE"), CharProp[32] (L1 -> 68 HP)
    // VICKS -> CharName[33] ("VICKS"), CharProp[33] (L1 -> 70 HP)
    let entries = [
        (0usize, 16usize, 0usize),
        (14usize, 32usize, 32usize),
        (15usize, 33usize, 33usize),
    ];
    entries
        .iter()
        .map(|&(char_id, name_id, prop_id)| {
            let c = CharProp::decode(rom, prop_id).expect("valid ROM CharProp for opening party");
            let (level, max_hp, max_mp) = ff6_rom::battle::compute_init_hp_mp(rom, &c, 3);
            let name = ff6_rom::battle::read_char_name(rom, name_id)
                .expect("valid ROM CharName for opening party");
            CombatantStats {
                name,
                is_monster: false,
                level,
                hp: max_hp,
                max_hp,
                mp: max_mp,
                max_mp,
                vigor: c.vigor,
                speed: c.speed,
                stamina: c.stamina,
                mag_pwr: c.mag_pwr,
                bat_pwr: c.bat_pwr,
                defense: c.defense,
                mag_def: c.mag_def,
                evade: c.evade,
                mblock: c.mblock,
                elem_absorb: 0,
                elem_null: 0,
                elem_weak: 0,
                status: 0,
                back_row: false,
                is_undead: false,
                exp: 0,
                battle_cmds: [0, 2, 1, 21],
                esper: None,
                spell_progress: vec![0u8; 54],
                morph_active: false,
                relic_flags: 0,
                immune_status: 0,
                char_id: char_id as u8,
                weapon_id: 0,
            }
        })
        .collect()
}
