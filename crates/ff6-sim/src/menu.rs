//! Bank `$C3` Full Menu Suite (Main, Item, Skills/Magic/Espers, Equip, Relics, Status, Config, Save)
//! and Shop UI (`ShopProp` at `$C4/7AC0`) rendered on `SPpu` with Bank `$C3` SFX (`$20..$24`).

use ff6_ppu::{OamEntry, SPpu, LAYER_BG3, LAYER_OBJ};
use ff6_rom::{
    battle::{
        decode_character_portrait, read_natural_magic, AttackProp, EsperProp, ItemProp, ESPER_COUNT,
    },
    field::ShopProp,
    Rom,
};
use serde::{Deserialize, Serialize};

use crate::{
    field::{clear_bg3, draw_bg3_text_box, VRAM_BG3_CHR, VRAM_BG3_MAP},
    input::InputState,
    rules::CombatantStats,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuScreen {
    Main,
    Items,
    Skills,
    Equip,
    Relics,
    Status,
    Config,
    Save,
    Shop { shop_id: u8 },
}

/// Bank `$C3` `pos_text` ROM addresses for the 7 Main Menu commands (`field_menu.asm:5102-5108`).
pub const MAIN_MENU_ROM_ADDRS: [u32; 7] = [
    0xC3_37CB, // Item
    0xC3_37D2, // Skills
    0xC3_37DB, // Equip
    0xC3_37E3, // Relic
    0xC3_37EB, // Status
    0xC3_37F4, // Config
    0xC3_37FD, // Save
];
pub const MAIN_MENU_TIME_ADDR: u32 = 0xC3_3804;
pub const MAIN_MENU_STEPS_ADDR: u32 = 0xC3_380F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuConfig {
    /// `false` = Active, `true` = Wait
    pub battle_wait: bool,
    /// `1..=6` (default 3)
    pub battle_speed: u8,
    /// `1..=6` (default 3)
    pub msg_speed: u8,
    /// `false` = Reset, `true` = Memory
    pub cursor_memory: bool,
    /// `true` = Stereo, `false` = Mono
    pub stereo: bool,
    /// `0..=7` index into ROM `WindowPal` (`$ED/1C00`)
    pub window_color: u8,
}

impl Default for MenuConfig {
    fn default() -> Self {
        Self {
            battle_wait: false,
            battle_speed: 3,
            msg_speed: 3,
            cursor_memory: false,
            stereo: true,
            window_color: 0,
        }
    }
}

/// Per-party-member equipment, relic, and esper loadout tracked by the Bank `$C3` menu suite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterLoadout {
    pub r_hand: Option<u8>,
    pub l_hand: Option<u8>,
    pub helmet: Option<u8>,
    pub armor: Option<u8>,
    pub relic1: Option<u8>,
    pub relic2: Option<u8>,
    pub esper: Option<u8>,
}

impl Default for CharacterLoadout {
    fn default() -> Self {
        Self {
            r_hand: None,
            l_hand: None,
            helmet: None,
            armor: None,
            relic1: None,
            relic2: None,
            esper: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuState {
    pub active: bool,
    pub screen: MenuScreen,
    pub cursor: usize,
    /// Active party member index (`0..party.len()`) for Skills, Equip, Relics, Status, and Item target.
    pub char_index: usize,
    /// Sub-tab inside `Skills`: `0` = Magic (castable field spells), `1` = Espers (equippable).
    pub skills_tab: usize,
    pub shop_items: [u8; 8],
    pub config: MenuConfig,
    pub loadouts: [CharacterLoadout; 4],
    pub status_message: String,
    pub last_sfx: Option<u8>,
    /// Live elapsed playtime in 60Hz frames for Bank `$C3` Time display.
    #[serde(default)]
    pub play_frames: u32,
    /// Live player step counter for Bank `$C3` Steps display.
    #[serde(default)]
    pub step_count: u32,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            active: false,
            screen: MenuScreen::Main,
            cursor: 0,
            char_index: 0,
            skills_tab: 0,
            shop_items: [0xFF; 8],
            config: MenuConfig::default(),
            loadouts: [CharacterLoadout::default(); 4],
            status_message: String::new(),
            last_sfx: None,
            play_frames: 0,
            step_count: 0,
        }
    }
}

fn inv_add(inventory: &mut Vec<(u8, u8)>, item_id: u8) {
    if let Some(slot) = inventory.iter_mut().find(|(id, _)| *id == item_id) {
        slot.1 = slot.1.saturating_add(1).min(99);
    } else {
        inventory.push((item_id, 1));
    }
}

fn inv_take(inventory: &mut Vec<(u8, u8)>, item_id: u8) -> bool {
    if let Some(pos) = inventory.iter().position(|(id, qty)| *id == item_id && *qty > 0) {
        inventory[pos].1 -= 1;
        if inventory[pos].1 == 0 {
            inventory.remove(pos);
        }
        true
    } else {
        false
    }
}

/// Apply or remove an `ItemProp`'s combat stat delta on a party member (`sign = +1` equip, `-1` unequip).
fn apply_item_stats(member: &mut CombatantStats, prop: &ItemProp, sign: i32) {
    let kind = prop.item_type & 0x07;
    match kind {
        1 => {
            // Weapon: Attack Power (`power`)
            member.bat_pwr = (member.bat_pwr as i32 + sign * prop.power as i32).clamp(1, 255) as u8;
        }
        2 | 3 | 4 => {
            // Armor / Shield / Helmet: Defense (`power`) + Magic Defense (`hit_rate_or_mdef`)
            member.defense = (member.defense as i32 + sign * prop.power as i32).clamp(0, 255) as u8;
            member.mag_def =
                (member.mag_def as i32 + sign * prop.hit_rate_or_mdef as i32).clamp(0, 255) as u8;
        }
        5 => {
            // Relic: Defense/MDef bonus if present in ROM fields
            member.defense = (member.defense as i32 + sign * prop.power as i32).clamp(0, 255) as u8;
            member.mag_def =
                (member.mag_def as i32 + sign * prop.hit_rate_or_mdef as i32).clamp(0, 255) as u8;
        }
        _ => {}
    }
}

fn equip_slot_accepts(slot: usize, item_type: u8) -> bool {
    let kind = item_type & 0x07;
    match slot {
        0 => kind == 1,             // R-Hand: Weapon
        1 => kind == 3 || kind == 1, // L-Hand: Shield (or Weapon)
        2 => kind == 4,             // Helmet
        3 => kind == 2,             // Armor
        _ => false,
    }
}

impl MenuState {
    pub fn open_main(&mut self) {
        self.active = true;
        self.screen = MenuScreen::Main;
        if !self.config.cursor_memory {
            self.cursor = 0;
        }
        self.status_message.clear();
        self.last_sfx = Some(0x20);
    }

