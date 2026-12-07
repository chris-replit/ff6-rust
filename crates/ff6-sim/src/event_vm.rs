//! Bank `$C0` Event VM executing real event bytecode directly from `vanilla/ff3.sfc`
//! (`$CA/0000–$CC/FFFF`), including `$CA/0003` cold New Game, `$1E80–$1F5F` event bits,
//! object movement queues (`$00–$34`), DTE dialog decoding, map loads (`$6A`/`$6B`),
//! fades (`$59–$5C`), audio (`$F0–$F9`), Mode 7 intro (`$A9`), and battles (`$4D`).

use crate::dialog::Dialog;
use ff6_rom::Rom;
use serde::{Deserialize, Serialize};

pub const EVENT_BASE: usize = 0xCA_0000;
pub const NEW_GAME_EVENT_OFFSET: usize = 0x00_0003; // $CA/0003
/// `EventScript::WaitDlg` (`$CA/0001`: `49 FE`), the subroutine `EventCmd_4b` calls.
pub const WAIT_DLG_EVENT_OFFSET: usize = 0x00_0001;
/// Treasure events started by `CheckTreasure` (field/player.asm:823-853).
pub const TREASURE_ITEM_EVENT_OFFSET: usize = 0x00_0008;
pub const TREASURE_MAGIC_EVENT_OFFSET: usize = 0x00_000C;
pub const TREASURE_GIL_EVENT_OFFSET: usize = 0x00_0010;
pub const TREASURE_EMPTY_EVENT_OFFSET: usize = 0x00_0014;
pub const TREASURE_MONSTER_EVENT_OFFSET: usize = 0x00_0040;

/// Action emitted by the Event VM for `Ff6Engine` to execute on Field / Battle / APU / PPU.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VmEffect {
    LoadMap {
        map_id: u16,
        x: u8,
        y: u8,
        facing: u8,
        with_fade: bool,
        /// `$11FA & $80`: run the map's startup event during the load.
        startup_event: bool,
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
    /// `$AB`: the game load menu was requested (not ported).
    GameLoadMenu,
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

/// Field object controlled by the event interpreter (`$00..$34`; `$30` is the camera). The real
/// object data is `$29` bytes at `$0867 + object * $29`; the fields here name the bytes they stand for.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventActor {
    pub id: u8,
    pub sprite_id: u8,
    pub palette: u8,
    /// `$0867 & $80`
    pub visible: bool,
    /// `$0867 & $40`: the object exists. Only enabled objects are in the active object list.
    #[serde(default)]
    pub enabled: bool,
    /// `$0867 & $07`: the party a character object belongs to (0 = none).
    #[serde(default)]
    pub party: u8,
    /// Position in pixels (`$0869-$086E`, 24 bits each with 8 fraction bits). Every speed is a
    /// multiple of 1/8 pixel, so the `f32` holds the same value exactly.
    pub x: f32,
    pub y: f32,
    pub facing: u8, // `$087F`: 0=up, 1=right, 2=down, 3=left
    /// `$0875` object speed (index into `ObjMoveMult`).
    #[serde(default = "default_obj_speed")]
    pub speed_idx: u8,
    pub pose: u8,
    /// The object script (the bytes after the event command that started it) and the position
    /// of its next command (`$0883`).
    pub queue: Vec<u8>,
    pub queue_idx: usize,
    /// `$087C & $0F == 1`: the object is running its script. An event waiting for the object
    /// (`$E1 & $80`) waits for this to clear (field/event.asm:95-110).
    #[serde(default)]
    pub scripted: bool,
    /// `$0886` tiles left to move in the current movement command.
    #[serde(default)]
    pub steps: u8,
    /// `$087E` movement direction (1-16, 0 = none).
    #[serde(default)]
    pub dir: u8,
    /// `$0882` script wait counter, in object updates (one every 4 frames).
    #[serde(default)]
    pub script_wait: u8,
    /// `$0871` / `$0873` movement speed in pixels per frame.
    #[serde(default)]
    pub vel_x: f32,
    #[serde(default)]
    pub vel_y: f32,
    #[serde(default)]
    pub walk_anim: bool,
    #[serde(default)]
    pub layer_prio: u8,
    #[serde(default)]
    pub vehicle: u8,
    /// `$0887` jump counter.
    #[serde(default)]
    pub jump: u8,
    /// `$086F` y-offset of a jumping object.
    #[serde(default)]
    pub jump_offset: u8,
    /// Movement applied by the last `move_obj` (pixels). Position changes made by `$D5` / `$D7`
    /// or a map load are not movement and leave it at zero, as they leave the object's speed
    /// (`$0871` / `$0873`) at zero.
    #[serde(default)]
    pub step_dx: f32,
    #[serde(default)]
    pub step_dy: f32,
}

fn default_obj_speed() -> u8 {
    2
}

/// `ObjMoveMult` (`$C0/7ECA`, field/obj.asm:5523): speed multiplier for each object speed.
const OBJ_MOVE_MULT_ADDR: u32 = 0xC0_7ECA;
/// `ObjMoveRateH` / `ObjMoveMaskH` / `ObjMoveRateV` / `ObjMoveMaskV` (`$C0/7ED4`, `$7EF4`,
/// `$7F14`, `$7F34`, field/obj.asm:5527-5544): 16 words each, one per movement direction.
const OBJ_MOVE_RATE_H_ADDR: u32 = 0xC0_7ED4;
const OBJ_MOVE_MASK_H_ADDR: u32 = 0xC0_7EF4;
const OBJ_MOVE_RATE_V_ADDR: u32 = 0xC0_7F14;
const OBJ_MOVE_MASK_V_ADDR: u32 = 0xC0_7F34;
/// `ObjMoveDirTbl` (`$C0/7F54`, field/obj.asm:5547): facing direction for each movement direction.
const OBJ_MOVE_DIR_TBL_ADDR: u32 = 0xC0_7F54;
/// `ObjJumpLowTbl` followed by `ObjJumpHighTbl` (`$C0/59AD`, field/obj.asm:1232-1243).
const OBJ_JUMP_TBL_ADDR: u32 = 0xC0_59AD;

