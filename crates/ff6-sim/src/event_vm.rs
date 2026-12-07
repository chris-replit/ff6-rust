//! Bank `$C0` Event VM executing real event bytecode directly from `vanilla/ff3.sfc`
//! (`$CA/0000–$CC/FFFF`), including `$CA/0003` cold New Game, `$1E80–$1F5F` event bits,
//! object movement queues (`$00–$34`), DTE dialog decoding, map loads (`$6A`/`$6B`),
//! fades (`$59–$5C`), audio (`$F0–$F9`), Mode 7 intro (`$A9`), and battles (`$4D`).

use ff6_rom::Rom;
use serde::{Deserialize, Serialize};

pub const EVENT_BASE: usize = 0xCA_0000;
pub const NEW_GAME_EVENT_OFFSET: usize = 0x00_0003; // $CA/0003

/// Action emitted by the Event VM for `Ff6Engine` to execute on Field / Battle / APU / PPU.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VmEffect {
    LoadMap {
        map_id: u16,
        x: u8,
        y: u8,
        facing: u8,
        with_fade: bool,
    },
    ShowDialog {
        dialog_id: u16,
        text: String,
        wait_for_input: bool,
        bottom_window: bool,
    },
    PlaySong {
        song_id: u8,
        fade_in: bool,
    },
    FadeOutSong {
        speed: u8,
    },
    PlaySfx {
        sfx_id: u8,
    },
    StartBattle {
        battle_group: u8,
        bg_override: u8,
    },
    StartMode7March,
    OpenShop {
        shop_id: u8,
    },
    SetFade {
        target: u8,
        speed: u8,
    },
    ScreenFlash {
        color_rgb: [u8; 3],
    },
    GiveItem(u8),
    RemoveItem(u8),
    GiveGil(u16),
    RemoveGil(u16),
    RestoreHp,
    RestoreMp,
    AssignParty {
        char_id: u8,
        party_id: u8,
    },
    SwitchParty(u8),
    GiveEsper(u8),
    TakeEsper(u8),
    NormalizeLevel(u8),
    UnequipAll(u8),
    OptimizeEquip(u8),
    OpenNameMenu(u8),
    OpenSaveMenu,
    MonsterInBox,
    SetParty([u8; 4]),
    InitCharProp {
        char_id: u8,
        prop_id: u8,
    },
    SetCharName {
        char_id: u8,
        name_id: u8,
    },
    MoveParty {
        x: u8,
        y: u8,
    },
    ShakeScreen {
        flags: u8,
    },
    SetMosaic(u8),
    ModifyStatus {
        char_id: u8,
        mask: u16,
        mode: u8, // 0=remove ($88), 1=set ($89), 2=toggle ($8A)
    },
    GiveAllSwdTechs,
    GiveBumRush,
    ResumePrevSong {
        speed: u8,
    },
    ChangeMapTiles {
        layer: u8,
        x: u8,
        y: u8,
        width: u8,
        height: u8,
        tiles: Vec<u8>,
        refresh_now: bool,
    },
    RefreshMapTiles,
}

/// Active countdown timer (`EventCmd_a0` / `EventCmd_a1`, 4 hardware timers `$1188..$119F`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct EventTimer {
    pub active: bool,
    pub frames_left: u16,
    pub event_pc: usize,
    pub flags: u8,
}

/// Active actor / NPC / camera object controlled by Event VM queues (`$00..$34`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventActor {
    pub id: u8,
    pub sprite_id: u8,
    pub palette: u8,
    pub visible: bool,
    pub x: f32,
    pub y: f32,
    pub facing: u8, // 0=up, 1=right, 2=down, 3=left
    pub speed: f32, // pixels per frame (0.5, 1.0, 2.0, 4.0)
    pub pose: u8,
    pub queue: Vec<u8>,
    pub queue_idx: usize,
    pub move_dx: f32,
    pub move_dy: f32,
    pub move_frames_left: u16,
    pub waiting: bool,
    #[serde(default)]
    pub walk_anim: bool,
    #[serde(default)]
    pub layer_prio: u8,
    #[serde(default)]
    pub vehicle: u8,
    #[serde(default)]
    pub jump_frames: u8,
    #[serde(default)]
    pub jump_height: u8,
    /// Movement applied by the last `tick` (pixels). Position changes made by `$D5` / `$D7` or a
    /// map load are not movement and leave it at zero, as they leave the object's speed
    /// (`$0871` / `$0873`) at zero.
    #[serde(default)]
    pub step_dx: f32,
    #[serde(default)]
    pub step_dy: f32,
}

/// `ObjMoveMult` (`$C0/7ECA`, field/obj.asm:5523): speed multiplier for each object speed.
const OBJ_MOVE_MULT_ADDR: u32 = 0xC0_7ECA;

/// Pixels per frame for an object speed. `CalcObjMoveDir` (field/obj.asm:5486-5521) multiplies
/// the direction's rate, `$40` for a straight move (`ObjMoveRateH` / `ObjMoveRateV`), by
/// `ObjMoveMult[speed]`; the result is in 1/256 pixel.
pub fn obj_speed_px(rom: &Rom, speed: u8) -> f32 {
    let mult = rom.hirom_u8(OBJ_MOVE_MULT_ADDR + speed as u32).expect("ObjMoveMult is inside the ROM");
    mult as f32 * 64.0 / 256.0
}

