//! Bank `$C3` Menu Suite (Main, Item, Skills/Magic/Espers, Equip, Relics, Status, Config, Save)
//! and Shop UI (`ShopProp` at `$C4/7AC0`) rendered on `SPpu` with Bank `$C3` SFX (`$20..$24`).

use ff6_ppu::{SPpu, LAYER_BG3};
use ff6_rom::{battle::ItemProp, field::ShopProp, Rom};
use serde::{Deserialize, Serialize};

use crate::{
    field::{clear_bg3, draw_bg3_text_box, VRAM_BG3_CHR, VRAM_BG3_MAP},
    input::InputState,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuState {
    pub active: bool,
    pub screen: MenuScreen,
    pub cursor: usize,
    pub shop_items: [u8; 8],
    pub status_message: String,
    pub last_sfx: Option<u8>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            active: false,
            screen: MenuScreen::Main,
            cursor: 0,
            shop_items: [0xFF; 8],
            status_message: String::new(),
            last_sfx: None,
        }
    }
}

impl MenuState {
    pub fn open_main(&mut self) {
        self.active = true;
        self.screen = MenuScreen::Main;
        self.cursor = 0;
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
    ) -> (Option<u8>, Option<usize>) {
        self.last_sfx = None;
        let mut save_slot = None;
        if !self.active {
            return (None, None);
        }

        if input.just_pressed_b() {
            self.last_sfx = Some(0x21);
            if matches!(self.screen, MenuScreen::Main | MenuScreen::Shop { .. }) {
                self.active = false;
            } else {
                self.screen = MenuScreen::Main;
                self.cursor = 0;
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
                            if let Some(slot) = inventory.iter_mut().find(|(id, _)| *id == item_id) {
                                slot.1 = slot.1.saturating_add(1).min(99);
                            } else {
                                inventory.push((item_id, 1));
                            }
                            self.status_message = format!("Bought item #{item_id} for {price} GP");
                            self.last_sfx = Some(0x24);
                        } else {
                            self.status_message = "Not enough GP".to_string();
                            self.last_sfx = Some(0x22);
                        }
                    }
                }
            }
            _ => {
                if input.just_pressed_down() {
                    self.cursor = (self.cursor + 1) % 4;
                    self.last_sfx = Some(0x20);
                } else if input.just_pressed_up() {
                    self.cursor = (self.cursor + 3) % 4;
                    self.last_sfx = Some(0x20);
                }
            }
        }

        (self.last_sfx, save_slot)
    }

    pub fn render(&self, ppu: &mut SPpu, fb: &mut [u8], rom: &Rom, gil: u32, party_names: &[String]) {
        ppu.clear_oam();
        ppu.clear_hdma();
        clear_bg3(ppu);

        ppu.bg_mode = 1;
        ppu.bg3_top_priority = true;
        ppu.tm = LAYER_BG3;
        ppu.brightness = 15;
        ppu.bg[2].map_base = VRAM_BG3_MAP;
        ppu.bg[2].chr_base = VRAM_BG3_CHR;
        ppu.bg[2].hofs = 0;
        ppu.bg[2].vofs = 0;
        if let Ok(wpal) = rom.hirom_slice(0xED_1C00, 32) {
            ppu.cgram[0] = u16::from_le_bytes([wpal[12], wpal[13]]);
            ppu.cgram[1] = u16::from_le_bytes([wpal[10], wpal[11]]);
            ppu.cgram[2] = u16::from_le_bytes([wpal[2], wpal[3]]);
            ppu.cgram[3] = 0x7FFF;
        }

        match self.screen {
            MenuScreen::Main => {
                for (i, label) in MAIN_MENU_ITEMS.iter().enumerate() {
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 22, 2 + i * 2, 9, &format!("{p}{label}"));
                }
                for (i, name) in party_names.iter().enumerate().take(4) {
                    draw_bg3_text_box(ppu, 2, 3 + i * 5, 16, name);
                }
                draw_bg3_text_box(ppu, 22, 22, 9, &format!("{gil} GP"));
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
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 2, 5 + i * 2, 26, &format!("{p}Item#{item_id} {price}GP"));
                }
            }
            MenuScreen::Save => {
                draw_bg3_text_box(ppu, 2, 2, 20, "SAVE TO SRAM");
                for i in 0..3 {
                    let p = if i == self.cursor { ">" } else { " " };
                    draw_bg3_text_box(ppu, 4, 6 + i * 3, 20, &format!("{p}Slot {}", i + 1));
                }
            }
            other => {
                draw_bg3_text_box(ppu, 2, 2, 24, &format!("MENU: {other:?}"));
            }
        }

        if !self.status_message.is_empty() {
            draw_bg3_text_box(ppu, 2, 24, 28, &self.status_message);
        }

        ppu.render_frame(fb);
    }
}
