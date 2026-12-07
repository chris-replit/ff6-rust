//! Runs the 65816 interpreter against the SingleStepTests/65816 vectors
//! (https://github.com/SingleStepTests/65816). The vectors are not in the repository; point
//! `SST_65816` at a directory of `xx.n.json` / `xx.e.json` files (truncated files are fine).
use ff6_snes::cpu::{Bus, Cpu};
use std::collections::HashMap;

struct TestBus {
    ram: HashMap<u32, u8>,
    cycles: Vec<(Option<u32>, Option<u8>)>,
}

impl Bus for TestBus {
    fn read(&mut self, addr: u32) -> u8 {
        let v = self.ram.get(&addr).copied();
        self.cycles.push((Some(addr), v));
        v.unwrap_or(0)
    }
    fn write(&mut self, addr: u32, val: u8) {
        self.ram.insert(addr, val);
        self.cycles.push((Some(addr), Some(val)));
    }
    fn idle(&mut self) {
        self.cycles.push((None, None));
    }
}

fn load(path: &std::path::Path) -> Vec<serde_json::Value> {
    let mut text = std::fs::read_to_string(path).unwrap();
    // a truncated download: cut after the last complete test and close the array
    if serde_json::from_str::<serde_json::Value>(&text).is_err() {
        let cut = text
            .rfind("},\n{ \"name\"")
            .expect("at least one complete test");
        text.truncate(cut + 1);
        text.push(']');
    }
    serde_json::from_str(&text).unwrap()
}

fn cpu_from(v: &serde_json::Value) -> Cpu {
    let g = |k: &str| v[k].as_u64().unwrap();
    Cpu {
        a: g("a") as u16,
        x: g("x") as u16,
        y: g("y") as u16,
        s: g("s") as u16,
        d: g("d") as u16,
        pc: g("pc") as u16,
        pbr: g("pbr") as u8,
        dbr: g("dbr") as u8,
        p: g("p") as u8,
        e: g("e") != 0,
        ..Cpu::default()
    }
}

#[test]
fn single_step_vectors() {
    let Ok(dir) = std::env::var("SST_65816") else {
        eprintln!("SST_65816 not set; skipping");
        return;
    };
    let only_native = std::env::var("SST_NATIVE_ONLY").is_ok();
    let mut total = 0usize;
    let mut failed: Vec<(String, usize, usize, String)> = Vec::new();
    for op in 0..256u32 {
        for mode in ["n", "e"] {
            if only_native && mode == "e" {
                continue;
            }
            // STP and WAI never finish in the vectors' sense
            if op == 0xDB || op == 0xCB {
                continue;
            }
            let path = std::path::Path::new(&dir).join(format!("{op:02x}.{mode}.json"));
            if !path.exists() {
                continue;
            }
            let tests = load(&path);
            let mut bad = 0;
            let mut first = String::new();
            for t in &tests {
                let mut cpu = cpu_from(&t["initial"]);
                if cpu.e {
                    // the vectors start emulation-mode tests with a random SH; the real
                    // register is pinned to page 1
                    cpu.s = 0x0100 | (cpu.s & 0xFF);
                }
                let mut bus = TestBus {
                    ram: HashMap::new(),
                    cycles: Vec::new(),
                };
                for e in t["initial"]["ram"].as_array().unwrap() {
                    bus.ram
                        .insert(e[0].as_u64().unwrap() as u32, e[1].as_u64().unwrap() as u8);
                }
                let cyc = t["cycles"].as_array().unwrap();
                let block = op == 0x44 || op == 0x54;
                cpu.step(&mut bus);
                // MVN/MVP: one byte per step here; the vectors run a stretch of the block
                while block && bus.cycles.len() < cyc.len() {
                    cpu.step(&mut bus);
                }
                let want = cpu_from(&t["final"]);
                let mut ok = cpu == want;
                let mut why = if ok {
                    String::new()
                } else {
                    format!("regs got {cpu:?} want {want:?}")
                };
                for e in t["final"]["ram"].as_array().unwrap() {
                    let (a, v) = (e[0].as_u64().unwrap() as u32, e[1].as_u64().unwrap() as u8);
                    if bus.ram.get(&a).copied().unwrap_or(0) != v {
                        ok = false;
                        why = format!("ram {a:06X} got {:?} want {v:02X}", bus.ram.get(&a));
                    }
                }
                if cyc.len() != bus.cycles.len() {
                    ok = false;
                    why = format!("cycles got {} want {}", bus.cycles.len(), cyc.len());
                } else {
                    for (i, (c, got)) in cyc.iter().zip(&bus.cycles).enumerate() {
                        if let (Some(a), Some(want_a)) = (got.0, c[0].as_u64()) {
                            if a != want_a as u32 {
                                ok = false;
                                why = format!("cycle {i} addr got {a:06X} want {want_a:06X}");
                                break;
                            }
                        }
                    }
                }
                if !ok {
                    bad += 1;
                    if first.is_empty() {
                        first = format!("{}: {why}", t["name"]);
                    }
                }
            }
            total += tests.len();
            if bad > 0 {
                failed.push((format!("{op:02x}.{mode}"), bad, tests.len(), first));
            }
        }
    }
    eprintln!(
        "{total} vectors, {} opcode files with failures",
        failed.len()
    );
    for (name, bad, n, first) in &failed {
        let short: String = first.chars().take(260).collect();
        eprintln!("  {name}: {bad}/{n}  {short}");
    }
    assert!(failed.is_empty());
}