impl EventActor {
    pub fn new(id: u8) -> Self {
        Self {
            id,
            sprite_id: id,
            palette: 0,
            visible: false,
            x: 0.0,
            y: 0.0,
            facing: 2,
            speed: 1.0,
            pose: 0,
            queue: Vec::new(),
            queue_idx: 0,
            move_dx: 0.0,
            move_dy: 0.0,
            move_frames_left: 0,
            waiting: false,
            walk_anim: true,
            layer_prio: 2,
            vehicle: 0,
            jump_frames: 0,
            jump_height: 0,
            step_dx: 0.0,
            step_dy: 0.0,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.move_frames_left > 0 || self.jump_frames > 0 || self.queue_idx < self.queue.len()
    }

    /// Advance this actor's movement queue by 1 frame (60 FPS), matching `ExecObjScript` (`field/obj.asm:4413`).
    /// Returns `Some(event_pc)` if `$F9` jumps to an event script.
    /// `party_pos` is the position of the party object (`$0803`) before this frame's updates.
    pub fn tick(&mut self, rom: &Rom, event_bits: &mut [u8], rng_state: &mut u32, party_pos: (f32, f32)) -> Option<usize> {
        self.step_dx = 0.0;
        self.step_dy = 0.0;
        if self.jump_frames > 0 {
            self.jump_frames -= 1;
        }
        if self.move_frames_left > 0 {
            self.x += self.move_dx;
            self.y += self.move_dy;
            self.step_dx = self.move_dx;
            self.step_dy = self.move_dy;
            self.move_frames_left -= 1;
            return None;
        }
        // Parse next queue command(s) until a timed move/wait is queued or queue ends
        let mut guard = 0;
        while self.queue_idx < self.queue.len() && guard < 16 {
            guard += 1;
            let cmd = self.queue[self.queue_idx];
            self.queue_idx += 1;
            match cmd {
                // Exact SNES `field/obj.asm:4490`: $00..$7F = set graphical pose
                0x00..=0x7F => {
                    self.pose = cmd;
                }
                // $80..$9F: cardinal 1..8 tile steps
                0x80..=0x9F => {
                    let dir = cmd & 3;
                    let tiles = ((cmd >> 2) & 7) + 1;
                    self.facing = dir;
                    let (dx, dy) = match dir {
                        0 => (0.0, -1.0),
                        1 => (1.0, 0.0),
                        2 => (0.0, 1.0),
                        _ => (-1.0, 0.0),
                    };
                    let frames = ((tiles as f32 * 16.0) / self.speed.max(0.25)).round() as u16;
                    self.move_dx = dx * self.speed;
                    self.move_dy = dy * self.speed;
                    self.move_frames_left = frames.max(1);
                    return None;
                }
                // $A0..$AF: diagonal 1-tile movement (NE/SE/SW/NW + facing)
                0xA0..=0xAF => {
                    let dir = cmd & 3;
                    let tiles = ((cmd >> 2) & 3) + 1;
                    let (dx, dy, face) = match dir {
                        0 => (1.0, -1.0, 1),  // NE
                        1 => (1.0, 1.0, 1),   // SE
                        2 => (-1.0, 1.0, 3),  // SW
                        _ => (-1.0, -1.0, 3), // NW
                    };
                    self.facing = face;
                    let frames = ((tiles as f32 * 16.0) / self.speed.max(0.25)).round() as u16;
                    self.move_dx = dx * self.speed;
                    self.move_dy = dy * self.speed;
                    self.move_frames_left = frames.max(1);
                    return None;
                }
                // $C0..$C5: object speed 0..5 (field/obj.asm:4527-4533)
                0xC0..=0xC5 => self.speed = obj_speed_px(rom, cmd - 0xC0),
                // $C6 / $C7: enable / disable walking animation
                0xC6 => self.walk_anim = true,
                0xC7 => self.walk_anim = false,
                // $C8 <prio>: set sprite layer priority (2 bytes)
                0xC8 => {
                    if self.queue_idx < self.queue.len() {
                        self.layer_prio = self.queue[self.queue_idx] & 3;
                        self.queue_idx += 1;
                    }
                }
                // $C9 <vehicle>: set object vehicle (2 bytes: 0=none, 1=Chocobo, 2=Magitek, 3=Raft)
                0xC9 => {
                    if self.queue_idx < self.queue.len() {
                        self.vehicle = self.queue[self.queue_idx];
                        self.queue_idx += 1;
                    }
                }
                // Facing ($CC..$CF)
                0xCC => self.facing = 0,
                0xCD => self.facing = 1,
                0xCE => self.facing = 2,
                0xCF => self.facing = 3,
                // Show / hide ($D0..$D1)
                0xD0 => self.visible = true,
                0xD1 => self.visible = false,
                // $D5 <x> <y>: set position (3 bytes)
                0xD5 => {
                    if self.queue_idx + 1 < self.queue.len() {
                        self.x = self.queue[self.queue_idx] as f32 * 16.0;
                        self.y = self.queue[self.queue_idx + 1] as f32 * 16.0;
                        self.queue_idx += 2;
                    }
                }
                // $D7: move the object to the party object's position (`ObjCmd_d7`, field/obj.asm:4916-4932)
                0xD7 => {
                    self.x = party_pos.0;
                    self.y = party_pos.1;
                }
                // $DC / $DD: jump low / jump high (1 byte)
                0xDC => {
                    self.jump_frames = 16;
                    self.jump_height = 8;
                    return None;
                }
                0xDD => {
                    self.jump_frames = 24;
                    self.jump_height = 16;
                    return None;
                }
                // $E0 <n>: pause n * 4 frames (2 bytes, `ObjCmd_e0`)
                0xE0 => {
                    let n = if self.queue_idx < self.queue.len() {
                        let v = self.queue[self.queue_idx];
                        self.queue_idx += 1;
                        v
                    } else {
                        1
                    };
                    self.move_dx = 0.0;
                    self.move_dy = 0.0;
                    self.move_frames_left = (n as u16).saturating_mul(4).max(1);
                    return None;
                }
                // $E1..$E3 <bit>: set event bit ($0000..$02FF) directly from actor queue (2 bytes)
                0xE1..=0xE3 => {
                    if self.queue_idx < self.queue.len() {
                        let bit = ((cmd - 0xE1) as u16) * 256 + self.queue[self.queue_idx] as u16;
                        self.queue_idx += 1;
                        let byte_idx = (bit >> 3) as usize;
                        if byte_idx < event_bits.len() {
                            event_bits[byte_idx] |= 1u8 << (bit & 7);
                        }
                    }
                }
                // $E4..$E6 <bit>: clear event bit ($0000..$02FF) directly from actor queue (2 bytes)
                0xE4..=0xE6 => {
                    if self.queue_idx < self.queue.len() {
                        let bit = ((cmd - 0xE4) as u16) * 256 + self.queue[self.queue_idx] as u16;
                        self.queue_idx += 1;
                        let byte_idx = (bit >> 3) as usize;
                        if byte_idx < event_bits.len() {
                            event_bits[byte_idx] &= !(1u8 << (bit & 7));
                        }
                    }
                }
                // $F9 <addr24>: jump to event script (4 bytes)
                0xF9 => {
                    if self.queue_idx + 2 < self.queue.len() {
                        let b0 = self.queue[self.queue_idx] as usize;
                        let b1 = self.queue[self.queue_idx + 1] as usize;
                        let b2 = self.queue[self.queue_idx + 2] as usize;
                        self.queue_idx += 3;
                        return Some(b0 | (b1 << 8) | (b2 << 16));
                    }
                }
                // $FA <n> / $FC <n>: branch backward (50% / always) (2 bytes)
                0xFA | 0xFC => {
                    if self.queue_idx < self.queue.len() {
                        let off = self.queue[self.queue_idx] as usize;
                        self.queue_idx += 1;
                        let take = if cmd == 0xFC {
                            true
                        } else {
                            *rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                            (*rng_state & 0x100) != 0
                        };
                        if take {
                            self.queue_idx = self.queue_idx.saturating_sub(off + 2);
                        }
                    }
                }
                // $FB <n> / $FD <n>: branch forward (50% / always) (2 bytes)
                0xFB | 0xFD => {
                    if self.queue_idx < self.queue.len() {
                        let off = self.queue[self.queue_idx] as usize;
                        self.queue_idx += 1;
                        let take = if cmd == 0xFD {
                            true
                        } else {
                            *rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                            (*rng_state & 0x100) != 0
                        };
                        if take {
                            self.queue_idx = (self.queue_idx + off).min(self.queue.len());
                        }
                    }
                }
                // End of queue ($FF)
                0xFF => {
                    self.queue_idx = self.queue.len();
                    return None;
                }
                _ => {}
            }
        }
        None
    }
}

/// Complete Bank `$C0` Event VM state (fully serializable for F1/F2 save states).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventVm {
    /// Current PC relative to `$CA/0000` (`0` = idle / player control).
    pub pc: usize,
    pub active: bool,
    pub party_in_magitek: bool,
    pub call_stack: Vec<usize>,
    pub loop_stack: Vec<(usize, u8)>,
    /// Event bits `$1E80..$1F5F` (224 bytes = 1792 bits, including NPC switches).
    pub event_bits: Vec<u8>,
    pub wait_frames: u16,
    pub waiting_for_dialog: bool,
    pub waiting_for_fade: bool,
    pub waiting_for_object: Option<u8>,
    pub waiting_for_battle: bool,
    pub waiting_for_mode7: bool,
    pub last_choice: u8,
    pub actors: Vec<EventActor>,
    pub rng_state: u32,
    pub executed_ops: u64,
    /// Battle flags `$1DC9..$1DE8` (32 bytes = 256 flags, `$B7`/`$B8`/`$B9`).
    #[serde(default)]
    pub battle_flags: Vec<u8>,
    /// Event variables `$1FC2..$1FE1` (16 × u16, `$E8..$EB`).
    #[serde(default)]
    pub event_vars: [u16; 16],
    /// Hardware countdown timers `$1188..$119F` (`$A0`/`$A1`).
    #[serde(default)]
    pub timers: [EventTimer; 4],
    /// Camera lock (`$38` lock / `$39` unlock) and user-control flag (`$3A`/`$3B`).
    #[serde(default)]
    pub screen_locked: bool,
    /// Object in party slot 0 (`$07FB`), which `sort_obj_work` makes the party object `$0803`
    /// (field/obj.asm:3723-3763). Set by event command `$3C` (field/event.asm:596-622).
    #[serde(default)]
    pub party_obj: u8,
    #[serde(default)]
    pub user_controlled: bool,
    /// Parent map (`$6C`) for returning to overworld / outer room.
    #[serde(default)]
    pub parent_map: Option<(u16, u8, u8, u8)>,
    /// Active party index (`1..=3`) and bitmask of party characters (`$DE`/`$E0..$E4`).
    #[serde(default)]
    pub active_party_id: u8,
    #[serde(default)]
    pub party_char_mask: u16,
    #[serde(default)]
    pub available_char_mask: u16,
}