/// Pixels per frame for an object speed moving straight. `CalcObjMoveDir`
/// (field/obj.asm:5486-5521) multiplies the direction's rate, `$40` for a straight move
/// (`ObjMoveRateH` / `ObjMoveRateV`), by `ObjMoveMult[speed]`; the result is in 1/256 pixel.
pub fn obj_speed_px(rom: &Rom, speed: u8) -> f32 {
    let mult = rom.hirom_u8(OBJ_MOVE_MULT_ADDR + speed as u32).expect("ObjMoveMult is inside the ROM");
    mult as f32 * 64.0 / 256.0
}

/// What the event interpreter is doing, for the object commands that depend on it.
pub struct ObjScriptCtx<'a> {
    pub event_bits: &'a mut [u8],
    pub rng_state: &'a mut u32,
    /// Position of the party object (`$0803`).
    pub party_pos: (f32, f32),
}

impl EventActor {
    pub fn new(id: u8) -> Self {
        Self {
            id,
            sprite_id: id,
            palette: 0,
            visible: false,
            enabled: false,
            party: 0,
            x: 0.0,
            y: 0.0,
            facing: 2,
            speed_idx: default_obj_speed(),
            pose: 0,
            queue: Vec::new(),
            queue_idx: 0,
            scripted: false,
            steps: 0,
            dir: 0,
            script_wait: 0,
            vel_x: 0.0,
            vel_y: 0.0,
            walk_anim: true,
            layer_prio: 2,
            vehicle: 0,
            jump: 0,
            jump_offset: 0,
            step_dx: 0.0,
            step_dy: 0.0,
        }
    }

    /// `$087C & $0F != 0`, for the one movement type modelled here (1: object script).
    pub fn is_busy(&self) -> bool {
        self.scripted
    }

    /// Start an object script (`InitObjScript`, field/event.asm:274-292).
    pub fn start_script(&mut self, script: Vec<u8>) {
        self.scripted = true;
        self.steps = 0;
        self.queue = script;
        self.queue_idx = 0;
    }

    /// The object is on a tile boundary: the fraction and the low 4 bits of both pixel
    /// positions are clear (field/obj.asm:4253-4263, 945-954).
    pub fn on_tile(&self) -> bool {
        self.x.rem_euclid(16.0) == 0.0 && self.y.rem_euclid(16.0) == 0.0
    }

    fn script_u8(&self, at: usize) -> u8 {
        *self.queue.get(at).unwrap_or_else(|| {
            panic!("object ${:02X}: script {:02X?} read at {at}, past its end without $FF", self.id, self.queue)
        })
    }

    /// `CalcObjMoveDir` (field/obj.asm:5486-5521): speed for the movement direction `$087E`.
    fn calc_move_dir(&mut self, rom: &Rom) {
        let word = |addr: u32, i: u32| rom.hirom_u16(addr + i * 2).expect("object movement tables are inside the ROM");
        let mult = rom.hirom_u8(OBJ_MOVE_MULT_ADDR + self.speed_idx as u32).expect("ObjMoveMult is inside the ROM") as u16;
        let i = (self.dir - 1) as u32;
        let vel = |rate: u16, mask: u16| {
            // 8-bit multiply, then `eor mask / bpl / inc`: negate when the mask is `$FFFF`
            let mut v = ((rate & 0xFF) * mult) ^ mask;
            if v & 0x8000 != 0 {
                v = v.wrapping_add(1);
            }
            v as i16 as f32 / 256.0
        };
        self.vel_x = vel(word(OBJ_MOVE_RATE_H_ADDR, i), word(OBJ_MOVE_MASK_H_ADDR, i));
        self.vel_y = vel(word(OBJ_MOVE_RATE_V_ADDR, i), word(OBJ_MOVE_MASK_V_ADDR, i));
    }

