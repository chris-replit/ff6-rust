//! Mod audio override hooks and lock-free SPSC audio ring buffer for real-time playback.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Optional mod audio override: lets mods substitute OGG/WAV/procedural stereo streams for any song or SFX ID
/// while leaving un-overridden tracks on the native SPC700 + S-DSP AKAO driver.
pub trait ModAudioOverride: Send + Sync {
    /// Return `true` if the mod handles `song_id` (and fill `out` with interleaved stereo `f32` at 32 kHz).
    fn render_song_override(&mut self, song_id: u8, out: &mut [f32]) -> bool;

    /// Mix any active modded SFX into `out` (interleaved stereo `f32` at 32 kHz).
    fn mix_sfx_overrides(&mut self, _out: &mut [f32]) {}
}

/// Lock-free single-producer, single-consumer ring buffer for audio streaming (power-of-two capacity).
pub struct SpscRingBuffer {
    buf: Box<[UnsafeCell<f32>]>,
    mask: usize,
    head: AtomicUsize, // read index (consumer)
    tail: AtomicUsize, // write index (producer)
}

unsafe impl Send for SpscRingBuffer {}
unsafe impl Sync for SpscRingBuffer {}

impl SpscRingBuffer {
    pub fn new(capacity_pow2: usize) -> Arc<Self> {
        assert!(capacity_pow2.is_power_of_two() && capacity_pow2 >= 2);
        let buf = (0..capacity_pow2)
            .map(|_| UnsafeCell::new(0.0f32))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Arc::new(Self {
            buf,
            mask: capacity_pow2 - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        })
    }

    pub fn capacity(&self) -> usize {
        self.mask
    }

    pub fn available_read(&self) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        tail.wrapping_sub(head) & self.mask
    }

    pub fn available_write(&self) -> usize {
        self.mask - self.available_read()
    }

    /// Producer: push as many samples from `src` as fit without blocking; returns count written.
    pub fn push_slice(&self, src: &[f32]) -> usize {
        let mut tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let free = self.mask - (tail.wrapping_sub(head) & self.mask);
        let n = src.len().min(free);
        for &s in &src[..n] {
            unsafe {
                *self.buf[tail & self.mask].get() = s;
            }
            tail = tail.wrapping_add(1);
        }
        self.tail.store(tail, Ordering::Release);
        n
    }

    /// Consumer: pop as many samples as available into `dst` without blocking; returns count read.
    pub fn pop_slice(&self, dst: &mut [f32]) -> usize {
        let mut head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let avail = tail.wrapping_sub(head) & self.mask;
        let n = dst.len().min(avail);
        for slot in &mut dst[..n] {
            unsafe {
                *slot = *self.buf[head & self.mask].get();
            }
            head = head.wrapping_add(1);
        }
        self.head.store(head, Ordering::Release);
        n
    }
}