impl Default for EventVm {
    fn default() -> Self {
        Self::new()
    }
}

impl EventVm {
    pub fn new() -> Self {
        let actors = (0..0x35).map(EventActor::new).collect();
        Self {
            pc: 0,
            active: false,
            party_in_magitek: false,
            call_stack: Vec::new(),
            loop_stack: Vec::new(),
            event_bits: vec![0u8; 0xE0],
            wait_frames: 0,
            waiting_for_dialog: false,
            waiting_for_fade: false,
            waiting_for_object: None,
            waiting_for_battle: false,
            waiting_for_mode7: false,
            last_choice: 0,
            actors,
            rng_state: 0x1337_BEEF,
            executed_ops: 0,
            battle_flags: vec![0u8; 32],
            event_vars: [0u16; 16],
            timers: [EventTimer::default(); 4],
            screen_locked: false,
            party_obj: 0,
            user_controlled: false,
            parent_map: None,
            active_party_id: 1,
            party_char_mask: 0x0001,
            available_char_mask: 0x0001,
        }
    }

    /// Start executing an event at a 24-bit offset relative to `$CA/0000`.
    pub fn start_event(&mut self, rel_offset: usize) {
        self.pc = rel_offset;
        self.active = true;
        self.call_stack.clear();
        self.loop_stack.clear();
        self.wait_frames = 0;
        self.waiting_for_dialog = false;
        self.waiting_for_fade = false;
        self.waiting_for_object = None;
        self.waiting_for_battle = false;
        self.waiting_for_mode7 = false;
    }

    pub fn get_bit(&self, bit_idx: u16) -> bool {
        let byte_idx = (bit_idx >> 3) as usize;
        let bit_mask = 1u8 << (bit_idx & 7);
        byte_idx < self.event_bits.len() && (self.event_bits[byte_idx] & bit_mask) != 0
    }

    pub fn set_bit(&mut self, bit_idx: u16, val: bool) {
        let byte_idx = (bit_idx >> 3) as usize;
        let bit_mask = 1u8 << (bit_idx & 7);
        if byte_idx < self.event_bits.len() {
            if val {
                self.event_bits[byte_idx] |= bit_mask;
            } else {
                self.event_bits[byte_idx] &= !bit_mask;
            }
        }
    }

    /// Write the 16-bit caseword `+$1EB4` (event bits `0x1A0..=0x1AF`).
    pub fn set_caseword(&mut self, val: u16) {
        if self.event_bits.len() > 0x35 {
            self.event_bits[0x34] = (val & 0xFF) as u8;
            self.event_bits[0x35] = (val >> 8) as u8;
        }
    }

    /// Read the 16-bit caseword `+$1EB4` (event bits `0x1A0..=0x1AF`).
    pub fn get_caseword(&self) -> u16 {
        if self.event_bits.len() > 0x35 {
            (self.event_bits[0x34] as u16) | ((self.event_bits[0x35] as u16) << 8)
        } else {
            0
        }
    }

    pub fn get_battle_flag(&self, flag: u8) -> bool {
        let byte_idx = (flag >> 3) as usize;
        let bit_mask = 1u8 << (flag & 7);
        byte_idx < self.battle_flags.len() && (self.battle_flags[byte_idx] & bit_mask) != 0
    }

    pub fn set_battle_flag(&mut self, flag: u8, val: bool) {
        if self.battle_flags.len() < 32 {
            self.battle_flags.resize(32, 0);
        }
        let byte_idx = (flag >> 3) as usize;
        let bit_mask = 1u8 << (flag & 7);
        if val {
            self.battle_flags[byte_idx] |= bit_mask;
        } else {
            self.battle_flags[byte_idx] &= !bit_mask;
        }
    }

