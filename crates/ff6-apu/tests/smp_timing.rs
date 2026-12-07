//! Checks the instruction core against the reference timing table (`smp_timing.rs`): it must
//! make the same bus accesses in the same order, and an instruction that stops part-way and
//! resumes must end in the same state as one that runs straight through.

use ff6_apu::smp_timing::OP_TIMING;
use ff6_apu::spc700::Spc700;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u8
    }
}

fn setup(op: u8, rng: &mut Rng) -> Box<Spc700> {
    let mut c = Box::new(Spc700::new());
    for b in c.ram.iter_mut() {
        *b = rng.next();
    }
    c.ipl_enabled = false;
    c.a = rng.next();
    c.x = rng.next();
    c.y = rng.next();
    c.sp = rng.next();
    c.psw = rng.next();
    c.pc = 0x0200 + rng.next() as u16;
    c.ram[c.pc as usize] = op;
    c
}

fn state(c: &Spc700) -> (u8, u8, u8, u8, u16, u8, u64, Vec<u8>) {
    (c.a, c.x, c.y, c.sp, c.pc, c.psw, c.cycles, c.ram.to_vec())
}

#[test]
fn access_order_matches_reference_table() {
    let mut rng = Rng(1);
    let mut bad = Vec::new();
    for op in 0..=255u8 {
        for _ in 0..40 {
            let mut c = setup(op, &mut rng);
            c.kinds = Some(String::new());
            c.clock = -1000;
            c.step_timed();
            let got = c.kinds.take().unwrap();
            let want = format!("p{}", OP_TIMING[op as usize].kinds);
            if got != want {
                bad.push(format!("{op:02X}: core {got} table {want}"));
                break;
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} opcodes differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn stopping_part_way_changes_nothing() {
    let mut rng = Rng(2);
    for op in 0..=255u8 {
        if OP_TIMING[op as usize].stop_before == 0 {
            continue;
        }
        for _ in 0..200 {
            let seed = rng.0;
            let mut a = setup(op, &mut Rng(seed));
            a.clock = -1000;
            a.step_timed();
            let mut b = setup(op, &mut Rng(seed));
            let mut passes = 0;
            loop {
                b.clock = -1;
                b.step_timed();
                passes += 1;
                if !b.mid_instruction() {
                    break;
                }
            }
            assert!(passes > 1, "{op:02X} never stopped");
            assert!(
                state(&a) == state(&b),
                "{op:02X}: stopping changed the result"
            );
            rng.next();
        }
    }
}