    /// `ExecObjScript` (field/obj.asm:4413-4560 and the `ObjCmd_xx` routines to 5098): one
    /// update of a script-controlled object. `UpdateObjActions` calls it at most once every
    /// 4 frames, and only while the object is on a tile boundary.
    /// Returns `Some(event_pc)` if `$F9` asks for an event script.
    ///
    /// Not ported: the test that stops a move into a tile another object occupies
    /// (obj.asm:4430-4449), the object map and layer priority updates, and `Rand`.
    pub fn exec_script(&mut self, rom: &Rom, ctx: &mut ObjScriptCtx) -> Option<usize> {
        loop {
            // obj.asm:4413-4418: script wait counter
            if self.script_wait > 0 {
                self.script_wait -= 1;
                return None;
            }
            // obj.asm:4420-4477: take the next step of a movement command
            if self.steps != 0 && self.dir != 0 {
                self.calc_move_dir(rom);
                self.steps -= 1;
                return None;
            }
            // obj.asm:4479-4541: next script command
            let at = self.queue_idx;
            let cmd = self.script_u8(at);
            match cmd {
                // $00-$7F: set graphical position
                0x00..=0x7F => {
                    self.pose = cmd;
                    self.queue_idx += 1;
                }
                // $80-$9F: move 1-8 tiles up / right / down / left
                0x80..=0x9F => {
                    let v = cmd - 0x80;
                    self.facing = v & 3;
                    self.dir = (v & 3) + 1;
                    self.steps = (v >> 2) + 1;
                    self.queue_idx += 1;
                }
                // $A0-$AB: one diagonal step (directions 5-16)
                0xA0..=0xAB => {
                    let v = cmd - 0x9C;
                    self.dir = v + 1;
                    self.facing = rom.hirom_u8(OBJ_MOVE_DIR_TBL_ADDR + v as u32).expect("ObjMoveDirTbl is inside the ROM");
                    self.steps = 1;
                    self.queue_idx += 1;
                }
                // $C0-$C5: set object speed
                0xC0..=0xC5 => {
                    self.speed_idx = cmd - 0xC0;
                    self.queue_idx += 1;
                }
                // $C6 / $C7: enable / disable walking animation
                0xC6 | 0xC7 => {
                    self.walk_anim = cmd == 0xC6;
                    self.queue_idx += 1;
                }
                // $C8 n: sprite layer priority
                0xC8 => {
                    self.layer_prio = self.script_u8(at + 1) & 3;
                    self.queue_idx += 2;
                }
                // $C9 n: vehicle
                0xC9 => {
                    self.vehicle = self.script_u8(at + 1);
                    self.queue_idx += 2;
                }
                // $CC-$CF: turn up / right / down / left
                0xCC..=0xCF => {
                    self.facing = cmd - 0xCC;
                    self.queue_idx += 1;
                }
                // $D0: show object
                0xD0 => {
                    self.visible = true;
                    self.queue_idx += 1;
                }
                // $D1: hide object. It also clears the movement type (obj.asm:4744-4746), so
                // the script goes on to the end of this update and is never run again.
                0xD1 => {
                    self.visible = false;
                    self.scripted = false;
                    self.queue_idx += 1;
                }
                // $D5 x y: set position; ends the update (obj.asm:4883-4910)
                0xD5 => {
                    self.x = self.script_u8(at + 1) as f32 * 16.0;
                    self.y = self.script_u8(at + 2) as f32 * 16.0;
                    self.queue_idx += 3;
                    return None;
                }
                // $D7: move to the party object's position; ends the update (obj.asm:4916-4932)
                0xD7 => {
                    self.x = ctx.party_pos.0;
                    self.y = ctx.party_pos.1;
                    self.queue_idx += 1;
                    return None;
                }
                // $DC / $DD: jump low / high (obj.asm:4938-4950)
                0xDC | 0xDD => {
                    self.jump = if cmd == 0xDC { 0x0F } else { 0x5F };
                    self.queue_idx += 1;
                }
                // $E0 n: stop and wait n updates; ends the update (obj.asm:4959-4977)
                0xE0 => {
                    self.vel_x = 0.0;
                    self.vel_y = 0.0;
                    self.script_wait = self.script_u8(at + 1);
                    self.queue_idx += 2;
                    return None;
                }
                // $E1-$E3 n: set event bit; $E4-$E6 n: clear event bit
                0xE1..=0xE6 => {
                    let set = cmd < 0xE4;
                    let page = (cmd - if set { 0xE1 } else { 0xE4 }) as usize;
                    let bit = page * 256 + self.script_u8(at + 1) as usize;
                    let mask = 1u8 << (bit & 7);
                    if set {
                        ctx.event_bits[bit >> 3] |= mask;
                    } else {
                        ctx.event_bits[bit >> 3] &= !mask;
                    }
                    self.queue_idx += 2;
                }
                // $F9 addr: start an event script; ends the update (obj.asm:4983-5011). The
                // caller starts it only if no event is running, and the script moves on only then.
                0xF9 => {
                    let b = |i| self.script_u8(at + i) as usize;
                    return Some(b(1) | (b(2) << 8) | (b(3) << 16));
                }
                // $FA n / $FC n: branch backward (50% chance / always); $FB n / $FD n: forward.
                // The offset counts from the command itself (obj.asm:5039-5079).
                0xFA..=0xFD => {
                    let take = cmd >= 0xFC || {
                        *ctx.rng_state = ctx.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                        (*ctx.rng_state & 0x100) != 0
                    };
                    let off = self.script_u8(at + 1) as usize;
                    self.queue_idx = if !take {
                        at + 2
                    } else if cmd & 1 == 0 {
                        at.checked_sub(off).unwrap_or_else(|| panic!("object ${:02X}: script branches back out of the script", self.id))
                    } else {
                        at + off
                    };
                }
                // $FF: end of script (obj.asm:5081-5098)
                0xFF => {
                    self.scripted = false;
                    self.vel_x = 0.0;
                    self.vel_y = 0.0;
                    self.queue.clear();
                    self.queue_idx = 0;
                    return None;
                }
                // The other entries of `ObjCmdTbl` are null (obj.asm:4563-4620).
                _ => panic!("object ${:02X}: script command ${cmd:02X} is not an object command", self.id),
            }
        }
    }

    /// One object's share of `MoveObjs` (field/obj.asm:858-960): add the speed to the position,
    /// advance a jump, and stop on reaching a tile boundary.
    pub fn move_obj(&mut self, rom: &Rom) {
        self.x += self.vel_x;
        self.y += self.vel_y;
        self.step_dx = self.vel_x;
        self.step_dy = self.vel_y;
        self.jump_offset = 0;
        if self.jump & 0x3F != 0 {
            self.jump_offset = rom.hirom_u8(OBJ_JUMP_TBL_ADDR + self.jump as u32).expect("ObjJumpLowTbl is inside the ROM");
            self.jump -= 1;
        }
        if self.on_tile() {
            self.vel_x = 0.0;
            self.vel_y = 0.0;
        }
    }
}

/// One entry of the event stack. The game keeps three parallel arrays indexed by the event stack
/// pointer `$E8`: the return address (`$0594,x`), the address a loop or repeated subroutine
/// starts at (`$05F4,x`) and its repeat count (`$05C4,x+3`) (field/event.asm:241-262, 3677-3812).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct EventFrame {
    pub ret: usize,
    pub start: usize,
    pub count: u8,
}

/// `$0594-$05C3` holds 16 three-byte return addresses.
pub const EVENT_STACK_DEPTH: usize = 16;

fn new_event_stack() -> Vec<EventFrame> {
    vec![EventFrame::default(); EVENT_STACK_DEPTH]
}

fn screen_on() -> u8 {
    0xF0
}

/// Object `$31` (`$07D9`) stands for an empty party character slot.
const NO_PARTY_SLOT: u8 = 0x31;

fn new_obj_maps() -> Vec<u16> {
    vec![0; 0x10]
}

/// What the reference emulator core leaves in work RAM at power on. `ClearRAM` clears only
/// `$0000-$11FF` (field/reset.asm:759-770), so anything above that the game reads before
/// writing has this value in the captures; on a console it is indeterminate. Seen in the
/// capture's work RAM dump (`goldens/raw/ref/battle_command_1.wram.bin`): the unused ranges
/// `$1440-$147F`, `$14C0-$14FF`, `$7E/E33F-$7E/E7BE` hold nothing but `$55`.
const POWER_ON_WRAM: u8 = 0x55;

fn new_saved_obj_pos() -> Vec<[u8; 2]> {
    vec![[POWER_ON_WRAM; 2]; 0x10]
}

fn empty_party_slots() -> [u8; 4] {
    [NO_PARTY_SLOT; 4]
}