    /// Notify VM that the current dialog box has been dismissed.
    pub fn on_dialog_closed(&mut self, choice: u8) {
        self.waiting_for_dialog = false;
        self.last_choice = choice;
    }

    pub fn on_fade_complete(&mut self) {
        self.waiting_for_fade = false;
    }

    pub fn on_battle_complete(&mut self) {
        self.waiting_for_battle = false;
    }

    pub fn on_mode7_complete(&mut self) {
        if self.waiting_for_mode7 {
            self.waiting_for_mode7 = false;
            // Exact `EventCmd_aa` (`field/event.asm:5154`): `IncEventPtrContinue` after `PopDP`
            self.pc += 1;
        }
    }

    fn read_u8(&self, rom: &Rom, offset: usize) -> u8 {
        rom.hirom_u8((EVENT_BASE + offset) as u32).unwrap_or(0xFE)
    }

    fn read_u16(&self, rom: &Rom, offset: usize) -> u16 {
        let lo = self.read_u8(rom, offset) as u16;
        let hi = self.read_u8(rom, offset + 1) as u16;
        lo | (hi << 8)
    }

    fn read_u24(&self, rom: &Rom, offset: usize) -> usize {
        let b0 = self.read_u8(rom, offset) as usize;
        let b1 = self.read_u8(rom, offset + 1) as usize;
        let b2 = self.read_u8(rom, offset + 2) as usize;
        b0 | (b1 << 8) | (b2 << 16)
    }

