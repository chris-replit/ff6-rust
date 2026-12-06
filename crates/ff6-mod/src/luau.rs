//! Sandboxed `mlua` Luau scripting host with F5 hot-reload and deterministic combat hooks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use mlua::{Function, Lua, StdLib, VmState};

use crate::registry::{ModError, Result};

const LUAU_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const LUAU_INTERRUPT_BUDGET: usize = 50_000;

pub struct LuauHost {
    lua: Lua,
    interrupt_ticks: Arc<AtomicUsize>,
    script_path: Option<PathBuf>,
    pub reload_count: u32,
}

impl LuauHost {
    fn build_sandboxed_vm() -> Result<(Lua, Arc<AtomicUsize>)> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8;
        let lua = Lua::new_with(libs, mlua::LuaOptions::default())
            .map_err(|e| ModError::Lua(e.to_string()))?;
        // Explicitly strip any host/runtime globals before locking the Luau sandbox
        let g = lua.globals();
        for name in ["io", "os", "debug", "dofile", "loadfile", "require", "collectgarbage"] {
            let _ = g.set(name, mlua::Value::Nil);
        }
        lua.set_memory_limit(LUAU_MEMORY_LIMIT_BYTES)
            .map_err(|e| ModError::Lua(e.to_string()))?;
        let ticks = Arc::new(AtomicUsize::new(0));
        let ticks_cb = Arc::clone(&ticks);
        lua.set_interrupt(move |_| {
            let n = ticks_cb.fetch_add(1, Ordering::Relaxed) + 1;
            if n > LUAU_INTERRUPT_BUDGET {
                Err(mlua::Error::RuntimeError(
                    "Luau script exceeded execution budget".to_string(),
                ))
            } else {
                Ok(VmState::Continue)
            }
        });
        lua.sandbox(true).map_err(|e| ModError::Lua(e.to_string()))?;
        Ok((lua, ticks))
    }

    /// Create a strictly sandboxed Luau VM (no `os`, `io`, `debug`, or filesystem access,
    /// with 16 MiB memory cap and per-call execution-budget interrupt).
    pub fn new_sandboxed() -> Result<Self> {
        let (lua, interrupt_ticks) = Self::build_sandboxed_vm()?;
        Ok(Self {
            lua,
            interrupt_ticks,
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
        self.interrupt_ticks.store(0, Ordering::Relaxed);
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
        let (fresh, ticks) = Self::build_sandboxed_vm()?;
        let src = std::fs::read_to_string(&path)?;
        ticks.store(0, Ordering::Relaxed);
        fresh
            .load(&src)
            .set_name(path.to_string_lossy().as_ref())
            .exec()
            .map_err(|e| ModError::Lua(e.to_string()))?;
        self.lua = fresh;
        self.interrupt_ticks = ticks;
        self.reload_count += 1;
        Ok(())
    }

    /// Invoke optional Luau `on_damage_roll(base_damage, is_crit, is_magical) -> i32` hook.
    pub fn call_damage_hook(&self, base_damage: i32, is_crit: bool, is_magical: bool) -> i32 {
        self.interrupt_ticks.store(0, Ordering::Relaxed);
        let globals = self.lua.globals();
        if let Ok(func) = globals.get::<Function>("on_damage_roll") {
            if let Ok(modified) = func.call::<i32>((base_damage, is_crit, is_magical)) {
                return modified.max(0);
            }
        }
        base_damage
    }

    /// Verify sandbox blocks unsafe globals (`io`, `os`, `debug`, `dofile`, `loadfile`, `require`, `collectgarbage`).
    pub fn verify_sandbox_isolation(&self) -> bool {
        let g = self.lua.globals();
        ["io", "os", "debug", "dofile", "loadfile", "require", "collectgarbage"]
            .iter()
            .all(|name| g.get::<mlua::Value>(*name).map(|v| v.is_nil()).unwrap_or(true))
    }
}
