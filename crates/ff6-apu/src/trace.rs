//! Diagnostic instruction trace shared by the audio processor and the machine that hosts it,
//! used to line execution up against the reference emulator. Off unless a file is set.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static OUT: Mutex<Option<BufWriter<File>>> = Mutex::new(None);

/// Start tracing to `path`, or stop (and flush) when `None`.
pub fn set(path: Option<&str>) {
    let mut out = OUT.lock().unwrap();
    *out = path.and_then(|p| File::create(p).ok()).map(BufWriter::new);
    ON.store(out.is_some(), Ordering::Relaxed);
}

#[inline]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn line(args: std::fmt::Arguments) {
    if let Some(w) = OUT.lock().unwrap().as_mut() {
        let _ = w.write_fmt(args);
        let _ = w.write_all(b"\n");
    }
}