    /// Tick actors and advance the Event VM for one 60 FPS frame, returning all emitted effects.
    pub fn tick(&mut self, rom: &Rom) -> Vec<VmEffect> {
        let mut effects = Vec::new();

        // Always tick active actor movement queues (`ExecObjScript`)
        let mut queue_jump: Option<usize> = None;
        let party_pos = self.actors.get(self.party_obj as usize).map(|a| (a.x, a.y)).unwrap_or((0.0, 0.0));
        for actor in &mut self.actors {
            if let Some(target_pc) = actor.tick(rom, &mut self.event_bits, &mut self.rng_state, party_pos) {
                queue_jump = Some(target_pc);
            }
        }
        if let Some(target_pc) = queue_jump {
            self.start_event(target_pc);
        }

        // Tick hardware countdown timers (`EventCmd_a0`)
        let mut fired_timer_pc: Option<usize> = None;
        for t in &mut self.timers {
            if t.active {
                if t.frames_left > 0 {
                    t.frames_left -= 1;
                }
                if t.frames_left == 0 {
                    t.active = false;
                    if t.event_pc != 0 {
                        fired_timer_pc = Some(t.event_pc);
                    }
                }
            }
        }
        if !self.active {
            if let Some(target) = fired_timer_pc {
                self.start_event(target);
            }
        }

        if !self.active {
            return effects;
        }

        // Check wait conditions
        if let Some(obj_id) = self.waiting_for_object {
            let idx = (obj_id as usize).min(self.actors.len() - 1);
            if self.actors[idx].is_busy() {
                return effects;
            }
            self.waiting_for_object = None;
        }

        if self.waiting_for_dialog || self.waiting_for_fade || self.waiting_for_battle || self.waiting_for_mode7 {
            return effects;
        }

        if self.wait_frames > 0 {
            self.wait_frames -= 1;
            return effects;
        }

        // Execute opcodes until a blocking/yield opcode or max budget per frame
        for _ in 0..64 {
            if !self.active
                || self.wait_frames > 0
                || self.waiting_for_dialog
                || self.waiting_for_fade
                || self.waiting_for_object.is_some()
                || self.waiting_for_battle
                || self.waiting_for_mode7
            {
                break;
            }

            let op = self.read_u8(rom, self.pc);
            self.executed_ops += 1;

            if op < 0x35 {
                // Object movement queue: [obj_id, len|wait_flag, bytes...]
                let header = self.read_u8(rom, self.pc + 1);
                let len = (header & 0x7F) as usize;
                let wait = (header & 0x80) != 0;
                let mut q = Vec::with_capacity(len);
                for i in 0..len {
                    q.push(self.read_u8(rom, self.pc + 2 + i));
                }
                self.pc += 2 + len;
                let obj_idx = (op as usize).min(self.actors.len() - 1);
                self.actors[obj_idx].queue = q;
                self.actors[obj_idx].queue_idx = 0;
                // Per Bank $C0, queuing movement does NOT force visibility — only $41 (ShowObject) or queue $D0 does.
                if wait {
                    self.waiting_for_object = Some(op);
                    break;
                }
                continue;
            }

            match op {
                // $35: Wait for object
                0x35 => {
                    let obj = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    if (obj as usize) < self.actors.len() && self.actors[obj as usize].is_busy() {
                        self.waiting_for_object = Some(obj);
                        break;
                    }
                }
                // $36 / $78: Disable / enable object passability
                0x36 | 0x78 => {
                    self.pc += 2;
                }
                // $37: Assign graphics/sprite to object
                0x37 => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    let gfx = self.read_u8(rom, self.pc + 2);
                    if obj < self.actors.len() {
                        self.actors[obj].sprite_id = gfx;
                    }
                    self.pc += 3;
                }
                // $38 / $39: Lock / unlock screen scroll
                0x38 => {
                    self.screen_locked = true;
                    self.pc += 1;
                }
                0x39 => {
                    self.screen_locked = false;
                    self.pc += 1;
                }
                // $3A / $3B: Make party user-controlled / script-controlled
                0x3A => {
                    self.user_controlled = true;
                    self.pc += 1;
                }
                0x3B => {
                    self.user_controlled = false;
                    self.pc += 1;
                }
                // $3C: Set up party characters (4 character IDs, 0xFF = empty)
                0x3C => {
                    let c = [
                        self.read_u8(rom, self.pc + 1),
                        self.read_u8(rom, self.pc + 2),
                        self.read_u8(rom, self.pc + 3),
                        self.read_u8(rom, self.pc + 4),
                    ];
                    let mut mask = 0u16;
                    for &cid in &c {
                        if cid < 16 {
                            mask |= 1u16 << cid;
                        }
                    }
                    self.party_char_mask = mask;
                    self.available_char_mask |= mask;
                    // EventCmd_3c stores the slot 0 character's object in `$07FB` (field/event.asm:601-602)
                    if c[0] < 16 {
                        self.party_obj = c[0];
                    }
                    self.pc += 5;
                    effects.push(VmEffect::SetParty(c));
                }
                // $3D: Create object (per Bank $C0 EventCmd_3d: enables object INVISIBLE; $41 shows it)
                0x3D => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() {
                        self.actors[obj].visible = false;
                    }
                    self.pc += 2;
                }
                // $3E: Delete object
                0x3E => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() {
                        self.actors[obj].visible = false;
                        self.actors[obj].queue.clear();
                    }
                    self.pc += 2;
                }
                // $40: Set character properties from ROM `CharProp`
                0x40 => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    let prop_id = self.read_u8(rom, self.pc + 2);
                    if char_id < 16 {
                        self.available_char_mask |= 1u16 << char_id;
                    }
                    self.pc += 3;
                    effects.push(VmEffect::InitCharProp { char_id, prop_id });
                }
                // $41: Show object
                0x41 => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() {
                        self.actors[obj].visible = true;
                    }
                    self.pc += 2;
                }
                // $42: Hide object
                0x42 => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() {
                        self.actors[obj].visible = false;
                    }
                    self.pc += 2;
                }
                // $43: Assign palette to object
                0x43 => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    let pal = self.read_u8(rom, self.pc + 2);
                    if obj < self.actors.len() {
                        self.actors[obj].palette = pal;
                    }
                    self.pc += 3;
                }
                // $44: Set object vehicle (Bank $C0 EventCmd_44: bits 5..6 = 0 none, 1 chocobo, 2 magitek, 3 raft; bit 7 = show rider)
                0x44 => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    let veh = self.read_u8(rom, self.pc + 2);
                    if obj < self.actors.len() {
                        self.actors[obj].vehicle = veh;
                    }
                    let veh_kind = (veh >> 5) & 3;
                    if veh_kind == 2 || veh == 2 {
                        self.party_in_magitek = true;
                    } else if veh_kind == 0 && veh == 0 && obj == 0 {
                        self.party_in_magitek = false;
                    }
                    self.pc += 3;
                }
                // $46: Activate party (1..=3)
                0x46 => {
                    let party_id = self.read_u8(rom, self.pc + 1) & 0x07;
                    self.active_party_id = party_id.max(1);
                    self.pc += 2;
                    effects.push(VmEffect::SwitchParty(self.active_party_id));
                }
                // $48: Display dialog message (continues immediately while window opens)
                0x48 => {
                    let word = self.read_u16(rom, self.pc + 1);
                    self.pc += 3;
                    let dialog_id = word & 0x0FFF;
                    let bottom_window = (word & 0x4000) == 0;
                    let text = decode_dialog(rom, dialog_id);
                    effects.push(VmEffect::ShowDialog {
                        dialog_id,
                        text,
                        wait_for_input: false,
                        bottom_window,
                    });
                }
                // $49 / $4A: Wait for dialog window / text
                0x49 | 0x4A => {
                    self.pc += 1;
                    self.waiting_for_dialog = true;
                    break;
                }
                // $58: Shake screen
                0x58 => {
                    let flags = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::ShakeScreen { flags });
                }
                // $62: Mosaic screen
                0x62 => {
                    let val = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::SetMosaic(val));
                }
                // $6C: Set parent map (for world map / outer exit return)
                0x6C => {
                    let map_word = self.read_u16(rom, self.pc + 1);
                    let x = self.read_u8(rom, self.pc + 3);
                    let y = self.read_u8(rom, self.pc + 4);
                    let facing = ((map_word >> 12) & 0x03) as u8;
                    self.parent_map = Some((map_word & 0x01FF, x, y, facing));
                    self.pc += 6;
                }
                // $73 / $74: Change map data (`EventCmd_73` immediate refresh / `EventCmd_74` deferred)
                // Format: [op, x, bbyyyyyy, width, height, width*height metatile bytes]
                0x73 | 0x74 => {
                    let x = self.read_u8(rom, self.pc + 1);
                    let b_y = self.read_u8(rom, self.pc + 2);
                    let layer = b_y >> 6;
                    let y = b_y & 0x3F;
                    let width = self.read_u8(rom, self.pc + 3);
                    let height = self.read_u8(rom, self.pc + 4);
                    let count = (width as usize) * (height as usize);
                    let mut tiles = Vec::with_capacity(count);
                    for i in 0..count {
                        tiles.push(self.read_u8(rom, self.pc + 5 + i));
                    }
                    self.pc += 5 + count;
                    effects.push(VmEffect::ChangeMapTiles {
                        layer,
                        x,
                        y,
                        width,
                        height,
                        tiles,
                        refresh_now: op == 0x73,
                    });
                }
                // $75: Refresh map after deferred `$74` tile changes
                0x75 => {
                    self.pc += 1;
                    effects.push(VmEffect::RefreshMapTiles);
                }
                // $79: Set party's map (`EventCmd_79`: party, map16)
                0x79 => {
                    let _party = self.read_u8(rom, self.pc + 1);
                    let map_id = self.read_u16(rom, self.pc + 2) & 0x01FF;
                    self.pc += 4;
                    effects.push(VmEffect::LoadMap {
                        map_id,
                        x: 8,
                        y: 8,
                        facing: 2,
                        with_fade: false,
                    });
                }
                // $7E: Move current party to tile (x, y)
                0x7E => {
                    let x = self.read_u8(rom, self.pc + 1);
                    let y = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::MoveParty { x, y });
                }
                // $7F: Set character name from ROM `CharName` (`$C4/78C0`)
                0x7F => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    let name_id = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::SetCharName { char_id, name_id });
                }
                // $87: Take Esper from party inventory
                0x87 => {
                    let esper_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::TakeEsper(esper_id));
                }
                // $88 / $89 / $8A: Remove / Set / Toggle character status
                0x88..=0x8A => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    let mask = self.read_u16(rom, self.pc + 2);
                    let mode = op - 0x88;
                    self.pc += 4;
                    effects.push(VmEffect::ModifyStatus { char_id, mask, mode });
                }
                // $8F: Give all SwdTechs
                0x8F => {
                    self.pc += 1;
                    effects.push(VmEffect::GiveAllSwdTechs);
                }
                // $90: Give Bum Rush
                0x90 => {
                    self.pc += 1;
                    effects.push(VmEffect::GiveBumRush);
                }
                // $A0: Set countdown timer (6 bytes: frames16, ptr24|flags)
                0xA0 => {
                    let frames = self.read_u16(rom, self.pc + 1);
                    let b0 = self.read_u8(rom, self.pc + 3) as usize;
                    let b1 = self.read_u8(rom, self.pc + 4) as usize;
                    let flags = self.read_u8(rom, self.pc + 5);
                    let timer_idx = ((flags >> 2) & 0x03) as usize;
                    let bank = (flags & 0x03) as usize;
                    let event_pc = b0 | (b1 << 8) | (bank << 16);
                    self.timers[timer_idx] = EventTimer {
                        active: frames > 0,
                        frames_left: frames,
                        event_pc,
                        flags,
                    };
                    self.pc += 6;
                }
                // $A1: Reset countdown timer
                0xA1 => {
                    let timer_idx = (self.read_u8(rom, self.pc + 1) & 0x03) as usize;
                    self.timers[timer_idx] = EventTimer::default();
                    self.pc += 2;
                }
                // $4B: Display dialog (wait for keypress unless bit 15 set)
                0x4B => {
                    let word = self.read_u16(rom, self.pc + 1);
                    self.pc += 3;
                    let dialog_id = word & 0x0FFF;
                    let bottom_window = (word & 0x4000) == 0;
                    let no_wait = (word & 0x8000) != 0;
                    let text = decode_dialog(rom, dialog_id);
                    effects.push(VmEffect::ShowDialog {
                        dialog_id,
                        text,
                        wait_for_input: !no_wait,
                        bottom_window,
                    });
                    if !no_wait {
                        self.waiting_for_dialog = true;
                        break;
                    }
                }
                // $4C: Center/caption dialog (used in War of the Magi Prologue over fades!)
                0x4C => {
                    let word = self.read_u16(rom, self.pc + 1);
                    self.pc += 3;
                    let dialog_id = word & 0x0FFF;
                    let text = decode_dialog(rom, dialog_id);
                    effects.push(VmEffect::ShowDialog {
                        dialog_id,
                        text,
                        wait_for_input: true,
                        bottom_window: false,
                    });
                    self.waiting_for_dialog = true;
                    break;
                }
                // $4D: Invoke battle
                0x4D => {
                    let battle_group = self.read_u8(rom, self.pc + 1);
                    let bg_override = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::StartBattle {
                        battle_group,
                        bg_override,
                    });
                    self.waiting_for_battle = true;
                    break;
                }
                // $59: Fade in from black (`EventCmd_59`: $4a = speed, bit 7 clear = fade in)
                0x59 => {
                    let speed = self.read_u8(rom, self.pc + 1).max(1);
                    self.pc += 2;
                    effects.push(VmEffect::SetFade { target: 15, speed });
                }
                // $5A: Fade out to black (`EventCmd_5a`: $4a = speed | $80, bit 7 set = fade out)
                0x5A => {
                    let speed = self.read_u8(rom, self.pc + 1).max(1);
                    self.pc += 2;
                    effects.push(VmEffect::SetFade { target: 0, speed });
                }
                // $96: Fast fade in (`EventCmd_96`: $4a = $10)
                0x96 => {
                    self.pc += 1;
                    effects.push(VmEffect::SetFade { target: 15, speed: 16 });
                }
                // $97: Fast fade out (`EventCmd_97`: $4a = $90)
                0x97 => {
                    self.pc += 1;
                    effects.push(VmEffect::SetFade { target: 0, speed: 16 });
                }
                // $5C: Wait for fade to complete
                0x5C => {
                    self.pc += 1;
                    self.waiting_for_fade = true;
                    break;
                }
                // $6A / $6B: Load map (with / without fade)
                0x6A | 0x6B => {
                    let map_word = self.read_u16(rom, self.pc + 1);
                    let x = self.read_u8(rom, self.pc + 3);
                    let y = self.read_u8(rom, self.pc + 4);
                    let flags = self.read_u8(rom, self.pc + 5);
                    self.pc += 6;
                    let map_id = map_word & 0x01FF;
                    let facing = (map_word >> 12) & 0x03;
                    effects.push(VmEffect::LoadMap {
                        map_id,
                        x,
                        y,
                        facing: facing as u8,
                        // Exact EventCmd_6B: bit 6 ($40) of flags disables auto fade-in
                        with_fade: op == 0x6A || (flags & 0x40) == 0,
                    });
                    self.wait_frames = 2;
                    break;
                }
                // $3F: Assign character to party (`party_bits & 7`: 0=remove, 1..=3=party)
                0x3F => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    let party_bits = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::AssignParty {
                        char_id,
                        party_id: party_bits & 0x07,
                    });
                }
                // $77: Normalize character level to active party average
                0x77 => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::NormalizeLevel(char_id));
                }
                // $80: Give item to inventory
                0x80 => {
                    let item_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::GiveItem(item_id));
                }
                // $81: Remove item from inventory
                0x81 => {
                    let item_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::RemoveItem(item_id));
                }
                // $84: Give GP (16-bit)
                0x84 => {
                    let amt = self.read_u16(rom, self.pc + 1);
                    self.pc += 3;
                    effects.push(VmEffect::GiveGil(amt));
                }
                // $85: Remove GP (16-bit)
                0x85 => {
                    let amt = self.read_u16(rom, self.pc + 1);
                    self.pc += 3;
                    effects.push(VmEffect::RemoveGil(amt));
                }
                // $86: Give Esper to party inventory
                0x86 => {
                    let esper_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::GiveEsper(esper_id));
                }
                // $99: Switch active party (1..=3)
                0x99 => {
                    let party_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::SwitchParty(party_id & 0x07));
                }
                // $8B: Restore party HP to max
                0x8B => {
                    self.pc += 1;
                    effects.push(VmEffect::RestoreHp);
                }
                // $8C: Restore party MP to max
                0x8C => {
                    self.pc += 1;
                    effects.push(VmEffect::RestoreMp);
                }
                // $8D: Unequip all items from character (`EventCmd_8d`)
                0x8D => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::UnequipAll(char_id));
                }
                // $8E: Monster-in-a-box battle (`EventCmd_8e`)
                0x8E => {
                    self.pc += 1;
                    effects.push(VmEffect::MonsterInBox);
                    break;
                }
                // $98: Character Name Change menu (`EventCmd_98`)
                0x98 => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::OpenNameMenu(char_id));
                }
                // $9C: Optimize character equipment (`EventCmd_9c`)
                0x9C => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::OptimizeEquip(char_id));
                }
                // $AB: Open Game Load / Save menu (`EventCmd_ab`)
                0xAB => {
                    self.pc += 1;
                    effects.push(VmEffect::OpenSaveMenu);
                    break;
                }
                // $91..$96: Timed pauses (15, 30, 45, 60, 120 frames)
                0x91 => { self.pc += 1; self.wait_frames = 15; break; }
                0x92 => { self.pc += 1; self.wait_frames = 30; break; }
                0x93 => { self.pc += 1; self.wait_frames = 45; break; }
                0x94 => { self.pc += 1; self.wait_frames = 60; break; }
                0x95 => { self.pc += 1; self.wait_frames = 120; break; }
                // $9B: Open shop
                0x9B => {
                    let shop_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::OpenShop { shop_id });
                    break;
                }
                // $A9: Title / New Game init marker (already past title on cold New Game)
                0xA9 => {
                    self.pc += 1;
                }
                // $AA: Opening Magitek March (`field/event.asm:5139`: `PushDP` preserves pc at $CA/5E92 until `PopDP` + `IncEventPtrContinue`)
                0xAA => {
                    self.set_bit(0x02FE, true);
                    effects.push(VmEffect::StartMode7March);
                    self.waiting_for_mode7 = true;
                    break;
                }
                // $B0: Loop start (repeat count)
                0xB0 => {
                    let count = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.loop_stack.push((self.pc, count));
                }
                // $B1: Loop end
                0xB1 => {
                    self.pc += 1;
                    if let Some((start_pc, rem)) = self.loop_stack.pop() {
                        if rem > 1 {
                            self.loop_stack.push((start_pc, rem - 1));
                            self.pc = start_pc;
                        }
                    }
                }
                // $B2: JSR 24-bit relative offset
                0xB2 => {
                    let target = self.read_u24(rom, self.pc + 1);
                    self.call_stack.push(self.pc + 4);
                    self.pc = target;
                }
                // $B3: JSR N times
                0xB3 => {
                    let count = self.read_u8(rom, self.pc + 1);
                    let target = self.read_u24(rom, self.pc + 2);
                    let ret = self.pc + 5;
                    for _ in 0..count.max(1) {
                        self.call_stack.push(ret);
                    }
                    self.pc = target;
                }
                // $B4: Pause N frames
                0xB4 => {
                    let n = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.wait_frames = n as u16;
                    break;
                }
                // $B5: Pause N * 15 frames
                0xB5 => {
                    let n = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.wait_frames = (n as u16) * 15;
                    break;
                }
                // $B6: Branch on dialog choice (1 byte count + N * 3-byte targets)
                0xB6 => {
                    let count = self.read_u8(rom, self.pc + 1) as usize;
                    let idx = (self.last_choice as usize).min(count.saturating_sub(1));
                    let target = self.read_u24(rom, self.pc + 2 + idx * 3);
                    self.pc = target;
                }
                // $B7: Jump if battle flag is clear (`EventCmd_b7`, 5 bytes)
                0xB7 => {
                    let flag = self.read_u8(rom, self.pc + 1);
                    let target = self.read_u24(rom, self.pc + 2);
                    if !self.get_battle_flag(flag) {
                        self.pc = target;
                    } else {
                        self.pc += 5;
                    }
                }
                // $B8 / $B9: Set / clear battle flag (`$1DC9`)
                0xB8 => {
                    let flag = self.read_u8(rom, self.pc + 1);
                    self.set_battle_flag(flag, true);
                    self.pc += 2;
                }
                0xB9 => {
                    let flag = self.read_u8(rom, self.pc + 1);
                    self.set_battle_flag(flag, false);
                    self.pc += 2;
                }
                // $BC: Return if event bit clear
                0xBC => {
                    let bit = self.read_u8(rom, self.pc + 1) as u16;
                    self.pc += 2;
                    if !self.get_bit(bit) {
                        self.do_return();
                    }
                }
                // $BD: Jump if 50% random
                0xBD => {
                    let target = self.read_u24(rom, self.pc + 1);
                    self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                    if (self.rng_state & 0x100) != 0 {
                        self.pc = target;
                    } else {
                        self.pc += 4;
                    }
                }
                // $BE: Jump to subroutine based on caseword `+$1EB4` (`EventCmd_be`)
                0xBE => {
                    let count = self.read_u8(rom, self.pc + 1) as usize;
                    let after_pc = self.pc + 2 + count * 3;
                    let mut matched_target: Option<usize> = None;
                    for i in 0..count {
                        let base = self.pc + 2 + i * 3;
                        let b0 = self.read_u8(rom, base) as usize;
                        let b1 = self.read_u8(rom, base + 1) as usize;
                        let b2 = self.read_u8(rom, base + 2);
                        let case_bit = ((b2 >> 4) as u16) + 0x01A0;
                        let addr = b0 | (b1 << 8) | (((b2 & 0x03) as usize) << 16);
                        if self.get_bit(case_bit) {
                            matched_target = Some(addr);
                            break;
                        }
                    }
                    if let Some(target) = matched_target {
                        self.call_stack.push(after_pc);
                        self.pc = target;
                    } else {
                        self.pc = after_pc;
                    }
                }
                // $C0..$C7: Conditional jump (OR across ((op & 7) + 1) event bits, `EventCmd_c0..c7`)
                // $C8..$CF: Conditional jump (AND across ((op & 7) + 1) event bits, `EventCmd_c8..cf`)
                0xC0..=0xCF => {
                    let num_conds = ((op & 7) + 1) as usize;
                    let is_and = op >= 0xC8;
                    let mut cond_met = is_and;
                    for i in 0..num_conds {
                        let w = self.read_u16(rom, self.pc + 1 + i * 2);
                        let bit_idx = w & 0x0FFF;
                        let expected = (w & 0x8000) != 0;
                        let actual = self.get_bit(bit_idx);
                        let matched = actual == expected;
                        if is_and {
                            cond_met &= matched;
                        } else {
                            cond_met |= matched;
                        }
                    }
                    let target_off = self.pc + 1 + num_conds * 2;
                    let target = self.read_u24(rom, target_off);
                    if cond_met {
                        self.pc = target;
                    } else {
                        self.pc = target_off + 3;
                    }
                }
                // $D0..$DD: Set (even) / Clear (odd) event bit (`$0000..$06FF`)
                0xD0..=0xDD => {
                    let base = (((op - 0xD0) >> 1) as u16) * 256;
                    let bit = base + self.read_u8(rom, self.pc + 1) as u16;
                    let set = (op & 1) == 0;
                    self.set_bit(bit, set);
                    self.pc += 2;
                }
                // $DE: Get characters in active party -> caseword `+$1EB4`
                0xDE => {
                    self.set_caseword(self.party_char_mask);
                    self.pc += 1;
                }
                // $DF: Get enabled character objects -> caseword `+$1EB4`
                0xDF => {
                    let mut mask = 0u16;
                    for cid in 0..16usize {
                        if cid < self.actors.len() && self.actors[cid].visible {
                            mask |= 1u16 << cid;
                        }
                    }
                    self.set_caseword(mask);
                    self.pc += 1;
                }
                // $E0 / $E1 / $E3: Get initialized / available / any-party characters -> `+$1EB4`
                0xE0 | 0xE1 | 0xE3 => {
                    self.set_caseword(self.available_char_mask);
                    self.pc += 1;
                }
                // $E2: Get showing party lead character -> `+$1EB4`
                0xE2 => {
                    let lead = self.party_char_mask.trailing_zeros().min(15) as u16;
                    self.set_caseword(1u16 << lead);
                    self.pc += 1;
                }
                // $E4: Get active party number (1..=3) -> `+$1EB4`
                0xE4 => {
                    self.set_caseword(self.active_party_id.max(1) as u16);
                    self.pc += 1;
                }
                // $E8: Set event variable (`$1FC2 + var*2 = val16`)
                0xE8 => {
                    let var = (self.read_u8(rom, self.pc + 1) as usize) & 0x0F;
                    let val = self.read_u16(rom, self.pc + 2);
                    self.event_vars[var] = val;
                    self.pc += 4;
                }
                // $E9: Add to event variable (saturating u16)
                0xE9 => {
                    let var = (self.read_u8(rom, self.pc + 1) as usize) & 0x0F;
                    let val = self.read_u16(rom, self.pc + 2);
                    self.event_vars[var] = self.event_vars[var].saturating_add(val);
                    self.pc += 4;
                }
                // $EA: Subtract from event variable (saturating u16)
                0xEA => {
                    let var = (self.read_u8(rom, self.pc + 1) as usize) & 0x0F;
                    let val = self.read_u16(rom, self.pc + 2);
                    self.event_vars[var] = self.event_vars[var].saturating_sub(val);
                    self.pc += 4;
                }
                // $EB: Compare event variable -> `+$1EB4` (1=equal, 2=greater, 4=less)
                0xEB => {
                    let var = (self.read_u8(rom, self.pc + 1) as usize) & 0x0F;
                    let val = self.read_u16(rom, self.pc + 2);
                    let cur = self.event_vars[var];
                    let res = if cur == val {
                        0x0001
                    } else if cur > val {
                        0x0002
                    } else {
                        0x0004
                    };
                    self.set_caseword(res);
                    self.pc += 4;
                }
                // $F0: Play song
                0xF0 => {
                    let song_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::PlaySong {
                        song_id,
                        fade_in: false,
                    });
                }
                // $F1: Fade-in song
                0xF1 => {
                    let song_id = self.read_u8(rom, self.pc + 1);
                    let _speed = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::PlaySong {
                        song_id,
                        fade_in: true,
                    });
                }
                // $F2: Fade-out song
                0xF2 => {
                    let speed = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::FadeOutSong { speed });
                }
                // $F3: Fade-in previous song
                0xF3 => {
                    let speed = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::ResumePrevSong { speed });
                }
                // $F4: Play SFX
                0xF4 => {
                    let sfx_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::PlaySfx { sfx_id });
                }
                // $F5: Play SFX with pan/volume
                0xF5 => {
                    let sfx_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 4;
                    effects.push(VmEffect::PlaySfx { sfx_id });
                }
                // $FE: Return from subroutine or end event
                0xFE => {
                    self.do_return();
                }
                // $FF: End event
                0xFF => {
                    self.call_stack.clear();
                    self.active = false;
                    self.pc = 0;
                    break;
                }
                // Remaining opcodes: advance by exact disassembly-verified instruction length
                _ => {
                    let len = opcode_length(op);
                    self.pc += len;
                }
            }
        }

        effects
    }

    fn do_return(&mut self) {
        if let Some(ret_pc) = self.call_stack.pop() {
            self.pc = ret_pc;
        } else {
            self.active = false;
            self.pc = 0;
        }
    }
}

