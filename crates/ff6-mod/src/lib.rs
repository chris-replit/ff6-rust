//! `ff6-mod` — Data-driven namespaced registries, sandboxed Luau scripting with F5 hot-reload,
//! swappable D&D 5e ruleset vertical slice, and FF6-styled BG3 UI primitives.

pub mod dnd5e;
pub mod luau;
pub mod registry;

pub use dnd5e::{build_dnd_sheet_ui, render_ui_primitives, Dnd5eRuleset, DndCharacterSheet, UiPrimitive};
pub use luau::LuauHost;
pub use registry::{
    validate_namespaced_id, AbilityScores, ClassDef, ModError, ModManifest, ModRegistry, SpellDef,
};
