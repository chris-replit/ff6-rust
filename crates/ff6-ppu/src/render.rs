use crate::registers::*;
use ff6_rom::codec::gfx::bgr555_to_rgba;
use ff6_rom::field::MapParallax;

/// Full 256×224 scanline SNES S-PPU model.
pub struct SPpu {
    /// 64 KiB VRAM stored as 32,768 16-bit words (matching SNES word addressing).
    pub vram: Vec<u16>,
    /// 256-entry BGR555 CGRAM palette RAM.
    pub cgram: [u16; 256],
    /// 128 OAM sprites.
    pub oam: [OamEntry; 128],
    /// OAM base address in VRAM words for tile index 0 (`OBSEL` `$2101`).
    pub obj_chr_base: u16,
    /// Small/large sprite sizes in pixels (default `8, 16`).
    pub obj_small_size: u8,
    pub obj_large_size: u8,
    /// Screen mode (`0`, `1`, `3`, `7`).
    pub bg_mode: u8,
    /// Mode 1 BG3 top-priority flag (`$2105` bit 3).
    pub bg3_top_priority: bool,
    /// `$2100` INIDISP: forced blank (bit 7) + brightness `0..=15`.
    pub forced_blank: bool,
    pub brightness: u8,
    /// Main screen (`$212C` TM) & Sub screen (`$212D` TS) layer masks.
    pub tm: u8,
    pub ts: u8,
    pub bg: [BgLayerConfig; 4],
    pub mode7: Mode7State,
    pub color_math: ColorMathState,
    pub mosaic: MosaicState,
    /// Per-scanline HDMA override table (`224` scanlines).
    pub hdma: Vec<ScanlineHdma>,
}

impl Default for SPpu {
    fn default() -> Self {
        Self::new()
    }
}

impl SPpu {
    pub fn new() -> Self {
        Self {
            vram: vec![0u16; 32768],
            cgram: [0u16; 256],
            oam: [OamEntry::default(); 128],
            obj_chr_base: 0,
            obj_small_size: 8,
            obj_large_size: 16,
            bg_mode: 1,
            bg3_top_priority: true,
            forced_blank: false,
            brightness: 15,
            tm: LAYER_BG1 | LAYER_BG2 | LAYER_BG3 | LAYER_OBJ,
            ts: 0,
            bg: [BgLayerConfig::default(); 4],
            mode7: Mode7State::default(),
            color_math: ColorMathState::default(),
            mosaic: MosaicState::default(),
            hdma: vec![ScanlineHdma::default(); SCREEN_HEIGHT],
        }
    }

    pub fn clear_hdma(&mut self) {
        for h in &mut self.hdma {
            *h = ScanlineHdma::default();
        }
    }

    pub fn clear_oam(&mut self) {
        for s in &mut self.oam {
            *s = OamEntry::default();
        }
    }

    /// Write raw bytes into VRAM starting at `word_addr` (little-endian 16-bit words).
    pub fn upload_vram_bytes(&mut self, word_addr: u16, bytes: &[u8]) {
        let mut w = word_addr as usize;
        for chunk in bytes.chunks_exact(2) {
            if w >= self.vram.len() {
                break;
            }
            self.vram[w] = u16::from_le_bytes([chunk[0], chunk[1]]);
            w += 1;
        }
    }

    /// Write BGR555 palette bytes into CGRAM starting at color index `start_color`.
    pub fn upload_cgram_bytes(&mut self, start_color: usize, bytes: &[u8]) {
        for (i, chunk) in bytes.chunks_exact(2).enumerate() {
            let idx = start_color + i;
            if idx >= 256 {
                break;
            }
            self.cgram[idx] = u16::from_le_bytes([chunk[0], chunk[1]]) & 0x7FFF;
        }
    }

    /// Set a Mode 7 tilemap byte (low byte of VRAM word `0..16384`) or pixel byte (high byte).
    pub fn set_mode7_tilemap(&mut self, tile_x: usize, tile_y: usize, tile_id: u8) {
        let idx = ((tile_y & 127) << 7) | (tile_x & 127);
        self.vram[idx] = (self.vram[idx] & 0xFF00) | (tile_id as u16);
    }

    pub fn set_mode7_pixel(&mut self, tile_id: u8, px: usize, py: usize, color_idx: u8) {
        let idx = ((tile_id as usize) << 6) | ((py & 7) << 3) | (px & 7);
        self.vram[idx] = (self.vram[idx] & 0x00FF) | ((color_idx as u16) << 8);
    }