/// `FirstObjTbl2` (`$C0/730A`, field/obj.asm:3939-3940): for each value of `$47 & 3`, the
/// active list entry `UpdateObjActions` starts at, times 2.
const FIRST_OBJ_TBL2_ADDR: u32 = 0xC0_730A;
/// `InitNPCSwitch` (`$C0/E0A0`, field/init_npc_switch.asm:17): the NPC event bits of a new game.
const INIT_NPC_SWITCH_ADDR: u32 = 0xC0_E0A0;
/// `MapInitEvent` (`$D1/FA00`): a 3-byte event pointer for each map (field/init.asm:438-447).
const MAP_INIT_EVENT_ADDR: u32 = 0xD1_FA00;
/// Event bit `$1CF` (`$1EB9` bit 7): the user has no control of the character.
pub const NO_USER_CONTROL_BIT: u16 = 0x01CF;
/// Stand-in event pc for the startup script the game keeps in RAM at `$00/0624`.
const STARTUP_STUB_PC: usize = 0x1000_0000;
/// Index of the first NPC event bit (`$1EE0`) in `event_bits` (`$1E80`).
pub const NPC_SWITCH_BIT: u16 = 0x300;

/// Map load requested by event command `$6A` / `$6B` (`$84`, `$1F64`, `$1FC0`, `$0743`, `$11FA`).
/// The main loop carries it out once no fade is running (field/reset.asm:60-78, 100-103).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MapLoadRequest {
    pub map_id: u16,
    pub x: u8,
    pub y: u8,
    pub facing: u8,
    /// `$11FA` map startup flags: `$40` disables the fade in (field/init.asm:519-522).
    pub flags: u8,
}

