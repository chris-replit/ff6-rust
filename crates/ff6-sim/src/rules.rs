//! Swappable ruleset traits enabling total-conversion mods (e.g., D&D d20 + spell slots)
//! without modifying `ff6:vanilla` or forking engine code.

use serde::{Deserialize, Serialize};

fn default_battle_cmds() -> [u8; 4] {
    [0, 2, 1, 21] // Fight, Magic, Item, Def
}

fn default_spell_progress() -> Vec<u8> {
    vec![0u8; 54]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatantStats {
    pub name: String,
    pub is_monster: bool,
    pub level: u8,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub vigor: u8,
    pub speed: u8,
    pub stamina: u8,
    pub mag_pwr: u8,
    pub bat_pwr: u8,
    pub defense: u8,
    pub mag_def: u8,
    pub evade: u8,
    pub mblock: u8,
    pub elem_absorb: u8,
    pub elem_null: u8,
    pub elem_weak: u8,
    pub status: u32,
    pub back_row: bool,
    pub is_undead: bool,
    #[serde(default)]
    pub exp: u32,
    #[serde(default = "default_battle_cmds")]
    pub battle_cmds: [u8; 4],
    #[serde(default)]
    pub esper: Option<u8>,
    #[serde(default = "default_spell_progress")]
    pub spell_progress: Vec<u8>,
    #[serde(default)]
    pub morph_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttackContext {
    pub attack_id: u8,
    pub is_magical: bool,
    pub spell_power: u8,
    pub hit_rate: u8,
    pub element: u8,
    pub mp_cost: u8,
    pub is_heal: bool,
    pub ignore_defense: bool,
    pub is_crit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DamageOutcome {
    pub hit: bool,
    pub damage: i32,
    pub healed: bool,
    pub critical: bool,
    pub log_note: String,
}

/// Swappable combat formula trait. `VanillaRuleset` implements exact Bank `$C2` disassembly formulas.
pub trait CombatRuleset: Send + Sync {
    fn id(&self) -> &str;

    /// ATB gauge step per tick (gauge fills at `65536`).
    fn atb_step(&self, speed: u8, haste: bool, slow: bool, is_monster: bool, battle_speed: u8) -> u32;

    /// Compute full damage/hit outcome for an attack.
    fn resolve_attack(
        &self,
        attacker: &CombatantStats,
        defender: &CombatantStats,
        ctx: &AttackContext,
        rng_u8: u8,
    ) -> DamageOutcome;
}

/// Exact Bank `$C2` FF6 Vanilla combat ruleset (`action_1.asm @09d2`, `init_attacker.asm @2ba6/@2b69`).
#[derive(Debug, Default, Clone)]
pub struct VanillaRuleset;

impl VanillaRuleset {
    /// Exact Bank `$C2` ATB step (`action_1.asm @09d2`).
    pub fn calc_atb_step(speed: u8, haste: bool, slow: bool, is_monster: bool, battle_speed: u8) -> u32 {
        let factor: u32 = if haste { 126 } else if slow { 48 } else { 96 };
        let mut spd: u32 = ((speed as u32).wrapping_add(20)) & 0xFF;
        if is_monster {
            let scale = 255i32.saturating_sub((battle_speed as i32) * 24).max(0) as u32;
            spd = (spd * scale) >> 8;
        }
        (spd * factor) >> 4
    }

    /// Exact Bank `$C2` Physical Base Damage (`init_attacker.asm @2ba6`, 65c816 `Mult24`).
    pub fn calc_physical_base(bat_pwr: u8, vigor: u8, level: u8, is_monster: bool) -> u32 {
        let atk = if is_monster { (bat_pwr as u32) * 4 } else { bat_pwr as u32 };
        let vig = if is_monster { vigor as u32 } else { ((vigor as u32) * 2).min(255) };
        let sum = atk + vig;
        let p1 = sum * (level as u32);
        let p2 = ((p1 >> 8) * (level as u32)) & 0xFFFF;
        if is_monster {
            p2
        } else {
            ((((bat_pwr as u32) * 2 + p2) >> 1) + p2) & 0xFFFF
        }
    }

    /// Exact Bank `$C2` Magical Base Damage (`init_attacker.asm @2b69`).
    pub fn calc_magical_base(spell_power: u8, mag_pwr: u8, level: u8, is_monster: bool) -> u32 {
        let sp = spell_power as u32;
        let base = if level >= 1 { sp * 4 } else { sp };
        let mag_stat = if is_monster {
            mag_pwr as u32
        } else {
            ((mag_pwr as u32) + ((mag_pwr as u32) >> 1)).min(255)
        };
        (base + ((sp * mag_stat * (level as u32)) >> 5)) & 0xFFFF
    }
}

impl CombatRuleset for VanillaRuleset {
    fn id(&self) -> &str {
        "ff6:vanilla"
    }

    fn atb_step(&self, speed: u8, haste: bool, slow: bool, is_monster: bool, battle_speed: u8) -> u32 {
        Self::calc_atb_step(speed, haste, slow, is_monster, battle_speed)
    }

    fn resolve_attack(
        &self,
        attacker: &CombatantStats,
        defender: &CombatantStats,
        ctx: &AttackContext,
        rng_u8: u8,
    ) -> DamageOutcome {
        let base = if ctx.is_magical {
            Self::calc_magical_base(ctx.spell_power, attacker.mag_pwr, attacker.level, attacker.is_monster)
        } else {
            Self::calc_physical_base(attacker.bat_pwr, attacker.vigor, attacker.level, attacker.is_monster)
        };

        // Variance: (dmg * (224..255)) / 256 + 1
        let variance = 224 + (rng_u8 as u32 & 31);
        let mut dmg = ((base * variance) >> 8) + 1;

        // Defense reduction unless ignored
        if !ctx.ignore_defense && !ctx.is_heal {
            let def = if ctx.is_magical { defender.mag_def } else { defender.defense } as u32;
            dmg = ((dmg * (255 - def)) >> 8) + 1;
        }

        // Back row physical halving
        if !ctx.is_magical && (attacker.back_row || defender.back_row) {
            dmg = (dmg >> 1).max(1);
        }

        // Critical hit (2x)
        if ctx.is_crit && !ctx.is_magical {
            dmg *= 2;
        }

        // Elemental check
        let mut healed = ctx.is_heal;
        if ctx.element != 0 {
            if (defender.elem_absorb & ctx.element) != 0 {
                healed = true;
            } else if (defender.elem_null & ctx.element) != 0 {
                dmg = 0;
            } else if (defender.elem_weak & ctx.element) != 0 {
                dmg *= 2;
            }
        }
        if defender.is_undead && ctx.is_heal {
            healed = false;
        }

        let capped = dmg.min(9999) as i32;
        DamageOutcome {
            hit: true,
            damage: capped,
            healed,
            critical: ctx.is_crit && !ctx.is_magical,
            log_note: String::new(),
        }
    }
}
