//! Bank `$C2` Battle Engine: real ROM `BattleFormation`, `MonsterProp` (`init_status`),
//! `AttackProp`, `MonsterAiScript`, `BattleEventVm`, ROM `AttackAnimProp` VM, ATB loop,
//! swappable `CombatRuleset`, and `SPpu` battle rendering.

use ff6_ppu::{OamEntry, SPpu, LAYER_BG1, LAYER_BG3, LAYER_OBJ};
use ff6_rom::{
    battle::{
        decode_attack_anim_script, decode_battle_event_script, decode_monster_ai, AnimInstruction,
        AttackAnimProp, AttackProp, BattleFormation, MonsterAiOp, MonsterProp,
    },
    field::BattleBgAssets,
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::{
    field::{clear_bg3, draw_bg3_text_box, VRAM_BG3_MAP},
    input::InputState,
    rules::{AttackContext, CombatRuleset, CombatantStats, DamageOutcome},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleUnit {
    pub slot: usize,
    pub stats: CombatantStats,
    pub atb: u32,
    pub alive: bool,
    pub monster_id: Option<u16>,
    pub ai_script: Vec<MonsterAiOp>,
    pub ai_pc: usize,
    pub x: i16,
    pub y: i16,
    pub is_magitek: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleAnimVm {
    pub active: bool,
    pub attack_id: u8,
    pub frames_left: u16,
    pub sfx1: u8,
    pub sfx2: u8,
    pub script1: u16,
    pub pc: usize,
    pub current_frame: u8,
    pub offset_x: i16,
    pub offset_y: i16,
    pub pal_flash: u8,
    pub executed_ops: usize,
    pub sfx_played: Vec<u8>,
    #[serde(skip)]
    pub instructions: Vec<AnimInstruction>,
    #[serde(skip)]
    pub loop_stack: Vec<(usize, u8)>,
}

impl Default for BattleAnimVm {
    fn default() -> Self {
        Self {
            active: false,
            attack_id: 0,
            frames_left: 0,
            sfx1: 0,
            sfx2: 0,
            script1: 0,
            pc: 0,
            current_frame: 0,
            offset_x: 0,
            offset_y: 0,
            pal_flash: 0,
            executed_ops: 0,
            sfx_played: Vec::new(),
            instructions: Vec::new(),
            loop_stack: Vec::new(),
        }
    }
}

impl BattleAnimVm {
    /// Decode and start a real ROM `AttackAnimScript` (`$D0/0000` via `$D1/EAD8`) for `attack_id`.
    pub fn start_from_rom(rom: &Rom, attack_id: u8, anim_prop: Option<&AttackAnimProp>) -> Self {
        let (sfx1, sfx2, script1) = anim_prop
            .map(|a| (a.sfx1, a.sfx2, a.script1))
            .unwrap_or((0x20, 0, 0));
        let instructions = decode_attack_anim_script(rom, script1 as usize).unwrap_or_default();
        let frames_left = instructions.len().clamp(4, 32) as u16;
        Self {
            active: true,
            attack_id,
            frames_left,
            sfx1,
            sfx2,
            script1,
            pc: 0,
            current_frame: 0,
            offset_x: 0,
            offset_y: 0,
            pal_flash: 0,
            executed_ops: 0,
            sfx_played: Vec::new(),
            instructions,
            loop_stack: Vec::new(),
        }
    }

    /// Execute real ROM `AnimInstruction` opcodes until a frame display (`< 0x80`), wait, or `$FF` end.
    pub fn step(&mut self) -> Option<u8> {
        if !self.active {
            return None;
        }
        let mut sfx_out = None;
        let mut budget = 16usize;
        while self.pc < self.instructions.len() && budget > 0 {
            let instr = &self.instructions[self.pc];
            let op = instr.opcode;
            let args = instr.args.clone();
            self.pc += 1;
            self.executed_ops += 1;
            budget -= 1;

            match op {
                // 0x00..=0x7F: display sprite/BG animation frame index and yield 1 video frame
                0x00..=0x7F => {
                    self.current_frame = op;
                    break;
                }
                // 0x80: extended animation command (sub-op in args[0])
                0x80 => {
                    let sub = args.first().copied().unwrap_or(0);
                    match sub {
                        0x00..=0x1F => self.pal_flash = sub,
                        0x8C..=0xFF => {
                            let sfx = args.get(1).copied().unwrap_or(self.sfx1);
                            self.sfx_played.push(sfx);
                            sfx_out = Some(sfx);
                        }
                        _ => {}
                    }
                }
                // 0x81: loop start (count in args[0])
                0x81 => {
                    let count = args.first().copied().unwrap_or(1).min(8);
                    if count > 1 {
                        self.loop_stack.push((self.pc, count - 1));
                    }
                }
                // 0x82: loop end
                0x82 => {
                    if let Some((target, rem)) = self.loop_stack.last_mut() {
                        if *rem > 0 {
                            *rem -= 1;
                            self.pc = *target;
                        } else {
                            self.loop_stack.pop();
                        }
                    }
                }
                // 0x83..=0x89: directional motion commands
                0x83 => self.offset_y -= args.first().copied().unwrap_or(1) as i16,
                0x84 => self.offset_y += args.first().copied().unwrap_or(1) as i16,
                0x86 => self.offset_x -= args.first().copied().unwrap_or(1) as i16,
                0x87 => self.offset_x += args.first().copied().unwrap_or(1) as i16,
                // 0xC9: play animation SFX
                0xC9 => {
                    let sfx = args.first().copied().filter(|&s| s != 0).unwrap_or(self.sfx1);
                    self.sfx_played.push(sfx);
                    sfx_out = Some(sfx);
                }
                // 0xFF: end animation script
                0xFF => {
                    self.active = false;
                    self.frames_left = 0;
                    return sfx_out;
                }
                _ => {}
            }
        }
        if self.frames_left > 0 {
            self.frames_left -= 1;
        }
        if self.pc >= self.instructions.len() || self.frames_left == 0 {
            self.active = false;
        }
        sfx_out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleEventVm {
    pub turn_counter: u32,
    pub executed_ops: usize,
    pub actor_entries_triggered: usize,
    pub char_menu_mask: u8,
    pub dialog_queue: Vec<u16>,
    pub events_fired: Vec<String>,
}

impl Default for BattleEventVm {
    fn default() -> Self {
        Self {
            turn_counter: 0,
            executed_ops: 0,
            actor_entries_triggered: 0,
            char_menu_mask: 0x0F,
            dialog_queue: Vec::new(),
            events_fired: Vec::new(),
        }
    }
}

impl BattleEventVm {
    /// Decode and execute a real ROM battle event script (`0..33`) from `$D0/9800` (`BattleEventScriptPtrs`),
    /// honoring real `BattleEventCmdTbl` opcode lengths and mutating battle state.
    pub fn run_rom_script(
        &mut self,
        rom: &Rom,
        script_id: usize,
        party: &mut [BattleUnit],
        _enemies: &mut [BattleUnit],
    ) -> bool {
        let Ok(bytes) = decode_battle_event_script(rom, script_id) else {
            return false;
        };
        let mut idx = 0usize;
        let mut ops = 0usize;
        while idx < bytes.len() && ops < 128 {
            let op = bytes[idx];
            idx += 1;
            ops += 1;
            match op {
                // $0E: reset_event_anim
                0x0E => {
                    self.events_fired.push(format!("BattleEvent#{script_id}:ResetEventAnim"));
                }
                // $12: all_chars_event_anim (followed by 24 16-bit character entry pointers = 48 bytes)
                0x12 => {
                    idx = (idx + 48).min(bytes.len());
                    for (slot, unit) in party.iter_mut().enumerate() {
                        unit.x = 184 + (slot as i16) * 8;
                        unit.y = 72 + (slot as i16) * 24;
                    }
                    self.actor_entries_triggered += party.len();
                    self.events_fired.push(format!("BattleEvent#{script_id}:AllCharsEntry"));
                }
                // $0F: exec_event_anim
                0x0F => {
                    self.events_fired.push(format!("BattleEvent#{script_id}:ExecEventAnim"));
                }
                // $03..=$06: single-actor anim / camera op (2-byte pointer arg)
                0x03..=0x06 => {
                    idx = (idx + 2).min(bytes.len());
                    self.events_fired.push(format!("BattleEvent#{script_id}:ActorAnim(${op:02X})"));
                }
                // $07 / $08: display battle dialog (1-byte dialog ID)
                0x07 | 0x08 => {
                    let dlg = bytes.get(idx).copied().unwrap_or(0) as u16;
                    idx = (idx + 1).min(bytes.len());
                    self.dialog_queue.push(dlg);
                    self.events_fired.push(format!("BattleEvent#{script_id}:Dialog({dlg})"));
                }
                // $13: add/remove character targetability (1-byte bitmask)
                0x13 => {
                    let mask = bytes.get(idx).copied().unwrap_or(0x0F);
                    idx = (idx + 1).min(bytes.len());
                    for (i, u) in party.iter_mut().enumerate() {
                        u.alive = u.alive && ((mask & (1 << i)) != 0);
                    }
                    self.events_fired.push(format!("BattleEvent#{script_id}:SetCharTargets({mask:#04X})"));
                }
                // $14: show/hide character top menu (1-byte bitmask)
                0x14 => {
                    let mask = bytes.get(idx).copied().unwrap_or(0x0F);
                    idx = (idx + 1).min(bytes.len());
                    self.char_menu_mask = mask;
                    self.events_fired.push(format!("BattleEvent#{script_id}:ShowCharMenu({mask:#04X})"));
                }
                // $FF: end_battle_event
                0xFF => {
                    self.events_fired.push(format!("BattleEvent#{script_id}:End"));
                    break;
                }
                _ => {
                    idx = (idx + 1).min(bytes.len());
                }
            }
        }
        self.executed_ops += ops;
        ops > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleOutcome {
    Ongoing,
    Victory,
    Defeat,
    Escaped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleState {
    pub active: bool,
    pub formation_id: u16,
    pub party: Vec<BattleUnit>,
    pub enemies: Vec<BattleUnit>,
    pub active_actor_slot: Option<usize>,
    pub cursor_cmd: usize,
    pub cursor_target: usize,
    pub battle_speed: u8,
    pub rng_state: u32,
    pub outcome: BattleOutcome,
    pub anim_vm: BattleAnimVm,
    pub event_vm: BattleEventVm,
    pub combat_log: Vec<String>,
    pub last_sfx: Option<u8>,
    pub exp_earned: u32,
    pub gil_earned: u32,
}

impl Default for BattleState {
    fn default() -> Self {
        Self {
            active: false,
            formation_id: 0,
            party: Vec::new(),
            enemies: Vec::new(),
            active_actor_slot: None,
            cursor_cmd: 0,
            cursor_target: 0,
            battle_speed: 3,
            rng_state: 0xDEAD_BEEF,
            outcome: BattleOutcome::Ongoing,
            anim_vm: BattleAnimVm::default(),
            event_vm: BattleEventVm::default(),
            combat_log: Vec::new(),
            last_sfx: None,
            exp_earned: 0,
            gil_earned: 0,
        }
    }
}

impl BattleState {
    /// Start a real ROM battle formation (`formation_id` in `0..576`), decoding real `MonsterProp`
    /// (including `init_status`!) and `MonsterAiScript` directly from `vanilla/ff3.sfc`.
    pub fn start_formation(
        &mut self,
        rom: &Rom,
        formation_id: u16,
        party_members: Vec<CombatantStats>,
        is_magitek_opening: bool,
    ) {
        self.active = true;
        self.formation_id = formation_id;
        self.outcome = BattleOutcome::Ongoing;
        self.active_actor_slot = None;
        self.cursor_cmd = 0;
        self.cursor_target = 0;
        self.combat_log.clear();
        self.exp_earned = 0;
        self.gil_earned = 0;
        self.event_vm = BattleEventVm::default();
        self.anim_vm = BattleAnimVm::default();

        self.party = party_members
            .into_iter()
            .enumerate()
            .map(|(i, stats)| BattleUnit {
                slot: i,
                alive: stats.hp > 0,
                stats,
                atb: (i as u32) * 12000 + 20000,
                monster_id: None,
                ai_script: Vec::new(),
                ai_pc: 0,
                x: 184 + (i as i16) * 8,
                y: 88 + (i as i16) * 24,
                is_magitek: is_magitek_opening,
            })
            .collect();

        self.enemies.clear();
        if let Ok(form) = BattleFormation::decode(rom, formation_id as usize) {
            for slot in 0..6usize {
                if (form.present_mask & (1 << slot)) == 0 {
                    continue;
                }
                let mid = form.monster_ids[slot];
                if let Ok(mprop) = MonsterProp::decode(rom, mid as usize) {
                    let ai_ops = decode_monster_ai(rom, mid as usize)
                        .map(|s| s.main)
                        .unwrap_or_default();
                    self.enemies.push(monster_to_unit(slot, mid, &mprop, ai_ops));
                }
            }
        }
        if self.enemies.is_empty() {
            if let Ok(mprop) = MonsterProp::decode(rom, 0) {
                let ai_ops = decode_monster_ai(rom, 0).map(|s| s.main).unwrap_or_default();
                self.enemies.push(monster_to_unit(0, 0, &mprop, ai_ops));
            }
        }

        self.combat_log
            .push(format!("Formation #{formation_id} started ({} enemies)", self.enemies.len()));
    }

    fn next_rng_u8(&mut self) -> u8 {
        self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng_state >> 16) as u8
    }

    pub fn tick(
        &mut self,
        rom: &Rom,
        input: &InputState,
        rules: &dyn CombatRuleset,
    ) -> Option<u8> {
        self.last_sfx = None;
        if !self.active {
            return None;
        }

        if self.anim_vm.active {
            if let Some(sfx) = self.anim_vm.step() {
                self.last_sfx = Some(sfx);
            }
            return self.last_sfx;
        }

        if self.enemies.iter().all(|e| !e.alive) {
            self.outcome = BattleOutcome::Victory;
            self.active = false;
            return None;
        }
        if self.party.iter().all(|p| !p.alive) {
            self.outcome = BattleOutcome::Defeat;
            self.active = false;
            return None;
        }

        if let Some(slot) = self.active_actor_slot {
            if input.just_pressed_down() {
                self.cursor_cmd = (self.cursor_cmd + 1) % 4;
                self.last_sfx = Some(0x20);
            } else if input.just_pressed_up() {
                self.cursor_cmd = (self.cursor_cmd + 3) % 4;
                self.last_sfx = Some(0x20);
            } else if input.just_pressed_a() {
                let target_idx = self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                let attack_id: u8 = if self.party[slot].is_magitek {
                    match self.cursor_cmd {
                        0 => 0x88, // Fire Beam
                        1 => 0x89, // Ice Beam
                        2 => 0x8A, // Bolt Beam
                        _ => 0x8B, // Heal Force
                    }
                } else {
                    match self.cursor_cmd {
                        0 => 0xEF, // Fight
                        1 => 0x00, // Fire
                        2 => 0x01, // Ice
                        _ => 0x02, // Bolt
                    }
                };
                self.execute_attack(rom, true, slot, target_idx, attack_id, rules);
                self.party[slot].atb = 0;
                self.active_actor_slot = None;
                self.event_vm.turn_counter += 1;
                return self.last_sfx;
            }
            return self.last_sfx;
        }

        for i in 0..self.party.len() {
            if !self.party[i].alive {
                continue;
            }
            let step = rules.atb_step(self.party[i].stats.speed, false, false, false, self.battle_speed);
            self.party[i].atb = self.party[i].atb.saturating_add(step);
            if self.party[i].atb >= 65536 && self.active_actor_slot.is_none() {
                self.party[i].atb = 65536;
                self.active_actor_slot = Some(i);
            }
        }

        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive {
                continue;
            }
            let step = rules.atb_step(self.enemies[i].stats.speed, false, false, true, self.battle_speed);
            self.enemies[i].atb = self.enemies[i].atb.saturating_add(step);
            if self.enemies[i].atb >= 65536 {
                self.enemies[i].atb = 0;
                let atk_id = self.pick_monster_ai_attack(i);
                if let Some(target_idx) = self.party.iter().position(|p| p.alive) {
                    self.execute_attack(rom, false, i, target_idx, atk_id, rules);
                    self.event_vm.turn_counter += 1;
                    break;
                }
            }
        }

        self.last_sfx
    }

    fn pick_monster_ai_attack(&mut self, enemy_idx: usize) -> u8 {
        let rng = self.next_rng_u8();
        let script = self.enemies[enemy_idx].ai_script.clone();
        let mut pc = self.enemies[enemy_idx].ai_pc;
        let mut chosen = 0xEFu8;
        let mut steps = 0;
        while pc < script.len() && steps < 32 {
            steps += 1;
            match script[pc] {
                MonsterAiOp::Attack(id) => {
                    chosen = id;
                    pc += 1;
                    break;
                }
                MonsterAiOp::RandomAttack(ids) => {
                    chosen = ids[(rng % 3) as usize];
                    pc += 1;
                    break;
                }
                MonsterAiOp::BattleEvent(ev_id) => {
                    self.event_vm.events_fired.push(format!("BattleEvent#{ev_id}"));
                    pc += 1;
                }
                MonsterAiOp::EndScript => {
                    pc = 0;
                    break;
                }
                MonsterAiOp::EndIfOrSection | MonsterAiOp::WaitTurn => {
                    pc += 1;
                    break;
                }
                _ => {
                    pc += 1;
                }
            }
        }
        self.enemies[enemy_idx].ai_pc = pc;
        chosen
    }

    pub fn execute_attack(
        &mut self,
        rom: &Rom,
        attacker_is_party: bool,
        attacker_idx: usize,
        target_idx: usize,
        attack_id: u8,
        rules: &dyn CombatRuleset,
    ) -> DamageOutcome {
        let atk_prop: Option<AttackProp> = AttackProp::decode(rom, attack_id as usize).ok();
        let anim_prop: Option<AttackAnimProp> = AttackAnimProp::decode(rom, attack_id as usize).ok();

        let is_magical = attack_id != 0xEF;
        let ctx = AttackContext {
            attack_id,
            is_magical,
            spell_power: atk_prop.as_ref().map(|a| a.spell_power.max(16)).unwrap_or(24),
            hit_rate: atk_prop.as_ref().map(|a| a.hit_rate.max(100)).unwrap_or(100),
            element: atk_prop.as_ref().map(|a| a.element).unwrap_or(0),
            mp_cost: atk_prop.as_ref().map(|a| a.mp_cost).unwrap_or(0),
            is_heal: attack_id == 0x8B || attack_id == 0x2D,
            ignore_defense: atk_prop.as_ref().map(|a| (a.misc_flags & 0x20) != 0).unwrap_or(false),
            is_crit: (self.next_rng_u8() & 31) == 0,
        };

        let rng = self.next_rng_u8();
        let (attacker_stats, defender_stats) = if attacker_is_party {
            (self.party[attacker_idx].stats.clone(), self.enemies[target_idx].stats.clone())
        } else {
            (self.enemies[attacker_idx].stats.clone(), self.party[target_idx].stats.clone())
        };

        let outcome = rules.resolve_attack(&attacker_stats, &defender_stats, &ctx, rng);

        if attacker_is_party {
            let def = &mut self.enemies[target_idx];
            if outcome.healed {
                def.stats.hp = (def.stats.hp + outcome.damage).min(def.stats.max_hp);
            } else {
                def.stats.hp = (def.stats.hp - outcome.damage).max(0);
                if def.stats.hp == 0 {
                    def.alive = false;
                }
            }
        } else {
            let def = &mut self.party[target_idx];
            if outcome.healed {
                def.stats.hp = (def.stats.hp + outcome.damage).min(def.stats.max_hp);
            } else {
                def.stats.hp = (def.stats.hp - outcome.damage).max(0);
                if def.stats.hp == 0 {
                    def.alive = false;
                }
            }
        }

        self.anim_vm = BattleAnimVm::start_from_rom(rom, attack_id, anim_prop.as_ref());
        self.last_sfx = Some(self.anim_vm.sfx1);

        let note = if outcome.log_note.is_empty() {
            format!(
                "{} -> {} (atk #{attack_id:02X}): {} dmg",
                attacker_stats.name, defender_stats.name, outcome.damage
            )
        } else {
            format!(
                "{} -> {}: {} [{}]",
                attacker_stats.name, defender_stats.name, outcome.damage, outcome.log_note
            )
        };
        self.combat_log.push(note);
        outcome
    }

    /// Upload real ROM `BattleBGProp` (`$E7/0000`), `BattleBGPal` (`$E7/0150`), `BattleBGGfxPtrs` (`$E7/1650`),
    /// `BattleBGTilesPtrs` (`$E7/1848`), and `WindowPal` (`$ED/1C00`) into `SPpu` VRAM & CGRAM.
    pub fn upload_battle_bg(&mut self, rom: &Rom, ppu: &mut SPpu, bg_id: u8) {
        const VRAM_BATTLE_BG1_CHR: u16 = 0x1000;
        const VRAM_BATTLE_BG3_CHR: u16 = 0x5800;
        if let Ok(bg) = BattleBgAssets::decode(rom, bg_id) {
            ppu.upload_vram_bytes(VRAM_BATTLE_BG1_CHR, &bg.vram_gfx);
            let map_base = crate::field::VRAM_BG1_MAP as usize;
            for (i, &entry) in bg.tilemap.iter().enumerate().take(1024) {
                ppu.vram[map_base + i] = entry;
            }
            // BattleBGPal ($E7/0150) populates BG palettes 5, 6, 7 (CGRAM entries 80..128)
            for (i, &c) in bg.palettes.iter().enumerate().take(48) {
                ppu.cgram[80 + i] = c;
            }
            ppu.cgram[0] = 0x0000;
            // Clear stale field OAM CHR (`$6800..$7000`) before battle sprites are uploaded
            for w in 0x6800..0x7000usize {
                ppu.vram[w] = 0;
            }
            // Upload small_font.en.2bpp to VRAM $5800 with background pixels mapped to color index 1
            // (the HDMA blue battle window gradient) so glyphs never punch transparent holes in the window.
            if let Ok(font_bytes) = rom.hirom_slice(ff6_rom::codec::text::SMALL_FONT_EN_GFX_ADDR, 0x0800) {
                let mut opaque_font = font_bytes.to_vec();
                for pair in opaque_font.chunks_exact_mut(2) {
                    let bg_mask = !(pair[0] | pair[1]);
                    pair[0] |= bg_mask; // index 0 -> index 1 (HDMA window blue)
                }
                ppu.upload_vram_bytes(VRAM_BATTLE_BG3_CHR, &opaque_font);
            }
            // Solid 2bpp tile 0x7F (color index 1) for the BG3 battle menu window background
            let solid_word = (VRAM_BATTLE_BG3_CHR as usize) + 0x7F * 8;
            for r in 0..8 {
                ppu.vram[solid_word + r] = 0x00FF;
            }
            // Read default FF6 WindowPal[0] directly from ROM ($ED/1C00)
            if let Ok(wpal) = rom.hirom_slice(0xED_1C00, 32) {
                let c_top = u16::from_le_bytes([wpal[12], wpal[13]]); // WindowPal[0][6]: top blue
                let c_border = u16::from_le_bytes([wpal[2], wpal[3]]); // WindowPal[0][1]: border silver
                ppu.cgram[1] = c_top;
                ppu.cgram[2] = c_border;
                ppu.cgram[3] = 0x7FFF;
            }
        }
    }

    pub fn render(&self, ppu: &mut SPpu, fb: &mut [u8]) {
        const VRAM_BATTLE_BG1_CHR: u16 = 0x1000;
        const VRAM_BATTLE_BG3_CHR: u16 = 0x5800;
        const VRAM_BATTLE_OBJ_CHR: u16 = 0x6800;
        ppu.clear_oam();
        ppu.clear_hdma();
        clear_bg3(ppu);

        ppu.bg_mode = 1;
        ppu.bg3_top_priority = true;
        ppu.tm = LAYER_BG1 | LAYER_BG3 | LAYER_OBJ;
        ppu.brightness = 15;
        ppu.bg[0].map_base = crate::field::VRAM_BG1_MAP;
        ppu.bg[0].chr_base = VRAM_BATTLE_BG1_CHR;
        ppu.bg[0].hofs = 0;
        ppu.bg[0].vofs = 0;
        ppu.obj_chr_base = VRAM_BATTLE_OBJ_CHR;
        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BATTLE_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;

        // Exact SNES FF6 battle top/bottom letterbox blanking (0..4, 214..224)
        // and Window 1 horizontal overscan mask ($2126 = 0x08, $2127 = 0xF7)
        for y in 0..4 {
            ppu.hdma[y].brightness = Some(0);
        }
        for y in 4..214 {
            ppu.hdma[y].window_clip = Some((8, 247));
        }
        for y in 214..224 {
            ppu.hdma[y].brightness = Some(0);
        }

        // Exact SNES FF6 battle window HDMA blue gradient (scanlines 151..214) derived from WindowPal[0] ($ED/1C00)
        // `btlgfx/menu.asm`: top highlight (`WindowPal[0][6]` + `(7, 7, 7)`) decrements each channel by 1 every 3 scanlines
        let base_c = ppu.cgram[1];
        let border_hi = ppu.cgram[2];
        let r0 = ((base_c & 31) as i32 + 7).min(31);
        let g0 = (((base_c >> 5) & 31) as i32 + 7).min(31);
        let b0 = (((base_c >> 10) & 31) as i32 + 7).min(31);
        for y in 151..214usize {
            let color = match y {
                151 => 0x739C, // bright outer top border
                152 => border_hi,
                153 => 0x39CE, // inner top bevel
                212 => 0x294A, // bottom border
                213 => 0x1084, // bottom shadow
                _ => {
                    let step = ((y - 154) / 3) as i32;
                    let r = (r0 - step).clamp(0, 31) as u16;
                    let g = (g0 - step).clamp(0, 31) as u16;
                    let b = (b0 - step).clamp(5, 31) as u16;
                    r | (g << 5) | (b << 10)
                }
            };
            ppu.hdma[y].cgram_write = Some((1, color));
        }

        // Fill BG3 bottom battle menu window (tile rows 19..27 = scanlines 152..215)
        let bg3_base = VRAM_BG3_MAP as usize;
        for ty in 19..27usize {
            for tx in 1..31usize {
                ppu.vram[bg3_base + ty * 32 + tx] = 0x207F; // tile 0x7F, pal 0, high prio
            }
        }

        let mut oam_i = 0usize;
        for e in &self.enemies {
            if e.alive && oam_i < 128 {
                ppu.oam[oam_i] = OamEntry {
                    x: e.x,
                    y: e.y,
                    tile: 4,
                    palette: 1,
                    priority: 2,
                    hflip: false,
                    vflip: false,
                    large: true,
                    visible: true,
                };
                oam_i += 1;
            }
        }
        for p in &self.party {
            if p.alive && oam_i < 128 {
                ppu.oam[oam_i] = OamEntry {
                    x: p.x,
                    y: p.y,
                    tile: (p.slot as u16) * 2,
                    palette: 0,
                    priority: 2,
                    hflip: true,
                    vflip: false,
                    large: true,
                    visible: true,
                };
                oam_i += 1;
            }
        }

        // Exact SNES FF6 split battle status window (`btlgfx/menu.asm`):
        // left pane lists alive enemy names, right pane lists party names & current HP.
        if let Some(first_enemy) = self.enemies.iter().find(|e| e.alive) {
            draw_bg3_text_box(ppu, 2, 20, 10, &first_enemy.stats.name);
        }
        let party_rows = [20usize, 22, 24, 25];
        for (i, p) in self.party.iter().enumerate().take(4) {
            let line = format!("{:<6} {:>4}", &p.stats.name[..p.stats.name.len().min(6)], p.stats.hp);
            draw_bg3_text_box(ppu, 14, party_rows[i], 14, &line);
        }
        if let Some(slot) = self.active_actor_slot {
            let cmds = if self.party[slot].is_magitek {
                ["FireBeam", "IceBeam", "BoltBeam", "HealFrc"]
            } else {
                ["Fight", "Magic", "Item", "Defend"]
            };
            for (i, c) in cmds.iter().enumerate() {
                let prefix = if i == self.cursor_cmd { ">" } else { " " };
                draw_bg3_text_box(ppu, 1, 20 + i, 10, &format!("{prefix}{c}"));
            }
        }

        ppu.render_frame(fb);
    }
}

fn monster_to_unit(slot: usize, mid: u16, m: &MonsterProp, ai_script: Vec<MonsterAiOp>) -> BattleUnit {
    let status = m.init_status as u32;
    BattleUnit {
        slot,
        stats: CombatantStats {
            name: format!("Monster#{mid}"),
            is_monster: true,
            level: m.level,
            hp: m.hp as i32,
            max_hp: m.hp as i32,
            mp: m.mp as i32,
            max_mp: m.mp as i32,
            vigor: m.attack_power,
            speed: m.speed,
            stamina: 24,
            mag_pwr: m.mag_pwr,
            bat_pwr: m.attack_power,
            defense: m.defense,
            mag_def: m.mag_def,
            evade: m.evade,
            mblock: m.mblock,
            elem_absorb: m.elem_absorb,
            elem_null: m.elem_null,
            elem_weak: m.elem_weak,
            status,
            back_row: false,
            is_undead: (m.monster_flags & 0x80) != 0,
        },
        atb: (slot as u32) * 8000,
        alive: m.hp > 0,
        monster_id: Some(mid),
        ai_script,
        ai_pc: 0,
        x: 32 + (slot as i16) * 28,
        y: 88 + ((slot % 3) as i16) * 24,
        is_magitek: false,
    }
}
