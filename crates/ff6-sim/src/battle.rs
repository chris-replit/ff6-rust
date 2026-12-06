//! Bank `$C2` Battle Engine: real ROM `BattleFormation`, `MonsterProp` (`init_status`),
//! `MonsterName`, `MonsterGfx`/`MonsterStencil`/`MonsterPal`, `AttackProp`, `MonsterAiScript`,
//! `BattleEventVm`, ROM `AttackAnimProp` VM, ATB loop, full Command/Magic/Item/Target submenus,
//! swappable `CombatRuleset`, and `SPpu` BG1+BG2+BG3+OBJ battle rendering.

use ff6_ppu::{OamEntry, SPpu, LAYER_BG1, LAYER_BG2, LAYER_BG3, LAYER_OBJ};
use ff6_rom::{
    battle::{
        decode_attack_anim_script, decode_attack_vfx_asset, decode_battle_bg_dance,
        decode_battle_char_palette, decode_battle_char_pose, decode_battle_cmd_name,
        decode_battle_damage_digits, decode_battle_event_script, decode_blitz_codes,
        decode_bushido_levels, decode_dance_prop, decode_esper_gfx, decode_esper_name,
        decode_item_name, decode_magic_name, decode_monster_ai, decode_monster_control,
        decode_monster_gfx, decode_monster_name, decode_monster_rage, decode_monster_sketch,
        decode_status_palette, decode_weapon_vfx_asset, read_battle_magic_points,
        read_natural_magic, AnimInstruction, AttackAnimProp, AttackProp, BattleDamageDigitsGfx,
        BattleFormation, ItemProp, MonsterAiOp, MonsterItems, MonsterProp, FROZEN_PAL_ADDR,
        PETRIFY_PAL_ADDR,
    },
    codec::gfx::read_vehicle_gfx,
    field::{decode_map_sprite_palettes, read_map_sprite_gfx, BattleBgAssets},
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::{
    field::{clear_bg3, draw_bg3_text_box, VRAM_BG3_MAP},
    input::InputState,
    rules::{AttackContext, CombatRuleset, CombatantStats, DamageOutcome},
};

const VRAM_BATTLE_OBJ_CHR: u16 = 0x0000; // Party battle sprites (OBJ, 0x0000..0x1000 = 256 tiles)
const VRAM_BATTLE_BG1_CHR: u16 = 0x1000; // Exact LoadBattleBG layout: gfx_0=$1000, gfx_1=$1800, gfx_2=$4800
const VRAM_BATTLE_BG2_CHR: u16 = 0x3400; // Enemy monster 4bpp tiles (0x3400..0x4800 = 320 tiles; preserves VRAM_BG3_CHR 0x3000 & gfx_2 0x4800)
const VRAM_BATTLE_BG3_CHR: u16 = 0x5800; // 2bpp opaque battle font
const VRAM_BATTLE_BG2_MAP: u16 = 0x6400; // Enemy monster BG2 tilemap

// Authentic FF6 32-bit status bitmask flags (`$3EE4..$3EE7`) used for battle sprite visuals & palettes
pub const STATUS_ZOMBIE: u32 = 0x0000_0002;
pub const STATUS_POISON: u32 = 0x0000_0004;
pub const STATUS_INVISIBLE: u32 = 0x0000_0010;
pub const STATUS_IMP: u32 = 0x0000_0020;
pub const STATUS_PETRIFY: u32 = 0x0000_0040;
pub const STATUS_BERSERK: u32 = 0x0020_0000;
pub const STATUS_FLOAT: u32 = 0x0100_0000;
pub const STATUS_SLEEP: u32 = 0x0200_0000;
pub const STATUS_FROZEN: u32 = 0x0800_0000;

/// Active Esper summon visual state (`MonsterGfxProp[384 + esper_id]`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ActiveSummon {
    pub esper_id: u8,
    pub frames_left: u8,
    pub total_frames: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FormationType {
    #[default]
    Normal,
    BackAttack,
    Pincer,
    SideAttack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleAction {
    Attack(u8),
    Item(u8),
    Defend,
    Steal,
    Special(u8), // 7=SwdTech, 8=Throw, 9=Tools, 10=Blitz
    Sketch,
    Control,
    Slot,
    GpRain,
    Rage(u8),
    Dance,
    Jump,
    Mimic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloatingDamage {
    pub tile_x: usize,
    pub tile_y: usize,
    pub text: String,
    pub frames_left: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleUiPhase {
    Command,
    MagicSelect,
    ItemSelect,
    SpecialSelect {
        cmd_id: u8,
    },
    BlitzInput,
    SwdTechCharge,
    TargetSelect {
        action: BattleAction,
        target_party: bool,
    },
}

impl Default for BattleUiPhase {
    fn default() -> Self {
        Self::Command
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BattlePose {
    #[default]
    Idle,
    AttackLunge,
    CastMagic,
    HitRecoil,
    LowHpKneel,
    Defend,
    Victory,
    Ko,
}

impl BattlePose {
    /// Map high-level battle pose to the authentic FF6 `_c2c745` (`$C2/C745`) pose index.
    pub fn rom_pose_id(self, frame: u32) -> u8 {
        match self {
            Self::Idle => 4,                                                 // WALKING_FORWARD_1
            Self::AttackLunge => if (frame & 4) != 0 { 19 } else { 17 },    // FIGHTING_1 / FIGHTING_3
            Self::CastMagic => if (frame & 8) != 0 { 9 } else { 8 },        // CASTING_1 / CASTING_2
            Self::HitRecoil => 22,                                           // HIT
            Self::LowHpKneel => 20,                                          // NEAR_FATAL
            Self::Defend => 21,                                              // READY
            Self::Victory => if (frame & 8) != 0 { 27 } else { 26 },        // LAUGHING_1 / LAUGHING_2
            Self::Ko => 0,                                                   // DEAD_HORZ
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleUnit {
    pub slot: usize,
    pub stats: CombatantStats,
    pub atb: u32,
    pub alive: bool,
    pub defending: bool,
    pub monster_id: Option<u16>,
    pub exp_reward: u16,
    pub gil_reward: u16,
    pub ai_script: Vec<MonsterAiOp>,
    pub ai_pc: usize,
    pub x: i16,
    pub y: i16,
    pub is_magitek: bool,
    #[serde(default)]
    pub pose: BattlePose,
    #[serde(default)]
    pub pose_timer: u8,
    /// Jump command airborne timer (`> 0` = untargetable in air, lands at 0 for 1.5x physical damage).
    #[serde(default)]
    pub airborne_frames: u8,
    #[serde(default)]
    pub airborne_target: usize,
    /// Gau's active Rage monster ID (`$CF/4600` 50/50 Battle vs Special auto-loop).
    #[serde(default)]
    pub rage_monster: Option<u8>,
    /// Mog's active Dance ID (`0..=7`, `$CF/FE80` 7/5/3/1 weighted auto-loop).
    #[serde(default)]
    pub active_dance: Option<u8>,
    /// Terra's Morph/Trance duration gauge (`0..=255`, decays per turn while morphed).
    #[serde(default)]
    pub morph_gauge: u16,
    /// Enemy controlled by Relm's Control command (`$CF/3D00`).
    #[serde(default)]
    pub controlled_by: Option<usize>,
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
    #[serde(default)]
    pub target_x: i16,
    #[serde(default)]
    pub target_y: i16,
    #[serde(default)]
    pub element: u8,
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
            target_x: 128,
            target_y: 96,
            element: 0,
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
            target_x: 128,
            target_y: 96,
            element: 0,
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
                    let sfx = args
                        .first()
                        .copied()
                        .filter(|&s| s != 0)
                        .unwrap_or(if self.sfx1 != 0 { self.sfx1 } else { self.sfx2 });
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
    pub ui_phase: BattleUiPhase,
    pub cursor_cmd: usize,
    pub cursor_sub: usize,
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
    #[serde(default)]
    pub ap_earned: u8,
    #[serde(default)]
    pub drops_earned: Vec<u8>,
    #[serde(default)]
    pub runic_slot: Option<usize>,
    #[serde(default)]
    pub esper_summoned: bool,
    #[serde(default)]
    pub active_summon: Option<ActiveSummon>,
    #[serde(default)]
    pub last_action_atk: u8,
    #[serde(default)]
    pub blitz_buffer: Vec<u8>,
    #[serde(default)]
    pub swdtech_gauge: u16,
    #[serde(default)]
    pub battle_frames: u32,
    #[serde(default)]
    pub floating_damages: Vec<FloatingDamage>,
    #[serde(default)]
    pub formation_type: FormationType,
    #[serde(default)]
    pub atb_wait_mode: bool,
    #[serde(default)]
    pub cursor_memory: bool,
    #[serde(default)]
    pub saved_cmd_cursor: [usize; 4],
    #[serde(default)]
    pub window_color: u8,
    #[serde(default)]
    pub battle_bg_id: u8,
    /// Victory fanfare / results screen countdown (0 = battle ongoing, >0 = showing Victory results).
    #[serde(default)]
    pub victory_frames: u16,
    /// Strago's learned Blue Magic Lores (`0x8B..=0xA2`), auto-learned when cast by enemies.
    #[serde(default)]
    pub learned_lores: Vec<u8>,
    /// Last party action executed (for Gogo's Mimic command).
    #[serde(default)]
    pub last_party_action: Option<BattleAction>,
    #[serde(skip)]
    pub enemy_bg2_tiles: Vec<Vec<(usize, u16)>>,
    #[serde(skip)]
    pub dmg_digits_gfx: Option<BattleDamageDigitsGfx>,
}

impl Default for BattleState {
    fn default() -> Self {
        Self {
            active: false,
            formation_id: 0,
            party: Vec::new(),
            enemies: Vec::new(),
            active_actor_slot: None,
            ui_phase: BattleUiPhase::Command,
            cursor_cmd: 0,
            cursor_sub: 0,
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
            ap_earned: 0,
            drops_earned: Vec::new(),
            runic_slot: None,
            esper_summoned: false,
            active_summon: None,
            last_action_atk: 0xEF,
            blitz_buffer: Vec::new(),
            swdtech_gauge: 0,
            battle_frames: 0,
            floating_damages: Vec::new(),
            formation_type: FormationType::Normal,
            atb_wait_mode: false,
            cursor_memory: false,
            saved_cmd_cursor: [0; 4],
            window_color: 0,
            battle_bg_id: 0,
            victory_frames: 0,
            learned_lores: vec![0x8B, 0x8C, 0x8D], // Aqua Rake, Aero, CleanSweep / starting Lores
            last_party_action: None,
            enemy_bg2_tiles: Vec::new(),
            dmg_digits_gfx: None,
        }
    }
}

impl BattleState {
    /// Start a real ROM battle formation (`formation_id` in `0..576`), decoding real `MonsterProp`
    /// (including `init_status`!), `MonsterName`, and `MonsterAiScript` directly from `vanilla/ff3.sfc`.
    pub fn start_formation(
        &mut self,
        rom: &Rom,
        formation_id: u16,
        party_members: Vec<CombatantStats>,
        is_magitek_opening: bool,
    ) {
        self.active = true;
        self.formation_id = formation_id;
        self.victory_frames = 0;
        self.outcome = BattleOutcome::Ongoing;
        self.active_actor_slot = None;
        self.ui_phase = BattleUiPhase::Command;
        self.cursor_cmd = 0;
        self.cursor_sub = 0;
        self.cursor_target = 0;
        self.combat_log.clear();
        self.exp_earned = 0;
        self.gil_earned = 0;
        self.ap_earned = 0;
        self.drops_earned.clear();
        self.runic_slot = None;
        self.esper_summoned = false;
        self.active_summon = None;
        self.last_action_atk = 0xEF;
        self.blitz_buffer.clear();
        self.swdtech_gauge = 0;
        self.battle_frames = 0;
        self.floating_damages.clear();
        self.event_vm = BattleEventVm::default();
        self.anim_vm = BattleAnimVm::default();

        self.party = party_members
            .into_iter()
            .enumerate()
            .map(|(i, mut stats)| {
                if (stats.relic_flags & crate::rules::RELIC_AUTO_HASTE) != 0 {
                    stats.status |= 0x0800;
                }
                if (stats.relic_flags & crate::rules::RELIC_AUTO_REGEN) != 0 {
                    stats.status |= 0x0002_0000;
                }
                if (stats.relic_flags & crate::rules::RELIC_AUTO_SHELL) != 0 {
                    stats.status |= 0x0010_0000;
                }
                if (stats.relic_flags & crate::rules::RELIC_AUTO_SAFE) != 0 {
                    stats.status |= 0x0040_0000;
                }
                if (stats.relic_flags & crate::rules::RELIC_AUTO_REFLECT) != 0 {
                    stats.status |= 0x0080_0000;
                }
                let (rom_x, rom_y) =
                    ff6_rom::battle::read_char_battle_pos(rom, 0, i, stats.back_row);
                BattleUnit {
                    slot: i,
                    alive: stats.hp > 0,
                    defending: false,
                    stats,
                    atb: (i as u32) * 12000 + 20000,
                    monster_id: None,
                    exp_reward: 0,
                    gil_reward: 0,
                    ai_script: Vec::new(),
                    ai_pc: 0,
                    x: rom_x - 4,
                    y: rom_y - 2,
                    is_magitek: is_magitek_opening,
                    pose: BattlePose::Idle,
                    pose_timer: 0,
                    airborne_frames: 0,
                    airborne_target: 0,
                    rage_monster: None,
                    active_dance: None,
                    morph_gauge: 128,
                    controlled_by: None,
                }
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
                    let name = decode_monster_name(rom, mid as usize)
                        .ok()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("Enemy {mid}"));
                    self.enemies.push(monster_to_unit(
                        slot,
                        mid,
                        name,
                        &mprop,
                        ai_ops,
                        form.positions[slot],
                    ));
                }
            }
        }
        if self.enemies.is_empty() {
            if let Ok(mprop) = MonsterProp::decode(rom, 0) {
                let ai_ops = decode_monster_ai(rom, 0).map(|s| s.main).unwrap_or_default();
                let name = decode_monster_name(rom, 0).unwrap_or_else(|_| "Guard".to_string());
                self.enemies.push(monster_to_unit(0, 0, name, &mprop, ai_ops, (48, 72)));
            }
        }

        self.combat_log
            .push(format!("Formation #{formation_id} started ({} enemies)", self.enemies.len()));
    }

    /// Configure Battle Formation Type (`Normal`, `BackAttack`, `Pincer`, `SideAttack`) with Bank `$C2` ATB offsets.
    pub fn set_formation_type(&mut self, ft: FormationType) {
        self.formation_type = ft;
        match ft {
            FormationType::Normal => {}
            FormationType::BackAttack => {
                for e in &mut self.enemies {
                    e.atb = e.atb.saturating_add(32768).min(65535);
                }
                self.combat_log.push("Back Attack!".to_string());
            }
            FormationType::Pincer => {
                for e in &mut self.enemies {
                    e.atb = e.atb.saturating_add(16384).min(65535);
                }
                self.combat_log.push("Pincer Attack!".to_string());
            }
            FormationType::SideAttack => {
                for p in &mut self.party {
                    p.atb = p.atb.saturating_add(45000).min(65535);
                }
                self.combat_log.push("Side Attack! Pre-emptive strike!".to_string());
            }
        }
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
        inventory: &mut Vec<(u8, u8)>,
    ) -> Option<u8> {
        self.last_sfx = None;
        if !self.active {
            return None;
        }

        // Tick floating damage numbers & active Esper summon visual
        self.battle_frames = self.battle_frames.wrapping_add(1);
        self.floating_damages.retain_mut(|d| {
            d.frames_left = d.frames_left.saturating_sub(1);
            d.frames_left > 0
        });
        if let Some(ref mut sum) = self.active_summon {
            sum.frames_left = sum.frames_left.saturating_sub(1);
            if sum.frames_left == 0 {
                self.active_summon = None;
            }
        }

        // Tick party & enemy pose timers and settle resting poses (Idle / LowHpKneel / Ko)
        for u in self.party.iter_mut().chain(self.enemies.iter_mut()) {
            if !u.alive {
                u.pose = BattlePose::Ko;
                u.pose_timer = 0;
            } else if u.pose_timer > 0 {
                u.pose_timer -= 1;
                if u.pose_timer == 0 {
                    u.pose = if u.stats.hp * 4 <= u.stats.max_hp {
                        BattlePose::LowHpKneel
                    } else if u.defending {
                        BattlePose::Defend
                    } else {
                        BattlePose::Idle
                    };
                }
            } else if u.stats.hp * 4 <= u.stats.max_hp {
                u.pose = BattlePose::LowHpKneel;
            } else if u.defending {
                u.pose = BattlePose::Defend;
            } else if u.pose != BattlePose::Victory {
                u.pose = BattlePose::Idle;
            }
        }

        // Tick Poison (0x04) & Regen (0x0200) status effects every 60 frames
        if self.battle_frames % 60 == 0 {
            for unit in self.party.iter_mut().chain(self.enemies.iter_mut()) {
                if !unit.alive {
                    continue;
                }
                let tick = (unit.stats.max_hp / 16).max(1);
                if (unit.stats.status & 0x04) != 0 {
                    unit.stats.hp = (unit.stats.hp - tick).max(0);
                    if unit.stats.hp == 0 {
                        unit.alive = false;
                    }
                    self.floating_damages.push(FloatingDamage {
                        tile_x: ((unit.x.max(8) as usize) / 8).min(26),
                        tile_y: ((unit.y.max(8) as usize) / 8).min(17),
                        text: format!("{tick}"),
                        frames_left: 35,
                    });
                }
                if (unit.stats.status & 0x0200) != 0 && unit.alive {
                    unit.stats.hp = (unit.stats.hp + tick).min(unit.stats.max_hp);
                    self.floating_damages.push(FloatingDamage {
                        tile_x: ((unit.x.max(8) as usize) / 8).min(26),
                        tile_y: ((unit.y.max(8) as usize) / 8).min(17),
                        text: format!("+{tick}"),
                        frames_left: 35,
                    });
                }
            }
        }

        if self.anim_vm.active {
            if let Some(sfx) = self.anim_vm.step() {
                self.last_sfx = Some(sfx);
            }
            return self.last_sfx;
        }

        if self.enemies.iter().all(|e| !e.alive) {
            if self.victory_frames == 0 {
                self.ap_earned = read_battle_magic_points(rom, self.formation_id).unwrap_or(1);
                self.outcome = BattleOutcome::Victory;
                for p in &mut self.party {
                    if p.alive {
                        p.pose = BattlePose::Victory;
                        p.pose_timer = 180;
                    }
                }
            }
            self.victory_frames = self.victory_frames.saturating_add(1);
            // Dismiss Victory screen on A/Start after 30 frames, or auto-complete after 160 frames
            if (self.victory_frames >= 30 && (input.just_pressed_a() || input.just_pressed_start()))
                || self.victory_frames >= 160
            {
                self.active = false;
            }
            return None;
        }
        if self.party.iter().all(|p| !p.alive) {
            self.outcome = BattleOutcome::Defeat;
            self.active = false;
            return None;
        }

        // L + R held together = Attempt Run/Escape
        if input.held.l && input.held.r {
            self.outcome = BattleOutcome::Escaped;
            self.active = false;
            self.last_sfx = Some(0x21);
            return self.last_sfx;
        }

        if let Some(slot) = self.active_actor_slot {
            self.party[slot].defending = false;
            match self.ui_phase {
                BattleUiPhase::Command => {
                    let cmd_count = if self.party[slot].is_magitek { 3 } else { 4 };
                    if self.cursor_cmd >= cmd_count {
                        self.cursor_cmd = 0;
                    }
                    if input.just_pressed_down() {
                        self.cursor_cmd = (self.cursor_cmd + 1) % cmd_count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor_cmd = (self.cursor_cmd + cmd_count - 1) % cmd_count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() {
                        self.last_sfx = Some(0x21);
                        self.saved_cmd_cursor[slot.min(3)] = self.cursor_cmd;
                        if self.party[slot].is_magitek {
                            // Authentic SNES Magitek Armor top-level menu: Fight / MagiTek / Item
                            match self.cursor_cmd {
                                0 => {
                                    // Fight -> Target enemy
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Attack(0xEF),
                                        target_party: false,
                                    };
                                }
                                1 => {
                                    // MagiTek submenu (Fire Beam / Ice Beam / Bolt Beam / Heal Force)
                                    self.cursor_sub = 0;
                                    self.ui_phase = BattleUiPhase::SpecialSelect { cmd_id: 23 };
                                }
                                _ => {
                                    // Item submenu
                                    self.cursor_sub = 0;
                                    self.ui_phase = BattleUiPhase::ItemSelect;
                                }
                            }
                        } else {
                            let cmd_id = self.party[slot]
                                .stats
                                .battle_cmds
                                .get(self.cursor_cmd)
                                .copied()
                                .unwrap_or(0);
                            match cmd_id {
                                0 => {
                                    // Fight -> Target enemy
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Attack(0xEF),
                                        target_party: false,
                                    };
                                }
                                2 => {
                                    // Magic submenu
                                    self.cursor_sub = 0;
                                    self.ui_phase = BattleUiPhase::MagicSelect;
                                }
                                1 => {
                                    // Item submenu
                                    self.cursor_sub = 0;
                                    self.ui_phase = BattleUiPhase::ItemSelect;
                                }
                                3 | 4 => {
                                    // Morph / Revert (Terra Trance: toggles 2x damage output with morph_gauge timer)
                                    if !self.party[slot].stats.morph_active && self.party[slot].morph_gauge == 0 {
                                        self.party[slot].morph_gauge = 128;
                                    }
                                    self.party[slot].stats.morph_active =
                                        !self.party[slot].stats.morph_active;
                                    self.party[slot].atb = 0;
                                    self.active_actor_slot = None;
                                    self.ui_phase = BattleUiPhase::Command;
                                    self.event_vm.turn_counter += 1;
                                    let state = if self.party[slot].stats.morph_active {
                                        "morphed!"
                                    } else {
                                        "reverted!"
                                    };
                                    self.combat_log
                                        .push(format!("{} {state}", self.party[slot].stats.name));
                                }
                                5 | 6 => {
                                    // Steal / Capture -> Target enemy
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Steal,
                                        target_party: false,
                                    };
                                }
                                7 => {
                                    // Authentic SwdTech real-time 1..=8 charge gauge!
                                    self.swdtech_gauge = 0;
                                    self.ui_phase = BattleUiPhase::SwdTechCharge;
                                }
                                10 => {
                                    // Authentic Blitz D-pad/button input matched against ROM `$C4/7A40`!
                                    self.blitz_buffer.clear();
                                    self.ui_phase = BattleUiPhase::BlitzInput;
                                }
                                8 | 9 => {
                                    // Throw / Tools -> interactive ROM item submenu
                                    self.cursor_sub = 0;
                                    self.ui_phase = BattleUiPhase::SpecialSelect { cmd_id };
                                }
                                12 => {
                                    // Lore (Strago Blue Magic: uses first learned Lore from `learned_lores`)
                                    let lore_atk = self.learned_lores.first().copied().unwrap_or(0x8B);
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Attack(lore_atk),
                                        target_party: false,
                                    };
                                }
                                13 => {
                                    // Sketch (Relm: uses real ROM `MonsterSketch` `$CF/4300`)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Sketch,
                                        target_party: false,
                                    };
                                }
                                14 => {
                                    // Control (Relm: uses real ROM `MonsterControl` `$CF/3D00`)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Control,
                                        target_party: false,
                                    };
                                }
                                15 => {
                                    // Slot (Setzer: resolves 3-reel `SlotAttackTbl`)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Slot,
                                        target_party: false,
                                    };
                                }
                                24 => {
                                    // GP Rain (Setzer with Coin Toss relic)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::GpRain,
                                        target_party: false,
                                    };
                                }
                                16 => {
                                    // Rage (Gau: activates real ROM `MonsterRage` `$CF/4600` auto-loop)
                                    let rage_mid = self
                                        .enemies
                                        .iter()
                                        .find(|e| e.alive)
                                        .and_then(|e| e.monster_id)
                                        .unwrap_or(0) as u8;
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Rage(rage_mid),
                                        target_party: false,
                                    };
                                }
                                18 => {
                                    // Mimic (Gogo: repeats last party action at 0 cost)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Mimic,
                                        target_party: false,
                                    };
                                }
                                19 => {
                                    // Dance (Mog: maps Battle BG via `$ED/8E5B` -> `DanceProp` `$CF/FE80`)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Dance,
                                        target_party: false,
                                    };
                                }
                                22 => {
                                    // Jump (launches airborne for 90 frames, untargetable, lands for 1.5x)
                                    self.cursor_target =
                                        self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                    self.ui_phase = BattleUiPhase::TargetSelect {
                                        action: BattleAction::Jump,
                                        target_party: false,
                                    };
                                }
                                11 => {
                                    // Runic (Celes: absorbs next enemy magical attack as MP)
                                    self.runic_slot = Some(slot);
                                    self.party[slot].atb = 0;
                                    self.active_actor_slot = None;
                                    self.ui_phase = BattleUiPhase::Command;
                                    self.event_vm.turn_counter += 1;
                                    self.combat_log.push(format!(
                                        "{} activates Runic!",
                                        self.party[slot].stats.name
                                    ));
                                }
                                _ => {
                                    // Defend: immediate turn end, halves incoming physical damage
                                    self.party[slot].defending = true;
                                    self.party[slot].atb = 0;
                                    self.active_actor_slot = None;
                                    self.ui_phase = BattleUiPhase::Command;
                                    self.event_vm.turn_counter += 1;
                                    self.combat_log
                                        .push(format!("{} defends", self.party[slot].stats.name));
                                }
                            }
                        }
                    }
                }
                BattleUiPhase::MagicSelect => {
                    let spells = self.known_spells_for(rom, slot);
                    let n = spells.len().max(1);
                    if input.just_pressed_b() {
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if (input.held.l && !input.prev.l) || (input.held.r && !input.prev.r) {
                        if !self.esper_summoned {
                            if let Some(eid) = self.party[slot].stats.esper {
                                self.esper_summoned = true;
                                self.active_summon = Some(ActiveSummon {
                                    esper_id: eid,
                                    frames_left: 60,
                                    total_frames: 60,
                                });
                                let ename = decode_esper_name(rom, eid as usize)
                                    .unwrap_or_else(|_| format!("Esper#{eid}"));
                                self.combat_log.push(format!(
                                    "{} summoned {ename}!",
                                    self.party[slot].stats.name
                                ));
                                let atk_id = 0x36u8.saturating_add(eid);
                                self.cursor_target =
                                    self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                                self.ui_phase = BattleUiPhase::TargetSelect {
                                    action: BattleAction::Attack(atk_id),
                                    target_party: false,
                                };
                                self.last_sfx = Some(0x20);
                            }
                        }
                    } else if input.just_pressed_down() {
                        self.cursor_sub = (self.cursor_sub + 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor_sub = (self.cursor_sub + n - 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() {
                        if let Some(&spell_id) = spells.get(self.cursor_sub) {
                            let base_mp = AttackProp::decode(rom, spell_id as usize)
                                .map(|a| a.mp_cost as i32)
                                .unwrap_or(0);
                            let mp_cost = if (self.party[slot].stats.relic_flags
                                & crate::rules::RELIC_ECONOMIZER)
                                != 0
                            {
                                1.min(base_mp.max(1))
                            } else {
                                base_mp
                            };
                            if self.party[slot].stats.mp >= mp_cost {
                                let is_heal = matches!(spell_id, 0x2D | 0x2E | 0x2F | 0x30 | 0x31);
                                self.cursor_target = if is_heal {
                                    slot
                                } else {
                                    self.enemies.iter().position(|e| e.alive).unwrap_or(0)
                                };
                                self.ui_phase = BattleUiPhase::TargetSelect {
                                    action: BattleAction::Attack(spell_id),
                                    target_party: is_heal,
                                };
                                self.last_sfx = Some(0x20);
                            } else {
                                self.last_sfx = Some(0x22); // buzz: insufficient MP
                            }
                        }
                    }
                }
                BattleUiPhase::SpecialSelect { cmd_id } => {
                    let entries = Self::special_submenu_entries(rom, cmd_id, inventory);
                    let n = entries.len().max(1);
                    if input.just_pressed_b() {
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if input.just_pressed_down() {
                        self.cursor_sub = (self.cursor_sub + 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor_sub = (self.cursor_sub + n - 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() {
                        if let Some(&(_, atk_id, consume_item)) = entries.get(self.cursor_sub) {
                            if let Some(iid) = consume_item {
                                if let Some(pos) = inventory.iter().position(|(id, q)| *id == iid && *q > 0) {
                                    inventory[pos].1 -= 1;
                                    if inventory[pos].1 == 0 {
                                        inventory.remove(pos);
                                    }
                                }
                            }
                            self.cursor_target =
                                self.enemies.iter().position(|e| e.alive).unwrap_or(0);
                            self.ui_phase = BattleUiPhase::TargetSelect {
                                action: BattleAction::Attack(atk_id),
                                target_party: false,
                            };
                            self.last_sfx = Some(0x20);
                        }
                    }
                }
                BattleUiPhase::BlitzInput => {
                    // Authentic FF6 Blitz input capture matched against ROM `BlitzCode` ($C4/7A40)
                    let dir_code = match (
                        input.held.up,
                        input.held.down,
                        input.held.left,
                        input.held.right,
                    ) {
                        (false, true, true, false) => Some(7u8),  // DOWN_LEFT
                        (false, true, false, false) => Some(8u8), // DOWN
                        (false, true, false, true) => Some(9u8),  // DOWN_RIGHT
                        (false, false, false, true) => Some(10u8), // RIGHT
                        (true, false, false, true) => Some(11u8), // UP_RIGHT
                        (true, false, false, false) => Some(12u8), // UP
                        (true, false, true, false) => Some(13u8), // UP_LEFT
                        (false, false, true, false) => Some(14u8), // LEFT
                        _ => None,
                    };
                    let any_dir_edge = input.just_pressed_up()
                        || input.just_pressed_down()
                        || input.just_pressed_left()
                        || input.just_pressed_right();
                    if input.just_pressed_b() {
                        self.blitz_buffer.clear();
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if input.just_pressed_a() {
                        // Match blitz_buffer against real ROM `BlitzCode` ($C4/7A40)
                        let matched = decode_blitz_codes(rom).ok().and_then(|codes| {
                            codes.iter().position(|seq| !seq.is_empty() && *seq == self.blitz_buffer)
                        });
                        if let Some(bidx) = matched {
                            let atk_id = 0x5Du8 + (bidx as u8);
                            if let Some(t) = self.enemies.iter().position(|e| e.alive) {
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            self.combat_log.push(format!(
                                "{} executed Blitz #{}!",
                                self.party[slot].stats.name, bidx
                            ));
                        } else {
                            let msg = ff6_rom::battle::decode_attack_msg(rom, 67, None)
                                .unwrap_or_default();
                            self.combat_log.push(msg);
                            self.last_sfx = Some(0x22);
                        }
                        self.blitz_buffer.clear();
                        self.party[slot].atb = 0;
                        self.active_actor_slot = None;
                        self.ui_phase = BattleUiPhase::Command;
                        self.event_vm.turn_counter += 1;
                    } else if any_dir_edge {
                        if let Some(c) = dir_code {
                            if self.blitz_buffer.len() < 10 {
                                self.blitz_buffer.push(c);
                                self.last_sfx = Some(0x20);
                            }
                        }
                    } else if input.just_pressed_x() {
                        if self.blitz_buffer.len() < 10 {
                            self.blitz_buffer.push(3); // BLITZ_CODE::X_BUTTON
                            self.last_sfx = Some(0x20);
                        }
                    } else if input.held.y && !input.prev.y {
                        if self.blitz_buffer.len() < 10 {
                            self.blitz_buffer.push(4); // BLITZ_CODE::Y_BUTTON
                            self.last_sfx = Some(0x20);
                        }
                    } else if input.held.l && !input.prev.l {
                        if self.blitz_buffer.len() < 10 {
                            self.blitz_buffer.push(5); // BLITZ_CODE::L_BUTTON
                            self.last_sfx = Some(0x20);
                        }
                    } else if input.held.r && !input.prev.r {
                        if self.blitz_buffer.len() < 10 {
                            self.blitz_buffer.push(6); // BLITZ_CODE::R_BUTTON
                            self.last_sfx = Some(0x20);
                        }
                    }
                }
                BattleUiPhase::SwdTechCharge => {
                    // Authentic Cyan SwdTech ticking 1..=8 charge bar using ROM `BushidoLevelTbl` ($E6/F490)
                    let levels = decode_bushido_levels(rom).unwrap_or([1, 6, 12, 15, 24, 34, 44, 70]);
                    let char_lv = self.party[slot].stats.level;
                    let max_lvl = levels.iter().filter(|&&req| char_lv >= req).count().clamp(1, 8) as u16;
                    if input.just_pressed_b() {
                        self.swdtech_gauge = 0;
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if input.just_pressed_a() {
                        let lvl = ((self.swdtech_gauge / 30) + 1).min(max_lvl) as u8;
                        let atk_id = 0x55u8 + (lvl - 1);
                        if let Some(t) = self.enemies.iter().position(|e| e.alive) {
                            self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                        }
                        self.combat_log.push(format!(
                            "{} unleashed SwdTech Lv{lvl}!",
                            self.party[slot].stats.name
                        ));
                        self.swdtech_gauge = 0;
                        self.party[slot].atb = 0;
                        self.active_actor_slot = None;
                        self.ui_phase = BattleUiPhase::Command;
                        self.event_vm.turn_counter += 1;
                    } else {
                        self.swdtech_gauge = (self.swdtech_gauge + 1) % (max_lvl * 30);
                    }
                }
                BattleUiPhase::ItemSelect => {
                    let n = inventory.len().max(1);
                    if input.just_pressed_b() {
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if input.just_pressed_down() && !inventory.is_empty() {
                        self.cursor_sub = (self.cursor_sub + 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() && !inventory.is_empty() {
                        self.cursor_sub = (self.cursor_sub + n - 1) % n;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() {
                        if let Some(&(item_id, qty)) = inventory.get(self.cursor_sub) {
                            if qty > 0 {
                                self.cursor_target = slot;
                                self.ui_phase = BattleUiPhase::TargetSelect {
                                    action: BattleAction::Item(item_id),
                                    target_party: true,
                                };
                                self.last_sfx = Some(0x20);
                            }
                        }
                    }
                }
                BattleUiPhase::TargetSelect {
                    action,
                    mut target_party,
                } => {
                    if input.just_pressed_b() {
                        self.ui_phase = BattleUiPhase::Command;
                        self.last_sfx = Some(0x21);
                    } else if input.just_pressed_left() || input.just_pressed_right() {
                        target_party = !target_party;
                        self.cursor_target = if target_party {
                            self.party.iter().position(|p| p.alive).unwrap_or(0)
                        } else {
                            self.enemies.iter().position(|e| e.alive).unwrap_or(0)
                        };
                        self.ui_phase = BattleUiPhase::TargetSelect {
                            action,
                            target_party,
                        };
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_down() || input.just_pressed_up() {
                        let step: isize = if input.just_pressed_down() { 1 } else { -1 };
                        let len = if target_party {
                            self.party.len()
                        } else {
                            self.enemies.len()
                        };
                        if len > 0 {
                            for _ in 0..len {
                                self.cursor_target = ((self.cursor_target as isize + step)
                                    .rem_euclid(len as isize))
                                    as usize;
                                let is_alive = if target_party {
                                    self.party[self.cursor_target].alive
                                } else {
                                    self.enemies[self.cursor_target].alive
                                };
                                if is_alive {
                                    break;
                                }
                            }
                        }
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() {
                        match action {
                            BattleAction::Attack(atk_id) => {
                                // Deduct MP for magical spells (Economizer reduces MP cost to 1)
                                if atk_id != 0xEF && !self.party[slot].is_magitek {
                                    let base_mp = AttackProp::decode(rom, atk_id as usize)
                                        .map(|a| a.mp_cost as i32)
                                        .unwrap_or(0);
                                    let mp_cost = if (self.party[slot].stats.relic_flags
                                        & crate::rules::RELIC_ECONOMIZER)
                                        != 0
                                    {
                                        1.min(base_mp.max(1))
                                    } else {
                                        base_mp
                                    };
                                    self.party[slot].stats.mp =
                                        (self.party[slot].stats.mp - mp_cost).max(0);
                                }
                                let rf = self.party[slot].stats.relic_flags;
                                let hit_count = if atk_id == 0xEF && !target_party {
                                    let mult_genji = if (rf & crate::rules::RELIC_GENJI_GLOVE) != 0 { 2 } else { 1 };
                                    let mult_offer = if (rf & crate::rules::RELIC_OFFERING) != 0 { 4 } else { 1 };
                                    mult_genji * mult_offer
                                } else {
                                    1
                                };
                                for _ in 0..hit_count {
                                    let target_idx = if target_party {
                                        self.cursor_target.min(self.party.len().saturating_sub(1))
                                    } else if self
                                        .enemies
                                        .get(self.cursor_target)
                                        .map(|e| e.alive)
                                        .unwrap_or(false)
                                    {
                                        self.cursor_target
                                    } else if let Some(next_e) = self.enemies.iter().position(|e| e.alive) {
                                        next_e
                                    } else {
                                        break;
                                    };
                                    self.execute_attack_targeted(
                                        rom,
                                        true,
                                        slot,
                                        target_party,
                                        target_idx,
                                        atk_id,
                                        rules,
                                    );
                                }
                            }
                            BattleAction::Item(item_id) => {
                                if let Some(pos) =
                                    inventory.iter().position(|&(id, q)| id == item_id && q > 0)
                                {
                                    let t = self.cursor_target.min(self.party.len().saturating_sub(1));
                                    if let Ok(prop) = ItemProp::decode(rom, item_id as usize) {
                                        let power = (prop.power as i32).max(1);
                                        // ROM ItemProp.item_flags ($D8/5000 byte 19): bit 3 = restores MP, bit 4 = restores HP, bit 5 = cures status
                                        let heals_mp = (prop.item_flags & 0x08) != 0;
                                        let heals_hp = (prop.item_flags & 0x10) != 0 || (!heals_mp && prop.power > 0);
                                        if heals_mp {
                                            self.party[t].stats.mp =
                                                (self.party[t].stats.mp + power).min(self.party[t].stats.max_mp);
                                        }
                                        if heals_hp {
                                            self.party[t].stats.hp =
                                                (self.party[t].stats.hp + power).min(self.party[t].stats.max_hp);
                                        }
                                        if (prop.item_flags & 0x20) != 0 {
                                            self.party[t].stats.status = 0;
                                        }
                                    }
                                    inventory[pos].1 -= 1;
                                    if inventory[pos].1 == 0 {
                                        inventory.remove(pos);
                                    }
                                    let item_name = decode_item_name(rom, item_id as usize)
                                        .unwrap_or_else(|_| format!("Item#{item_id:02X}"));
                                    self.last_sfx = Some(0x20);
                                    self.combat_log.push(format!(
                                        "{} used {item_name} on {}",
                                        self.party[slot].stats.name, self.party[t].stats.name
                                    ));
                                }
                            }
                            BattleAction::Steal => {
                                let t = if self
                                    .enemies
                                    .get(self.cursor_target)
                                    .map(|e| e.alive)
                                    .unwrap_or(false)
                                {
                                    self.cursor_target
                                } else {
                                    self.enemies.iter().position(|e| e.alive).unwrap_or(0)
                                };
                                let roll = self.next_rng_u8();
                                if let Some(mid) = self.enemies.get(t).and_then(|e| e.monster_id) {
                                    if let Ok(mi) = MonsterItems::decode(rom, mid as usize) {
                                        let stolen_id = if roll < 32 && mi.steal_rare != 0xFF {
                                            Some(mi.steal_rare)
                                        } else if mi.steal_common != 0xFF {
                                            Some(mi.steal_common)
                                        } else if mi.steal_rare != 0xFF {
                                            Some(mi.steal_rare)
                                        } else {
                                            None
                                        };
                                        if let Some(item_id) = stolen_id {
                                            if let Some(e) = inventory.iter_mut().find(|(id, _)| *id == item_id) {
                                                e.1 = e.1.saturating_add(1).min(99);
                                            } else if inventory.len() < 256 {
                                                inventory.push((item_id, 1));
                                            }
                                            let name = decode_item_name(rom, item_id as usize)
                                                .unwrap_or_else(|_| format!("Item#{item_id:02X}"));
                                            self.combat_log.push(format!(
                                                "{} stole {name}!",
                                                self.party[slot].stats.name
                                            ));
                                            self.floating_damages.push(FloatingDamage {
                                                tile_x: ((self.enemies[t].x.max(8) as usize) / 8).min(24),
                                                tile_y: ((self.enemies[t].y.max(8) as usize) / 8).min(17),
                                                text: "STOLE!".to_string(),
                                                frames_left: 45,
                                            });
                                        } else {
                                            let msg = ff6_rom::battle::decode_attack_msg(rom, 2, None)
                                                .unwrap_or_default();
                                            self.combat_log.push(msg);
                                        }
                                    }
                                }
                                self.last_sfx = Some(0x20);
                            }
                            BattleAction::Special(cmd_id) => {
                                let t = if self
                                    .enemies
                                    .get(self.cursor_target)
                                    .map(|e| e.alive)
                                    .unwrap_or(false)
                                {
                                    self.cursor_target
                                } else {
                                    self.enemies.iter().position(|e| e.alive).unwrap_or(0)
                                };
                                // Real ROM attack IDs: SwdTech Dispatch=0x55, Throw=0xEF, Tools AutoCrossbow=0x66, Blitz Pummel=0x5D
                                let atk_id = match cmd_id {
                                    7 => 0x55,
                                    9 => 0x66,
                                    10 => 0x5D,
                                    _ => 0xEF,
                                };
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            BattleAction::Defend => {
                                self.party[slot].defending = true;
                            }
                            BattleAction::Sketch => {
                                let t = self.pick_alive_enemy_target();
                                let atk_id = self
                                    .enemies
                                    .get(t)
                                    .and_then(|e| e.monster_id)
                                    .and_then(|mid| decode_monster_sketch(rom, mid as usize).ok())
                                    .map(|[rare, common]| {
                                        if self.next_rng_u8() < 64 { rare } else { common }
                                    })
                                    .unwrap_or(0xEF);
                                self.combat_log.push(format!(
                                    "{} sketched enemy attack 0x{atk_id:02X}!",
                                    self.party[slot].stats.name
                                ));
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            BattleAction::Control => {
                                let t = self.pick_alive_enemy_target();
                                let atk_id = self
                                    .enemies
                                    .get(t)
                                    .and_then(|e| e.monster_id)
                                    .and_then(|mid| decode_monster_control(rom, mid as usize).ok())
                                    .map(|cmds| {
                                        cmds.iter()
                                            .copied()
                                            .find(|&c| c != 0xFF)
                                            .unwrap_or(0xEF)
                                    })
                                    .unwrap_or(0xEF);
                                if let Some(enemy) = self.enemies.get_mut(t) {
                                    enemy.controlled_by = Some(slot);
                                }
                                self.combat_log.push(format!(
                                    "{} took Control (attack 0x{atk_id:02X})!",
                                    self.party[slot].stats.name
                                ));
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            BattleAction::Slot => {
                                // Real ROM Bank `$C2` `SlotAttackTbl` (`$C2/4E4A`, action_2.asm:432)
                                let slot_tbl = ff6_rom::battle::read_slot_attack_table(rom)
                                    .unwrap_or([0x94, 0x94, 0x43, 0xFF, 0x80, 0x7F, 0x81, 0xFE]);
                                let roll = (self.next_rng_u8() & 7) as usize;
                                let atk_id = slot_tbl[roll];
                                if atk_id == 0xFE {
                                    // Lagomorph heals all alive party members!
                                    for p in &mut self.party {
                                        if p.alive {
                                            p.stats.hp = (p.stats.hp + 80).min(p.stats.max_hp);
                                        }
                                    }
                                    self.combat_log.push(format!(
                                        "{} rolled Slot -> Lagomorph (party healed!)",
                                        self.party[slot].stats.name
                                    ));
                                } else {
                                    let t = self.pick_alive_enemy_target();
                                    let resolved = if atk_id == 0xFF { 0x43 } else { atk_id };
                                    self.combat_log.push(format!(
                                        "{} rolled Slot -> attack 0x{resolved:02X}!",
                                        self.party[slot].stats.name
                                    ));
                                    self.execute_attack_targeted(rom, true, slot, false, t, resolved, rules);
                                }
                            }
                            BattleAction::GpRain => {
                                let lv = self.party[slot].stats.level.max(1) as i32;
                                let alive_cnt = self.enemies.iter().filter(|e| e.alive).count().max(1) as i32;
                                let dmg = ((lv * 30) * 2 / alive_cnt).max(1);
                                for ei in 0..self.enemies.len() {
                                    if self.enemies[ei].alive {
                                        self.enemies[ei].stats.hp = (self.enemies[ei].stats.hp - dmg).max(0);
                                        if self.enemies[ei].stats.hp == 0 {
                                            self.enemies[ei].alive = false;
                                        }
                                    }
                                }
                                self.combat_log.push(format!(
                                    "{} threw GP Rain ({dmg} dmg to all enemies)!",
                                    self.party[slot].stats.name
                                ));
                            }
                            BattleAction::Rage(mid) => {
                                self.party[slot].rage_monster = Some(mid);
                                let atk_id = decode_monster_rage(rom, mid as usize)
                                    .map(|[a0, a1]| if (self.next_rng_u8() & 1) == 0 { a0 } else { a1 })
                                    .unwrap_or(0xEF);
                                let t = self.pick_alive_enemy_target();
                                self.combat_log.push(format!(
                                    "{} Rages (monster #{mid} -> 0x{atk_id:02X})!",
                                    self.party[slot].stats.name
                                ));
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            BattleAction::Dance => {
                                let dance_id = decode_battle_bg_dance(rom, self.battle_bg_id as usize)
                                    .unwrap_or(0)
                                    .min(7);
                                self.party[slot].active_dance = Some(dance_id);
                                let atk_id = self.pick_dance_attack(rom, dance_id);
                                let t = self.pick_alive_enemy_target();
                                self.combat_log.push(format!(
                                    "{} starts Dance #{dance_id} -> 0x{atk_id:02X}!",
                                    self.party[slot].stats.name
                                ));
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                            BattleAction::Jump => {
                                let t = self.pick_alive_enemy_target();
                                self.party[slot].airborne_frames = 90;
                                self.party[slot].airborne_target = t;
                                self.combat_log.push(format!(
                                    "{} leaped into the air!",
                                    self.party[slot].stats.name
                                ));
                            }
                            BattleAction::Mimic => {
                                let prev = self.last_party_action.unwrap_or(BattleAction::Attack(self.last_action_atk));
                                let t = self.pick_alive_enemy_target();
                                let atk_id = match prev {
                                    BattleAction::Attack(id) => id,
                                    _ => self.last_action_atk,
                                };
                                self.combat_log.push(format!(
                                    "{} Mimicked action 0x{atk_id:02X}!",
                                    self.party[slot].stats.name
                                ));
                                self.execute_attack_targeted(rom, true, slot, false, t, atk_id, rules);
                            }
                        }
                        if !matches!(action, BattleAction::Mimic) {
                            self.last_party_action = Some(action);
                        }
                        // Morph/Trance gauge decays each turn while morphed and auto-reverts at 0
                        if self.party[slot].stats.morph_active {
                            self.party[slot].morph_gauge = self.party[slot].morph_gauge.saturating_sub(32);
                            if self.party[slot].morph_gauge == 0 {
                                self.party[slot].stats.morph_active = false;
                                self.combat_log.push(format!(
                                    "{}'s Morph wore off!",
                                    self.party[slot].stats.name
                                ));
                            }
                        }
                        self.party[slot].atb = 0;
                        self.active_actor_slot = None;
                        self.ui_phase = BattleUiPhase::Command;
                        self.event_vm.turn_counter += 1;
                    }
                }
            }
            return self.last_sfx;
        }

        // ATB Wait Mode: pause all ATB gauges while inside Magic/Item/Special/Target submenus
        if self.atb_wait_mode && !matches!(self.ui_phase, BattleUiPhase::Command) {
            return self.last_sfx;
        }

        // Tick Jump airborne landing timers (lands for 1.5x damage on target!)
        for i in 0..self.party.len() {
            if self.party[i].alive && self.party[i].airborne_frames > 0 {
                self.party[i].airborne_frames -= 1;
                if self.party[i].airborne_frames == 0 {
                    let t = if self
                        .enemies
                        .get(self.party[i].airborne_target)
                        .map(|e| e.alive)
                        .unwrap_or(false)
                    {
                        self.party[i].airborne_target
                    } else {
                        self.enemies.iter().position(|e| e.alive).unwrap_or(0)
                    };
                    if let Some(enemy) = self.enemies.get(t) {
                        if enemy.alive {
                            let before_hp = enemy.stats.hp;
                            self.execute_attack_targeted(rom, true, i, false, t, 0xEF, rules);
                            // Add +50% Jump bonus damage (1.5x total)
                            let dealt = (before_hp - self.enemies[t].stats.hp).max(0);
                            let bonus = dealt / 2;
                            if bonus > 0 && self.enemies[t].alive {
                                self.enemies[t].stats.hp = (self.enemies[t].stats.hp - bonus).max(0);
                                if self.enemies[t].stats.hp == 0 {
                                    self.enemies[t].alive = false;
                                }
                            }
                            self.combat_log.push(format!(
                                "{} landed Jump (+{bonus} bonus)!",
                                self.party[i].stats.name
                            ));
                        }
                    }
                }
            }
        }

        // Pause ATB while Stopped (0x0010), Petrified (0x0040), or Asleep (0x0200_0000)
        const ATB_PAUSE_MASK: u32 = 0x0200_0050;
        for i in 0..self.party.len() {
            if !self.party[i].alive
                || self.party[i].airborne_frames > 0
                || (self.party[i].stats.status & ATB_PAUSE_MASK) != 0
            {
                continue;
            }
            let haste = (self.party[i].stats.status & 0x0800) != 0;
            let slow = (self.party[i].stats.status & 0x0400) != 0;
            let step = rules.atb_step(self.party[i].stats.speed, haste, slow, false, self.battle_speed);
            self.party[i].atb = self.party[i].atb.saturating_add(step);
            if self.party[i].atb >= 65536 {
                // Confuse (0x0020_0000): automatically attack a random living target
                if (self.party[i].stats.status & 0x0020_0000) != 0 {
                    self.party[i].atb = 0;
                    if let Some(t) = self.party.iter().position(|p| p.alive && p.airborne_frames == 0) {
                        self.execute_attack_targeted(rom, true, i, true, t, 0xEF, rules);
                        self.event_vm.turn_counter += 1;
                    }
                } else if let Some(mid) = self.party[i].rage_monster {
                    // Gau's Rage auto-loop (`$CF/4600`: 50% Battle / 50% Special)
                    self.party[i].atb = 0;
                    let atk_id = decode_monster_rage(rom, mid as usize)
                        .map(|[a0, a1]| if (self.next_rng_u8() & 1) == 0 { a0 } else { a1 })
                        .unwrap_or(0xEF);
                    if let Some(t) = self.enemies.iter().position(|e| e.alive) {
                        self.execute_attack_targeted(rom, true, i, false, t, atk_id, rules);
                        self.event_vm.turn_counter += 1;
                    }
                } else if let Some(dance_id) = self.party[i].active_dance {
                    // Mog's Dance auto-loop (`$CF/FE80`: 7/16, 5/16, 3/16, 1/16)
                    self.party[i].atb = 0;
                    let atk_id = self.pick_dance_attack(rom, dance_id);
                    if let Some(t) = self.enemies.iter().position(|e| e.alive) {
                        self.execute_attack_targeted(rom, true, i, false, t, atk_id, rules);
                        self.event_vm.turn_counter += 1;
                    }
                } else if self.active_actor_slot.is_none() {
                    self.party[i].atb = 65536;
                    self.active_actor_slot = Some(i);
                    self.cursor_cmd = if self.cursor_memory {
                        self.saved_cmd_cursor[i.min(3)]
                    } else {
                        0
                    };
                    self.ui_phase = BattleUiPhase::Command;
                }
            }
        }

        for i in 0..self.enemies.len() {
            if !self.enemies[i].alive || (self.enemies[i].stats.status & ATB_PAUSE_MASK) != 0 {
                continue;
            }
            let haste = (self.enemies[i].stats.status & 0x0800) != 0;
            let slow = (self.enemies[i].stats.status & 0x0400) != 0;
            let step = rules.atb_step(self.enemies[i].stats.speed, haste, slow, true, self.battle_speed);
            self.enemies[i].atb = self.enemies[i].atb.saturating_add(step);
            if self.enemies[i].atb >= 65536 {
                self.enemies[i].atb = 0;
                let atk_id = self.pick_monster_ai_attack(i);
                // Auto-learn enemy Blue Magic Lore (0x8B..=0xA2) if Strago (char_id=7) is alive in party!
                if (0x8B..=0xA2).contains(&atk_id)
                    && self.party.iter().any(|p| p.alive && p.stats.char_id == 7)
                    && !self.learned_lores.contains(&atk_id)
                {
                    self.learned_lores.push(atk_id);
                    self.combat_log.push(format!("Strago learned Lore 0x{atk_id:02X}!"));
                }
                if let Some(target_idx) = self.party.iter().position(|p| p.alive && p.airborne_frames == 0) {
                    self.execute_attack(rom, false, i, target_idx, atk_id, rules);
                    self.event_vm.turn_counter += 1;
                    break;
                }
            }
        }

        self.last_sfx
    }

    fn pick_alive_enemy_target(&self) -> usize {
        if self.enemies.get(self.cursor_target).map(|e| e.alive).unwrap_or(false) {
            self.cursor_target
        } else {
            self.enemies.iter().position(|e| e.alive).unwrap_or(0)
        }
    }

    /// Pick one of Mog's 4 Dance attacks from real ROM `DanceProp` (`$CF/FE80`) using SNES 7/16, 5/16, 3/16, 1/16 weights.
    fn pick_dance_attack(&mut self, rom: &Rom, dance_id: u8) -> u8 {
        let attacks = decode_dance_prop(rom, dance_id as usize).unwrap_or([0x71; 4]);
        let r = self.next_rng_u8() & 0x0F;
        if r < 7 {
            attacks[0]
        } else if r < 12 {
            attacks[1]
        } else if r < 15 {
            attacks[2]
        } else {
            attacks[3]
        }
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
                MonsterAiOp::Condition(cond, arg1, arg2) => {
                    let satisfied = match cond {
                        0x04 => {
                            // Elemental hit / generic condition: treat as false unless turn > 0
                            self.event_vm.turn_counter > 0
                        }
                        0x06 => {
                            // Self HP below arg2 * 128
                            self.enemies[enemy_idx].stats.hp < (arg2 as i32) * 128
                        }
                        0x07 => {
                            // Self MP below arg2
                            self.enemies[enemy_idx].stats.mp < (arg2 as i32)
                        }
                        0x08 => {
                            // Self has status bit
                            (self.enemies[enemy_idx].stats.status & (1u32 << (arg2 & 31))) != 0
                        }
                        0x0B => {
                            // Turn counter >= arg1
                            self.event_vm.turn_counter >= (arg1 as u32)
                        }
                        0x10 => {
                            // Alive enemy count <= arg2
                            self.enemies.iter().filter(|e| e.alive).count() <= (arg2 as usize)
                        }
                        0x11 => {
                            // Alive party count <= arg2
                            self.party.iter().filter(|p| p.alive).count() <= (arg2 as usize)
                        }
                        _ => false,
                    };
                    pc += 1;
                    if !satisfied {
                        // Skip forward to matching EndIfOrSection (`$FE`) or EndScript (`$FF`)
                        while pc < script.len() {
                            if matches!(
                                script[pc],
                                MonsterAiOp::EndIfOrSection | MonsterAiOp::EndScript
                            ) {
                                pc += 1;
                                break;
                            }
                            pc += 1;
                        }
                    }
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

    /// Return the sorted, deduplicated spell list for party member `slot`:
    /// Esper-learned spells (`spell_progress[id] >= 100`) merged with Terra/Celes natural magic.
    pub fn known_spells_for(&self, rom: &Rom, slot: usize) -> Vec<u8> {
        let mut spells: Vec<u8> = Vec::new();
        if let Some(unit) = self.party.get(slot) {
            for (id, &pct) in unit.stats.spell_progress.iter().enumerate() {
                if pct >= 100 && id < 54 {
                    spells.push(id as u8);
                }
            }
            if let Ok((terra, celes)) = read_natural_magic(rom) {
                let nat = match unit.stats.char_id {
                    0 => &terra[..],
                    6 => &celes[..],
                    _ => &[],
                };
                for &(spell_id, req_lv) in nat {
                    if unit.stats.level >= req_lv && !spells.contains(&spell_id) {
                        spells.push(spell_id);
                    }
                }
            }
        }
        spells.sort_unstable();
        spells.dedup();
        spells
    }

    /// Build submenu entries `(label, rom_attack_id, optional_consumed_item_id)` for
    /// MagiTek (`23`), SwdTech (`7`), Throw (`8`), Tools (`9`), and Blitz (`10`) directly from ROM name tables.
    pub fn special_submenu_entries(
        rom: &Rom,
        cmd_id: u8,
        inventory: &[(u8, u8)],
    ) -> Vec<(String, u8, Option<u8>)> {
        match cmd_id {
            23 => [0x83u8, 0x85, 0x84, 0x87]
                .into_iter()
                .map(|id| {
                    let name = ff6_rom::battle::decode_attack_name(rom, id as usize)
                        .unwrap_or_default();
                    (name, id, None)
                })
                .collect(),
            7 => (0..8usize)
                .map(|i| {
                    let name = ff6_rom::battle::decode_bushido_name(rom, i)
                        .unwrap_or_default();
                    (name, 0x55 + i as u8, None)
                })
                .collect(),
            9 => {
                // Real ROM Tools items ($A3..=$AA -> attack IDs $66..=$6D)
                let owned: Vec<_> = inventory
                    .iter()
                    .filter(|(iid, q)| *q > 0 && (0xA3..=0xAA).contains(iid))
                    .map(|&(iid, _)| {
                        let name = decode_item_name(rom, iid as usize)
                            .unwrap_or_default();
                        (name, 0x66 + (iid - 0xA3), None)
                    })
                    .collect();
                if owned.is_empty() {
                    [0xA4u8, 0xA7, 0xA8]
                        .into_iter()
                        .map(|iid| {
                            let name = decode_item_name(rom, iid as usize).unwrap_or_default();
                            (name, 0x66 + (iid - 0xA3), None)
                        })
                        .collect()
                } else {
                    owned
                }
            }
            10 => (0..8usize)
                .map(|i| {
                    let atk_id = 0x5D + i as u8;
                    let name = ff6_rom::battle::decode_attack_name(rom, atk_id as usize)
                        .unwrap_or_default();
                    (name, atk_id, None)
                })
                .collect(),
            8 => {
                let throwable: Vec<_> = inventory
                    .iter()
                    .filter(|(_, q)| *q > 0)
                    .take(8)
                    .map(|&(iid, _)| {
                        let name = decode_item_name(rom, iid as usize)
                            .unwrap_or_else(|_| "Shuriken".to_string());
                        (name, 0xEF, Some(iid))
                    })
                    .collect();
                if throwable.is_empty() {
                    vec![("Shuriken".to_string(), 0xEF, None)]
                } else {
                    throwable
                }
            }
            _ => vec![("Attack".to_string(), 0xEF, None)],
        }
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
        self.execute_attack_targeted(
            rom,
            attacker_is_party,
            attacker_idx,
            !attacker_is_party,
            target_idx,
            attack_id,
            rules,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_attack_targeted(
        &mut self,
        rom: &Rom,
        attacker_is_party: bool,
        attacker_idx: usize,
        target_is_party: bool,
        target_idx: usize,
        attack_id: u8,
        rules: &dyn CombatRuleset,
    ) -> DamageOutcome {
        let atk_prop: Option<AttackProp> = AttackProp::decode(rom, attack_id as usize).ok();
        let anim_prop: Option<AttackAnimProp> = AttackAnimProp::decode(rom, attack_id as usize).ok();

        let is_magical = attack_id != 0xEF;
        let is_heal = matches!(attack_id, 0x8B | 0x2D | 0x2E | 0x2F | 0x30 | 0x31);
        self.last_action_atk = attack_id;
        // Set attacker battle pose (AttackLunge for physical, CastMagic for spells/specials)
        if attacker_is_party {
            if let Some(a) = self.party.get_mut(attacker_idx) {
                a.pose = if is_magical { BattlePose::CastMagic } else { BattlePose::AttackLunge };
                a.pose_timer = if is_magical { 22 } else { 18 };
            }
        }
        // Reflect (0x0080_0000): bounce single-target reflectable magic back to attacker's side
        let reflectable = is_magical && atk_prop.as_ref().map(|a| (a.misc_flags & 0x04) == 0).unwrap_or(true);
        let mut target_is_party = target_is_party;
        let mut target_idx = target_idx;
        if reflectable {
            let target_has_reflect = if target_is_party {
                self.party.get(target_idx).map(|u| (u.stats.status & 0x0080_0000) != 0).unwrap_or(false)
            } else {
                self.enemies.get(target_idx).map(|u| (u.stats.status & 0x0080_0000) != 0).unwrap_or(false)
            };
            if target_has_reflect {
                target_is_party = attacker_is_party;
                target_idx = if target_is_party {
                    self.party.iter().position(|u| u.alive).unwrap_or(0)
                } else {
                    self.enemies.iter().position(|u| u.alive).unwrap_or(0)
                };
                self.floating_damages.push(FloatingDamage {
                    tile_x: 12,
                    tile_y: 8,
                    text: "REFLECT".to_string(),
                    frames_left: 40,
                });
                self.combat_log.push("Spell reflected!".to_string());
            }
        }
        // Runic (Celes): absorb incoming enemy magical attack as MP!
        if !attacker_is_party && is_magical {
            if let Some(rslot) = self.runic_slot.take() {
                if self.party.get(rslot).map(|u| u.alive).unwrap_or(false) {
                    let mp_gain = atk_prop.as_ref().map(|a| a.mp_cost as i32).unwrap_or(10).max(8);
                    let u = &mut self.party[rslot];
                    u.stats.mp = (u.stats.mp + mp_gain).min(u.stats.max_mp);
                    let tx = ((u.x.max(8) as usize) / 8).min(25);
                    let ty = ((u.y.max(8) as usize) / 8).min(17);
                    self.floating_damages.push(FloatingDamage {
                        tile_x: tx,
                        tile_y: ty,
                        text: format!("+{mp_gain}MP"),
                        frames_left: 45,
                    });
                    self.combat_log
                        .push(format!("{} absorbed spell (+{mp_gain} MP)!", u.stats.name));
                    return DamageOutcome {
                        hit: true,
                        damage: 0,
                        healed: true,
                        critical: false,
                        log_note: format!("Runic +{mp_gain}MP"),
                    };
                }
            }
        }
        let ctx = AttackContext {
            attack_id,
            is_magical,
            spell_power: atk_prop.as_ref().map(|a| a.spell_power.max(16)).unwrap_or(24),
            hit_rate: atk_prop.as_ref().map(|a| a.hit_rate.max(100)).unwrap_or(100),
            element: atk_prop.as_ref().map(|a| a.element).unwrap_or(0),
            mp_cost: atk_prop.as_ref().map(|a| a.mp_cost).unwrap_or(0),
            is_heal,
            ignore_defense: atk_prop.as_ref().map(|a| (a.misc_flags & 0x20) != 0).unwrap_or(false),
            is_crit: (self.next_rng_u8() & 31) == 0,
        };

        let rng = self.next_rng_u8();
        let attacker_stats = if attacker_is_party {
            self.party[attacker_idx].stats.clone()
        } else {
            self.enemies[attacker_idx].stats.clone()
        };
        let (defender_stats, defender_defending) = if target_is_party {
            (
                self.party[target_idx].stats.clone(),
                self.party[target_idx].defending,
            )
        } else {
            (
                self.enemies[target_idx].stats.clone(),
                self.enemies[target_idx].defending,
            )
        };

        let mut outcome = rules.resolve_attack(&attacker_stats, &defender_stats, &ctx, rng);
        if attacker_is_party && attacker_stats.morph_active && !outcome.healed {
            outcome.damage = outcome.damage.saturating_mul(2).min(9999);
        }
        if !outcome.healed && !is_magical && defender_defending {
            outcome.damage /= 2;
        }

        if !target_is_party {
            let mut died_mid = None;
            {
                let def = &mut self.enemies[target_idx];
                if outcome.healed {
                    def.stats.hp = (def.stats.hp + outcome.damage).min(def.stats.max_hp);
                } else {
                    def.stats.hp = (def.stats.hp - outcome.damage).max(0);
                    if def.stats.hp == 0 && def.alive {
                        def.alive = false;
                        self.exp_earned += def.exp_reward as u32;
                        self.gil_earned += def.gil_reward as u32;
                        died_mid = def.monster_id;
                    }
                }
            }
            if let Some(mid) = died_mid {
                let drop_roll = self.next_rng_u8();
                if let Ok(mi) = MonsterItems::decode(rom, mid as usize) {
                    let drop_id = if drop_roll < 32 && mi.drop_rare != 0xFF {
                        Some(mi.drop_rare)
                    } else if mi.drop_common != 0xFF {
                        Some(mi.drop_common)
                    } else {
                        None
                    };
                    if let Some(id) = drop_id {
                        self.drops_earned.push(id);
                    }
                }
            }
        } else {
            let def = &mut self.party[target_idx];
            if outcome.healed {
                def.stats.hp = (def.stats.hp + outcome.damage).min(def.stats.max_hp);
            } else {
                def.stats.hp = (def.stats.hp - outcome.damage).max(0);
                // Physical damage wakes Sleep (0x0200_0000) and clears Confuse (0x0020_0000)
                if !is_magical && outcome.damage > 0 {
                    def.stats.status &= !(0x0220_0000);
                }
                if outcome.damage > 0 {
                    def.pose = BattlePose::HitRecoil;
                    def.pose_timer = 12;
                }
                if def.stats.hp == 0 {
                    if (def.stats.status & 0x0400_0000) != 0 {
                        // Reraise (Life 3): revive immediately with 1/8 max HP and clear Reraise
                        def.stats.status &= !0x0400_0000;
                        def.stats.hp = (def.stats.max_hp / 8).max(1);
                        def.alive = true;
                        self.floating_damages.push(FloatingDamage {
                            tile_x: ((def.x.max(8) as usize) / 8).min(24),
                            tile_y: ((def.y.max(8) as usize) / 8).min(16),
                            text: "RERAISE".to_string(),
                            frames_left: 45,
                        });
                        self.combat_log.push(format!("{} revived by Reraise!", def.stats.name));
                    } else {
                        def.alive = false;
                    }
                }
            }
        }

        self.anim_vm = BattleAnimVm::start_from_rom(rom, attack_id, anim_prop.as_ref());
        let (vfx_x, vfx_y) = if !target_is_party {
            let def = &self.enemies[target_idx];
            (def.x, def.y)
        } else {
            let def = &self.party[target_idx];
            (def.x, def.y)
        };
        self.anim_vm.target_x = vfx_x;
        self.anim_vm.target_y = vfx_y;
        self.anim_vm.element = atk_prop.as_ref().map(|a| a.element).unwrap_or(0);
        self.last_sfx = Some(self.anim_vm.sfx1);

        // Spawn floating damage/heal number over the target on BG3
        let (tx, ty) = if !target_is_party {
            let def = &self.enemies[target_idx];
            (((def.x.max(8) as usize) / 8).min(26), ((def.y.max(8) as usize) / 8).min(17))
        } else {
            let def = &self.party[target_idx];
            (((def.x.max(8) as usize) / 8).min(26), ((def.y.max(8) as usize) / 8).min(17))
        };
        let popup_text = if !outcome.hit {
            "MISS".to_string()
        } else if outcome.healed {
            format!("+{}", outcome.damage)
        } else {
            format!("{}", outcome.damage)
        };
        self.floating_damages.push(FloatingDamage {
            tile_x: tx,
            tile_y: ty,
            text: popup_text,
            frames_left: 45,
        });

        let note = if outcome.log_note.is_empty() {
            format!(
                "{} -> {} (atk #{attack_id:02X}): {} {}",
                attacker_stats.name,
                defender_stats.name,
                outcome.damage,
                if outcome.healed { "healed" } else { "dmg" }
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
    /// `BattleBGTilesPtrs` (`$E7/1848`), `WindowPal` (`$ED/1C00`), plus real ROM monster & party battle sprites.
    pub fn upload_battle_bg(&mut self, rom: &Rom, ppu: &mut SPpu, bg_id: u8) {
        if let Ok(bg) = BattleBgAssets::decode(rom, bg_id) {
            // Upload exact LoadBattleBG chunks without overwriting VRAM_BG3_CHR ($3000) or BG2 monster CHR ($3400..$4800):
            // - gfx_0 + gfx_1: bytes 0x0000..0x3000 -> VRAM $1000..$2800
            // - gfx_2:         bytes 0x7000..0x9000 -> VRAM $4800..$5800
            if bg.vram_gfx.len() >= 0x3000 {
                ppu.upload_vram_bytes(VRAM_BATTLE_BG1_CHR, &bg.vram_gfx[0x0000..0x3000]);
            }
            if bg.vram_gfx.len() >= 0x9000 {
                ppu.upload_vram_bytes(0x4800, &bg.vram_gfx[0x7000..0x9000]);
            }
            let map_base = crate::field::VRAM_BG1_MAP as usize;
            for (i, &entry) in bg.tilemap.iter().enumerate().take(1024) {
                ppu.vram[map_base + i] = entry;
            }
            // BattleBGPal ($E7/0150) populates BG palettes 5, 6, 7 (CGRAM entries 80..128)
            for (i, &c) in bg.palettes.iter().enumerate().take(48) {
                ppu.cgram[80 + i] = c;
            }
            ppu.cgram[0] = 0x0000;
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
        self.upload_battle_sprites(rom, ppu);
    }

    /// Decode and upload real ROM monster sprites (`MonsterGfx` + `MonsterStencil` + `MonsterPal`) into BG2
    /// and real ROM party battle sprites (`vehicle.4bpp` / `MapSpriteGfx` + `MapSpritePal`) into OBJ VRAM.
    pub fn upload_battle_sprites(&mut self, rom: &Rom, ppu: &mut SPpu) {
        // 1. Clear BG2 monster CHR ($3400..$4800) and BG2 tilemap ($6400..$6800)
        for w in (VRAM_BATTLE_BG2_CHR as usize)..0x4800usize {
            ppu.vram[w] = 0;
        }
        for w in (VRAM_BATTLE_BG2_MAP as usize)..(VRAM_BATTLE_BG2_MAP as usize + 1024) {
            ppu.vram[w] = 0;
        }
        self.enemy_bg2_tiles.clear();

        // Tile 0 of BG2 CHR is kept all-zero (transparent)
        let mut next_tile: u16 = 1;
        let max_tiles: u16 = ((0x4800 - VRAM_BATTLE_BG2_CHR) / 16) as u16; // 320 4bpp tiles

        for (idx, e) in self.enemies.iter().enumerate() {
            let mut placements = Vec::new();
            let pal_slot = 1 + (idx % 4); // BG palettes 1..=4 (CGRAM 16..80)
            if let Some(mid) = e.monster_id {
                if let Ok(gfx) = decode_monster_gfx(rom, mid as usize) {
                    let pal_base = pal_slot * 16;
                    ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&gfx.palette);
                    let base_tx = (e.x.max(8) as usize) / 8;
                    let base_ty = (e.y.max(8) as usize) / 8;
                    for (gx, gy, tile_4bpp) in &gfx.tiles {
                        if next_tile >= max_tiles {
                            break;
                        }
                        let vram_word = VRAM_BATTLE_BG2_CHR + next_tile * 16;
                        ppu.upload_vram_bytes(vram_word, tile_4bpp);
                        let tx = base_tx + (*gx as usize);
                        let ty = base_ty + (*gy as usize);
                        if tx < 32 && ty < 19 {
                            let entry = (next_tile & 0x03FF) | ((pal_slot as u16) << 10) | (1 << 13);
                            placements.push((ty * 32 + tx, entry));
                        }
                        next_tile += 1;
                    }
                }
            }
            self.enemy_bg2_tiles.push(placements);
        }

        // 2. Upload real ROM MapSpritePal ($E6/8000) + BattleCharPal ($ED/6300) into OBJ CGRAM 128..256
        if let Ok(spal) = decode_map_sprite_palettes(rom) {
            ppu.cgram[128..256].copy_from_slice(&spal);
        }
        if !self.party.iter().any(|p| p.is_magitek) {
            for (slot, p) in self.party.iter().enumerate().take(4) {
                if let Ok(pal) = decode_battle_char_palette(rom, p.stats.char_id) {
                    let base = 128 + slot * 16;
                    ppu.cgram[base..base + 16].copy_from_slice(&pal);
                }
            }
        }

        // 3. Upload real ROM party sprites into VRAM_BATTLE_OBJ_CHR ($0000..$1000)
        for w in (VRAM_BATTLE_OBJ_CHR as usize)..(VRAM_BATTLE_BG1_CHR as usize) {
            ppu.vram[w] = 0;
        }
        let any_magitek = self.party.iter().any(|p| p.is_magitek);
        if any_magitek {
            if let Ok(veh) = read_vehicle_gfx(rom) {
                // `vehicle.4bpp` is in SNES 16-tile OAM row stride; upload full 256-tile bank
                let len = veh.len().min(0x2000);
                ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR, &veh[..len]);
            }
        } else {
            // Upload each party member's real ROM MapSpriteGfx (16 tiles = 512 bytes per slot)
            for (slot, _p) in self.party.iter().enumerate().take(4) {
                if let Ok(tiles) = read_map_sprite_gfx(rom, slot as u8, 16) {
                    let word_off = VRAM_BATTLE_OBJ_CHR + (slot as u16) * 256;
                    ppu.upload_vram_bytes(word_off, &tiles);
                }
            }
        }
        // 4. Decode and upload real ROM battle damage digits (`StatusGfx` $D2/E000 -> OBJ tiles 0xF0..=0xFB)
        if let Ok(dgfx) = decode_battle_damage_digits(rom) {
            for (d, tile_bytes) in dgfx.digits.iter().enumerate() {
                ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + (0xF0 + d as u16) * 16, tile_bytes);
            }
            for (m, tile_bytes) in dgfx.miss.iter().enumerate() {
                ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + (0xFA + m as u16) * 16, tile_bytes);
            }
            self.dmg_digits_gfx = Some(dgfx);
        }
    }

    pub fn render(&self, rom: &Rom, ppu: &mut SPpu, fb: &mut [u8], inventory: &[(u8, u8)]) {
        ppu.clear_oam();
        ppu.clear_hdma();
        clear_bg3(ppu);

        ppu.bg_mode = 1;
        // Keep bg3_top_priority = false so OBJ priority 3 (pointing-hand cursor) renders IN FRONT OF the bottom BG3 battle windows.
        ppu.bg3_top_priority = false;
        ppu.tm = LAYER_BG1 | LAYER_BG2 | LAYER_BG3 | LAYER_OBJ;
        ppu.brightness = 15;
        ppu.bg[0].map_base = crate::field::VRAM_BG1_MAP;
        ppu.bg[0].chr_base = VRAM_BATTLE_BG1_CHR;
        ppu.bg[0].hofs = 0;
        ppu.bg[0].vofs = 0;
        ppu.bg[1].map_base = VRAM_BATTLE_BG2_MAP;
        ppu.bg[1].chr_base = VRAM_BATTLE_BG2_CHR;
        ppu.bg[1].hofs = if self.anim_vm.active { self.anim_vm.offset_x as i32 } else { 0 };
        ppu.bg[1].vofs = if self.anim_vm.active { self.anim_vm.offset_y as i32 } else { 0 };
        ppu.obj_chr_base = VRAM_BATTLE_OBJ_CHR;
        ppu.obj_small_size = 8;
        ppu.obj_large_size = 16;
        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BATTLE_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;

        // Upload a guaranteed-transparent 4bpp tile at BG1 tile 0x3FF (VRAM 0x4FF0, outside gfx_0/1/2)
        // and fill rows 19..28 with it so BG1 never occludes the bottom BG3 battle window while keeping
        // `bg3_top_priority = false` (allowing OBJ priority 3 pointing-hand cursor to render ON TOP of the command box).
        let zero_tile_4bpp = [0u8; 32];
        ppu.upload_vram_bytes(VRAM_BATTLE_BG1_CHR + 0x3FF * 16, &zero_tile_4bpp);
        let bg1_base = crate::field::VRAM_BG1_MAP as usize;
        for ty in 19..28usize {
            for tx in 0..32usize {
                ppu.vram[(bg1_base + ty * 32 + tx) & 0x7FFF] = 0x03FF;
            }
        }

        // Populate BG2 monster tilemap with ONLY alive enemies (dead enemies vanish immediately)
        let bg2_base = VRAM_BATTLE_BG2_MAP as usize;
        for i in 0..1024usize {
            ppu.vram[bg2_base + i] = 0;
        }
        for (idx, e) in self.enemies.iter().enumerate() {
            if e.alive {
                if let Some(placements) = self.enemy_bg2_tiles.get(idx) {
                    for &(map_off, entry) in placements {
                        ppu.vram[bg2_base + map_off] = entry;
                    }
                }
            }
        }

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
        let _border_hi = ppu.cgram[2];
        let r0 = ((base_c & 31) as i32 + 7).min(31);
        let g0 = (((base_c >> 5) & 31) as i32 + 7).min(31);
        let b0 = (((base_c >> 10) & 31) as i32 + 7).min(31);
        // Exact SNES FF6 lavender-blue to midnight-navy battle window HDMA gradient on color 1 (`y = 152..215` only,
        // leaving BG1 palette 0 on scanlines `0..151` completely untouched!).
        let _ = (r0, g0, b0);
        // Derive the battle window HDMA lavender-to-navy gradient from ROM `WindowPal` (`$ED/1C00`) style 0
        // (col 6 = base interior tint, col 7 = deeper interior tint).
        let wpal0 = ff6_rom::field::read_window_pal(rom, 0).unwrap_or([0; 16]);
        let base_r = ((wpal0[6] & 0x1F) as i32 + 7).clamp(0, 31);
        let base_g = (((wpal0[6] >> 5) & 0x1F) as i32 + 7).clamp(0, 31);
        let base_b = (((wpal0[6] >> 10) & 0x1F) as i32 + 7).clamp(0, 31);
        let min_b = (((wpal0[7] >> 10) & 0x1F) as i32 - 11).clamp(0, 31);
        for y in 152..214usize {
            let step = ((y.saturating_sub(154) * 3) / 8) as i32;
            let r = (base_r - step).clamp(0, base_r) as u16;
            let g = (base_g - step).clamp(0, base_g) as u16;
            let b = (base_b - step).clamp(min_b, base_b) as u16;
            ppu.hdma[y].cgram_write = Some((1, r | (g << 5) | (b << 10)));
        }

        // Party battle sprites on OBJ using real ROM `_c2c745` (`$C2/C745`) character battle pose frames
        // plus real ROM status-ailment visuals (Invisible, Float, Imp, Sleep, Petrify/Frozen palettes, Poison/Zombie/Berserk tints).
        // Iterate bottom-to-top (front-most party member first) so lower OAM indices draw cleanly in front
        // Reserve OAM slots 0..2 for the pointing-hand cursor and overhead `▼` turn pointer
        // (lower OAM index = higher priority on SNES PPU, matching `cursor_sprite.asm` `$0300..$031F`).
        let mut oam_i = 2usize;
        for p in self.party.iter().rev() {
            let st = p.stats.status;
            // Vanish / Invisible or Jump airborne hides alive sprites
            if p.alive && ((st & STATUS_INVISIBLE) != 0 || p.airborne_frames > 0) {
                continue;
            }
            let (dx, mut dy) = match p.pose {
                BattlePose::AttackLunge => (-16, 0),
                BattlePose::CastMagic => (-10, 0),
                BattlePose::HitRecoil => (8, 0),
                BattlePose::Victory => (0, if (self.battle_frames & 8) != 0 { -4 } else { 0 }),
                BattlePose::Ko => (0, 8),
                _ => (0, 0),
            };
            // Float status raises sprite above ground with gentle sinusoidal bob
            if p.alive && (st & STATUS_FLOAT) != 0 {
                dy -= 6 + if (self.battle_frames & 16) != 0 { 1 } else { 0 };
            }
            if p.is_magitek {
                // Load exact ROM `MapSpritePal[7]` ($E6/80E0, 16 BGR555 words = olive-green & gold Magitek palette)
                let mpal_base = 128 + 7 * 16;
                if let Ok(mpal) = rom.hirom_slice(0xE6_80E0, 32) {
                    for c in 0..16 {
                        ppu.cgram[mpal_base + c] = u16::from_le_bytes([mpal[c * 2], mpal[c * 2 + 1]]);
                    }
                }
                // Draw 16x16 pilot (rider) head+shoulders on top of the cockpit in character palette,
                // then 32x32 Magitek Armor facing left as 2x2 16x16 OAM sprites in palette 7 (`MagitekPal`).
                if oam_i + 8 <= 128 {
                    let bx = (p.x + dx - 8).clamp(0, 224);
                    let by = (p.y + dy - 8).clamp(0, 192);
                    // Both Vicks (14) and Wedge (15) use ROM `SOLDIER` sprite/palette (14) in Magitek Armor
                    let rider_char_id = if p.stats.char_id == 15 { 14 } else { p.stats.char_id };
                    if let Ok(base_pal) = decode_battle_char_palette(rom, rider_char_id) {
                        let final_pal = apply_status_palette_tint(rom, &base_pal, if p.alive { st } else { 0 });
                        let cgram_base = 128 + (p.slot & 3) * 16;
                        ppu.cgram[cgram_base..cgram_base + 16].copy_from_slice(&final_pal);
                    }
                    let tile_base = (p.slot as u16) * 8;
                    if let Ok(pose_tiles) = decode_battle_char_pose(rom, rider_char_id, 4) {
                        for (t, bytes) in pose_tiles.iter().enumerate() {
                            let vram_word = VRAM_BATTLE_OBJ_CHR + (tile_base + t as u16) * 16;
                            ppu.upload_vram_bytes(vram_word, bytes);
                        }
                        for (t, ox, oy) in [(2u16, 8i16, -6i16), (3, 16, -6), (4, 8, 2), (5, 16, 2)] {
                            ppu.oam[oam_i] = OamEntry {
                                x: (bx + ox).clamp(0, 247),
                                y: (by + oy).clamp(0, 215),
                                tile: tile_base + t,
                                palette: (p.slot as u8) & 3,
                                priority: 2,
                                hflip: false,
                                vflip: false,
                                large: false,
                                visible: true,
                            };
                            oam_i += 1;
                        }
                    }
                    let quads = match p.pose {
                        BattlePose::AttackLunge | BattlePose::Victory => {
                            [(192u16, 0i16, 0i16), (194, 16, 0), (196, 0, 16), (198, 16, 16)]
                        }
                        _ => [(168u16, 0i16, 0i16), (170, 16, 0), (172, 0, 16), (174, 16, 16)],
                    };
                    for (tile, ox, oy) in quads {
                        ppu.oam[oam_i] = OamEntry {
                            x: bx + ox,
                            y: by + oy,
                            tile,
                            palette: 7, // Exact `MagitekPal` ($C2/CFD4)
                            priority: 2,
                            hflip: false,
                            vflip: false,
                            large: true,
                            visible: true,
                        };
                        oam_i += 1;
                    }
                }
            } else if oam_i + 6 <= 128 {
                // Imp status swaps sprite to real ROM Imp (`CharGfxPtrs[15]`)
                let render_char_id = if p.alive && (st & STATUS_IMP) != 0 {
                    15u8
                } else {
                    p.stats.char_id
                };
                // Refresh OBJ CGRAM palette with authentic status override / tint
                if let Ok(base_pal) = decode_battle_char_palette(rom, render_char_id) {
                    let final_pal = apply_status_palette_tint(rom, &base_pal, if p.alive { st } else { 0 });
                    let cgram_base = 128 + (p.slot & 3) * 16;
                    ppu.cgram[cgram_base..cgram_base + 16].copy_from_slice(&final_pal);
                }
                let pose_id = if p.alive && (st & STATUS_SLEEP) != 0 && p.pose == BattlePose::Idle {
                    20 // NEAR_FATAL / sleeping kneel
                } else if p.alive && (st & (STATUS_PETRIFY | STATUS_FROZEN)) != 0 {
                    4 // Frozen/petrified static standing pose
                } else {
                    p.pose.rom_pose_id(self.battle_frames)
                };
                let tile_base = (p.slot as u16) * 8;
                if let Ok(pose_tiles) = decode_battle_char_pose(rom, render_char_id, pose_id) {
                    for (t, bytes) in pose_tiles.iter().enumerate() {
                        let vram_word = VRAM_BATTLE_OBJ_CHR + (tile_base + t as u16) * 16;
                        ppu.upload_vram_bytes(vram_word, bytes);
                    }
                }
                let bx = (p.x + dx).clamp(0, 232);
                let by = (p.y + dy).clamp(0, 200);
                if p.pose == BattlePose::Ko {
                    // DEAD_HORZ (pose 0): tiles [0,1,4] top row (24x8), [2,3,6] bottom row (24x8)
                    let ko_layout = [(0, 0, 0), (1, 8, 0), (4, 16, 0), (2, 0, 8), (3, 8, 8), (6, 16, 8)];
                    for (t, ox, oy) in ko_layout {
                        ppu.oam[oam_i] = OamEntry {
                            x: bx + ox,
                            y: by + oy,
                            tile: tile_base + t,
                            palette: (p.slot as u8) & 7,
                            priority: 2,
                            hflip: false,
                            vflip: false,
                            large: false,
                            visible: true,
                        };
                        oam_i += 1;
                    }
                } else {
                    // Standing/action 16x24 poses: tiles [2,3]=head, [4,5]=torso, [6,7]=legs
                    let body_layout = [(2, 0, 0), (3, 8, 0), (4, 0, 8), (5, 8, 8), (6, 0, 16), (7, 8, 16)];
                    for (t, ox, oy) in body_layout {
                        ppu.oam[oam_i] = OamEntry {
                            x: bx + ox,
                            y: by + oy,
                            tile: tile_base + t,
                            palette: (p.slot as u8) & 7,
                            priority: 2,
                            hflip: false,
                            vflip: false,
                            large: false,
                            visible: true,
                        };
                        oam_i += 1;
                    }
                    // Real ROM weapon swing sprite (`WeaponAnimProp` $EC/E400) during AttackLunge
                    if p.pose == BattlePose::AttackLunge && oam_i < 128 {
                        if let Ok(wvfx) = decode_weapon_vfx_asset(rom, p.stats.weapon_id) {
                            let wpal_base = 128 + 6 * 16;
                            for c in 0..8 {
                                ppu.cgram[wpal_base + c] = wvfx.palette[c];
                            }
                            let frame_count = wvfx.tiles_4bpp.len().min(8);
                            for (wt, wbytes) in wvfx.tiles_4bpp.iter().take(frame_count).enumerate() {
                                let vram_word = VRAM_BATTLE_OBJ_CHR + (0xD0 + wt as u16) * 16;
                                ppu.upload_vram_bytes(vram_word, wbytes);
                            }
                            let frame = (self.battle_frames as usize / 3) % frame_count.max(1);
                            ppu.oam[oam_i] = OamEntry {
                                x: (bx - 10).clamp(0, 247),
                                y: (by + 4).clamp(0, 215),
                                tile: 0xD0 + frame as u16,
                                palette: 6,
                                priority: 3,
                                hflip: false,
                                vflip: false,
                                large: false,
                                visible: true,
                            };
                            oam_i += 1;
                        }
                    }
                }
            }
        }

        // Real ROM Esper Summon sprite (`MonsterGfxProp[384 + esper_id]`) rendered on OBJ tiles 0x40..0x9F, palette 4
        if let Some(sum) = self.active_summon {
            if let Ok(esper_gfx) = decode_esper_gfx(rom, sum.esper_id) {
                let pal_base = 128 + 4 * 16;
                ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&esper_gfx.palette);
                let max_tiles = esper_gfx.tiles.len().min(96);
                let dim_px = (esper_gfx.grid_dim as i16) * 8;
                let base_x = (128 - dim_px / 2).clamp(8, 184);
                let bob = if (self.battle_frames & 8) != 0 { -2 } else { 0 };
                let base_y = (72 - dim_px / 2 + bob).clamp(8, 120);
                for (idx, &(gx, gy, ref tile_bytes)) in esper_gfx.tiles.iter().take(max_tiles).enumerate() {
                    if oam_i >= 120 {
                        break; // Reserve OAM slots for damage digits
                    }
                    let tile_id = 0x40u16 + idx as u16;
                    ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + tile_id * 16, tile_bytes);
                    let sx = base_x + (gx as i16) * 8;
                    let sy = base_y + (gy as i16) * 8;
                    if (0..=248).contains(&sx) && (0..=144).contains(&sy) {
                        ppu.oam[oam_i] = OamEntry {
                            x: sx,
                            y: sy,
                            tile: tile_id,
                            palette: 4,
                            priority: 2,
                            hflip: false,
                            vflip: false,
                            large: false,
                            visible: true,
                        };
                        oam_i += 1;
                    }
                }
            }
        }

        // Real ROM multi-sprite OAM spell VFX (`AttackGfx2bpp`/`AttackGfx3bpp` + `AttackPal` via `AttackAnimProp`)
        if self.anim_vm.active && oam_i + 4 <= 128 {
            if let Ok(vfx) = decode_attack_vfx_asset(rom, self.anim_vm.attack_id as usize) {
                let pal_base = 128 + 7 * 16;
                for c in 0..8 {
                    ppu.cgram[pal_base + c] = vfx.palette[c];
                }
                let tile_count = vfx.tiles_4bpp.len().min(16);
                for (t, tile_bytes) in vfx.tiles_4bpp.iter().take(tile_count).enumerate() {
                    let vram_word = VRAM_BATTLE_OBJ_CHR + (0xE0 + t as u16) * 16;
                    ppu.upload_vram_bytes(vram_word, tile_bytes);
                }
                let cx = self.anim_vm.target_x + self.anim_vm.offset_x;
                let cy = self.anim_vm.target_y + self.anim_vm.offset_y;
                let phase = (self.anim_vm.current_frame as usize + self.anim_vm.frames_left as usize)
                    % tile_count.max(1);
                let spread = 4 + ((self.anim_vm.frames_left as i16) & 7);
                let offsets = [(-spread, -spread), (spread, -spread), (-spread, spread), (spread, spread)];
                for (k, (dx, dy)) in offsets.into_iter().enumerate() {
                    ppu.oam[oam_i] = OamEntry {
                        x: (cx + dx).clamp(0, 247),
                        y: (cy + dy).clamp(0, 215),
                        tile: 0xE0 + ((phase + k) % tile_count.max(1)) as u16,
                        palette: 7,
                        priority: 3,
                        hflip: (k & 1) != 0,
                        vflip: (k & 2) != 0,
                        large: false,
                        visible: true,
                    };
                    oam_i += 1;
                }
            }
        }

        // Upload real ROM `WindowGfx` (`$ED/0000`, style 0 tiles 0,16,17,19,20,21,24,25,27) converted to 2bpp onto BG3
        // (`upload_battle_bg` already uploaded opaque `small_font.en.2bpp` with color 1 = HDMA blue gradient).
        // Color 1 = HDMA gradient blue fill, Color 2 = ROM WindowPal bevel, Color 3 = bright highlight.
        {
            if let Ok(border_tiles) = ff6_rom::field::decode_window_border_2bpp(rom, 0, 1, 2, 3) {
                for (i, tile) in border_tiles.iter().enumerate() {
                    ppu.upload_vram_bytes(VRAM_BATTLE_BG3_CHR + (0xF4 + i as u16) * 8, tile);
                }
            }

            let map_base = crate::field::VRAM_BG3_MAP as usize;
            let draw_bg3_frame = |ppu: &mut SPpu, x0: usize, y0: usize, x1: usize, y1: usize| {
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        // Tiles 0xF4..=0xFC = [bg, tl, top, tr, left, right, bl, bot, br] directly from ROM WindowGfx
                        let tid: u16 = if y == y0 && x == x0 {
                            0x00F5 // TL
                        } else if y == y0 && x == x1 {
                            0x00F7 // TR
                        } else if y == y1 && x == x0 {
                            0x00FA // BL
                        } else if y == y1 && x == x1 {
                            0x00FC // BR
                        } else if y == y0 {
                            0x00F6 // Top
                        } else if y == y1 {
                            0x00FB // Bottom
                        } else if x == x0 {
                            0x00F8 // Left
                        } else if x == x1 {
                            0x00F9 // Right
                        } else {
                            0x00F4 // Interior fill
                        };
                        ppu.vram[map_base + y * 32 + x] = 0x2000 | tid;
                    }
                }
            };
            // Left Enemy window (cols 0..=12, rows 19..=26) + Right Party Status window (cols 13..=31, rows 19..=26)
            draw_bg3_frame(ppu, 0, 19, 12, 26);
            draw_bg3_frame(ppu, 13, 19, 31, 26);
            // Authentic SNES FF6 top battle message banner during victory
            if self.victory_frames > 0 {
                ppu.bg3_top_priority = true;
                draw_bg3_frame(ppu, 1, 1, 30, 3);
                for y in 8..32usize {
                    let step = (y.saturating_sub(10) / 2) as i32;
                    let r = (base_r - step).clamp(0, base_r) as u16;
                    let g = (base_g - step).clamp(0, base_g) as u16;
                    let b = (base_b - step).clamp(min_b, base_b) as u16;
                    ppu.hdma[y].cgram_write = Some((1, r | (g << 5) | (b << 10)));
                }
            }
        }

        // Exact SNES FF6 split battle status window (`btlgfx/menu.asm`):
        // left pane lists unique alive enemy names (when not in command menu), right pane lists party names, HP, and ATB gauge.
        let show_enemy_list = self.victory_frames == 0
            && (self.active_actor_slot.is_none()
                || matches!(self.ui_phase, BattleUiPhase::TargetSelect { .. }));
        if show_enemy_list {
            let mut seen_names: Vec<&str> = Vec::new();
            for e in self.enemies.iter() {
                if !e.alive || seen_names.contains(&e.stats.name.as_str()) {
                    continue;
                }
                let row = 20 + seen_names.len();
                if row < 26 {
                    draw_bg3_text_box(ppu, 2, row, 9, &e.stats.name);
                    seen_names.push(&e.stats.name);
                }
            }
        }

        // When a party member's Command popup is open, overlay the SNES Command window at cols 3..=12
        // (leaving cols 0..=2 of the enemy window peeking out on the left, matching real SNES FF6).
        if self.victory_frames == 0
            && self.active_actor_slot.is_some()
            && matches!(self.ui_phase, BattleUiPhase::Command)
        {
            let map_base = crate::field::VRAM_BG3_MAP as usize;
            for y in 19..=26usize {
                for x in 3..=12usize {
                    let tid: u16 = if y == 19 && x == 3 {
                        0x00F5
                    } else if y == 19 && x == 12 {
                        0x00F7
                    } else if y == 26 && x == 3 {
                        0x00FA
                    } else if y == 26 && x == 12 {
                        0x00FC
                    } else if y == 19 {
                        0x00F6
                    } else if y == 26 {
                        0x00FB
                    } else if x == 3 {
                        0x00F8
                    } else if x == 12 {
                        0x00F9
                    } else {
                        0x00F4
                    };
                    ppu.vram[map_base + y * 32 + x] = 0x2000 | tid;
                }
            }
        }

        // Configure BG3 palette 1 (CGRAM 4..7) for yellow/gold full-ATB bar flash (matching SNES FF6 ready gauge)
        let atb_pulse = if (self.battle_frames / 8) & 1 == 0 { 0x03FFu16 } else { 0x035Fu16 };
        ppu.cgram[5] = wpal0[7];
        ppu.cgram[6] = 0x0256;
        ppu.cgram[7] = atb_pulse;

        let party_rows = [20usize, 21, 22, 23];
        let map_base = crate::field::VRAM_BG3_MAP as usize;
        for (i, p) in self.party.iter().enumerate().take(4) {
            let line = format!(
                "{:<6} {:>3}",
                &p.stats.name[..p.stats.name.len().min(6)],
                p.stats.hp,
            );
            draw_bg3_text_box(ppu, 14, party_rows[i], 10, &line);
            // Authentic ROM 6-tile capsule ATB gauge from `small_font.en.2bpp` (`$C4/87C0` tiles 0x79, 0x70..=0x78, 0x7A)
            let fill_px = ((p.atb as usize * 32) / 65535).min(32);
            let atb_attr: u16 = if p.atb >= 65535 && p.stats.hp > 0 { 0x2400 } else { 0x2000 };
            ppu.vram[map_base + party_rows[i] * 32 + 24] = atb_attr | 0x0079; // left rounded cap
            for s in 0..4usize {
                let seg = fill_px.saturating_sub(s * 8).min(8) as u16;
                ppu.vram[map_base + party_rows[i] * 32 + 25 + s] = atb_attr | (0x0070 + seg);
            }
            ppu.vram[map_base + party_rows[i] * 32 + 29] = atb_attr | 0x007A; // right rounded cap
        }

        // Upload real ROM pointing-hand cursor (`MenuSpriteGfx` $ED/5AC0 tiles 0,1 / 16,17) to OBJ tiles 0x80..0x91
        // and real ROM downward turn-pointer arrow (`MenuSpriteGfx` tiles 3,4 / 19,20) to OBJ tiles 0x82..0x93.
        if let Ok(mspr) = rom.hirom_slice(0xED_5AC0, 0x0400) {
            ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + 0x80 * 16, &mspr[0..64]);
            ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + 0x90 * 16, &mspr[16 * 32..18 * 32]);
            ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + 0x82 * 16, &mspr[3 * 32..5 * 32]);
            ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + 0x92 * 16, &mspr[19 * 32..21 * 32]);
        }
        // Load exact ROM `CursorPal` (`$D8/E8B8`, 4 BGR555 words) into OBJ palette 5 colors 12..15
        let hand_pal = 128 + 5 * 16;
        if let Ok(cpal) = rom.hirom_slice(0xD8_E8B8, 8) {
            for c in 0..4 {
                ppu.cgram[hand_pal + 12 + c] = u16::from_le_bytes([cpal[c * 2], cpal[c * 2 + 1]]);
            }
        }
        let mut battle_hand_pos: Option<(i16, i16)> = None;

        if self.victory_frames > 0 {
            let msg = if self.victory_frames > 60 {
                ff6_rom::battle::decode_attack_msg(rom, 39, Some(self.exp_earned))
                    .unwrap_or_default()
            } else {
                ff6_rom::battle::decode_attack_msg(rom, 38, Some(self.gil_earned))
                    .unwrap_or_default()
            };
            draw_bg3_text_box(ppu, 3, 2, 26, &msg);
        } else if let Some(slot) = self.active_actor_slot {
            match self.ui_phase {
                BattleUiPhase::Command => {
                    if self.party[slot].is_magitek {
                        let cmd_ids = [0usize, 29, 1]; // ROM BattleCmdName ($D8/CEA0): Fight (0), MagiTek (29), Item (1)
                        for (i, &cid) in cmd_ids.iter().enumerate() {
                            let name = decode_battle_cmd_name(rom, cid).unwrap_or_default();
                            draw_bg3_text_box(ppu, 5, 20 + i, 7, &name);
                            if i == self.cursor_cmd {
                                battle_hand_pos = Some((24, ((20 + i) as i16) * 8 - 4));
                            }
                        }
                    } else {
                        for i in 0..4usize {
                            let cmd_id = self.party[slot].stats.battle_cmds[i];
                            if cmd_id == 0xFF {
                                continue;
                            }
                            let name = decode_battle_cmd_name(rom, cmd_id as usize)
                                .unwrap_or_default();
                            draw_bg3_text_box(ppu, 5, 20 + i, 7, &name);
                            if i == self.cursor_cmd {
                                battle_hand_pos = Some((24, ((20 + i) as i16) * 8 - 4));
                            }
                        }
                    }
                }
                BattleUiPhase::MagicSelect => {
                    let spells = self.known_spells_for(rom, slot);
                    let start = self.cursor_sub.saturating_sub(3);
                    for (row, &spell_id) in spells.iter().skip(start).take(5).enumerate() {
                        let idx = start + row;
                        let mp = AttackProp::decode(rom, spell_id as usize)
                            .map(|a| a.mp_cost)
                            .unwrap_or(0);
                        let name = decode_magic_name(rom, spell_id as usize)
                            .unwrap_or_default();
                        draw_bg3_text_box(ppu, 2, 20 + row, 10, &format!("{name:<7}{mp:>2}"));
                        if idx == self.cursor_sub {
                            battle_hand_pos = Some((4, ((20 + row) as i16) * 8 - 4));
                        }
                    }
                }
                BattleUiPhase::SpecialSelect { cmd_id } => {
                    let entries = Self::special_submenu_entries(rom, cmd_id, inventory);
                    let start = self.cursor_sub.saturating_sub(3);
                    for (row, (name, _, _)) in entries.iter().skip(start).take(5).enumerate() {
                        let idx = start + row;
                        let short: String = name.chars().take(10).collect();
                        draw_bg3_text_box(ppu, 2, 20 + row, 10, &format!("{short:<10}"));
                        if idx == self.cursor_sub {
                            battle_hand_pos = Some((4, ((20 + row) as i16) * 8 - 4));
                        }
                    }
                }
                BattleUiPhase::BlitzInput => {
                    let blitz_lbl = decode_battle_cmd_name(rom, 10).unwrap_or_default();
                    draw_bg3_text_box(ppu, 2, 20, 10, &blitz_lbl);
                    draw_bg3_text_box(
                        ppu,
                        2,
                        22,
                        10,
                        &format!("Keys:{} + A", self.blitz_buffer.len()),
                    );
                }
                BattleUiPhase::SwdTechCharge => {
                    let lvl = ((self.swdtech_gauge / 30) + 1).min(8);
                    let bar: String = (1..=8)
                        .map(|i| if i <= lvl { char::from(b'0' + i as u8) } else { '-' })
                        .collect();
                    let swd_lbl = decode_battle_cmd_name(rom, 7).unwrap_or_default();
                    draw_bg3_text_box(ppu, 2, 20, 10, &swd_lbl);
                    draw_bg3_text_box(ppu, 2, 22, 10, &format!("[{bar}]"));
                }
                BattleUiPhase::ItemSelect => {
                    if inventory.is_empty() {
                        draw_bg3_text_box(ppu, 2, 20, 10, " No Items");
                    } else {
                        let start = self.cursor_sub.saturating_sub(3);
                        for (row, &(item_id, qty)) in inventory.iter().skip(start).take(5).enumerate() {
                            let idx = start + row;
                            let name = decode_item_name(rom, item_id as usize)
                                .unwrap_or_default();
                            let short: String = name.chars().take(7).collect();
                            draw_bg3_text_box(ppu, 2, 20 + row, 10, &format!("{short:<7}{qty:>2}"));
                            if idx == self.cursor_sub {
                                battle_hand_pos = Some((4, ((20 + row) as i16) * 8 - 4));
                            }
                        }
                    }
                }
                BattleUiPhase::TargetSelect { target_party, .. } => {
                    if target_party {
                        if let Some(p) = self.party.get(self.cursor_target) {
                            battle_hand_pos = Some(((p.x - 18).clamp(0, 239), p.y.clamp(8, 184)));
                        }
                    } else if let Some(e) = self.enemies.get(self.cursor_target) {
                        battle_hand_pos = Some(((e.x - 18).clamp(0, 239), (e.y + 8).clamp(8, 184)));
                    }
                }
            }
        }
        if let Some((hx, hy)) = battle_hand_pos {
            ppu.oam[0] = OamEntry {
                x: hx,
                y: hy,
                tile: 0x80,
                palette: 5,
                priority: 3,
                hflip: false,
                vflip: false,
                large: true,
                visible: true,
            };
        }
        // Real ROM overhead downward `▼` turn pointer (`cursor_sprite.asm:243-256`, `MenuSpriteGfx` tiles 3,4/19,20)
        if self.victory_frames == 0 {
            if let Some(slot) = self.active_actor_slot {
                if let Some(p) = self.party.get(slot) {
                    let bob = ((self.battle_frames / 8) & 3) as i16;
                    let bob_y = if bob == 3 { 1 } else { bob };
                    ppu.oam[1] = OamEntry {
                        x: (p.x + 8).clamp(0, 239),
                        y: (p.y - 16 + bob_y).clamp(0, 200),
                        tile: 0x82,
                        palette: 5,
                        priority: 3,
                        hflip: false,
                        vflip: false,
                        large: true,
                        visible: true,
                    };
                }
            }
        }

        // Apply user's Config Window Color (`WindowPal` $ED/1C00, styles 0..=7) to Battle UI backdrop when customized
        if self.window_color > 0 {
            let style = (self.window_color as usize) % 8;
            if let Ok(wpal) = rom.hirom_slice(0xED_1C00 + (style as u32) * 32, 32) {
                ppu.cgram[1] = u16::from_le_bytes([wpal[12], wpal[13]]);
            }
        }
        // Render active floating damage/heal numbers using real ROM OAM digit sprites (`StatusGfx` $D2/E000)
        // and `DmgNumBounceTbl` ($C2/CF93) bounce physics; fall back to BG3 for non-numeric callouts (e.g. REFLECT).
        if !self.floating_damages.is_empty() {
            let owned_dgfx;
            let dgfx_opt = if let Some(ref cached) = self.dmg_digits_gfx {
                Some(cached)
            } else {
                owned_dgfx = decode_battle_damage_digits(rom).ok();
                if let Some(ref d) = owned_dgfx {
                    for (idx, tile_bytes) in d.digits.iter().enumerate() {
                        ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + (0xF0 + idx as u16) * 16, tile_bytes);
                    }
                    for (m, tile_bytes) in d.miss.iter().enumerate() {
                        ppu.upload_vram_bytes(VRAM_BATTLE_OBJ_CHR + (0xFA + m as u16) * 16, tile_bytes);
                    }
                }
                owned_dgfx.as_ref()
            };
            if let Some(dgfx) = dgfx_opt {
                for dmg in &self.floating_damages {
                    let elapsed = 45u8.saturating_sub(dmg.frames_left.min(45)) as usize;
                    let base_x = (dmg.tile_x as i16) * 8;
                    let base_y = ((dmg.tile_y as i16) * 8).clamp(20, 144);
                    if dmg.text == "MISS" {
                        let pal_base = 128 + 5 * 16;
                        ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&dgfx.damage_pal);
                        let bounce = dgfx.bounce_tbl[elapsed.min(64)] as i16;
                        for k in 0..2u16 {
                            if oam_i < 128 {
                                ppu.oam[oam_i] = OamEntry {
                                    x: (base_x + (k as i16) * 8).clamp(0, 247),
                                    y: (base_y - bounce).clamp(0, 215),
                                    tile: 0xFA + k,
                                    palette: 5,
                                    priority: 3,
                                    hflip: false,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_i += 1;
                            }
                        }
                    } else {
                        let is_heal = dmg.text.starts_with('+');
                        let digit_str = dmg.text.trim_start_matches('+');
                        if !digit_str.is_empty() && digit_str.bytes().all(|b| b.is_ascii_digit()) {
                            let pal_idx: u8 = if is_heal {
                                // Use OBJ palette 5 for heals unless mixed with damage; load heal_pal into slot 5 when heal
                                let pal_base = 128 + 5 * 16;
                                ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&dgfx.heal_pal);
                                5
                            } else {
                                let pal_base = 128 + 5 * 16;
                                ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&dgfx.damage_pal);
                                5
                            };
                            for (di, b) in digit_str.bytes().enumerate() {
                                if oam_i >= 128 {
                                    break;
                                }
                                let d = (b - b'0') as u16;
                                // Authentic 2-frame wave stagger per digit across `DmgNumBounceTbl`
                                let t = elapsed.saturating_sub(di * 2).min(64);
                                let bounce = dgfx.bounce_tbl[t] as i16;
                                ppu.oam[oam_i] = OamEntry {
                                    x: (base_x + (di as i16) * 8).clamp(0, 247),
                                    y: (base_y - bounce).clamp(0, 215),
                                    tile: 0xF0 + d,
                                    palette: pal_idx,
                                    priority: 3,
                                    hflip: false,
                                    vflip: false,
                                    large: false,
                                    visible: true,
                                };
                                oam_i += 1;
                            }
                        } else {
                            let rise = if dmg.frames_left < 30 { 1 } else { 0 };
                            let ty = dmg.tile_y.saturating_sub(rise).min(18);
                            draw_bg3_text_box(ppu, dmg.tile_x, ty, dmg.text.len().max(4), &dmg.text);
                        }
                    }
                }
            }
        }

        ppu.render_frame(fb);
    }
}

/// Apply authentic FF6 status-ailment CGRAM palette override (`PetrifyPal` `$C2/CFEC`, `FrozenPal` `$C2/D004`)
/// or BGR555 channel tint (Poison purple, Zombie pale green, Berserk crimson).
fn apply_status_palette_tint(rom: &Rom, base: &[u16; 16], status: u32) -> [u16; 16] {
    if (status & STATUS_PETRIFY) != 0 {
        if let Ok(pal) = decode_status_palette(rom, PETRIFY_PAL_ADDR, 12) {
            return pal;
        }
    }
    if (status & STATUS_FROZEN) != 0 {
        if let Ok(pal) = decode_status_palette(rom, FROZEN_PAL_ADDR, 11) {
            return pal;
        }
    }
    let mut out = *base;
    if (status & (STATUS_POISON | STATUS_ZOMBIE | STATUS_BERSERK)) == 0 {
        return out;
    }
    for c in out.iter_mut().skip(1) {
        let r = (*c & 0x1F) as u16;
        let g = ((*c >> 5) & 0x1F) as u16;
        let b = ((*c >> 10) & 0x1F) as u16;
        let (nr, ng, nb) = if (status & STATUS_ZOMBIE) != 0 {
            let lum = (r + g + b) / 3;
            ((lum * 3 / 4).min(31), (lum + 4).min(31), (lum / 2).min(31))
        } else if (status & STATUS_POISON) != 0 {
            ((r + 6).min(31), g / 2, (b + 8).min(31))
        } else {
            // Berserk crimson tint
            ((r + 10).min(31), (g * 2) / 3, (b * 2) / 3)
        };
        *c = (nr & 0x1F) | ((ng & 0x1F) << 5) | ((nb & 0x1F) << 10);
    }
    out
}

fn monster_to_unit(
    slot: usize,
    mid: u16,
    name: String,
    m: &MonsterProp,
    ai_script: Vec<MonsterAiOp>,
    pos: (u8, u8),
) -> BattleUnit {
    let status = m.init_status as u32;
    BattleUnit {
        slot,
        stats: CombatantStats {
            name,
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
            exp: 0,
            battle_cmds: [0, 2, 1, 21],
            esper: None,
            spell_progress: Vec::new(),
            morph_active: false,
            relic_flags: 0,
            immune_status: 0,
            char_id: 0,
            weapon_id: 0,
        },
        atb: (slot as u32) * 8000,
        alive: m.hp > 0,
        defending: false,
        monster_id: Some(mid),
        exp_reward: m.exp,
        gil_reward: m.gil,
        ai_script,
        ai_pc: 0,
        x: pos.0 as i16,
        y: pos.1 as i16,
        is_magitek: false,
        pose: BattlePose::Idle,
        pose_timer: 0,
        airborne_frames: 0,
        airborne_target: 0,
        rage_monster: None,
        active_dance: None,
        morph_gauge: 0,
        controlled_by: None,
    }
}