/// Complete Bank `$C0` Event VM state (fully serializable for F1/F2 save states).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventVm {
    /// Current PC relative to `$CA/0000` (`0` = idle / player control).
    pub pc: usize,
    pub active: bool,
    pub party_in_magitek: bool,
    /// Event stack (`$0594` / `$05C4` / `$05F4`) and the number of entries in use (`$E8` / 3).
    #[serde(default = "new_event_stack")]
    pub stack: Vec<EventFrame>,
    #[serde(default)]
    pub sp: usize,
    /// Event bits `$1E80..$1F5F` (224 bytes = 1792 bits, including NPC switches).
    pub event_bits: Vec<u8>,
    /// `$E3` event pause counter.
    pub wait_frames: u16,
    /// `$E1` what the event waits for: `$80` an object script, `$40` the fade, `$20` the scroll.
    #[serde(default)]
    pub wait: u8,
    /// `$E2` object the event waits for.
    #[serde(default)]
    pub wait_obj: u8,
    /// `$47` event frame counter. The objects are sorted when its low two bits are clear.
    #[serde(default)]
    pub counter: u8,
    /// `$0798` waiting for the object sort.
    #[serde(default)]
    pub sort_wait: bool,
    /// `$4A` fade speed (bit 7 set: fading out; 0: no fade running).
    #[serde(default)]
    pub fade_ctrl: u8,
    /// `$4C` screen brightness * 16.
    #[serde(default = "screen_on")]
    pub brightness: u8,
    /// `$84` map load pending.
    #[serde(default)]
    pub map_load: Option<MapLoadRequest>,
    /// `$0803` the active objects in update order, as object numbers (`sort_objects`).
    #[serde(default)]
    pub obj_list: Vec<u8>,
    /// `$07FB-$0801` party character slots, as object numbers (`$31` = empty).
    #[serde(default = "empty_party_slots")]
    pub party_slots: [u8; 4],
    /// `$82` current map, for the object sort.
    #[serde(default)]
    pub map_id: u16,
    /// The map startup script at `$0624-$062B` (`begin_startup_event`).
    #[serde(default)]
    pub startup_stub: [u8; 8],
    /// `$1FD3`/`$1FD4` of each character object: the tile it was on at the last map change
    /// (`PushPartyMap`). `InitNewGame` (field/init.asm:78-233) does not write these, so a new
    /// game starts with the power-on contents.
    #[serde(default = "new_saved_obj_pos")]
    pub saved_obj_pos: Vec<[u8; 2]>,
    /// `$1F81` of each character object: `$088D` saved by `PushPartyMap`.
    #[serde(default = "new_obj_maps")]
    pub saved_obj_map: Vec<u16>,
    /// `$088D` of each character object: the map it was last in the active party on.
    #[serde(default = "new_obj_maps")]
    pub obj_map: Vec<u16>,
    pub waiting_for_battle: bool,
    pub waiting_for_mode7: bool,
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
    /// The party object `$0803`: the first entry of the active object list, set by
    /// `sort_objects` (field/obj.asm:3725-3933).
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
            stack: new_event_stack(),
            sp: 0,
            event_bits: vec![0u8; 0xE0],
            wait_frames: 0,
            wait: 0,
            wait_obj: 0,
            counter: 0,
            sort_wait: false,
            fade_ctrl: 0,
            brightness: screen_on(),
            map_load: None,
            obj_list: Vec::new(),
            party_slots: empty_party_slots(),
            map_id: 0,
            startup_stub: [0; 8],
            saved_obj_pos: new_saved_obj_pos(),
            saved_obj_map: new_obj_maps(),
            obj_map: new_obj_maps(),
            waiting_for_battle: false,
            waiting_for_mode7: false,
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
        // One entry that returns to `NoEvent` and runs once (field/obj.asm:4212-4218).
        self.stack[0] = EventFrame { ret: 0, start: rel_offset, count: 1 };
        self.sp = 1;
        self.wait_frames = 0;
        self.wait = 0;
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

    /// `UpdateBrightness` (field/screen.asm:1223-1255), which the NMI runs every frame
    /// (field/reset.asm:205). Returns the value it writes to `INIDISP`.
    pub fn update_brightness(&mut self) -> u8 {
        if self.fade_ctrl & 0x80 == 0 {
            if self.brightness & 0xF0 == 0xF0 {
                self.fade_ctrl = 0;
            } else {
                self.brightness = (self.fade_ctrl & 0x1F).wrapping_add(self.brightness);
            }
        } else if self.brightness == 0 {
            self.fade_ctrl = 0;
        } else {
            self.brightness = self.brightness.wrapping_sub(self.fade_ctrl & 0x1F);
        }
        self.brightness >> 4
    }

    /// The end of `LoadMap`: a fade in unless `$11FA & $40` (field/init.asm:519-522; `FadeIn`,
    /// screen.asm:1199-1205) and the event counter at 3 (545-548). The brightness was cleared
    /// at the start of the load (365); that is done here too, so a startup event that changes
    /// the brightness is not reproduced.
    pub fn map_loaded(&mut self, fade_in: bool) {
        self.counter = 3;
        self.brightness = 0;
        if fade_in {
            self.fade_ctrl = 0x10;
            self.brightness = 0x10;
        }
    }

    /// `InitNPCSwitches` (field/obj.asm:176-184), which a new game runs (field/init.asm:212).
    pub fn init_npc_switches(&mut self, rom: &Rom) {
        let init = rom.hirom_slice(INIT_NPC_SWITCH_ADDR, 0x80).expect("InitNPCSwitch is inside the ROM");
        let at = (NPC_SWITCH_BIT >> 3) as usize;
        self.event_bits[at..at + 0x80].copy_from_slice(init);
    }

    /// `_c0714a` (field/obj.asm:3725-3933): build the active object list `$0803` and end the
    /// wait for it (`$0798`). The list holds the party characters in slot order, the other
    /// enabled characters of the active party, the camera, the enabled characters outside the
    /// active party (party 0, or last seen on this map), and the enabled NPCs.
    ///
    /// The party slots are only what `$3C` and `$46` leave in them: `GetTopChar`
    /// (obj.asm:3460-3587) and `PopCharFlags` (init.asm:44-66) are not ported, so the order of
    /// the party characters can differ from the game's. The map a character was last active
    /// on (`$088D`) is kept in `obj_map`.
    pub fn sort_objects(&mut self) {
        let cur = self.active_party_id;
        let mut list: Vec<u8> = Vec::new();
        for i in 0..4 {
            let obj = self.party_slots[i];
            if obj == NO_PARTY_SLOT {
                continue;
            }
            let a = &self.actors[obj as usize];
            if !a.enabled {
                // a slot whose character is gone empties itself and the slots after it
                for s in &mut self.party_slots[i..] {
                    *s = NO_PARTY_SLOT;
                }
                break;
            }
            if a.party == cur {
                list.push(obj);
            }
        }
        for obj in 0..0x10u8 {
            let a = &self.actors[obj as usize];
            if !self.party_slots.contains(&obj) && a.enabled && a.party == cur {
                list.push(obj);
            }
        }
        for &obj in &list {
            self.obj_map[obj as usize] = self.map_id;
        }
        list.push(0x30);
        for obj in 0..0x10u8 {
            let a = &self.actors[obj as usize];
            if a.enabled && (a.party == 0 || (a.party != cur && self.obj_map[obj as usize] == self.map_id)) {
                list.push(obj);
            }
        }
        for obj in 0x10..0x30u8 {
            if self.actors[obj as usize].enabled {
                list.push(obj);
            }
        }
        // `$0803`, the first entry, is the party object
        self.party_obj = list[0];
        self.obj_list = list;
        self.sort_wait = false;
    }

    /// `UpdateObjActions` (field/obj.asm:4239-4267, 4334-4344, 4353-4360) for script-controlled
    /// objects: six entries of the active list each frame, chosen by `$47 & 3`, and only
    /// objects that are on a tile boundary.
    pub fn update_obj_actions(&mut self, rom: &Rom) {
        let first = rom.hirom_u8(FIRST_OBJ_TBL2_ADDR + (self.counter & 3) as u32).expect("FirstObjTbl2 is inside the ROM") as usize / 2;
        for slot in first..(first + 6).min(self.obj_list.len()) {
            let obj = self.obj_list[slot] as usize;
            if !self.actors[obj].on_tile() || !self.actors[obj].scripted {
                continue;
            }
            let party_pos = match self.obj_list.first() {
                Some(&p) => (self.actors[p as usize].x, self.actors[p as usize].y),
                None => (0.0, 0.0),
            };
            let mut ctx = ObjScriptCtx { event_bits: &mut self.event_bits, rng_state: &mut self.rng_state, party_pos };
            if let Some(target) = self.actors[obj].exec_script(rom, &mut ctx) {
                // `ObjCmd_f9` (obj.asm:4983-5011): only if no event is running
                if self.pc == 0 {
                    self.actors[obj].queue_idx += 4;
                    self.start_event(target);
                }
            }
        }
    }

    /// `MoveObjs` (field/obj.asm:858-960): the first 24 objects of the active list.
    pub fn move_objs(&mut self, rom: &Rom) {
        for a in &mut self.actors {
            a.step_dx = 0.0;
            a.step_dy = 0.0;
        }
        for slot in 0..self.obj_list.len().min(24) {
            let obj = self.obj_list[slot] as usize;
            self.actors[obj].move_obj(rom);
        }
    }

    /// Push an event stack entry (`PushEventPtr`, field/event.asm:241-262, and the subroutine
    /// commands, 3754-3812). Only the subroutine commands write the return address; `$B0` leaves
    /// whatever the entry held.
    fn push_frame(&mut self, ret: Option<usize>, start: usize, count: u8) {
        assert!(self.sp < self.stack.len(), "event stack overflow at ${:06X}", EVENT_BASE + self.pc);
        let f = &mut self.stack[self.sp];
        if let Some(ret) = ret {
            f.ret = ret;
        }
        f.start = start;
        f.count = count;
        self.sp += 1;
    }

    /// The entry the event stack pointer refers to (`$05C4,x` / `$05F1,x`).
    fn top_frame(&mut self) -> &mut EventFrame {
        assert!(self.sp > 0, "event stack underflow at ${:06X}", EVENT_BASE + self.pc);
        &mut self.stack[self.sp - 1]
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
        if offset >= STARTUP_STUB_PC {
            return self.startup_stub[offset - STARTUP_STUB_PC];
        }
        rom.hirom_u8((EVENT_BASE + offset) as u32).unwrap_or(0xFE)
    }

    /// `PushPartyMap` (field/obj.asm:3338-3362): save the map and the tile of the 16 character
    /// objects.
    pub fn push_party_map(&mut self) {
        for i in 0..0x10 {
            self.saved_obj_map[i] = self.obj_map[i];
            let a = &self.actors[i];
            self.saved_obj_pos[i] = [((a.x as i32 as u16) >> 4) as u8, ((a.y as i32 as u16) >> 4) as u8];
        }
    }

    /// `PopPartyPos` (field/obj.asm:3388-3418): put the 16 character objects back on their
    /// saved tiles. Not ported: the two flag bits it sets (`$0880`, `$0881` bit 5).
    pub fn pop_party_pos(&mut self) {
        for i in 0..0x10 {
            let [x, y] = self.saved_obj_pos[i];
            self.actors[i].x = (x as u16 * 16) as f32;
            self.actors[i].y = (y as u16 * 16) as f32;
        }
    }

    /// The event pc as the address the game holds in `$E5`.
    pub fn pc_address(&self) -> usize {
        if self.pc >= STARTUP_STUB_PC {
            0x00_0624 + (self.pc - STARTUP_STUB_PC)
        } else {
            EVENT_BASE + self.pc
        }
    }

    /// The start of a map's startup event in `LoadMap` (field/init.asm:421-484). The game
    /// writes a short script to RAM at `$00/0624` (call the map's event from `MapInitEvent`,
    /// clear event bit `$1CF`, `$FD`, return), sets event bit `$1CF` (`$1EB9` bit 7, no user
    /// control) and calls that script as a subroutine of whatever is running. Returns false
    /// when the map's event is just a return, in which case nothing is set up.
    /// Not ported: saving the party object's movement type (`$087D`).
    pub fn begin_startup_event(&mut self, rom: &Rom, map_id: u16) -> bool {
        let ptr = rom
            .hirom_slice(MAP_INIT_EVENT_ADDR + (map_id & 0x01FF) as u32 * 3, 3)
            .expect("MapInitEvent is inside the ROM");
        let target = ptr[0] as usize | (ptr[1] as usize) << 8 | (ptr[2] as usize) << 16;
        if self.read_u8(rom, target) == 0xFE {
            return false;
        }
        self.startup_stub = [0xB2, ptr[0], ptr[1], ptr[2], 0xD3, 0xCF, 0xFD, 0xFE];
        self.set_bit(NO_USER_CONTROL_BIT, true);
        self.push_frame(Some(self.pc), STARTUP_STUB_PC, 1);
        self.pc = STARTUP_STUB_PC;
        self.active = true;
        true
    }

    /// What `LoadMap` does once the startup event has given control back (field/init.asm:
    /// 500-516): if the event pc is at a return and the entry it returns to is `NoEvent`, the
    /// interpreter runs once more, which ends the event.
    pub fn startup_event_returns_to_idle(&self, rom: &Rom) -> bool {
        self.read_u8(rom, self.pc) == 0xFE && self.sp > 0 && self.stack[self.sp - 1].ret == 0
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
    pub fn tick(&mut self, rom: &Rom, dialog: &mut Dialog) -> Vec<VmEffect> {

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

        // The field main loop does not run while a battle or the Mode 7 scene does.
        if self.waiting_for_battle || self.waiting_for_mode7 {
            return Vec::new();
        }

        let mut effects = self.exec_event(rom, dialog);

        // The main loop loads the requested map as soon as no fade is running, straight after
        // `ExecEvent`: the rest of that frame, the object updates included, does not happen
        // (field/reset.asm:60-78, 100-103). Otherwise the frame goes on to `UpdateObjActions`
        // and `MoveObjs` (reset.asm:133-135).
        if self.fade_ctrl == 0 && self.map_load.is_some() {
            let l = self.map_load.take().expect("checked above");
            effects.push(VmEffect::LoadMap {
                map_id: l.map_id,
                x: l.x,
                y: l.y,
                facing: l.facing,
                with_fade: l.flags & 0x40 == 0,
                startup_event: l.flags & 0x80 != 0,
            });
        } else {
            self.update_obj_actions(rom);
            self.move_objs(rom);
        }

        effects
    }

    /// `ExecEvent` (field/event.asm:60-185): one call of the event interpreter.
    pub fn exec_event(&mut self, rom: &Rom, dialog: &mut Dialog) -> Vec<VmEffect> {
        let mut effects = Vec::new();

        // event.asm:60-69: count the frame and sort the objects every fourth one, unless a map
        // load is pending (`$84`). The sort (`_c0714a`) ends the wait `$0798`
        // (field/obj.asm:3932).
        self.counter = self.counter.wrapping_add(1);
        if self.map_load.is_none() && self.counter & 3 == 0 {
            self.sort_objects();
        }

        // `ContinueEvent` (field/event.asm:71-185). A command that ends in `IncEventPtrContinue`
        // or `jmp ContinueEvent` comes back here in the same frame (falling out of the `match`
        // below); one that ends in `IncEventPtrReturn` or `rts` ends the frame (`break`).
        let mut budget = 100_000u32;
        loop {
            budget -= 1;
            assert!(budget > 0, "event script at ${:06X} never yields", EVENT_BASE + self.pc);
            // event.asm:72-76: the pause counter `$E3`
            if self.wait_frames > 0 {
                self.wait_frames -= 1;
                break;
            }
            // event.asm:77-79: waiting for the object sort
            if self.sort_wait {
                break;
            }
            if self.wait & 0x80 != 0 {
                // event.asm:95-110: waiting for an object script to end
                let idx = (self.wait_obj as usize).min(self.actors.len() - 1);
                if self.actors[idx].is_busy() {
                    break;
                }
                self.wait &= 0x7F;
            } else if self.wait & 0x40 != 0 {
                // event.asm:113-123: waiting for the fade; the frame it ends on runs no command
                if self.fade_ctrl == 0 {
                    self.wait &= 0xBF;
                }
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
                self.actors[obj_idx].start_script(q);
                // Per Bank $C0, queuing movement does NOT force visibility — only $41 (ShowObject) or queue $D0 does.
                // `InitObjScript` (event.asm:294-313): `$E2` = object, `$E1` = `$80` (not OR-ed).
                if wait {
                    self.wait_obj = op;
                    self.wait = 0x80;
                }
                continue;
            }

            match op {
                // $35: wait for object (EventCmd_35, event.asm:350-369)
                0x35 => {
                    self.wait_obj = self.read_u8(rom, self.pc + 1);
                    self.wait = 0x80;
                    self.pc += 2;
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
                    // event.asm:594-617: the slots after the first empty one stay empty
                    self.party_slots = empty_party_slots();
                    for (slot, &cid) in c.iter().enumerate() {
                        if slot > 0 && cid & 0x80 != 0 {
                            break;
                        }
                        self.party_slots[slot] = cid.min(NO_PARTY_SLOT);
                    }
                    // event.asm:618-619
                    self.sort_wait = true;
                    self.pc += 5;
                    effects.push(VmEffect::SetParty(c));
                }
                // $45: sort active objects (EventCmd_45, event.asm:476-480).
                // $47: update party objects (EventCmd_47, event.asm:502-507); its `GetTopChar`
                // asks for the same sort (field/obj.asm:3585-3586). Choosing the showing
                // character is not ported.
                0x45 | 0x47 => {
                    self.sort_wait = true;
                    self.pc += 1;
                }
                // $3D: create object: enabled and not visible, unless it already exists
                // (EventCmd_3d, event.asm:707-728)
                0x3D => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() && !self.actors[obj].enabled {
                        self.actors[obj].enabled = true;
                        self.actors[obj].visible = false;
                    }
                    self.pc += 2;
                }
                // $3E: delete object (EventCmd_3e, event.asm:734-760). `GetTopCharPtr` is not ported.
                0x3E => {
                    let obj = self.read_u8(rom, self.pc + 1) as usize;
                    if obj < self.actors.len() && self.actors[obj].enabled {
                        self.actors[obj].enabled = false;
                        self.actors[obj].visible = false;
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
                    // event.asm:488-495
                    self.party_slots = empty_party_slots();
                    self.pc += 2;
                    effects.push(VmEffect::SwitchParty(self.active_party_id));
                }
                // $48: display dialog message (EventCmd_48, event.asm:1580)
                0x48 => {
                    let word = self.read_u16(rom, self.pc + 1);
                    dialog.event_show(rom, word);
                    self.pc += 3;
                }
                // $49: wait for dialog window to close (EventCmd_49, event.asm:1606)
                0x49 => {
                    if dialog.window != 0 {
                        break;
                    }
                    self.pc += 1;
                }
                // $4A: wait for dialog text to display (EventCmd_4a, event.asm:1617)
                0x4A => {
                    if dialog.key_state != 1 {
                        break;
                    }
                    self.pc += 1;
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
                    // `IncEventPtrReturn` (event.asm:2880)
                    break;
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
                        startup_event: false,
                    });
                }
                // $7E: Move current party to tile (x, y)
                0x7E => {
                    let x = self.read_u8(rom, self.pc + 1);
                    let y = self.read_u8(rom, self.pc + 2);
                    self.pc += 3;
                    effects.push(VmEffect::MoveParty { x, y });
                    // `IncEventPtrReturn` (EventCmd_7e, event.asm:1509)
                    break;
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
                // $4B: display dialog message, then call `WaitDlg` (EventCmd_4b, event.asm:1634).
                // `WaitDlg` is the event script at `$CA/0001`; the return address is pc+3.
                0x4B => {
                    let word = self.read_u16(rom, self.pc + 1);
                    dialog.event_show(rom, word);
                    self.push_frame(Some(self.pc + 3), WAIT_DLG_EVENT_OFFSET, 1);
                    self.pc = WAIT_DLG_EVENT_OFFSET;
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
                // $59: fade in at speed N (EventCmd_59, event.asm:2248-2254)
                0x59 => {
                    self.fade_ctrl = self.read_u8(rom, self.pc + 1);
                    self.brightness = 0x10;
                    self.pc += 2;
                }
                // $5A: fade out at speed N (EventCmd_5a, event.asm:2262-2269)
                0x5A => {
                    self.fade_ctrl = self.read_u8(rom, self.pc + 1) | 0x80;
                    self.brightness = 0xF0;
                    self.pc += 2;
                }
                // $5B: stop the fade (EventCmd_5b, event.asm:2275-2278)
                0x5B => {
                    self.fade_ctrl = 0;
                    self.pc += 1;
                }
                // $96: fade in (EventCmd_96, event.asm:2220-2226)
                0x96 => {
                    self.fade_ctrl = 0x10;
                    self.brightness = 0x10;
                    self.pc += 1;
                }
                // $97: fade out (EventCmd_97, event.asm:2232-2238)
                0x97 => {
                    self.fade_ctrl = 0x90;
                    self.brightness = 0xF0;
                    self.pc += 1;
                }
                // $5C: wait for the fade (EventCmd_5c, event.asm:2284-2289)
                0x5C => {
                    self.wait |= 0x40;
                    self.pc += 1;
                }
                // $6A: fade out, wait for it, then load a map; $6B: load a map now
                // (EventCmd_6a / EventCmd_6b, event.asm:2739-2832). Both end the frame. The
                // previous-map / parent-map / world-map cases (event.asm:2784-2830) are not ported.
                0x6A | 0x6B => {
                    // event.asm:2740, 2766
                    self.push_party_map();
                    let map_word = self.read_u16(rom, self.pc + 1);
                    if op == 0x6A {
                        // `FadeOut` (field/screen.asm:1211-1217)
                        self.fade_ctrl = 0x90;
                        self.brightness = 0xF0;
                        self.wait |= 0x40;
                    } else {
                        self.fade_ctrl = 0;
                    }
                    self.map_load = Some(MapLoadRequest {
                        map_id: map_word & 0x01FF,
                        x: self.read_u8(rom, self.pc + 3),
                        y: self.read_u8(rom, self.pc + 4),
                        facing: ((map_word >> 12) & 0x03) as u8,
                        flags: self.read_u8(rom, self.pc + 5),
                    });
                    self.pc += 6;
                    break;
                }
                // $3F: Assign character to party (`party_bits & 7`: 0=remove, 1..=3=party)
                0x3F => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    let party_bits = self.read_u8(rom, self.pc + 2);
                    // event.asm:563-573: the party goes into `$0867 & $07`. `PopCharFlags`,
                    // the battle slot and `GetTopCharPtr` are not ported.
                    if (char_id as usize) < 0x10 {
                        self.actors[char_id as usize].party = party_bits & 0x07;
                    }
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
                    // `IncEventPtrReturn` (EventCmd_99, event.asm:3525)
                    break;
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
                    // `IncEventPtrReturn` (EventCmd_98, event.asm:3495)
                    break;
                }
                // $9C: Optimize character equipment (`EventCmd_9c`)
                0x9C => {
                    let char_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::OptimizeEquip(char_id));
                }
                // $AB: game load menu (EventCmd_ab, event.asm:5077-5102). The menu itself is not
                // ported: saved games are loaded from the title screen. Event bit `$2FF` gets
                // "a saved game was loaded" (`$0205 & $80`), which is always false here, and the
                // event continues. With no saved game the real menu also returns without being
                // shown (reference trace: `$CA/5E23` lasts one frame). Not ported: the random
                // seed update, `$58` and `UpdateEquip`.
                0xAB => {
                    self.set_bit(0x02FF, false);
                    self.pc += 1;
                    effects.push(VmEffect::GameLoadMenu);
                }
                // $91..$95: pause 15, 30, 45, 60, 120 frames (EventCmd_91..95, event.asm:3853-3899).
                // They continue, so `ContinueEvent` takes the first frame off straight away.
                0x91 => { self.pc += 1; self.wait_frames = 15; }
                0x92 => { self.pc += 1; self.wait_frames = 30; }
                0x93 => { self.pc += 1; self.wait_frames = 45; }
                0x94 => { self.pc += 1; self.wait_frames = 60; }
                0x95 => { self.pc += 1; self.wait_frames = 120; }
                // $9B: Open shop
                0x9B => {
                    let shop_id = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    effects.push(VmEffect::OpenShop { shop_id });
                    break;
                }
                // $A9: title screen (EventCmd_a9, event.asm:5117-5133). The title screen runs
                // before the event starts here, and it only ends on a button press, which is
                // `$0200 = $FF` (cutscene/title.asm:146-147), so event bit `$2FF` is set.
                0xA9 => {
                    self.set_bit(0x02FF, true);
                    self.pc += 1;
                }
                // $AA: Opening Magitek March (`field/event.asm:5139`: `PushDP` preserves pc at $CA/5E92 until `PopDP` + `IncEventPtrContinue`)
                0xAA => {
                    self.set_bit(0x02FE, true);
                    effects.push(VmEffect::StartMode7March);
                    self.waiting_for_mode7 = true;
                    break;
                }
                // $B0: loop start (EventCmd_b0, event.asm:3677-3682)
                0xB0 => {
                    let count = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.push_frame(None, self.pc, count);
                }
                // $B1: loop end (EventCmd_b1, event.asm:3688-3708)
                0xB1 => {
                    let f = self.top_frame();
                    f.count = f.count.wrapping_sub(1);
                    if f.count != 0 {
                        self.pc = f.start;
                    } else {
                        self.sp -= 1;
                        self.pc += 1;
                    }
                }
                // $B2: jump to subroutine (EventCmd_b2, event.asm:3754-3780)
                0xB2 => {
                    let target = self.read_u24(rom, self.pc + 1);
                    self.push_frame(Some(self.pc + 4), target, 1);
                    self.pc = target;
                }
                // $B3: jump to subroutine N times (EventCmd_b3, event.asm:3787-3812)
                0xB3 => {
                    let count = self.read_u8(rom, self.pc + 1);
                    let target = self.read_u24(rom, self.pc + 2);
                    self.push_frame(Some(self.pc + 5), target, count);
                    self.pc = target;
                }
                // $B4: pause N frames (EventCmd_b4, event.asm:3821-3826)
                0xB4 => {
                    let n = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.wait_frames = n as u16;
                }
                // $B5: pause N * 15 frames (EventCmd_b5, event.asm:3832-3841)
                0xB5 => {
                    let n = self.read_u8(rom, self.pc + 1);
                    self.pc += 2;
                    self.wait_frames = (n as u16) * 15;
                }
                // $B6: jump based on dialog selection (EventCmd_b6, event.asm:4663)
                0xB6 => {
                    let y = (dialog.choice as usize) * 3 + 1;
                    self.pc = self.read_u24(rom, self.pc + y);
                    dialog.choice = 0;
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
                // $BC: loop while an event bit is clear (EventCmd_bc, event.asm:3720-3744)
                0xBC => {
                    let bit = self.read_u16(rom, self.pc + 1);
                    if !self.get_bit(bit) {
                        self.pc = self.top_frame().start;
                    } else {
                        self.top_frame();
                        self.sp -= 1;
                        self.pc += 3;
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
                        // event.asm:4731-4759
                        self.push_frame(Some(after_pc), target, 1);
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
                // $FE: return (EventCmd_fe, event.asm:5015-5045): run the subroutine again while
                // its repeat count lasts, then pop the return address. The event is over when
                // the stack is empty; the address popped then is `NoEvent`.
                0xFE => {
                    let f = self.top_frame();
                    f.count = f.count.wrapping_sub(1);
                    if f.count != 0 {
                        self.pc = f.start;
                    } else {
                        self.sp -= 1;
                        self.pc = self.stack[self.sp].ret;
                        if self.sp == 0 {
                            self.active = false;
                        }
                    }
                }
                // $FF: `rts` without moving on (EventCmd_ff, event.asm:5070-5071). `NoEvent`
                // (`$CA/0000`) is this command, which is how an idle interpreter spends the frame.
                0xFF => {
                    break;
                }
                // Remaining opcodes are not implemented: advance by the instruction length.
                // These ones end the frame (`IncEventPtrReturn`): $4C (event.asm:1777), $4E (1673),
                // $4F (1831), $50-$53 (1882, 1938, 1987, 2043), $9A (3600), $9D (3574),
                // $AF (1708), $FB / $FD (5009).
                _ => {
                    let len = opcode_length(op);
                    self.pc += len;
                    if matches!(op, 0x4C | 0x4E..=0x53 | 0x9A | 0x9D | 0xAF | 0xFB | 0xFD) {
                        break;
                    }
                }
            }
        }

        effects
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
