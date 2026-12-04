use crate::{Result, Rom, RomError};
use serde::{Deserialize, Serialize};

pub const SPC_UPLOAD_TABLE_ADDR: u32 = 0xC5_0010;
pub const SPC_DEST_TABLE_ADDR: u32 = 0xC5_001C;
pub const NUM_SONGS_ADDR: u32 = 0xC5_3C5E;
pub const SAMPLE_PTRS_ADDR: u32 = 0xC5_3C5F;
pub const SAMPLE_LOOP_ADDR: u32 = 0xC5_3D1C;
pub const SAMPLE_FREQ_ADDR: u32 = 0xC5_3D9A;
pub const SAMPLE_ADSR_ADDR: u32 = 0xC5_3E18;
pub const SONG_PTRS_ADDR: u32 = 0xC5_3E96;
pub const SAMPLE_COUNT: usize = 63;

/// One of the 6 initial SPC700 ROM upload blocks from `$C5/0010` / `$C5/001C`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpcUploadBlock {
    pub index: usize,
    pub src_addr: u32,
    pub spc_dest: u16,
    pub data: Vec<u8>,
}

/// Read the 6 initial SPC700 upload blocks from `$C5/0010` (2-byte lengths precede each block in ROM).
pub fn read_spc_upload_blocks(rom: &Rom) -> Result<[SpcUploadBlock; 6]> {
    let mut blocks = Vec::with_capacity(6);
    for i in 0..6 {
        let src_off = rom.hirom_u16(SPC_UPLOAD_TABLE_ADDR + (i * 2) as u32)? as u32;
        let spc_dest = rom.hirom_u16(SPC_DEST_TABLE_ADDR + (i * 2) as u32)?;
        let src_addr = 0xC5_0000 | src_off;
        let len = rom.hirom_u16(src_addr)? as usize;
        let data = rom.hirom_slice(src_addr + 2, len)?.to_vec();
        blocks.push(SpcUploadBlock {
            index: i,
            src_addr,
            spc_dest,
            data,
        });
    }
    Ok(blocks.try_into().expect("6 upload blocks"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrrSampleMeta {
    pub id: u8,
    pub rom_addr: u32,
    pub loop_offset: u16,
    pub freq_mult: u16,
    pub adsr: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundMetadata {
    pub num_songs: u8,
    pub samples: Vec<BrrSampleMeta>,
    pub song_ptrs: Vec<u32>,
    /// Per-song instrument table: 16 sample IDs (`0` = unused, `1..=63` = 1-based sample index).
    pub song_instruments: Vec<[u16; 16]>,
}

impl SoundMetadata {
    pub fn decode(rom: &Rom) -> Result<Self> {
        let num_songs = rom.hirom_u8(NUM_SONGS_ADDR)?;
        let mut samples = Vec::with_capacity(SAMPLE_COUNT);
        for i in 0..SAMPLE_COUNT {
            let rom_addr = rom.hirom_u24(SAMPLE_PTRS_ADDR + (i * 3) as u32)?;
            let loop_offset = rom.hirom_u16(SAMPLE_LOOP_ADDR + (i * 2) as u32)?;
            let freq_mult = rom.hirom_u16(SAMPLE_FREQ_ADDR + (i * 2) as u32)?;
            let adsr = rom.hirom_u16(SAMPLE_ADSR_ADDR + (i * 2) as u32)?;
            samples.push(BrrSampleMeta {
                id: (i + 1) as u8,
                rom_addr,
                loop_offset,
                freq_mult,
                adsr,
            });
        }

        let mut song_ptrs = Vec::with_capacity(num_songs as usize);
        for i in 0..(num_songs as usize) {
            song_ptrs.push(rom.hirom_u24(SONG_PTRS_ADDR + (i * 3) as u32)?);
        }

        let inst_base = SONG_PTRS_ADDR + (num_songs as u32) * 3;
        let mut song_instruments = Vec::with_capacity(num_songs as usize);
        for i in 0..(num_songs as usize) {
            let b = rom.hirom_slice(inst_base + (i * 32) as u32, 32)?;
            let mut insts = [0u16; 16];
            for k in 0..16 {
                insts[k] = u16::from_le_bytes([b[k * 2], b[k * 2 + 1]]);
            }
            song_instruments.push(insts);
        }

        Ok(Self {
            num_songs,
            samples,
            song_ptrs,
            song_instruments,
        })
    }

    pub fn read_song_data<'a>(&self, rom: &'a Rom, song_id: usize) -> Result<&'a [u8]> {
        if song_id >= self.song_ptrs.len() {
            return Err(RomError::IndexOutOfRange {
                table: "Songs",
                index: song_id,
                count: self.song_ptrs.len(),
            });
        }
        let ptr = self.song_ptrs[song_id];
        let addr = if ptr < 0xC0_0000 { ptr + 0xC0_0000 } else { ptr };
        let len = rom.hirom_u16(addr)? as usize;
        rom.hirom_slice(addr + 2, len)
    }

    pub fn read_sample_brr<'a>(&self, rom: &'a Rom, sample_id_1based: usize) -> Result<&'a [u8]> {
        if sample_id_1based == 0 || sample_id_1based > self.samples.len() {
            return Err(RomError::IndexOutOfRange {
                table: "BrrSamples",
                index: sample_id_1based,
                count: self.samples.len(),
            });
        }
        let ptr = self.samples[sample_id_1based - 1].rom_addr;
        let addr = if ptr < 0xC0_0000 { ptr + 0xC0_0000 } else { ptr };
        let len = rom.hirom_u16(addr)? as usize;
        rom.hirom_slice(addr + 2, len)
    }
}
