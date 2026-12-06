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

pub const MAIN_MENU_ITEMS: [&str; 7] = [
    "Item", "Skills", "Equip", "Relic", "Status", "Config", "Save",
];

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
                    self.cursor = (self.cursor + 1) % MAIN_MENU_ITEMS.len();
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + MAIN_MENU_ITEMS.len() - 1) % MAIN_MENU_ITEMS.len();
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
                    // Natural Magic list decoded from ROM (`read_natural_magic`)
                    let spells: Vec<(u8, u8)> = read_natural_magic(rom)
                        .map(|(terra, _)| terra.to_vec())
                        .unwrap_or_default();
                    let count = spells.len().max(1);
                    if input.just_pressed_down() {
                        self.cursor = (self.cursor + 1) % count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_up() {
                        self.cursor = (self.cursor + count - 1) % count;
                        self.last_sfx = Some(0x20);
                    } else if input.just_pressed_a() && !spells.is_empty() && !party.is_empty() {
                        let (spell_id, _req_lv) = spells[self.cursor % spells.len()];
                        if let Ok(atk) = AttackProp::decode(rom, spell_id as usize) {
                            let caster = &mut party[self.char_index];
                            let cost = atk.mp_cost as i32;
                            if caster.mp >= cost {
                                caster.mp -= cost;
                                let heal = (atk.spell_power as i32 * 4)
                                    .saturating_add(caster.mag_pwr as i32 * 2)
                                    .max(40);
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
                ppu.cgram[16 + c] = u16::from_le_bytes([wpal[c * 2], wpal[c * 2 + 1]]);
            }
            ppu.cgram[0] = u16::from_le_bytes([wpal[12], wpal[13]]);
            ppu.cgram[1] = u16::from_le_bytes([wpal[10], wpal[11]]);
            ppu.cgram[2] = u16::from_le_bytes([wpal[2], wpal[3]]);
            ppu.cgram[3] = 0x7FFF;
        }

        // Draw real ROM FF6 beveled window borders & 4×4 wallpaper on BG1
        match self.screen {
            MenuScreen::Main => {
                draw_rom_window(ppu, 0x5000, 0, 0, 21, 26, 1);
                draw_rom_window(ppu, 0x5000, 21, 0, 11, 20, 1);
                draw_rom_window(ppu, 0x5000, 21, 20, 11, 6, 1);
            }
            _ => {
                draw_rom_window(ppu, 0x5000, 0, 0, 32, 27, 1);
            }
        }

        let active_member = party.get(self.char_index.min(party.len().saturating_sub(1)));
        let active_loadout = self.loadouts[self.char_index.min(3)];

        match self.screen {
            MenuScreen::Main => {
                for (i, label) in MAIN_MENU_ITEMS.iter().enumerate() {
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 22, 2 + i * 2, 9, &format!("{p}{label}"));
                }
                // Place party text at col 8 (x=64), cleanly to the right of the 40x40 portraits (x=8..48)
                for (i, m) in party.iter().enumerate().take(4) {
                    let base_row = 1 + i * 6;
                    draw_bg3_text_box(ppu, 8, base_row, 12, &format!("{:<6} LV{:>2}", m.name, m.level));
                    draw_bg3_text_box(
                        ppu,
                        8,
                        base_row + 2,
                        12,
                        &format!("HP {:>4}/{:>4}", m.hp, m.max_hp),
                    );
                    draw_bg3_text_box(
                        ppu,
                        8,
                        base_row + 3,
                        12,
                        &format!("MP {:>4}/{:>4}", m.mp, m.max_mp),
                    );
                }
                draw_bg3_text_box(ppu, 22, 21, 9, "GP");
                draw_bg3_text_box(ppu, 22, 23, 9, &format!("{gil:>8}"));
            }

            MenuScreen::Items => {
                let target_hdr = active_member
                    .map(|m| format!("ITEMS  Target:{} {}/{}", m.name, m.hp, m.max_hp))
                    .unwrap_or_else(|| "ITEMS".to_string());
                draw_bg3_text_box(ppu, 2, 2, 28, &target_hdr);
                if inventory.is_empty() {
                    draw_bg3_text_box(ppu, 4, 6, 20, "(Bag is empty)");
                } else {
                    for (i, &(id, qty)) in inventory.iter().enumerate().take(8) {
                        let p = if i == self.cursor { ">" } else { " " };
                        let name = ff6_rom::battle::decode_item_name(rom, id as usize)
                            .unwrap_or_else(|_| format!("Item#{id:03}"));
                        draw_bg3_text_box(
                            ppu,
                            2,
                            5 + i * 2,
                            26,
                            &format!("{p}{name:<13} x{qty:02}"),
                        );
                    }
                }
            }

            MenuScreen::Skills => {
                let name = active_member.map(|m| m.name.as_str()).unwrap_or("Party");
                let tab = if self.skills_tab == 0 { "MAGIC" } else { "ESPERS" };
                draw_bg3_text_box(ppu, 2, 2, 28, &format!("SKILLS [{tab}] {name}"));
                if self.skills_tab == 0 {
                    let spells = read_natural_magic(rom)
                        .map(|(terra, _)| terra)
                        .unwrap_or_default();
                    for (i, &(spell_id, req_lv)) in spells.iter().enumerate().take(8) {
                        let p = if i == self.cursor { ">" } else { " " };
                        let mp = AttackProp::decode(rom, spell_id as usize)
                            .map(|a| a.mp_cost)
                            .unwrap_or(0);
                        let sname = ff6_rom::battle::decode_magic_name(rom, spell_id as usize)
                            .unwrap_or_else(|_| format!("Spell#{spell_id:02}"));
                        draw_bg3_text_box(
                            ppu,
                            2,
                            5 + i * 2,
                            26,
                            &format!("{p}{sname:<8} MP:{mp:02} Lv:{req_lv}"),
                        );
                    }
                } else {
                    let start = (self.cursor / 8) * 8;
                    for (row, eid) in (start..(start + 8).min(ESPER_COUNT)).enumerate() {
                        let p = if eid == self.cursor { ">" } else { " " };
                        let eq = if active_loadout.esper == Some(eid as u8) { "*" } else { " " };
                        let ename = ff6_rom::battle::decode_esper_name(rom, eid)
                            .unwrap_or_else(|_| format!("Esper#{eid:02}"));
                        let bonus = EsperProp::decode(rom, eid)
                            .map(|e| e.level_bonus)
                            .unwrap_or(0);
                        draw_bg3_text_box(
                            ppu,
                            2,
                            5 + row * 2,
                            26,
                            &format!("{p}{eq}{ename:<9} Bonus:{bonus}"),
                        );
                    }
                }
            }

            MenuScreen::Equip => {
                if let Some(m) = active_member {
                    draw_bg3_text_box(
                        ppu,
                        2,
                        2,
                        28,
                        &format!("EQUIP {} ATK:{} DEF:{}", m.name, m.bat_pwr, m.defense),
                    );
                }
                let slots = [
                    ("R-Hand", active_loadout.r_hand),
                    ("L-Hand", active_loadout.l_hand),
                    ("Helmet", active_loadout.helmet),
                    ("Armor ", active_loadout.armor),
                ];
                for (i, (label, item)) in slots.iter().enumerate() {
                    let p = if i == self.cursor { ">" } else { " " };
                    let val = item
                        .map(|id| {
                            ff6_rom::battle::decode_item_name(rom, id as usize)
                                .unwrap_or_else(|_| format!("Item#{id:03}"))
                        })
                        .unwrap_or_else(|| "Empty".to_string());
                    draw_bg3_text_box(ppu, 2, 6 + i * 3, 26, &format!("{p}{label}: {val}"));
                }
            }

            MenuScreen::Relics => {
                let name = active_member.map(|m| m.name.as_str()).unwrap_or("Party");
                draw_bg3_text_box(ppu, 2, 2, 28, &format!("RELICS  {name}"));
                let slots = [
                    ("Relic 1", active_loadout.relic1),
                    ("Relic 2", active_loadout.relic2),
                ];
                for (i, (label, item)) in slots.iter().enumerate() {
                    let p = if i == self.cursor % 2 { ">" } else { " " };
                    let val = item
                        .map(|id| {
                            ff6_rom::battle::decode_item_name(rom, id as usize)
                                .unwrap_or_else(|_| format!("Relic#{id:03}"))
                        })
                        .unwrap_or_else(|| "Empty".to_string());
                    draw_bg3_text_box(ppu, 2, 7 + i * 4, 26, &format!("{p}{label}: {val}"));
                }
            }

            MenuScreen::Status => {
                if let Some(m) = active_member {
                    draw_bg3_text_box(ppu, 2, 2, 28, &format!("STATUS  {} LV{}", m.name, m.level));
                    draw_bg3_text_box(
                        ppu,
                        2,
                        5,
                        28,
                        &format!("HP {}/{}  MP {}/{}", m.hp, m.max_hp, m.mp, m.max_mp),
                    );
                    draw_bg3_text_box(
                        ppu,
                        2,
                        8,
                        28,
                        &format!("VIG:{} SPD:{} STA:{} MAG:{}", m.vigor, m.speed, m.stamina, m.mag_pwr),
                    );
                    draw_bg3_text_box(
                        ppu,
                        2,
                        11,
                        28,
                        &format!("ATK:{} DEF:{} MDF:{}", m.bat_pwr, m.defense, m.mag_def),
                    );
                    draw_bg3_text_box(
                        ppu,
                        2,
                        14,
                        28,
                        &format!("EVD:{} MBL:{} ESPER:{:?}", m.evade, m.mblock, active_loadout.esper),
                    );
                }
            }

            MenuScreen::Config => {
                draw_bg3_text_box(ppu, 2, 2, 24, "CONFIG");
                let rows = [
                    format!(
                        "Battle: {}",
                        if self.config.battle_wait { "Wait" } else { "Active" }
                    ),
                    format!("Bat.Speed: {}", self.config.battle_speed),
                    format!("Msg.Speed: {}", self.config.msg_speed),
                    format!(
                        "Cursor: {}",
                        if self.config.cursor_memory { "Memory" } else { "Reset" }
                    ),
                    format!(
                        "Sound: {}",
                        if self.config.stereo { "Stereo" } else { "Mono" }
                    ),
                    format!("Window: Theme {}", self.config.window_color),
                ];
                for (i, line) in rows.iter().enumerate() {
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 2, 5 + i * 3, 26, &format!("{p}{line}"));
                }
            }

            MenuScreen::Shop { shop_id } => {
                draw_bg3_text_box(ppu, 2, 2, 24, &format!("SHOP #{shop_id}   {gil} GP"));
                for (i, &item_id) in self.shop_items.iter().enumerate() {
                    if item_id == 0xFF {
                        continue;
                    }
                    let price = ItemProp::decode(rom, item_id as usize)
                        .map(|it| it.price)
                        .unwrap_or(50);
                    let item_name = ff6_rom::battle::decode_item_name(rom, item_id as usize)
                        .unwrap_or_else(|_| format!("Item#{item_id}"));
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 2, 5 + i * 2, 26, &format!("{p}{item_name:<13} {price:>5}GP"));
                }
            }

            MenuScreen::Save => {
                draw_bg3_text_box(ppu, 2, 2, 20, "SAVE TO SRAM");
                for i in 0..3 {
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 4, 6 + i * 3, 20, &format!("{p}Slot {}", i + 1));
                }
            }
        }

        if !self.status_message.is_empty() {
            draw_bg3_text_box(ppu, 2, 24, 28, &self.status_message);
        }

        // Real ROM 40x40 (5x5 tile) character portraits (`PortraitGfx` $ED/1D00 + `PortraitPal` $ED/5860) on OBJ
        let mut oam_i = 0usize;
        match self.screen {
            MenuScreen::Main => {
                for (slot, member) in party.iter().enumerate().take(4) {
                    if let Ok(port) = decode_character_portrait(rom, member.char_id) {
                        let pal_base = 128 + slot * 16;
                        ppu.cgram[pal_base..pal_base + 16].copy_from_slice(&port.palette);
                        let tile_base = (slot as u16) * 25;
                        for (t, bytes) in port.tiles_4bpp.iter().enumerate() {
                            ppu.upload_vram_bytes(0x2000 + (tile_base + t as u16) * 16, bytes);
                        }
                        let px = 8i16;
                        let py = 12 + (slot as i16) * 48;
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
                        for (t, bytes) in port.tiles_4bpp.iter().enumerate() {
                            ppu.upload_vram_bytes(0x2000 + (t as u16) * 16, bytes);
                        }
                        for ty in 0..5 {
                            for tx in 0..5 {
                                if oam_i < 128 {
                                    ppu.oam[oam_i] = OamEntry {
                                        x: 204 + (tx as i16) * 8,
                                        y: 12 + (ty as i16) * 8,
                                        tile: (ty * 5 + tx) as u16,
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