    /// Apply `map_parallax.bin` scroll multipliers (`1/16` fixed-point) and auto-scroll speeds to BG2 & BG3.
    pub fn apply_map_parallax(
        &mut self,
        cam_x: i32,
        cam_y: i32,
        parallax: &MapParallax,
        bg2_shift: [i8; 2],
        bg3_shift: [i8; 2],
        frame: i32,
    ) {
        self.bg[0].hofs = cam_x;
        self.bg[0].vofs = cam_y;
        self.bg[1].hofs = ((cam_x * parallax.bg2_mult_x as i32) >> 4)
            + (bg2_shift[0] as i32) * 16
            + ((parallax.bg2_speed_x as i32 * frame) >> 2);
        self.bg[1].vofs = ((cam_y * parallax.bg2_mult_y as i32) >> 4)
            + (bg2_shift[1] as i32) * 16
            + ((parallax.bg2_speed_y as i32 * frame) >> 2);
        self.bg[2].hofs = ((cam_x * parallax.bg3_mult_x as i32) >> 4)
            + (bg3_shift[0] as i32) * 16
            + ((parallax.bg3_speed_x as i32 * frame) >> 2);
        self.bg[2].vofs = ((cam_y * parallax.bg3_mult_y as i32) >> 4)
            + (bg3_shift[1] as i32) * 16
            + ((parallax.bg3_speed_y as i32 * frame) >> 2);
    }

    /// Compute camera position with independent per-axis wrapping/clamping (`width == 0` wraps X, `height == 0` wraps Y).
    pub fn clamp_camera_per_axis(
        cam_x: i32,
        cam_y: i32,
        map_width_tiles: u8,
        map_height_tiles: u8,
    ) -> (i32, i32) {
        let out_x = if map_width_tiles == 0 {
            cam_x
        } else {
            let max_x = ((map_width_tiles as i32) * 16 - SCREEN_WIDTH as i32).max(0);
            cam_x.clamp(0, max_x)
        };
        let out_y = if map_height_tiles == 0 {
            cam_y
        } else {
            let max_y = ((map_height_tiles as i32) * 16 - SCREEN_HEIGHT as i32).max(0);
            cam_y.clamp(0, max_y)
        };
        (out_x, out_y)
    }

    /// Render a full 256×224 RGBA8888 frame scanline-by-scanline.
    pub fn render_frame(&self, fb: &mut [u8]) {
        assert!(fb.len() >= FRAMEBUFFER_LEN);
        if self.forced_blank || self.brightness == 0 {
            for px in fb[..FRAMEBUFFER_LEN].chunks_exact_mut(4) {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
                px[3] = 255;
            }
            return;
        }

        for y in 0..SCREEN_HEIGHT {
            self.render_scanline(y, &mut fb[y * SCREEN_WIDTH * 4..(y + 1) * SCREEN_WIDTH * 4]);
        }
    }

