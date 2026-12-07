//! Runs the SPC700 interpreter against the SingleStepTests/spc700 vectors
//! (https://github.com/SingleStepTests/spc700). Not in the repository; point `SST_SPC700` at
//! a directory of `xx.json` files (truncated files are fine).
use ff6_apu::spc700::Spc700;

fn load(path: &std::path::Path) -> Vec<serde_json::Value> {
    let mut text = std::fs::read_to_string(path).unwrap();
    if serde_json::from_str::<serde_json::Value>(&text).is_err() {
        let cut = text
            .rfind("},{\"name\"")
            .expect("at least one complete test");
        text.truncate(cut + 1);
        text.push(']');
    }
    serde_json::from_str(&text).unwrap()
}

#[test]
fn single_step_vectors() {
    let Ok(dir) = std::env::var("SST_SPC700") else {
        eprintln!("SST_SPC700 not set; skipping");
        return;
    };
    let mut total = 0usize;
    let mut failed = Vec::new();
    for op in 0..256u32 {
        // SLEEP and STOP never finish
        if op == 0xEF || op == 0xFF {
            continue;
        }
        let path = std::path::Path::new(&dir).join(format!("{op:02x}.json"));
        if !path.exists() {
            continue;
        }
        let mut bad = 0;
        let mut n = 0;
        let mut first = String::new();
        for t in &load(&path) {
            let touches_io = |k: &str| {
                t[k]["ram"].as_array().unwrap().iter().any(|e| {
                    let a = e[0].as_u64().unwrap();
                    (0xF0..=0xFF).contains(&a)
                })
            };
            // the vectors treat the I/O page as plain memory
            if touches_io("initial") || touches_io("final") {
                continue;
            }
            n += 1;
            let i = &t["initial"];
            let g = |v: &serde_json::Value, k: &str| v[k].as_u64().unwrap();
            let mut cpu = Spc700::new();
            cpu.ipl_enabled = false;
            cpu.pc = g(i, "pc") as u16;
            cpu.a = g(i, "a") as u8;
            cpu.x = g(i, "x") as u8;
            cpu.y = g(i, "y") as u8;
            cpu.sp = g(i, "sp") as u8;
            cpu.psw = g(i, "psw") as u8;
            for e in i["ram"].as_array().unwrap() {
                cpu.ram[e[0].as_u64().unwrap() as usize] = e[1].as_u64().unwrap() as u8;
            }
            let cycles = cpu.step_instruction() as usize;
            let f = &t["final"];
            let mut why = String::new();
            let got = (cpu.pc, cpu.a, cpu.x, cpu.y, cpu.sp, cpu.psw);
            let want = (
                g(f, "pc") as u16,
                g(f, "a") as u8,
                g(f, "x") as u8,
                g(f, "y") as u8,
                g(f, "sp") as u8,
                g(f, "psw") as u8,
            );
            if got != want {
                why = format!("regs (pc,a,x,y,sp,psw) got {got:X?} want {want:X?}");
            }
            for e in f["ram"].as_array().unwrap() {
                let (a, v) = (
                    e[0].as_u64().unwrap() as usize,
                    e[1].as_u64().unwrap() as u8,
                );
                if cpu.ram[a] != v {
                    why = format!("ram {a:04X} got {:02X} want {v:02X}", cpu.ram[a]);
                }
            }
            let want_cycles = t["cycles"].as_array().unwrap().len();
            if why.is_empty() && cycles != want_cycles {
                why = format!("cycles got {cycles} want {want_cycles}");
            }
            if !why.is_empty() {
                bad += 1;
                if first.is_empty() {
                    first = format!("{}: {why}", t["name"]);
                }
            }
        }
        total += n;
        if bad > 0 {
            failed.push((op, bad, n, first));
        }
    }
    eprintln!("{total} vectors, {} opcodes with failures", failed.len());
    for (op, bad, n, first) in &failed {
        let short: String = first.chars().take(200).collect();
        eprintln!("  {op:02x}: {bad}/{n}  {short}");
    }
    assert!(failed.is_empty());
}
