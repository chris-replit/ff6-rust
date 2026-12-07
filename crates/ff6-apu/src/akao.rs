//! FF6 AKAO Sound Driver Host (`$C5/0010` 6-block upload, per-song ARAM layout, `$2140–$2143` command protocol).

use crate::spc700::Spc700;
use ff6_rom::sound::{SoundMetadata, SpcUploadBlock, read_spc_upload_blocks};
use ff6_rom::{Result, Rom};

pub const SPC_SONG_SEQ_DEST: u16 = 0x1C00;
pub const SPC_SFX_SCRIPT_DEST: u16 = 0x2C00;
pub const SPC_SONG_BRR_START: u16 = 0x4C00;
pub const SPC_SONG_BRR_CAP: u16 = 0xFFC0;
pub const SPC_SONG_DIR_DEST: u16 = 0x1B80;
pub const SPC_SONG_FREQ_DEST: u16 = 0x1A40;
pub const SPC_SONG_ADSR_DEST: u16 = 0x1AC0;

/// Recorded audio command for deterministic timeline verification in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioCommandLog {
    Boot,
    PlaySong { song_id: u8, volume: u8 },
    PlaySfx { sfx_id: u8, pan: u8, volume: u8 },
    PlayMenuSfx { cmd: u8 },
    StopSong,
}

pub struct Ff6Apu {
    pub spc: Spc700,
    pub blocks: [SpcUploadBlock; 6],
    pub meta: SoundMetadata,
    pub current_song: Option<u8>,
    pub sfx_region_dirty: bool,
    pub log: Vec<AudioCommandLog>,
}

impl Ff6Apu {
    /// Initialize from `vanilla/ff3.sfc`: reads the 6 `$C5/0010` upload blocks & sound metadata, then boots SPC700.
    pub fn from_rom(rom: &Rom) -> Result<Self> {
        let blocks = read_spc_upload_blocks(rom)?;
        let meta = SoundMetadata::decode(rom)?;
        let mut apu = Self {
            spc: Spc700::new(),
            blocks,
            meta,
            current_song: None,
            sfx_region_dirty: false,
            log: Vec::new(),
        };
        apu.boot();
        Ok(apu)
    }

    /// Cleanly reset SPC700 + S-DSP + ARAM, upload all 6 `$C5/0010` blocks, and start the AKAO driver at `$0200`.
    pub fn boot(&mut self) {
        self.spc.reset();
        for blk in &self.blocks {
            let dst = blk.spc_dest as usize;
            let end = (dst + blk.data.len()).min(self.spc.ram.len());
            self.spc.ram[dst..end].copy_from_slice(&blk.data[..end - dst]);
        }
        self.spc.boot_at(0x0200);
        self.sfx_region_dirty = false;
        self.current_song = None;
        self.log.push(AudioCommandLog::Boot);

        // Run driver initialization until AKAO finishes its echo-clear wait and unmutes FLG ($6C bit 6/7 = 0)
        for _ in 0..200_000 {
            self.spc.step_sample();
            if (self.spc.dsp.regs[0x6C] & 0xC0) == 0 {
                break;
            }
        }
    }

    /// Send a 4-port command (`$2140–$2143` -> SPC `$F4–$F7`) and step until acknowledged (or bounded timeout).
    pub fn send_cmd(&mut self, p0: u8, p1: u8, p2: u8, p3: u8, clear_after: bool) {
        self.spc.write_cpu_port(1, p1);
        self.spc.write_cpu_port(2, p2);
        self.spc.write_cpu_port(3, p3);
        self.spc.write_cpu_port(0, p0);

        for _ in 0..4096 {
            self.spc.step_sample();
            if self.spc.read_cpu_port(0) == p0 {
                break;
            }
        }

        if clear_after {
            self.spc.write_cpu_port(0, 0x00);
            self.spc.write_cpu_port(1, 0x00);
            self.spc.write_cpu_port(2, 0x00);
            self.spc.write_cpu_port(3, 0x00);
            for _ in 0..1024 {
                self.spc.step_sample();
                if self.spc.read_cpu_port(0) == 0x00 {
                    break;
                }
            }
        }
    }