    fn render_scanline(&self, y: usize, row: &mut [u8]) {
        let hdma = &self.hdma[y];
        let bright = hdma.brightness.unwrap_or(self.brightness).min(15) as u32;
        if bright == 0 {
            for px in row.chunks_exact_mut(4) {
                px.copy_from_slice(&[0, 0, 0, 255]);
            }
            return;
        }

        let backdrop_rgb = bgr555_to_rgba(self.cgram[0]);
        let fixed_rgb = if let Some((r, g, b)) = hdma.fixed_color {
            [
                ((r as u16) * 255 / 31) as u8,
                ((g as u16) * 255 / 31) as u8,
                ((b as u16) * 255 / 31) as u8,
            ]
        } else {
            [
                ((self.color_math.fixed_r as u16) * 255 / 31) as u8,
                ((self.color_math.fixed_g as u16) * 255 / 31) as u8,
                ((self.color_math.fixed_b as u16) * 255 / 31) as u8,
            ]
        };

        // Sample OAM sprites for this scanline once (color_idx, priority)
        let mut obj_line = [(0u8, 0u8); SCREEN_WIDTH];
        self.sample_oam_scanline(y, &mut obj_line);

        let m7 = hdma.mode7.unwrap_or(self.mode7);

        for x in 0..SCREEN_WIDTH {
            if let Some((wl, wr)) = hdma.window_clip {
                if (x as u8) < wl || (x as u8) > wr {
                    let off = x * 4;
                    row[off] = 0;
                    row[off + 1] = 0;
                    row[off + 2] = 0;
                    row[off + 3] = 255;
                    continue;
                }
            }

            let (main_rgb, main_layer) = self.resolve_pixel(x, y, self.tm, hdma, &m7, &obj_line, backdrop_rgb);
            let mut r = main_rgb[0] as i32;
            let mut g = main_rgb[1] as i32;
            let mut b = main_rgb[2] as i32;

            // Color Math ($2130 / $2131 / $2132)
            if (self.color_math.enable_mask & main_layer) != 0 {
                let sub = if self.color_math.add_subscreen && self.ts != 0 {
                    let (sub_rgb, _) = self.resolve_pixel(x, y, self.ts, hdma, &m7, &obj_line, [fixed_rgb[0], fixed_rgb[1], fixed_rgb[2], 255]);
                    [sub_rgb[0] as i32, sub_rgb[1] as i32, sub_rgb[2] as i32]
                } else {
                    [fixed_rgb[0] as i32, fixed_rgb[1] as i32, fixed_rgb[2] as i32]
                };

                if self.color_math.subtract {
                    r -= sub[0];
                    g -= sub[1];
                    b -= sub[2];
                } else {
                    r += sub[0];
                    g += sub[1];
                    b += sub[2];
                }
                if self.color_math.half {
                    r >>= 1;
                    g >>= 1;
                    b >>= 1;
                }
                r = r.clamp(0, 255);
                g = g.clamp(0, 255);
                b = b.clamp(0, 255);
            }

            // Master Brightness ($2100)
            if bright < 15 {
                r = (r * bright as i32) / 15;
                g = (g * bright as i32) / 15;
                b = (b * bright as i32) / 15;
            }

            let off = x * 4;
            row[off] = r as u8;
            row[off + 1] = g as u8;
            row[off + 2] = b as u8;
            row[off + 3] = 255;
        }
    }

