//! D&D 5e Total-Conversion Ruleset (`dnd5e:overhaul`) implementing `ff6_sim::CombatRuleset`
//! with classes, ability scores, AC, d20 attack rolls (nat 1 miss / nat 20 crit),
//! spell slot tracking, and Luau hook integration, plus FF6-styled BG3 UI primitives.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ff6_ppu::{SPpu, LAYER_BG3};
use ff6_sim::field::{clear_bg3, draw_bg3_text_box, VRAM_BG3_CHR, VRAM_BG3_MAP};
use ff6_sim::rules::{AttackContext, CombatRuleset, CombatantStats, DamageOutcome};
use serde::{Deserialize, Serialize};

use crate::luau::LuauHost;
use crate::registry::{AbilityScores, ClassDef, ModRegistry};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DndCharacterSheet {
    pub class_id: String,
    pub level: u8,
    pub ac: u8,
    pub proficiency_bonus: i32,
    pub stats: AbilityScores,
    pub spell_slots: [u8; 3], // Level 1, 2, 3 remaining slots
    pub max_spell_slots: [u8; 3],
}

impl DndCharacterSheet {
    pub fn from_class(cls: &ClassDef, level: u8) -> Self {
        let dex_mod = AbilityScores::modifier(cls.base_stats.dex_score);
        let ac = (cls.base_ac as i32 + dex_mod).clamp(10, 24) as u8;
        let slots = [cls.spell_slots_l1, cls.spell_slots_l2, cls.spell_slots_l3];
        Self {
            class_id: cls.id.clone(),
            level,
            ac,
            proficiency_bonus: 2 + ((level.saturating_sub(1)) / 4) as i32,
            stats: cls.base_stats.clone(),
            spell_slots: slots,
            max_spell_slots: slots,
        }
    }
}

/// D&D 5e d20 + Spell Slot `CombatRuleset` that plugs cleanly into `Ff6Engine::set_ruleset`.
pub struct Dnd5eRuleset {
    pub registry: ModRegistry,
    pub sheets: Arc<Mutex<BTreeMap<String, DndCharacterSheet>>>,
    pub luau: Arc<Mutex<LuauHost>>,
}

impl Dnd5eRuleset {
    pub fn new(registry: ModRegistry, luau: LuauHost) -> Self {
        let mut sheets = BTreeMap::new();
        if let Some(wizard) = registry.classes.get("dnd5e:wizard") {
            sheets.insert("Terra".to_string(), DndCharacterSheet::from_class(wizard, 3));
        }
        if let Some(fighter) = registry.classes.get("dnd5e:fighter") {
            sheets.insert("Vicks".to_string(), DndCharacterSheet::from_class(fighter, 3));
            sheets.insert("Wedge".to_string(), DndCharacterSheet::from_class(fighter, 3));
        }
        Self {
            registry,
            sheets: Arc::new(Mutex::new(sheets)),
            luau: Arc::new(Mutex::new(luau)),
        }
    }

    /// Export all D&D character sheets & remaining spell slots into `engine.mod_data`.
    pub fn persist_to_mod_data(&self, mod_data: &mut BTreeMap<String, serde_json::Value>) {
        if let Ok(sheets) = self.sheets.lock() {
            if let Ok(val) = serde_json::to_value(&*sheets) {
                mod_data.insert("dnd5e:sheets".to_string(), val);
            }
        }
    }

    /// Restore D&D character sheets & spell slots from `engine.mod_data`.
    pub fn restore_from_mod_data(&self, mod_data: &BTreeMap<String, serde_json::Value>) {
        if let Some(val) = mod_data.get("dnd5e:sheets") {
            if let Ok(restored) = serde_json::from_value::<BTreeMap<String, DndCharacterSheet>>(val.clone()) {
                if let Ok(mut sheets) = self.sheets.lock() {
                    *sheets = restored;
                }
            }
        }
    }
}

impl CombatRuleset for Dnd5eRuleset {
    fn id(&self) -> &str {
        "dnd5e:overhaul"
    }

    fn atb_step(&self, speed: u8, haste: bool, slow: bool, _is_monster: bool, _battle_speed: u8) -> u32 {
        // Initiative-weighted ATB fill rate (DEX/speed driven)
        let mult = if haste { 140 } else if slow { 50 } else { 100 };
        (((speed as u32) + 25) * mult) >> 4
    }

