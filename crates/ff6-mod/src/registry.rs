//! Serde-validated namespaced TOML/JSON registries (`namespace:id`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ModError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid namespaced id '{0}' (expected 'namespace:name')")]
    InvalidId(String),
    #[error("Duplicate registry entry '{0}'")]
    DuplicateId(String),
    #[error("Luau runtime error: {0}")]
    Lua(String),
}

pub type Result<T> = std::result::Result<T, ModError>;

pub fn validate_namespaced_id(id: &str) -> Result<()> {
    let Some((ns, name)) = id.split_once(':') else {
        return Err(ModError::InvalidId(id.to_string()));
    };
    if ns.is_empty()
        || name.is_empty()
        || !ns.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(ModError::InvalidId(id.to_string()));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub ruleset: Option<String>,
    #[serde(default)]
    pub entry_script: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbilityScores {
    pub str_score: u8,
    pub dex_score: u8,
    pub con_score: u8,
    pub int_score: u8,
    pub wis_score: u8,
    pub cha_score: u8,
}

impl AbilityScores {
    pub fn modifier(score: u8) -> i32 {
        ((score as i32) - 10).div_euclid(2)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassDef {
    pub id: String,
    pub name: String,
    pub hit_die: u8,
    pub base_ac: u8,
    pub primary_stat: String,
    pub base_stats: AbilityScores,
    #[serde(default)]
    pub spell_slots_l1: u8,
    #[serde(default)]
    pub spell_slots_l2: u8,
    #[serde(default)]
    pub spell_slots_l3: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpellDef {
    pub id: String,
    pub name: String,
    pub slot_level: u8,
    pub dice_count: u8,
    pub dice_sides: u8,
    pub damage_type: String,
    #[serde(default)]
    pub is_heal: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClassRegistryFile {
    #[serde(default)]
    pub classes: Vec<ClassDef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpellRegistryFile {
    #[serde(default)]
    pub spells: Vec<SpellDef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModRegistry {
    pub manifests: BTreeMap<String, ModManifest>,
    pub classes: BTreeMap<String, ClassDef>,
    pub spells: BTreeMap<String, SpellDef>,
}

impl ModRegistry {
    pub fn load_mod_dir(&mut self, dir: impl AsRef<Path>) -> Result<ModManifest> {
        let dir = dir.as_ref();
        let manifest_str = std::fs::read_to_string(dir.join("mod.toml"))?;
        let manifest: ModManifest = toml::from_str(&manifest_str)?;
        validate_namespaced_id(&manifest.id)?;
        self.manifests.insert(manifest.id.clone(), manifest.clone());

        let classes_path = dir.join("classes.toml");
        if classes_path.exists() {
            let txt = std::fs::read_to_string(classes_path)?;
            let file: ClassRegistryFile = toml::from_str(&txt)?;
            for cls in file.classes {
                validate_namespaced_id(&cls.id)?;
                if self.classes.insert(cls.id.clone(), cls.clone()).is_some() {
                    return Err(ModError::DuplicateId(cls.id));
                }
            }
        }

        let spells_path = dir.join("spells.toml");
        if spells_path.exists() {
            let txt = std::fs::read_to_string(spells_path)?;
            let file: SpellRegistryFile = toml::from_str(&txt)?;
            for sp in file.spells {
                validate_namespaced_id(&sp.id)?;
                if self.spells.insert(sp.id.clone(), sp.clone()).is_some() {
                    return Err(ModError::DuplicateId(sp.id));
                }
            }
        }

        Ok(manifest)
    }
}