    #[inline]
    fn cgram_rgba(&self, idx: u8, hdma: &ScanlineHdma) -> [u8; 4] {
        let color = if let Some((hi, hc)) = hdma.cgram_write {
            if hi == idx { hc } else { self.cgram[idx as usize] }
        } else {
            self.cgram[idx as usize]
        };
        bgr555_to_rgba(color)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_pixel(
        &self,
        x: usize,
        y: usize,
        layer_mask: u8,
        hdma: &ScanlineHdma,
        m7: &Mode7State,
        obj_line: &[(u8, u8); SCREEN_WIDTH],
        backdrop: [u8; 4],
    ) -> ([u8; 4], u8) {
        let eff_mode = hdma.bg_mode.unwrap_or(self.bg_mode);
        if eff_mode == 7 {
            // Mode 7: BG1 affine + OBJ
            let (obj_c, obj_p) = if (layer_mask & LAYER_OBJ) != 0 {
                obj_line[x]
            } else {
                (0, 0)
            };
            if obj_c != 0 && obj_p >= 2 {
                return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
            }
            if (layer_mask & LAYER_BG1) != 0 {
                if let Some(c) = self.sample_mode7_pixel(x, y, m7) {
                    return (self.cgram_rgba(c, hdma), LAYER_BG1);
                }
            }
            if obj_c != 0 {
                return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
            }
            return (backdrop, 0x20);
        }

        // Sample enabled BG layers: returns Option<(cgram_idx, tile_priority)>
        let bg1 = if (layer_mask & LAYER_BG1) != 0 {
            self.sample_bg_pixel(0, x, y, 4, hdma)
        } else {
            None
        };
        let bg2 = if (layer_mask & LAYER_BG2) != 0 {
            self.sample_bg_pixel(1, x, y, 4, hdma)
        } else {
            None
        };
        let bg3 = if (layer_mask & LAYER_BG3) != 0 {
            self.sample_bg_pixel(2, x, y, 2, hdma)
        } else {
            None
        };
        let (obj_c, obj_p) = if (layer_mask & LAYER_OBJ) != 0 {
            obj_line[x]
        } else {
            (0, 0)
        };

        // Exact SNES Mode 1 priority order (highest to lowest):
        // 1. BG3 prio 1 (when bg3_top_priority is set)
        if self.bg3_top_priority {
            if let Some((c, true)) = bg3 {
                return (self.cgram_rgba(c, hdma), LAYER_BG3);
            }
        }
        // 2. OBJ prio 3
        if obj_c != 0 && obj_p == 3 {
            return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
        }
        // 3. BG1 prio 1
        if let Some((c, true)) = bg1 {
            return (self.cgram_rgba(c, hdma), LAYER_BG1);
        }
        // 4. BG2 prio 1
        if let Some((c, true)) = bg2 {
            return (self.cgram_rgba(c, hdma), LAYER_BG2);
        }
        // 5. OBJ prio 2
        if obj_c != 0 && obj_p == 2 {
            return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
        }
        // 6. BG1 prio 0
        if let Some((c, false)) = bg1 {
            return (self.cgram_rgba(c, hdma), LAYER_BG1);
        }
        // 7. BG2 prio 0
        if let Some((c, false)) = bg2 {
            return (self.cgram_rgba(c, hdma), LAYER_BG2);
        }
        // 8. OBJ prio 1
        if obj_c != 0 && obj_p == 1 {
            return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
        }
        // 9. BG3 prio 1 (when !bg3_top_priority)
        if !self.bg3_top_priority {
            if let Some((c, true)) = bg3 {
                return (self.cgram_rgba(c, hdma), LAYER_BG3);
            }
        }
        // 10. BG3 prio 0
        if let Some((c, false)) = bg3 {
            return (self.cgram_rgba(c, hdma), LAYER_BG3);
        }
        // 11. OBJ prio 0
        if obj_c != 0 {
            return (self.cgram_rgba(obj_c, hdma), LAYER_OBJ);
        }
        // 12. Backdrop (color 0)
        (backdrop, 0x20)
    }

    fn sample_bg_pixel(
        &self,
        layer: usize,
        x: usize,
        y: usize,
        bpp: usize,
        hdma: &ScanlineHdma,
    ) -> Option<(u8, bool)> {
        let cfg = &self.bg[layer];
        let layer_bit = 1u8 << layer;

        // Hardware Mosaic ($2106)
        let (sx, sy) = if self.mosaic.size > 0 && (self.mosaic.enable_mask & layer_bit) != 0 {
            let blk = self.mosaic.block_size();
            (x - (x % blk), y - (y % blk))
        } else {
            (x, y)
        };

        let hofs = hdma.bg_hofs[layer].unwrap_or(cfg.hofs);
        let vofs = hdma.bg_vofs[layer].unwrap_or(cfg.vofs);
        let tile_px = if cfg.large_tiles { 16 } else { 8 };
        let map_w_px = (if cfg.map_wide { 64 } else { 32 }) * tile_px;
        let map_h_px = (if cfg.map_tall { 64 } else { 32 }) * tile_px;

        let wx = (sx as i32 + hofs).rem_euclid(map_w_px) as usize;
        let wy = (sy as i32 + vofs).rem_euclid(map_h_px) as usize;

        let tile_x = wx / (tile_px as usize);
        let tile_y = wy / (tile_px as usize);
        let mut sub_x = wx % (tile_px as usize);
        let mut sub_y = wy % (tile_px as usize);

        // SNES 32x32 screen block layout
        let screen_x = tile_x >> 5;
        let screen_y = tile_y >> 5;
        let local_x = tile_x & 31;
        let local_y = tile_y & 31;
        let screen_idx = if cfg.map_wide {
            screen_y * 2 + screen_x
        } else {
            screen_y
        };
        let entry_addr = (cfg.map_base as usize + screen_idx * 1024 + local_y * 32 + local_x) & 0x7FFF;
        let entry = self.vram[entry_addr];

        let mut tile_num = entry & 0x03FF;
        let palette = ((entry >> 10) & 0x07) as u8;
        let priority = (entry & 0x2000) != 0;
        let hflip = (entry & 0x4000) != 0;
        let vflip = (entry & 0x8000) != 0;

        if hflip {
            sub_x = (tile_px as usize - 1) - sub_x;
        }
        if vflip {
            sub_y = (tile_px as usize - 1) - sub_y;
        }
        if cfg.large_tiles {
            if sub_x >= 8 {
                tile_num = tile_num.wrapping_add(1);
                sub_x -= 8;
            }
            if sub_y >= 8 {
                tile_num = tile_num.wrapping_add(16);
                sub_y -= 8;
            }
        }

        let px_val = self.sample_vram_tile(cfg.chr_base, tile_num, sub_x, sub_y, bpp);
        if px_val == 0 {
            return None;
        }
        let cgram_idx = if bpp == 2 {
            (palette << 2) | px_val
        } else {
            (palette << 4) | px_val
        };
        Some((cgram_idx, priority))
    }

    fn sample_vram_tile(&self, chr_base: u16, tile_num: u16, px: usize, py: usize, bpp: usize) -> u8 {
        let bit = 7 - (px & 7);
        if bpp == 2 {
            let word_addr = (chr_base as usize + (tile_num as usize) * 8 + (py & 7)) & 0x7FFF;
            let w = self.vram[word_addr];
            let p0 = ((w as u8) >> bit) & 1;
            let p1 = (((w >> 8) as u8) >> bit) & 1;
            p0 | (p1 << 1)
        } else {
            let word_addr0 = (chr_base as usize + (tile_num as usize) * 16 + (py & 7)) & 0x7FFF;
            let word_addr1 = (word_addr0 + 8) & 0x7FFF;
            let w0 = self.vram[word_addr0];
            let w1 = self.vram[word_addr1];
            let p0 = ((w0 as u8) >> bit) & 1;
            let p1 = (((w0 >> 8) as u8) >> bit) & 1;
            let p2 = ((w1 as u8) >> bit) & 1;
            let p3 = (((w1 >> 8) as u8) >> bit) & 1;
            p0 | (p1 << 1) | (p2 << 2) | (p3 << 3)
        }
    }

    fn sample_oam_scanline(&self, y: usize, out: &mut [(u8, u8); SCREEN_WIDTH]) {
        // Iterate in reverse so lower OAM index has higher priority (SNES hardware rule)
        for spr in self.oam.iter().rev() {
            if !spr.visible {
                continue;
            }
            let size = if spr.large {
                self.obj_large_size as i32
            } else {
                self.obj_small_size as i32
            };
            let sy = y as i32 - spr.y as i32;
            if sy < 0 || sy >= size {
                continue;
            }
            let fy = if spr.vflip { (size - 1 - sy) as usize } else { sy as usize };
            let tile_row = (fy >> 3) as u16;
            let sub_y = fy & 7;

            for sx in 0..size {
                let screen_x = spr.x as i32 + sx;
                if !(0..SCREEN_WIDTH as i32).contains(&screen_x) {
                    continue;
                }
                let fx = if spr.hflip { (size - 1 - sx) as usize } else { sx as usize };
                let tile_col = (fx >> 3) as u16;
                let sub_x = fx & 7;
                let tile_num = spr.tile.wrapping_add(tile_row * 16 + tile_col);
                let px_val = self.sample_vram_tile(self.obj_chr_base, tile_num, sub_x, sub_y, 4);
                if px_val != 0 {
                    let cgram_idx = 128 + ((spr.palette & 7) << 4) + px_val;
                    out[screen_x as usize] = (cgram_idx, spr.priority & 3);
                }
            }
        }
    }

    fn sample_mode7_pixel(&self, x: usize, y: usize, m7: &Mode7State) -> Option<u8> {
        let sx = if (m7.sel & 0x01) != 0 { (255 - x) as i32 } else { x as i32 };
        let sy = if (m7.sel & 0x02) != 0 { (255 - y) as i32 } else { y as i32 };

        let dx = sx + m7.hofs as i32 - m7.center_x as i32;
        let dy = sy + m7.vofs as i32 - m7.center_y as i32;

        let mx = ((m7.a as i32 * dx + m7.b as i32 * dy) >> 8) + m7.center_x as i32;
        let my = ((m7.c as i32 * dx + m7.d as i32 * dy) >> 8) + m7.center_y as i32;

        let out_of_bounds = !(0..1024).contains(&mx) || !(0..1024).contains(&my);
        let (tx, ty, px, py) = if out_of_bounds {
            if (m7.sel & 0x80) != 0 {
                if (m7.sel & 0x40) != 0 {
                    // Fill with tile 0
                    (0usize, 0usize, (mx & 7) as usize, (my & 7) as usize)
                } else {
                    return None;
                }
            } else {
                let wx = mx.rem_euclid(1024) as usize;
                let wy = my.rem_euclid(1024) as usize;
                (wx >> 3, wy >> 3, wx & 7, wy & 7)
            }
        } else {
            let wx = mx as usize;
            let wy = my as usize;
            (wx >> 3, wy >> 3, wx & 7, wy & 7)
        };

        let tile_id = if out_of_bounds && (m7.sel & 0xC0) == 0xC0 {
            0usize
        } else {
            (self.vram[(ty << 7) | tx] & 0x00FF) as usize
        };
        let color_idx = (self.vram[(tile_id << 6) | (py << 3) | px] >> 8) as u8;
        if color_idx == 0 {
            None
        } else {
            Some(color_idx)
        }
    }
}