    /// Upload and start an FF6 song (`0..num_songs`) using the exact per-song ARAM layout & handshake.
    pub fn play_song(&mut self, rom: &Rom, song_id: u8, volume: u8) -> Result<()> {
        let sid = song_id as usize;
        let seq = self.meta.read_song_data(rom, sid)?;
        let insts = self.meta.song_instruments[sid];

        // Clean boot resets echo buffer & voices before song switch
        self.boot();

        // Upload song sequence to $1C00 (mark $2C00 dirty if seq >= 0x1000)
        let seq_dst = SPC_SONG_SEQ_DEST as usize;
        let seq_end = (seq_dst + seq.len()).min(self.spc.ram.len());
        self.spc.ram[seq_dst..seq_end].copy_from_slice(&seq[..seq_end - seq_dst]);
        self.sfx_region_dirty = seq.len() >= 0x1000;

        // Upload up to 16 BRR instruments starting at $4C00 (capped at $FFC0)
        let mut cursor = SPC_SONG_BRR_START as usize;
        for (slot, &sample_id) in insts.iter().enumerate() {
            let dir_off = (SPC_SONG_DIR_DEST as usize) + slot * 4;
            let freq_off = (SPC_SONG_FREQ_DEST as usize) + slot * 2;
            let adsr_off = (SPC_SONG_ADSR_DEST as usize) + slot * 2;

            if sample_id == 0 || (sample_id as usize) > self.meta.samples.len() {
                self.spc.ram[dir_off..dir_off + 4].fill(0);
                self.spc.ram[freq_off..freq_off + 2].fill(0);
                self.spc.ram[adsr_off..adsr_off + 2].fill(0);
                continue;
            }

            let meta = &self.meta.samples[(sample_id - 1) as usize];
            let brr = self.meta.read_sample_brr(rom, sample_id as usize)?;
            if cursor + brr.len() <= (SPC_SONG_BRR_CAP as usize) {
                let start_addr = cursor as u16;
                let loop_addr = start_addr.wrapping_add(meta.loop_offset);
                self.spc.ram[cursor..cursor + brr.len()].copy_from_slice(brr);
                cursor += brr.len();

                self.spc.ram[dir_off..dir_off + 2].copy_from_slice(&start_addr.to_le_bytes());
                self.spc.ram[dir_off + 2..dir_off + 4].copy_from_slice(&loop_addr.to_le_bytes());
                self.spc.ram[freq_off..freq_off + 2].copy_from_slice(&meta.freq_mult.to_le_bytes());
                self.spc.ram[adsr_off..adsr_off + 2].copy_from_slice(&meta.adsr.to_le_bytes());
            }
        }

        // FF6 song load handshake: sendCmd(0x10, songId, volume, 0x00, false) -> sendCmd(0xF0, 0xF0, 0, 0, true)
        self.send_cmd(0x10, song_id, volume, 0x00, false);
        self.send_cmd(0xF0, 0xF0, 0x00, 0x00, true);
        self.current_song = Some(song_id);
        self.log.push(AudioCommandLog::PlaySong { song_id, volume });
        Ok(())
    }

    /// Reload `$2C00` SFX scripts if a large song (`>= 0x1000` bytes) overwrote them.
    fn ensure_sfx_region(&mut self) {
        if self.sfx_region_dirty {
            let blk = &self.blocks[1];
            let dst = blk.spc_dest as usize;
            let end = (dst + blk.data.len()).min(self.spc.ram.len());
            self.spc.ram[dst..end].copy_from_slice(&blk.data[..end - dst]);
            self.sfx_region_dirty = false;
        }
    }

    /// Bank `$C2` battle/field SFX (`0x00..=0xFF`): `sendCmd(0x18, sfxId, pan, volume, true)`.
    pub fn play_sfx(&mut self, sfx_id: u8, pan: u8, volume: u8) {
        self.ensure_sfx_region();
        self.send_cmd(0x18, sfx_id, pan, volume, true);
        self.log.push(AudioCommandLog::PlaySfx {
            sfx_id,
            pan,
            volume,
        });
    }

    /// Bank `$C3` menu SFX: direct Port 0 command `$20..=$24` (cursor `$20`, confirm `$21`, buzz `$22`, chime `$23`, cancel `$24`).
    pub fn play_menu_sfx(&mut self, cmd: u8) {
        self.ensure_sfx_region();
        self.send_cmd(cmd, 0x00, 0x00, 0x00, true);
        self.log.push(AudioCommandLog::PlayMenuSfx { cmd });
    }

    pub fn stop_song(&mut self) {
        self.send_cmd(0xF0, 0x00, 0x00, 0x00, true);
        self.current_song = None;
        self.log.push(AudioCommandLog::StopSong);
    }

    /// Render `frames` stereo 32 kHz PCM samples (`i16`, interleaved L/R).
    pub fn render_i16(&mut self, out: &mut [i16]) {
        for chunk in out.chunks_exact_mut(2) {
            let (l, r) = self.spc.step_sample();
            chunk[0] = l;
            chunk[1] = r;
        }
    }

    /// Render `frames` stereo 32 kHz PCM samples (`f32` in `[-1.0, 1.0]`, interleaved L/R).
    pub fn render_f32(&mut self, out: &mut [f32]) {
        for chunk in out.chunks_exact_mut(2) {
            let (l, r) = self.spc.step_sample();
            chunk[0] = (l as f32) / 32768.0;
            chunk[1] = (r as f32) / 32768.0;
        }
    }

    /// Render stereo 32 kHz PCM samples with optional `ModAudioOverride` hooks for custom BGM and SFX mixing.
    pub fn render_f32_with_override(
        &mut self,
        out: &mut [f32],
        override_hook: Option<&mut dyn crate::ModAudioOverride>,
    ) {
        if let Some(hook) = override_hook {
            let overridden = self
                .current_song
                .map(|song_id| hook.render_song_override(song_id, out))
                .unwrap_or(false);
            if !overridden {
                self.render_f32(out);
            }
            hook.mix_sfx_overrides(out);
        } else {
            self.render_f32(out);
        }
    }
}
