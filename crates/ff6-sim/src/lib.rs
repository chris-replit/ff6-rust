//! `ff6-sim` — Deterministic 60 FPS Final Fantasy VI simulation engine.

pub mod battle;
pub mod dialog;
pub mod engine;
pub mod event_vm;
pub mod field;
pub mod input;
pub mod menu;
pub mod rules;

pub use battle::{BattleOutcome, BattleState};
pub use dialog::Dialog;
pub use engine::{EngineSnapshot, Ff6Engine, GameMode, TimelineEvent};
pub use event_vm::{decode_dialog, EventVm, VmEffect, NEW_GAME_EVENT_OFFSET};
pub use field::{FieldState, Mode7MarchState, WorldMapState};
pub use input::{InputState, Joypad};
pub use menu::{MenuScreen, MenuState};
pub use rules::{AttackContext, CombatRuleset, CombatantStats, DamageOutcome, VanillaRuleset};
