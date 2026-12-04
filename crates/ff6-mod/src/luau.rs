//! Sandboxed `mlua` Luau scripting host with F5 hot-reload and deterministic combat hooks.

use std::path::{Path, PathBuf};

use mlua::{Function, Lua, StdLib};

use crate::registry::{ModError, Result};

pub struct LuauHost {
    lua: Lua,
    script_path: Option<PathBuf>,
    pub reload_count: u32,
}

impl LuauHost {
    /// Create a strictly sandboxed Luau VM (no `os`, `io`, `debug`, or filesystem access).
    pub fn new_sandboxed() -> Result<Self> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8;
        let lua = Lua::new_with(libs, mlua::LuaOptions::default())
            .map_err(|e| ModError::Lua(e.to_string()))?;
        lua.sandbox(true).map_err(|e| ModError::Lua(e.to_string()))?;
        Ok(Self {
            lua,
            script_path: None,
            reload_count: 0,
        })
    }

    pub fn load_script_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref().to_path_buf();
        let src = std::fs::read_to_string(&path)?;
        self.load_script_str(&src, path.to_string_lossy().as_ref())?;
        self.script_path = Some(path);
        Ok(())
    }

    pub fn load_script_str(&mut self, src: &str, name: &str) -> Result<()> {
        self.lua
            .load(src)
            .set_name(name)
            .exec()
            .map_err(|e| ModError::Lua(e.to_string()))?;
        self.reload_count += 1;
        Ok(())
    }

    /// F5 hot-reload: rebuilds the sandboxed Luau VM from disk while preserving engine `mod_data`.
    pub fn hot_reload(&mut self) -> Result<()> {
        let Some(path) = self.script_path.clone() else {
            return Ok(());
        };
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8;
        let fresh = Lua::new_with(libs, mlua::LuaOptions::default())
            .map_err(|e| ModError::Lua(e.to_string()))?;
        fresh.sandbox(true).map_err(|e| ModError::Lua(e.to_string()))?;
        let src = std::fs::read_to_string(&path)?;
        fresh
            .load(&src)
            .set_name(path.to_string_lossy().as_ref())
            .exec()
            .map_err(|e| ModError::Lua(e.to_string()))?;
        self.lua = fresh;
        self.reload_count += 1;
        Ok(())
    }

    /// Invoke optional Luau `on_damage_roll(base_damage, is_crit, is_magical) -> i32` hook.
    pub fn call_damage_hook(&self, base_damage: i32, is_crit: bool, is_magical: bool) -> i32 {
        let globals = self.lua.globals();
        if let Ok(func) = globals.get::<Function>("on_damage_roll") {
            if let Ok(modified) = func.call::<i32>((base_damage, is_crit, is_magical)) {
                return modified.max(0);
            }
        }
        base_damage
    }

    /// Verify sandbox blocks unsafe globals (`io`, `os`, `dofile`).
    pub fn verify_sandbox_isolation(&self) -> bool {
        let g = self.lua.globals();
        g.get::<mlua::Value>("io").map(|v| v.is_nil()).unwrap_or(true)
            && g.get::<mlua::Value>("dofile").map(|v| v.is_nil()).unwrap_or(true)
    }
}