    fn resolve_attack(
        &self,
        attacker: &CombatantStats,
        defender: &CombatantStats,
        ctx: &AttackContext,
        rng_u8: u8,
    ) -> DamageOutcome {
        // Deterministic d20 roll (1..=20) from engine RNG
        let d20 = ((rng_u8 % 20) + 1) as i32;
        let nat_miss = d20 == 1;
        let nat_crit = d20 == 20;

        let mut atk_mod = ((attacker.vigor as i32) - 20) / 4 + 2;
        let mut target_ac = 10 + (defender.defense as i32 / 12);
        let mut slot_note = String::new();

        fn sheet_key(c: &CombatantStats) -> &str {
            match c.char_id {
                0 => "Terra",
                14 => "Wedge",
                15 => "Vicks",
                _ => c.name.as_str(),
            }
        }
        if let Ok(mut sheets) = self.sheets.lock() {
            if let Some(def_sheet) = sheets
                .get(&defender.name)
                .or_else(|| sheets.get(sheet_key(defender)))
            {
                target_ac = def_sheet.ac as i32;
            }
            let atk_key = if sheets.contains_key(&attacker.name) {
                attacker.name.as_str()
            } else {
                sheet_key(attacker)
            };
            if let Some(atk_sheet) = sheets.get_mut(atk_key) {
                let stat_score = if ctx.is_magical {
                    atk_sheet.stats.int_score
                } else {
                    atk_sheet.stats.str_score
                };
                atk_mod = AbilityScores::modifier(stat_score) + atk_sheet.proficiency_bonus;

                // Spend a level-1 spell slot if casting a spell and slots remain
                if ctx.is_magical {
                    if atk_sheet.spell_slots[0] > 0 {
                        atk_sheet.spell_slots[0] -= 1;
                        slot_note = format!(" [L1 slots left: {}]", atk_sheet.spell_slots[0]);
                    } else {
                        slot_note = " [Cantrip]".to_string();
                    }
                }
            }
        }

        let total_roll = d20 + atk_mod;
        let hit = if nat_miss {
            false
        } else if nat_crit {
            true
        } else {
            total_roll >= target_ac
        };

        if !hit && !ctx.is_heal {
            return DamageOutcome {
                hit: false,
                damage: 0,
                healed: false,
                critical: false,
                log_note: format!("d20({d20})+{atk_mod}={total_roll} vs AC {target_ac} MISS{slot_note}"),
            };
        }

        // Roll damage dice (2d8 for spells, 1d8+mod for weapon attacks; doubled on nat 20 crit)
        let die1 = ((rng_u8.rotate_right(3) % 8) + 1) as i32;
        let die2 = ((rng_u8.rotate_left(2) % 8) + 1) as i32;
        let mut raw_dmg = if ctx.is_magical {
            die1 + die2 + atk_mod.max(1)
        } else {
            die1 + atk_mod.max(1)
        };
        if nat_crit {
            raw_dmg *= 2;
        }

        // Run optional sandboxed Luau damage hook!
        if let Ok(luau) = self.luau.lock() {
            raw_dmg = luau.call_damage_hook(raw_dmg, nat_crit, ctx.is_magical);
        }

        DamageOutcome {
            hit: true,
            damage: raw_dmg.clamp(1, 9999),
            healed: ctx.is_heal,
            critical: nat_crit,
            log_note: format!(
                "d20({d20})+{atk_mod}={total_roll} vs AC {target_ac}{}{slot_note}",
                if nat_crit { " CRIT!" } else { " HIT" }
            ),
        }
    }
}

/// FF6-styled UI primitives rendered onto `SPpu` BG3 using real ROM `small_font.en.2bpp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UiPrimitive {
    WindowBox { x: usize, y: usize, w: usize, title: String },
    TextRow { x: usize, y: usize, text: String },
    StatBar { x: usize, y: usize, label: String, current: u32, max: u32 },
}

pub fn render_ui_primitives(ppu: &mut SPpu, fb: &mut [u8], primitives: &[UiPrimitive]) {
    ppu.clear_oam();
    ppu.clear_hdma();
    clear_bg3(ppu);
    ppu.bg_mode = 1;
    ppu.bg3_top_priority = true;
    ppu.tm = LAYER_BG3;
    ppu.brightness = 15;
    ppu.bg[2].map_base = VRAM_BG3_MAP;
    ppu.bg[2].chr_base = VRAM_BG3_CHR;

    for prim in primitives {
        match prim {
            UiPrimitive::WindowBox { x, y, w, title } => {
                draw_bg3_text_box(ppu, *x, *y, *w, title);
            }
            UiPrimitive::TextRow { x, y, text } => {
                draw_bg3_text_box(ppu, *x, *y, 28, text);
            }
            UiPrimitive::StatBar { x, y, label, current, max } => {
                draw_bg3_text_box(ppu, *x, *y, 24, &format!("{label} {current}/{max}"));
            }
        }
    }
    ppu.render_frame(fb);
}

/// Build an FF6-styled D&D 5e character sheet screen from `DndCharacterSheet`.
pub fn build_dnd_sheet_ui(name: &str, sheet: &DndCharacterSheet) -> Vec<UiPrimitive> {
    vec![
        UiPrimitive::WindowBox {
            x: 2,
            y: 2,
            w: 26,
            title: format!("{name} LV{} {}", sheet.level, sheet.class_id),
        },
        UiPrimitive::TextRow {
            x: 2,
            y: 5,
            text: format!("AC:{}  PROF:+{}", sheet.ac, sheet.proficiency_bonus),
        },
        UiPrimitive::TextRow {
            x: 2,
            y: 7,
            text: format!(
                "STR:{} DEX:{} CON:{}",
                sheet.stats.str_score, sheet.stats.dex_score, sheet.stats.con_score
            ),
        },
        UiPrimitive::TextRow {
            x: 2,
            y: 9,
            text: format!(
                "INT:{} WIS:{} CHA:{}",
                sheet.stats.int_score, sheet.stats.wis_score, sheet.stats.cha_score
            ),
        },
        UiPrimitive::StatBar {
            x: 2,
            y: 12,
            label: "L1 SLOTS".into(),
            current: sheet.spell_slots[0] as u32,
            max: sheet.max_spell_slots[0] as u32,
        },
    ]
}