    pub fn open_shop(&mut self, rom: &Rom, shop_id: u8) {
        self.active = true;
        self.screen = MenuScreen::Shop { shop_id };
        self.cursor = 0;
        self.shop_items = ShopProp::decode(rom, shop_id as usize)
            .map(|s| s.items)
            .unwrap_or([0xFF; 8]);
        self.status_message = format!("Shop #{shop_id}");
        self.last_sfx = Some(0x20);
    }

    pub fn tick(
        &mut self,
        rom: &Rom,
        input: &InputState,
        gil: &mut u32,
        inventory: &mut Vec<(u8, u8)>,
        party: &mut [CombatantStats],
    ) -> (Option<u8>, Option<usize>) {
        self.last_sfx = None;
        let mut save_slot = None;
        if !self.active {
            return (None, None);
        }

        if !party.is_empty() && self.char_index >= party.len() {
            self.char_index = 0;
        }

        if input.just_pressed_b() {
            self.last_sfx = Some(0x21);
            if matches!(self.screen, MenuScreen::Main | MenuScreen::Shop { .. }) {
                self.active = false;
            } else {
                self.screen = MenuScreen::Main;
                if !self.config.cursor_memory {
                    self.cursor = 0;
                }
                self.status_message.clear();
            }
            return (self.last_sfx, None);
        }

        match self.screen {
            MenuScreen::Main => {
                if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % MAIN_MENU_ROM_ADDRS.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + MAIN_MENU_ROM_ADDRS.len() - 1) % MAIN_MENU_ROM_ADDRS.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() {
                    self.last_sfx = Some(0x20);
                    self.screen = match self.cursor {
                        0 => MenuScreen::Items,
                        1 => MenuScreen::Skills,
                        2 => MenuScreen::Equip,
                        3 => MenuScreen::Relics,
                        4 => MenuScreen::Status,
                        5 => MenuScreen::Config,
                        _ => MenuScreen::Save,
                    };
                    self.cursor = 0;
                    self.status_message.clear();
                }
            }

            // Bank $C3 Item screen: browse inventory, select target with L/R, press A to use consumable from ROM ItemProp
            MenuScreen::Items => {
                let count = inventory.len();
                if count > 0 && self.cursor >= count {
                    self.cursor = count - 1;
                }
                if input.just_pressed_right() && !party.is_empty() {
                    self.char_index = (self.char_index + 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_left() && !party.is_empty() {
                    self.char_index = (self.char_index + party.len() - 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_down() && count > 0 {
                    self.cursor = (self.cursor + 1) % count;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() && count > 0 {
                    self.cursor = (self.cursor + count - 1) % count;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() && count > 0 && !party.is_empty() {
                    let item_id = inventory[self.cursor].0;
                    if let Ok(prop) = ItemProp::decode(rom, item_id as usize) {
                        let kind = prop.item_type & 0x07;
                        if kind == 6 {
                            let target = &mut party[self.char_index];
                            let mut used = false;
                            // FF6 ROM ItemProp: power * 2 / 50 for HP/MP tonics & ethers, or clear status
                            let restore = (prop.power as i32).max(25);
                            let item_name = ff6_rom::battle::decode_item_name(rom, item_id as usize)
                                .unwrap_or_else(|_| format!("Item#{item_id}"));
                            if (prop.item_flags & 0x10) != 0 && target.mp < target.max_mp {
                                target.mp = (target.mp + restore).min(target.max_mp);
                                self.status_message =
                                    format!("{} +{} MP ({item_name})", target.name, restore);
                                used = true;
                            } else if target.hp < target.max_hp {
                                let hp_gain = (restore * 2).max(50);
                                target.hp = (target.hp + hp_gain).min(target.max_hp);
                                self.status_message =
                                    format!("{} +{} HP ({item_name})", target.name, hp_gain);
                                used = true;
                            } else if target.status != 0 {
                                target.status = 0;
                                self.status_message =
                                    format!("{} cured ({item_name})", target.name);
                                used = true;
                            }
                            if used {
                                inv_take(inventory, item_id);
                                if !inventory.is_empty() && self.cursor >= inventory.len() {
                                    self.cursor = inventory.len() - 1;
                                }
                                self.last_sfx = Some(0x24);
                            } else {
                                self.status_message = "No effect".to_string();
                                self.last_sfx = Some(0x22);
                            }
                        } else {
                            self.status_message = "Not usable on field".to_string();
                            self.last_sfx = Some(0x22);
                        }
                    }
                }
            }

            // Bank $C3 Skills screen: Left/Right switches Magic vs Espers; A casts field Cure or equips ROM Esper
            MenuScreen::Skills => {
                if input.just_pressed_left() || input.just_pressed_right() {
                    self.skills_tab = 1 - self.skills_tab;
                    self.cursor = 0;
                    self.last_sfx = Some(0x20);
                } else if self.skills_tab == 0 {
                    // Selected character's learned spells (`spell_progress >= 100`) + ROM natural magic for Terra/Celes
                    let mut spells: Vec<u8> = Vec::new();
                    if let Some(caster) = party.get(self.char_index) {
                        for (id, &pct) in caster.spell_progress.iter().enumerate() {
                            if pct >= 100 && id < 54 {
                                spells.push(id as u8);
                            }
                        }
                        if let Ok((terra, celes)) = read_natural_magic(rom) {
                            let nat = match caster.char_id {
                                0 => &terra[..],
                                6 => &celes[..],
                                _ => &[],
                            };
                            for &(spell_id, req_lv) in nat {
                                if caster.level >= req_lv && !spells.contains(&spell_id) {
                                    spells.push(spell_id);
                                }
                            }
                        }
                    }
                    spells.sort_unstable();
                    let count = spells.len().max(1);
                    if input.just_pressed_down() {
                        self.cursor = (self.cursor + 1) % count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor = (self.cursor + count - 1) % count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() && !spells.is_empty() && !party.is_empty() {
                        let spell_id = spells[self.cursor % spells.len()];
                        if let Ok(atk) = AttackProp::decode(rom, spell_id as usize) {
                            let caster = &mut party[self.char_index];
                            let cost = atk.mp_cost as i32;
                            if caster.mp >= cost {
                                caster.mp -= cost;
                                // Authentic Bank $C2/$C3 Cure formula: Power * 4 + (Level * MagPwr * Power) / 32
                                let pwr = atk.spell_power as i32;
                                let heal = (pwr * 4)
                                    .saturating_add((caster.level as i32 * caster.mag_pwr as i32 * pwr) / 32)
                                    .max(1);
                                caster.hp = (caster.hp + heal).min(caster.max_hp);
                                let sname = ff6_rom::battle::decode_magic_name(rom, spell_id as usize)
                                    .unwrap_or_else(|_| format!("Spell#{spell_id}"));
                                self.status_message =
                                    format!("Cast {sname} (-{cost}MP +{heal}HP)");
                                self.last_sfx = Some(0x24);
                            } else {
                                self.status_message = "Not enough MP".to_string();
                                self.last_sfx = Some(0x22);
                            }
                        }
                    }
                } else {
                    // Espers decoded from ROM (`EsperProp`, 27 espers)
                    if input.just_pressed_down() {
                        self.cursor = (self.cursor + 1) % ESPER_COUNT;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor = (self.cursor + ESPER_COUNT - 1) % ESPER_COUNT;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() && !party.is_empty() {
                        let esper_id = (self.cursor % ESPER_COUNT) as u8;
                        if let Ok(esper) = EsperProp::decode(rom, esper_id as usize) {
                            let slot = self.char_index.min(3);
                            self.loadouts[slot].esper = Some(esper.id);
                            party[self.char_index].esper = Some(esper.id);
                            let ename = ff6_rom::battle::decode_esper_name(rom, esper.id as usize)
                                .unwrap_or_else(|_| format!("Esper#{}", esper.id));
                            self.status_message = format!(
                                "{} equipped {ename} (bonus {})",
                                party[self.char_index].name, esper.level_bonus
                            );
                            self.last_sfx = Some(0x24);
                        }
                    }
                }
            }

            // Bank $C3 Equip screen: 4 slots (R-Hand, L-Hand, Helmet, Armor); L/R cycles party member; A equips next matching ROM ItemProp from inventory
            MenuScreen::Equip => {
                if input.just_pressed_right() && !party.is_empty() {
                    self.char_index = (self.char_index + 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_left() && !party.is_empty() {
                    self.char_index = (self.char_index + party.len() - 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % 4;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + 3) % 4;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() && !party.is_empty() {
                    let slot_idx = self.cursor % 4;
                    let c_idx = self.char_index.min(3);
                    let candidate = inventory.iter().find_map(|&(id, qty)| {
                        if qty == 0 {
                            return None;
                        }
                        let prop = ItemProp::decode(rom, id as usize).ok()?;
                        equip_slot_accepts(slot_idx, prop.item_type).then_some((id, prop))
                    });
                    let current = match slot_idx {
                        0 => &mut self.loadouts[c_idx].r_hand,
                        1 => &mut self.loadouts[c_idx].l_hand,
                        2 => &mut self.loadouts[c_idx].helmet,
                        _ => &mut self.loadouts[c_idx].armor,
                    };
                    if let Some((new_id, new_prop)) = candidate {
                        if let Some(old_id) = current.take() {
                            if let Ok(old_prop) = ItemProp::decode(rom, old_id as usize) {
                                apply_item_stats(&mut party[self.char_index], &old_prop, -1);
                            }
                            inv_add(inventory, old_id);
                        }
                        inv_take(inventory, new_id);
                        apply_item_stats(&mut party[self.char_index], &new_prop, 1);
                        *current = Some(new_id);
                        let item_name = ff6_rom::battle::decode_item_name(rom, new_id as usize)
                            .unwrap_or_else(|_| format!("Item#{new_id}"));
                        self.status_message =
                            format!("Equipped {item_name} on {}", party[self.char_index].name);
                        self.last_sfx = Some(0x24);
                    } else if let Some(old_id) = current.take() {
                        if let Ok(old_prop) = ItemProp::decode(rom, old_id as usize) {
                            apply_item_stats(&mut party[self.char_index], &old_prop, -1);
                        }
                        inv_add(inventory, old_id);
                        let item_name = ff6_rom::battle::decode_item_name(rom, old_id as usize)
                            .unwrap_or_else(|_| format!("Item#{old_id}"));
                        self.status_message = format!("Unequipped {item_name}");
                        self.last_sfx = Some(0x24);
                    } else {
                        self.status_message = "No matching gear in bag".to_string();
                        self.last_sfx = Some(0x22);
                    }
                }
            }

            // Bank $C3 Relics screen: 2 relic slots; A equips/unequips ROM ItemProp (item_type == 5)
            MenuScreen::Relics => {
                if input.just_pressed_right() && !party.is_empty() {
                    self.char_index = (self.char_index + 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_left() && !party.is_empty() {
                    self.char_index = (self.char_index + party.len() - 1) % party.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_down() || input.just_pressed_up() {
                    self.cursor = 1 - (self.cursor % 2);
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() && !party.is_empty() {
                    let c_idx = self.char_index.min(3);
                    let candidate = inventory.iter().find_map(|&(id, qty)| {
                        if qty == 0 {
                            return None;
                        }
                        let prop = ItemProp::decode(rom, id as usize).ok()?;
                        ((prop.item_type & 0x07) == 5).then_some((id, prop))
                    });
                    let current = if self.cursor % 2 == 0 {
                        &mut self.loadouts[c_idx].relic1
                    } else {
                        &mut self.loadouts[c_idx].relic2
                    };
                    if let Some((new_id, new_prop)) = candidate {
                        if let Some(old_id) = current.take() {
                            if let Ok(old_prop) = ItemProp::decode(rom, old_id as usize) {
                                apply_item_stats(&mut party[self.char_index], &old_prop, -1);
                            }
                            inv_add(inventory, old_id);
                        }
                        inv_take(inventory, new_id);
                        apply_item_stats(&mut party[self.char_index], &new_prop, 1);
                        *current = Some(new_id);
                        let item_name = ff6_rom::battle::decode_item_name(rom, new_id as usize)
                            .unwrap_or_else(|_| format!("Relic#{new_id}"));
                        self.status_message = format!("Equipped {item_name}");
                        self.last_sfx = Some(0x24);
                    } else if let Some(old_id) = current.take() {
                        if let Ok(old_prop) = ItemProp::decode(rom, old_id as usize) {
                            apply_item_stats(&mut party[self.char_index], &old_prop, -1);
                        }
                        inv_add(inventory, old_id);
                        let item_name = ff6_rom::battle::decode_item_name(rom, old_id as usize)
                            .unwrap_or_else(|_| format!("Relic#{old_id}"));
                        self.status_message = format!("Removed {item_name}");
                        self.last_sfx = Some(0x24);
                    } else {
                        self.status_message = "No relics in bag".to_string();
                        self.last_sfx = Some(0x22);
                    }
                }
            }

            // Bank $C3 Status screen: cycle party members with Up/Down/Left/Right
            MenuScreen::Status => {
                if !party.is_empty() {
                    if input.just_pressed_down() || input.just_pressed_right() {
                        self.char_index = (self.char_index + 1) % party.len();
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() || input.just_pressed_left() {
                        self.char_index = (self.char_index + party.len() - 1) % party.len();
                        self.last_sfx = Some(0x20);
                    }
                }
            }

            // Bank $C3 Config screen: 6 live FF6 settings (Battle Mode, Battle Speed, Msg Speed, Cursor, Sound, Window Color)
            MenuScreen::Config => {
                if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % 6;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + 5) % 6;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_right() || input.just_pressed_a() {
                    match self.cursor {
                        0 => self.config.battle_wait = !self.config.battle_wait,
                        1 => self.config.battle_speed = (self.config.battle_speed % 6) + 1,
                        2 => self.config.msg_speed = (self.config.msg_speed % 6) + 1,
                        3 => self.config.cursor_memory = !self.config.cursor_memory,
                        4 => self.config.stereo = !self.config.stereo,
                        _ => self.config.window_color = (self.config.window_color + 1) % 8,
                    }
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_left() {
                    match self.cursor {
                        0 => self.config.battle_wait = !self.config.battle_wait,
                        1 => {
                            self.config.battle_speed = if self.config.battle_speed <= 1 {
                                6
                            } else {
                                self.config.battle_speed - 1
                            };
                        }
                        2 => {
                            self.config.msg_speed = if self.config.msg_speed <= 1 {
                                6
                            } else {
                                self.config.msg_speed - 1
                            };
                        }
                        3 => self.config.cursor_memory = !self.config.cursor_memory,
                        4 => self.config.stereo = !self.config.stereo,
                        _ => self.config.window_color = (self.config.window_color + 7) % 8,
                    }
                    self.last_sfx = Some(0x20);
                }
            }

            MenuScreen::Save => {
                if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % 3;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + 2) % 3;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() {
                    save_slot = Some(self.cursor + 1); // 1-based SRAM slot
                    self.status_message = format!("Saved to slot {}", self.cursor + 1);
                    self.last_sfx = Some(0x24);
                }
            }

            MenuScreen::Shop { .. } => {
                let count = self.shop_items.iter().filter(|&&id| id != 0xFF).count().max(1);
                if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % count;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + count - 1) % count;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_a() {
                    let item_id = self.shop_items[self.cursor.min(7)];
                    if item_id != 0xFF {
                        let price = ItemProp::decode(rom, item_id as usize)
                            .map(|it| it.price as u32)
                            .unwrap_or(50);
                        if *gil >= price {
                            *gil -= price;
                            inv_add(inventory, item_id);
                            self.status_message = format!("Bought item #{item_id} for {price} GP");
                            self.last_sfx = Some(0x24);
                        } else {
                            self.status_message = "Not enough GP".to_string();
                            self.last_sfx = Some(0x22);
                        }
                    }
                }
            }
        }

        (self.last_sfx, save_slot)
    }

    pub fn render(
        &self,
        ppu: &mut SPpu,
        fb: &mut [u8],
        rom: &Rom,
        gil: u32,
        party: &[CombatantStats],
        inventory: &[(u8, u8)],
    ) {
        ppu.clear_oam();
        ppu.clear_hdma();
        clear_bg3(ppu);

        ppu.bg_mode = 1;
        ppu.bg3_top_priority = true;
        ppu.tm = ff6_ppu::LAYER_BG1 | LAYER_BG3 | LAYER_OBJ;
        ppu.obj_chr_base = 0x2000;
        ppu.obj_small_size = 8;
        ppu.obj_large_size = 16;
        ppu.brightness = 15;
        ppu.bg[0].map_base = 0x5000;
        ppu.bg[0].chr_base = 0x4000;
        ppu.bg[0].hofs = 0;
        ppu.bg[0].vofs = 0;
        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;

        // Clear BG1 window tilemap (`$5000..$5400`)
        for i in 0..1024usize {
            ppu.vram[0x5000 + i] = 0;
        }

        // Upload real ROM `WindowGfx` (`$ED/0000`) & `WindowPal` (`$ED/1C00`) for selected style (`0..7`)
        let style_idx = (self.config.window_color as usize) % 8;
        if let Ok(wgfx) = rom.hirom_slice(0xED_0000 + (style_idx as u32) * 0x0380, 0x0380) {
            ppu.upload_vram_bytes(0x4000, wgfx);
        }
        let pal_addr = 0xED_1C00 + (style_idx as u32) * 32;
        if let Ok(wpal) = rom.hirom_slice(pal_addr, 32) {
            for c in 0..16 {
                ppu.cgram[16 + c] = u16::from_le_bytes([wpal[c * 2], wpal[c * 2 + 1]]) & 0x7FFF;
            }
            ppu.cgram[0] = ppu.cgram[16 + 6];
            ppu.cgram[1] = ppu.cgram[16 + 5];
            ppu.cgram[2] = ppu.cgram[16 + 1];
            ppu.cgram[3] = 0x7FFF;
            // Authentic Bank `$C3` vertical HDMA lavender-to-navy window gradient on BG1 palette 1 interior fill (CGRAM 23)
            let c6 = ppu.cgram[16 + 6];
            let c7 = ppu.cgram[16 + 7];
            let base_r = ((c6 & 0x1F) as i32 + 7).clamp(0, 31);
            let base_g = (((c6 >> 5) & 0x1F) as i32 + 7).clamp(0, 31);
            let base_b = (((c6 >> 10) & 0x1F) as i32 + 7).clamp(0, 31);
            let min_b = (((c7 >> 10) & 0x1F) as i32 - 11).clamp(0, 31);
            for y in 0..224usize {
                let step = ((y * 14) / 224) as i32;
                let r = (base_r - step).clamp(0, base_r) as u16;
                let g = (base_g - step).clamp(0, base_g) as u16;
                let b = (base_b - step).clamp(min_b, base_b) as u16;
                ppu.hdma[y].cgram_write = Some((23, r | (g << 5) | (b << 10)));
            }
        }

        // Always upload real ROM `small_font.en.2bpp` into `VRAM_BG3_CHR` so menu text is crisp
        // even right after transitioning from Battle (which reuses VRAM for monster/BG1 tiles).
        if let Ok(font) = rom.hirom_slice(ff6_rom::codec::text::SMALL_FONT_EN_GFX_ADDR, 0x0800) {
            ppu.upload_vram_bytes(crate::field::VRAM_BG3_CHR, font);
        }

        // Upload real ROM `MenuSpriteGfx` (`$ED/5AC0`) to OBJ tile 0..31 for the pointing-hand cursor
        if let Ok(mspr) = rom.hirom_slice(0xED_5AC0, 0x0400) {
            ppu.upload_vram_bytes(0x2000, mspr);
        }
        // Load exact ROM `CursorPal` (`GrayscalePal + $18` at `$D8/E8B8`, 4 BGR555 words)
        // into OBJ palette 7 colors 12..15 (`cgram[$FC..$100]`), matching `LoadMiscMenuSpritePal` (`menu_gfx.asm:322`).
        let hand_pal_base = 128 + 7 * 16;
        if let Ok(cpal) = rom.hirom_slice(0xD8_E8B8, 8) {
            for c in 0..4 {
                ppu.cgram[hand_pal_base + 12 + c] = u16::from_le_bytes([cpal[c * 2], cpal[c * 2 + 1]]);
            }
        }

        // Draw exact Bank `$C3` (`reference/ff6disasm/src/menu/*.asm`) multi-window layouts on BG1
        match self.screen {
            MenuScreen::Main => {
                // MainMenuCharWindow, MainMenuOptionsWindow, MainMenuTimeWindow, MainMenuStepsWindow
                draw_rom_window(ppu, 0x5000, 0, 0, 22, 27, 1);
                draw_rom_window(ppu, 0x5000, 22, 0, 10, 16, 1);
                draw_rom_window(ppu, 0x5000, 22, 16, 10, 4, 1);
                draw_rom_window(ppu, 0x5000, 21, 20, 11, 7, 1);
            }
            MenuScreen::Items => {
                // ItemTitleWindow, ItemOptionsWindow, ItemDescWindow, ItemListWindow
                draw_rom_window(ppu, 0x5000, 0, 0, 7, 4, 1);
                draw_rom_window(ppu, 0x5000, 7, 0, 25, 4, 1);
                draw_rom_window(ppu, 0x5000, 0, 4, 32, 5, 1);
                draw_rom_window(ppu, 0x5000, 0, 9, 32, 18, 1);
            }
            MenuScreen::Skills => {
                // SkillsTitleWindow, SkillsTabsWindow, SkillsCharWindow, SkillsListWindow
                draw_rom_window(ppu, 0x5000, 0, 0, 9, 4, 1);
                draw_rom_window(ppu, 0x5000, 9, 0, 23, 4, 1);
                draw_rom_window(ppu, 0x5000, 0, 4, 32, 7, 1);
                draw_rom_window(ppu, 0x5000, 0, 11, 32, 16, 1);
            }
            MenuScreen::Equip | MenuScreen::Relics => {
                // EquipOptionsWindow, EquipTitleWindow, EquipTopWindow1, EquipBtmWindow1
                draw_rom_window(ppu, 0x5000, 0, 0, 23, 4, 1);
                draw_rom_window(ppu, 0x5000, 23, 0, 9, 4, 1);
                draw_rom_window(ppu, 0x5000, 0, 4, 32, 9, 1);
                draw_rom_window(ppu, 0x5000, 0, 13, 32, 14, 1);
            }
            MenuScreen::Status => {
                // StatusMainWindow, StatusTitleWindow, StatusCmdWindow
                draw_rom_window(ppu, 0x5000, 0, 0, 32, 27, 1);
                draw_rom_window(ppu, 0x5000, 0, 0, 9, 3, 1);
                draw_rom_window(ppu, 0x5000, 18, 11, 12, 8, 1);
            }
            MenuScreen::Config => {
                // ConfigLabelWindow, ConfigMainWindow
                draw_rom_window(ppu, 0x5000, 0, 3, 32, 24, 1);
                draw_rom_window(ppu, 0x5000, 23, 0, 9, 4, 1);
            }
            MenuScreen::Save => {
                // SaveTitleWindow, SaveSlot1..3Window
                draw_rom_window(ppu, 0x5000, 0, 1, 32, 4, 1);
                draw_rom_window(ppu, 0x5000, 0, 5, 32, 7, 1);
                draw_rom_window(ppu, 0x5000, 0, 12, 32, 7, 1);
                draw_rom_window(ppu, 0x5000, 0, 19, 32, 7, 1);
            }
            MenuScreen::Shop { .. } => {
                draw_rom_window(ppu, 0x5000, 0, 0, 20, 4, 1);
                draw_rom_window(ppu, 0x5000, 20, 0, 12, 4, 1);
                draw_rom_window(ppu, 0x5000, 0, 4, 32, 23, 1);
            }
        }

        let active_member = party.get(self.char_index.min(party.len().saturating_sub(1)));
        let active_loadout = self.loadouts[self.char_index.min(3)];
        let mut hand_pos: Option<(i16, i16)> = None;

        match self.screen {
            MenuScreen::Main => {
                for (i, &addr) in MAIN_MENU_ROM_ADDRS.iter().enumerate() {
                    let row = 1 + i * 2;
                    let label = ff6_rom::field::decode_c3_pos_text(rom, addr).unwrap_or_default();
                    draw_bg3_text_box(ppu, 24, row, 7, &label);
                    if i == self.cursor {
                        hand_pos = Some((22 * 8 - 1, (row as i16) * 8 - 4));
                    }
                }
                // Place party text at col 8 (x=64), cleanly to the right of the 40x40 portraits (x=8..48)
                for (i, m) in party.iter().enumerate().take(4) {
                    let base_row = 1 + i * 6;
                    draw_bg3_text_box(ppu, 8, base_row, 13, &format!("{:<7} LV{:>2}", m.name, m.level));
                    draw_bg3_text_box(
                        ppu,
                        8,
                        base_row + 2,
                        13,
                        &format!("HP {:>4}/{:>4}", m.hp, m.max_hp),
                    );
                    draw_bg3_text_box(
                        ppu,
                        8,
                        base_row + 3,
                        13,
                        &format!("MP {:>4}/{:>4}", m.mp, m.max_mp),
                    );
                }
                let time_lbl = ff6_rom::field::decode_c3_pos_text(rom, MAIN_MENU_TIME_ADDR).unwrap_or_default();
                let steps_lbl = ff6_rom::field::decode_c3_pos_text(rom, MAIN_MENU_STEPS_ADDR).unwrap_or_default();
                let total_sec = self.play_frames / 60;
                let hrs = (total_sec / 3600).min(99);
                let mins = (total_sec / 60) % 60;
                draw_bg3_text_box(ppu, 23, 17, 4, &time_lbl);
                draw_bg3_text_box(ppu, 26, 18, 5, &format!("{hrs:>2}:{mins:02}"));
                draw_bg3_text_box(ppu, 22, 21, 9, &format!("{steps_lbl:<5}{:>4}", self.step_count.min(9999)));
                draw_bg3_text_box(ppu, 22, 23, 9, &format!("{gil:>6} GP"));
            }

            MenuScreen::Items => {
                let item_lbl = ff6_rom::field::decode_c3_pos_text(rom, MAIN_MENU_ROM_ADDRS[0]).unwrap_or_default();
                draw_bg3_text_box(ppu, 2, 1, 6, &item_lbl);
                draw_bg3_text_box(ppu, 9, 1, 21, "USE   ARRANGE   RARE");
                let target_hdr = active_member
                    .map(|m| format!("Target: {}  HP {}/{}", m.name, m.hp, m.max_hp))
                    .unwrap_or_else(|| "Select an item to use".to_string());
                draw_bg3_text_box(ppu, 2, 6, 28, &target_hdr);
                if inventory.is_empty() {
                    draw_bg3_text_box(ppu, 4, 11, 20, "(Bag is empty)");
                } else {
                    for (i, &(id, qty)) in inventory.iter().enumerate().take(7) {
                        let row = 11 + i * 2;
                        let name = ff6_rom::battle::decode_item_name(rom, id as usize)
                            .unwrap_or_else(|_| format!("Item#{id:03}"));
                        draw_bg3_text_box(ppu, 4, row, 25, &format!("{name:<14} : {qty:>2}"));
                        if i == self.cursor {
                            hand_pos = Some((12, (row as i16) * 8 - 4));
                        }
                    }
                }
            }

            MenuScreen::Skills => {
                let name = active_member.map(|m| m.name.as_str()).unwrap_or("Party");
                let skills_lbl = ff6_rom::field::decode_c3_pos_text(rom, MAIN_MENU_ROM_ADDRS[1]).unwrap_or_default();
                draw_bg3_text_box(ppu, 2, 1, 6, &skills_lbl);
                let tab_hdr = if self.skills_tab == 0 {
                    "*Magic   Espers"
                } else {
                    " Magic  *Espers"
                };
                draw_bg3_text_box(ppu, 11, 1, 19, tab_hdr);
                if let Some(m) = active_member {
                    draw_bg3_text_box(ppu, 9, 5, 18, &format!("{name:<8} LV {:>2}", m.level));
                    draw_bg3_text_box(ppu, 9, 7, 20, &format!("HP {:>4}/{:>4}", m.hp, m.max_hp));
                    draw_bg3_text_box(ppu, 9, 8, 20, &format!("MP {:>4}/{:>4}", m.mp, m.max_mp));
                }
                if self.skills_tab == 0 {
                    let spells = read_natural_magic(rom)
                        .map(|(terra, _)| terra)
                        .unwrap_or_default();
                    let start = (self.cursor / 6) * 6;
                    for (row_i, &(spell_id, req_lv)) in spells.iter().skip(start).take(6).enumerate() {
                        let i = start + row_i;
                        let row = 12 + row_i * 2;
                        let mp = AttackProp::decode(rom, spell_id as usize)
                            .map(|a| a.mp_cost)
                            .unwrap_or(0);
                        let sname = ff6_rom::battle::decode_magic_name(rom, spell_id as usize)
                            .unwrap_or_else(|_| format!("Spell#{spell_id:02}"));
                        draw_bg3_text_box(ppu, 4, row, 26, &format!("{sname:<10} MP {:>2}  Lv{:>2}", mp, req_lv));
                        if i == self.cursor {
                            hand_pos = Some((12, (row as i16) * 8 - 4));
                        }
                    }
                } else {
                    let start = (self.cursor / 6) * 6;
                    for (row_i, eid) in (start..(start + 6).min(ESPER_COUNT)).enumerate() {
                        let row = 12 + row_i * 2;
                        let eq = if active_loadout.esper == Some(eid as u8) { "*" } else { " " };
                        let ename = ff6_rom::battle::decode_esper_name(rom, eid)
                            .unwrap_or_else(|_| format!("Esper#{eid:02}"));
                        let bonus = EsperProp::decode(rom, eid)
                            .map(|e| e.level_bonus)
                            .unwrap_or(0);
                        draw_bg3_text_box(ppu, 4, row, 26, &format!("{eq}{ename:<10} Bonus:{bonus}"));
                        if eid == self.cursor {
                            hand_pos = Some((12, (row as i16) * 8 - 4));
                        }
                    }
                }
            }

            MenuScreen::Equip => {
                draw_bg3_text_box(ppu, 2, 1, 20, "EQUIP  OPTIMUM  RMV");
                draw_bg3_text_box(ppu, 25, 1, 6, "Equip");
                let slots = [
                    ("R-Hand", active_loadout.r_hand),
                    ("L-Hand", active_loadout.l_hand),
                    ("Helmet", active_loadout.helmet),
                    ("Armor ", active_loadout.armor),
                ];
                for (i, (label, item)) in slots.iter().enumerate() {
                    let row = 5 + i * 2;
                    let val = item
                        .map(|id| {
                            ff6_rom::battle::decode_item_name(rom, id as usize)
                                .unwrap_or_else(|_| format!("Item#{id:03}"))
                        })
                        .unwrap_or_else(|| "Empty".to_string());
                    draw_bg3_text_box(ppu, 4, row, 20, &format!("{label} {val}"));
                    if i == self.cursor {
                        hand_pos = Some((16, (row as i16) * 8 - 4));
                    }
                }
                if let Some(m) = active_member {
                    draw_bg3_text_box(ppu, 2, 14, 14, &format!("Vigor   {:>3}", m.vigor));
                    draw_bg3_text_box(ppu, 2, 16, 14, &format!("Speed   {:>3}", m.speed));
                    draw_bg3_text_box(ppu, 2, 18, 14, &format!("Stamina {:>3}", m.stamina));
                    draw_bg3_text_box(ppu, 2, 20, 14, &format!("Mag.Pwr {:>3}", m.mag_pwr));
                    draw_bg3_text_box(ppu, 17, 14, 13, &format!("Bat.Pwr {:>3}", m.bat_pwr));
                    draw_bg3_text_box(ppu, 17, 16, 13, &format!("Defense {:>3}", m.defense));
                    draw_bg3_text_box(ppu, 17, 18, 13, &format!("Evade   {:>3}", m.evade));
                    draw_bg3_text_box(ppu, 17, 20, 13, &format!("Mag.Def {:>3}", m.mag_def));
                }
            }

            MenuScreen::Relics => {
                draw_bg3_text_box(ppu, 2, 1, 20, "EQUIP   REMOVE");
                draw_bg3_text_box(ppu, 25, 1, 6, "Relic");
                let slots = [
                    ("Relic 1", active_loadout.relic1),
                    ("Relic 2", active_loadout.relic2),
                ];
                for (i, (label, item)) in slots.iter().enumerate() {
                    let row = 6 + i * 3;
                    let val = item
                        .map(|id| {
                            ff6_rom::battle::decode_item_name(rom, id as usize)
                                .unwrap_or_else(|_| format!("Relic#{id:03}"))
                        })
                        .unwrap_or_else(|| "Empty".to_string());
                    draw_bg3_text_box(ppu, 4, row, 20, &format!("{label} {val}"));
                    if i == self.cursor % 2 {
                        hand_pos = Some((16, (row as i16) * 8 - 4));
                    }
                }
                if let Some(m) = active_member {
                    draw_bg3_text_box(ppu, 2, 15, 28, &format!("{}  LV {}  HP {}/{}", m.name, m.level, m.hp, m.max_hp));
                    draw_bg3_text_box(ppu, 2, 18, 28, &format!("ATK {:>3}  DEF {:>3}  EVD {:>3}", m.bat_pwr, m.defense, m.evade));
                }
            }

            MenuScreen::Status => {
                let status_lbl = ff6_rom::field::decode_c3_pos_text(rom, MAIN_MENU_ROM_ADDRS[4]).unwrap_or_default();
                draw_bg3_text_box(ppu, 2, 1, 6, &status_lbl);
                if let Some(m) = active_member {
                    draw_bg3_text_box(ppu, 9, 4, 20, &format!("{:<8} LV {:>2}", m.name, m.level));
                    draw_bg3_text_box(ppu, 9, 6, 20, &format!("HP {:>4}/{:>4}", m.hp, m.max_hp));
                    draw_bg3_text_box(ppu, 9, 7, 20, &format!("MP {:>4}/{:>4}", m.mp, m.max_mp));
                    draw_bg3_text_box(ppu, 2, 11, 15, &format!("Vigor    {:>3}", m.vigor));
                    draw_bg3_text_box(ppu, 2, 13, 15, &format!("Speed    {:>3}", m.speed));
                    draw_bg3_text_box(ppu, 2, 15, 15, &format!("Stamina  {:>3}", m.stamina));
                    draw_bg3_text_box(ppu, 2, 17, 15, &format!("Mag.Pwr  {:>3}", m.mag_pwr));
                    draw_bg3_text_box(ppu, 2, 19, 15, &format!("Bat.Pwr  {:>3}", m.bat_pwr));
                    draw_bg3_text_box(ppu, 2, 21, 15, &format!("Defense  {:>3}", m.defense));
                    draw_bg3_text_box(ppu, 2, 23, 15, &format!("Mag.Def  {:>3}", m.mag_def));
                    for (ci, &cmd_id) in m.battle_cmds.iter().take(4).enumerate() {
                        // Gate Terra's Morph (0x03) until unlocked later in the story (matches vanilla Lv 3 opening)
                        if cmd_id == 0x03 && m.level < 12 {
                            continue;
                        }
                        let cname = ff6_rom::battle::decode_battle_cmd_name(rom, cmd_id as usize)
                            .unwrap_or_else(|_| "Fight".to_string());
                        draw_bg3_text_box(ppu, 20, 12 + ci + (ci / 2), 9, &cname);
                    }
                    draw_bg3_text_box(ppu, 18, 21, 12, &format!("EXP {:>7}", m.exp));
                }
            }

            MenuScreen::Config => {
                draw_bg3_text_box(ppu, 25, 1, 6, "Config");
                let rows = [
                    format!("Bat.Mode   {}", if self.config.battle_wait { "Wait  " } else { "Active" }),
                    format!("Bat.Speed  {}", self.config.battle_speed),
                    format!("Msg.Speed  {}", self.config.msg_speed),
                    format!("Cursor     {}", if self.config.cursor_memory { "Memory" } else { "Reset " }),
                    format!("Sound      {}", if self.config.stereo { "Stereo" } else { "Mono  " }),
                    format!("Window     Style {}", self.config.window_color + 1),
                ];
                for (i, line) in rows.iter().enumerate() {
                    let row = 5 + i * 3;
                    draw_bg3_text_box(ppu, 4, row, 26, line);
                    if i == self.cursor {
                        hand_pos = Some((16, (row as i16) * 8 - 4));
                    }
                }
            }

            MenuScreen::Shop { shop_id } => {
                draw_bg3_text_box(ppu, 2, 1, 16, &format!("Shop #{shop_id}"));
                draw_bg3_text_box(ppu, 22, 1, 9, &format!("{gil:>6} GP"));
                for (i, &item_id) in self.shop_items.iter().enumerate() {
                    if item_id == 0xFF {
                        continue;
                    }
                    let row = 6 + i * 2;
                    let price = ItemProp::decode(rom, item_id as usize)
                        .map(|it| it.price)
                        .unwrap_or(50);
                    let item_name = ff6_rom::battle::decode_item_name(rom, item_id as usize)
                        .unwrap_or_else(|_| format!("Item#{item_id}"));
                    draw_bg3_text_box(ppu, 4, row, 26, &format!("{item_name:<14} {price:>5} GP"));
                    if i == self.cursor {
                        hand_pos = Some((16, (row as i16) * 8 - 4));
                    }
                }
            }

            MenuScreen::Save => {
                draw_bg3_text_box(ppu, 2, 2, 26, "Save to which slot?");
                for i in 0..3 {
                    let row = 7 + i * 7;
                    let lead = party.first().map(|m| format!("{} LV{}", m.name, m.level)).unwrap_or_default();
                    draw_bg3_text_box(ppu, 5, row, 24, &format!("Slot {}   {lead}", i + 1));
                    draw_bg3_text_box(ppu, 5, row + 2, 24, &format!("GP {gil}"));
                    if i == self.cursor {
                        hand_pos = Some((20, (row as i16) * 8 - 4));
                    }
                }
            }
        }

        if !self.status_message.is_empty() {
            draw_bg3_text_box(ppu, 2, 24, 28, &self.status_message);
        }

        // OAM 0: Real ROM FF6 pointing gloved hand cursor (`MenuSpriteGfx` $ED/5AC0 tile 0, 16x16)
        let mut oam_i = 0usize;
        if let Some((hx, hy)) = hand_pos {
            ppu.oam[oam_i] = OamEntry {
                x: hx,
                y: hy,
                tile: 0,
                palette: 7,
                priority: 3,
                hflip: false,
                vflip: false,
                large: true,
                visible: true,
            };
            oam_i += 1;
        }

        // Real ROM 40x40 (5x5 tile) character portraits (`PortraitGfx` $ED/1D00 + `PortraitPal` $ED/5860) on OBJ tiles >= 64
        match self.screen {
            MenuScreen::Main => {
                for (slot, member) in party.iter().enumerate().take(4) {
                    if let Ok(port) = decode_character_portrait(rom, member.char_id) {
                        let pal_base = 128 + slot * 16;
                        ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&port.palette);
                        let tile_base = 64 + (slot as u16) * 25;
                        for (t, bytes) in port.tiles_4bpp.iter().enumerate() {
                            ppu.upload_vram_bytes(0x2000 + (tile_base + t as u16) * 16, bytes);
                        }
                        let px = 10i16;
                        let py = 10 + (slot as i16) * 48;
                        for ty in 0..5 {
                            for tx in 0..5 {
                                if oam_i < 128 {
                                    ppu.oam[oam_i] = OamEntry {
                                        x: px + (tx as i16) * 8,
                                        y: py + (ty as i16) * 8,
                                        tile: tile_base + (ty * 5 + tx) as u16,
                                        palette: slot as u8,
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
            }
            MenuScreen::Skills | MenuScreen::Equip | MenuScreen::Relics | MenuScreen::Status => {
                if let Some(member) = party.get(self.char_index).or_else(|| party.first()) {
                    if let Ok(port) = decode_character_portrait(rom, member.char_id) {
                        ppu.cgram[128..144].copy_from_slice(&port.palette);
                        let tile_base = 64u16;
                        for (t, bytes) in port.tiles_4bpp.iter().enumerate() {
                            ppu.upload_vram_bytes(0x2000 + (tile_base + t as u16) * 16, bytes);
                        }
                        let (px, py) = match self.screen {
                            MenuScreen::Skills => (14i16, 40i16),
                            MenuScreen::Status => (14i16, 32i16),
                            _ => (200i16, 42i16),
                        };
                        for ty in 0..5 {
                            for tx in 0..5 {
                                if oam_i < 128 {
                                    ppu.oam[oam_i] = OamEntry {
                                        x: px + (tx as i16) * 8,
                                        y: py + (ty as i16) * 8,
                                        tile: tile_base + (ty * 5 + tx) as u16,
                                        palette: 0,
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
            }
            _ => {}
        }

        ppu.render_frame(fb);
    }
}

/// Draw a real ROM FF6 beveled menu window (`WindowGfx` 28 tiles: 0..15 = 4×4 wallpaper, 16..27 = borders)
/// onto a 32×32 SNES BG tilemap at `map_base` using palette `pal` (0..7).
pub fn draw_rom_window(
    ppu: &mut SPpu,
    map_base: u16,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pal: u16,
) {
    if w < 2 || h < 2 {
        return;
    }
    let pal_bits = (pal & 7) << 10;
    for dy in 0..h {
        let ty = y + dy;
        if ty >= 32 {
            break;
        }
        for dx in 0..w {
            let tx = x + dx;
            if tx >= 32 {
                break;
            }
            let tile: u16 = if dy == 0 && dx == 0 {
                16
            } else if dy == 0 && dx + 1 == w {
                19
            } else if dy + 1 == h && dx == 0 {
                24
            } else if dy + 1 == h && dx + 1 == w {
                27
            } else if dy == 0 {
                if (dx & 1) == 1 { 17 } else { 18 }
            } else if dy + 1 == h {
                if (dx & 1) == 1 { 25 } else { 26 }
            } else if dx == 0 {
                if (dy & 1) == 1 { 20 } else { 22 }
            } else if dx + 1 == w {
                if (dy & 1) == 1 { 21 } else { 23 }
            } else {
                (((dy & 3) * 4) + (dx & 3)) as u16
            };
            ppu.vram[(map_base as usize) + ty * 32 + tx] = tile | pal_bits;
        }
    }
}
