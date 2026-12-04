use ff6_ppu::*;
use ff6_rom::field::{MapParallax, MapProp};
use ff6_rom::Rom;

fn pixel(fb: &[u8], x: usize, y: usize) -> [u8; 4] {
    let off = (y * SCREEN_WIDTH + x) * 4;
    [fb[off], fb[off + 1], fb[off + 2], fb[off + 3]]
}

#[test]
fn mode1_bg_layers_oam_and_per_tile_priority() {
    let mut ppu = SPpu::new();
    ppu.bg_mode = 1;
    ppu.bg3_top_priority = true;
    ppu.tm = LAYER_BG1 | LAYER_BG2 | LAYER_BG3 | LAYER_OBJ;

    // Palette setup:
    // Color 0 = black backdrop
    // BG1 pal 0 color 1 = pure red (0x001F)
    // BG3 pal 0 color 1 = pure green (0x03E0)
    // OBJ pal 0 color 1 (CGRAM 129) = pure blue (0x7C00)
    ppu.cgram[0] = 0x0000;
    ppu.cgram[1] = 0x001F;
    ppu.cgram[129] = 0x7C00;

    // BG1: map at 0x0000, chr at 0x1000 (4bpp)
    ppu.bg[0] = BgLayerConfig { map_base: 0x0000, chr_base: 0x1000, ..Default::default() };
    // BG3: map at 0x0400, chr at 0x2000 (2bpp)
    ppu.bg[2] = BgLayerConfig { map_base: 0x0400, chr_base: 0x2000, ..Default::default() };
    ppu.obj_chr_base = 0x1000;

    // Solid color-1 tile at tile #1 in 4bpp (chr 0x1000 + 16 words)
    for row in 0..8 {
        ppu.vram[0x1000 + 16 + row] = 0x00FF; // plane 0 = 0xFF, plane 1 = 0x00
    }
    // Solid color-1 tile at tile #1 in 2bpp (chr 0x2000 + 8 words), using palette 1 (CGRAM 4+1=5)
    ppu.cgram[5] = 0x03E0; // pure green
    for row in 0..8 {
        ppu.vram[0x2000 + 8 + row] = 0x00FF;
    }

    // Place BG1 tile (0,0) with priority 0
    ppu.vram[0x0000] = 1;
    // Place OAM sprite 0 at (0,0) with priority 2 (above BG1 prio 0, below BG3 top prio 1)
    ppu.oam[0] = OamEntry { x: 0, y: 0, tile: 1, palette: 0, priority: 2, visible: true, ..Default::default() };
    // Place BG3 tile (0,0) with priority 1 and palette 1 (0x2401)
    ppu.vram[0x0400] = 0x2401;

    let mut fb = vec![0u8; FRAMEBUFFER_LEN];
    ppu.render_frame(&mut fb);
    // BG3 prio 1 wins over OBJ prio 2 & BG1 prio 0 -> green
    assert_eq!(pixel(&fb, 2, 2), [0, 255, 0, 255]);

    // Drop BG3 tile priority to 0 -> OBJ prio 2 wins -> blue
    ppu.vram[0x0400] = 0x0401;
    ppu.render_frame(&mut fb);
    assert_eq!(pixel(&fb, 2, 2), [0, 0, 255, 255]);

    // Raise BG1 tile priority to 1 -> BG1 prio 1 wins over OBJ prio 2 -> red
    ppu.vram[0x0000] = 0x2001;
    ppu.render_frame(&mut fb);
    assert_eq!(pixel(&fb, 2, 2), [255, 0, 0, 255]);
}

#[test]
fn hdma_per_scanline_scroll_and_color_math_half_blend() {
    let mut ppu = SPpu::new();
    ppu.tm = LAYER_BG1;
    ppu.ts = LAYER_BG2;
    ppu.cgram[1] = 0x001F; // red
    ppu.cgram[17] = 0x7C00; // blue (pal 1, color 1)
    ppu.bg[0] = BgLayerConfig { map_base: 0x0000, chr_base: 0x1000, ..Default::default() };
    ppu.bg[1] = BgLayerConfig { map_base: 0x0400, chr_base: 0x1000, ..Default::default() };

    for row in 0..8 {
        ppu.vram[0x1000 + 16 + row] = 0x00FF;
    }
    // Fill BG1 row 0..32 with tile 1 (red), BG2 with tile 1 pal 1 (blue)
    for t in 0..1024 {
        ppu.vram[t] = 1;
        ppu.vram[0x0400 + t] = 0x0401;
    }

    // Enable half-add color math on BG1 with subscreen BG2 -> purple (127, 0, 127)
    ppu.color_math = ColorMathState {
        add_subscreen: true,
        subtract: false,
        half: true,
        enable_mask: LAYER_BG1,
        ..Default::default()
    };
    // HDMA: dim bottom half of screen to brightness 7
    for y in 112..224 {
        ppu.hdma[y].brightness = Some(7);
    }

    let mut fb = vec![0u8; FRAMEBUFFER_LEN];
    ppu.render_frame(&mut fb);
    assert_eq!(pixel(&fb, 10, 10), [127, 0, 127, 255]);
    let bot = pixel(&fb, 10, 150);
    assert!(bot[0] < 70 && bot[0] > 50 && bot[2] == bot[0], "HDMA brightness split failed: {bot:?}");
}