/// Disassembly-verified byte length for Bank `$C0` Event VM opcodes `$35..=$FF`.
pub fn opcode_length(op: u8) -> usize {
    const LENS: [u8; 203] = [
        // $35..$44
        2, 2, 3, 1, 1, 1, 1, 5, 2, 2, 3, 3, 2, 2, 3, 3,
        // $45..$54
        1, 2, 1, 3, 1, 1, 3, 3, 3, 1, 1, 2, 4, 2, 4, 1,
        // $55..$64
        2, 2, 2, 2, 2, 2, 1, 1, 3, 3, 3, 3, 4, 2, 2, 3,
        // $65..$74
        3, 1, 1, 1, 1, 6, 6, 6, 1, 1, 1, 3, 3, 3, 1, 1,
        // $75..$84
        1, 1, 2, 2, 4, 5, 1, 2, 2, 3, 3, 2, 2, 2, 2, 3,
        // $85..$94
        3, 2, 3, 4, 4, 4, 3, 3, 2, 1, 1, 1, 1, 1, 1, 1,
        // $95..$A4
        1, 1, 1, 2, 4, 1, 2, 2, 1, 1, 1, 6, 2, 1, 1, 1,
        // $A5..$B4
        1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 4, 5, 2,
        // $B5..$C4 ($C0..$C4 are OR conditional jumps: 6, 8, 10, 12, 14 bytes)
        2, 2, 5, 2, 2, 2, 2, 2, 4, 1, 4, 6, 8, 10, 12, 14,
        // $C5..$D4 ($C5..$C7 = 16..20; $C8..$CF are AND conditional jumps: 6..20 bytes)
        16, 18, 20, 6, 8, 10, 12, 14, 16, 18, 20, 2, 2, 2, 2, 2,
        // $D5..$E4 ($DE..$E4 are 1-byte caseword queries)
        2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1,
        // $E5..$F4
        1, 1, 2, 4, 4, 4, 4, 2, 3, 2, 3, 2, 3, 2, 2, 2,
        // $F5..$FF
        4, 4, 1, 1, 2, 1, 1, 1, 1, 1, 1,
    ];
    if op < 0x35 {
        2
    } else {
        LENS[(op - 0x35) as usize] as usize
    }
}

/// Decode an English FF6 dialog entry (`$CC/E600` DlgBankInc, `$CC/E602` DlgPtrs, `$CD/0000`+`$CE/0000`, DTE at `$C0/DFA0`).
pub fn decode_dialog(rom: &Rom, dialog_id: u16) -> String {
    let bank_inc = rom.hirom_u16(0xCC_E600).unwrap_or(0xFFFF);
    let ptr_addr = 0xCC_E602 + (dialog_id as u32) * 2;
    let rel_ptr = rom.hirom_u16(ptr_addr).unwrap_or(0) as u32;
    let bank_base = if dialog_id >= bank_inc {
        0xCE_0000
    } else {
        0xCD_0000
    };
    let start = bank_base + rel_ptr;
    let Ok(raw) = rom.hirom_slice(start, 256) else {
        return String::new();
    };
    let end = raw.iter().position(|&b| b == 0x00).unwrap_or(raw.len());
    ff6_rom::codec::text::decode_dialog_en(rom, &raw[..end])
}
