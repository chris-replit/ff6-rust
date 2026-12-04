use crate::{Result, RomError};

const RING_SIZE: usize = 0x800;
const RING_MASK: usize = RING_SIZE - 1;
const INIT_CURSOR: usize = 0x07DE;

/// Decompress FF6 LZSS block.
///
/// Format (verified against `vanilla/ff3.sfc` and `tools/ff6_lzss.py`):
/// - 2-byte little-endian compressed length (includes the 2-byte length header itself)
/// - 2048-byte zero-initialized ring buffer with write cursor starting at `0x07DE`
/// - Flag bytes read LSB-first:
///   - bit `1`: literal byte
///   - bit `0`: 2-byte back-reference `lo, hi` where `pos = lo | ((hi & 0x07) << 8)`
///     and `len = ((hi >> 3) & 0x1F) + 3` (3..=34 bytes).
pub fn decompress(src: &[u8]) -> Result<Vec<u8>> {
    if src.len() < 2 {
        return Err(RomError::Lzss("input shorter than 2-byte header".into()));
    }
    let comp_len = u16::from_le_bytes([src[0], src[1]]) as usize;
    if comp_len < 2 || comp_len > src.len() {
        return Err(RomError::Lzss(format!(
            "invalid compressed length {comp_len} (available {})",
            src.len()
        )));
    }

    let mut ring = [0u8; RING_SIZE];
    let mut write_pos = INIT_CURSOR;
    let mut out = Vec::with_capacity(comp_len * 2);
    let mut idx = 2usize;

    while idx < comp_len {
        let flags = src[idx];
        idx += 1;
        for bit in 0..8 {
            if idx >= comp_len {
                break;
            }
            if (flags & (1 << bit)) != 0 {
                let b = src[idx];
                idx += 1;
                out.push(b);
                ring[write_pos] = b;
                write_pos = (write_pos + 1) & RING_MASK;
            } else {
                if idx + 1 >= comp_len {
                    break;
                }
                let lo = src[idx] as usize;
                let hi = src[idx + 1] as usize;
                idx += 2;
                let mut pos = lo | ((hi & 0x07) << 8);
                let len = ((hi >> 3) & 0x1F) + 3;
                for _ in 0..len {
                    let b = ring[pos];
                    out.push(b);
                    ring[write_pos] = b;
                    pos = (pos + 1) & RING_MASK;
                    write_pos = (write_pos + 1) & RING_MASK;
                }
            }
        }
    }

    Ok(out)
}

/// Compress data into FF6 LZSS format (used for lossless round-trip verification and tooling).
pub fn compress(raw: &[u8]) -> Vec<u8> {
    let mut ring = [0u8; RING_SIZE];
    let mut write_pos = INIT_CURSOR;
    let mut body = Vec::with_capacity(raw.len());
    let mut i = 0usize;

    while i < raw.len() {
        let flag_idx = body.len();
        body.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8 {
            if i >= raw.len() {
                break;
            }
            // Greedy match search in ring buffer
            let max_len = (raw.len() - i).min(34);
            let mut best_len = 0usize;
            let mut best_pos = 0usize;

            if max_len >= 3 {
                for start in 0..RING_SIZE {
                    if ring[start] != raw[i] {
                        continue;
                    }
                    let mut len = 1usize;
                    while len < max_len {
                        let ring_idx = (start + len) & RING_MASK;
                        // Avoid reading unwritten future bytes when match overlaps write_pos
                        if ring_idx == write_pos {
                            break;
                        }
                        if ring[ring_idx] != raw[i + len] {
                            break;
                        }
                        len += 1;
                    }
                    if len > best_len {
                        best_len = len;
                        best_pos = start;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let lo = (best_pos & 0xFF) as u8;
                let hi = (((best_len - 3) as u8) << 3) | (((best_pos >> 8) & 0x07) as u8);
                body.push(lo);
                body.push(hi);
                for k in 0..best_len {
                    ring[write_pos] = raw[i + k];
                    write_pos = (write_pos + 1) & RING_MASK;
                }
                i += best_len;
            } else {
                flags |= 1 << bit;
                let b = raw[i];
                body.push(b);
                ring[write_pos] = b;
                write_pos = (write_pos + 1) & RING_MASK;
                i += 1;
            }
        }
        body[flag_idx] = flags;
    }

    let total_len = (body.len() + 2) as u16;
    let mut out = Vec::with_capacity(body.len() + 2);
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&body);
    out
}