#[test]
fn hardware_mosaic_2106_samples_blocks() {
    let mut ppu = SPpu::new();
    ppu.tm = LAYER_BG1;
    ppu.cgram[1] = 0x7FFF; // white
    ppu.cgram[2] = 0x001F; // red
    ppu.bg[0] = BgLayerConfig { map_base: 0x0000, chr_base: 0x1000, ..Default::default() };

    // Tile #1: pixel (0,0) = color 1 (white), all other pixels = color 2 (red)
    for row in 0..8 {
        let p0 = if row == 0 { 0x80u16 } else { 0x00u16 };
        let p1 = if row == 0 { 0x7Fu16 } else { 0xFFu16 };
        ppu.vram[0x1000 + 16 + row] = p0 | (p1 << 8);
    }
    ppu.vram[0] = 1;

    // Mosaic $31 => size = 3 (4x4 block), BG1 enabled
    ppu.mosaic = MosaicState::from_reg(0x31);
    let mut fb = vec![0u8; FRAMEBUFFER_LEN];
    ppu.render_frame(&mut fb);

    // Entire 4x4 block (0..4, 0..4) must replicate (0,0) = white
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(pixel(&fb, x, y), [255, 255, 255, 255], "mosaic failed at ({x},{y})");
        }
    }
    // Block (4..8, 0..4) replicates (4,0) = red
    assert_eq!(pixel(&fb, 4, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&fb, 7, 3), [255, 0, 0, 255]);
}

#[test]
fn mode7_affine_and_per_scanline_perspective_hdma() {
    let mut ppu = SPpu::new();
    ppu.bg_mode = 7;
    ppu.tm = LAYER_BG1;
    ppu.cgram[1] = 0x001F; // red
    ppu.cgram[2] = 0x7C00; // blue

    // Checkerboard of tile 1 (red) and tile 2 (blue) across Mode 7 128x128 tilemap
    for ty in 0..128 {
        for tx in 0..128 {
            ppu.set_mode7_tilemap(tx, ty, if (tx + ty) % 2 == 0 { 1 } else { 2 });
        }
    }
    for py in 0..8 {
        for px in 0..8 {
            ppu.set_mode7_pixel(1, px, py, 1);
            ppu.set_mode7_pixel(2, px, py, 2);
        }
    }

    // Per-scanline perspective scaling via HDMA (zooming in as y increases, like Magitek March / World Map)
    for y in 0..SCREEN_HEIGHT {
        let scale = (512 - (y as i16 * 2)).max(64);
        ppu.hdma[y].mode7 = Some(Mode7State {
            a: scale,
            b: 0,
            c: 0,
            d: scale,
            center_x: 128,
            center_y: 112,
            hofs: 0,
            vofs: 0,
            sel: 0,
        });
    }

    let mut fb = vec![0u8; FRAMEBUFFER_LEN];
    ppu.render_frame(&mut fb);
    // Verify both tile colors appear and top/bottom scanlines have different tile widths due to perspective HDMA
    let top_transitions: usize = (1..256).filter(|&x| pixel(&fb, x, 10) != pixel(&fb, x - 1, 10)).count();
    let bot_transitions: usize = (1..256).filter(|&x| pixel(&fb, x, 210) != pixel(&fb, x - 1, 210)).count();
    assert!(top_transitions > bot_transitions, "Mode 7 perspective HDMA should shrink tiles near horizon (top={top_transitions}, bot={bot_transitions})");
}

#[test]
fn map18_parallax_and_independent_axis_wrap() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vanilla/ff3.sfc");
    let rom = Rom::from_file(path).unwrap();
    let map18 = MapProp::decode(&rom, 18).unwrap();
    let parallax = MapParallax::decode(&rom, map18.parallax_mode as usize).unwrap();

    // Map 18 (Narshe Cliffs): width=0 wraps X freely, height=23 clamps Y!
    let (cx, cy) = SPpu::clamp_camera_per_axis(-100, 999, map18.width, map18.height);
    assert_eq!(cx, -100, "X must wrap freely when width == 0");
    assert_eq!(cy, 23 * 16 - SCREEN_HEIGHT as i32, "Y must clamp when height == 23");

    let mut ppu = SPpu::new();
    ppu.apply_map_parallax(160, 80, &parallax, map18.bg2_shift, map18.bg3_shift, 0);
    assert_eq!(ppu.bg[0].hofs, 160);
    assert_ne!(ppu.bg[1].hofs, 160, "BG2 parallax mode 2 must differ from BG1 scroll");
}
