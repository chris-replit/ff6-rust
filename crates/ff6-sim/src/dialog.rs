//! Field dialogue text and window, ported routine by routine from
//! `reference/ff6disasm/src/field/text.asm`, `window.asm` and `hdma.asm`.
//!
//! Every variable here is the game's own variable (address in the doc comment) and every table is
//! read from the ROM at the address the disassembly labels. The letter graphics are built in the
//! same work buffers the game uses (`$7E9003..$9182`) and copied to VRAM by the same transfer
//! routines, so text VRAM can be compared byte for byte with a reference capture.
//!
//! Not ported (see `docs/ACCURACY.md`): `ShowMapTitle` and the map title window, `InitDlgVWF`
//! (a width cache nothing here reads), the fade bars, and the per-frame window/scroll HDMA updates
//! that belong to the map renderer.

use ff6_rom::Rom;
use serde::{Deserialize, Serialize};

/// `FontWidth` (text.asm:20 import; `$C4/8FC0`), one byte per letter.
const FONT_WIDTH: u32 = 0xC4_8FC0;
/// `FontGfx := LargeFontGfx-32*22` (text.asm:1353), 22 bytes (11 rows of 16 pixels) per letter.
const FONT_GFX: u32 = 0xC4_90C0 - 32 * 22;
/// `DTETbl` (`$C0/DFA0`), two letters per entry.
const DTE_TBL: u32 = 0xC0_DFA0;
/// `ItemName` (`$D2/B300`), 13 bytes per item, first byte is the icon.
const ITEM_NAME: u32 = 0xD2_B300;
const ITEM_NAME_SIZE: u32 = 13;
/// `MagicName` (`$E6/F567`).
const MAGIC_NAME: u32 = 0xE6_F567;
/// `DlgBankInc` / `DlgPtrs` (`$CC/E600`, `$CC/E602`); `^Dlg` is bank `$CD`.
const DLG_BANK_INC: u32 = 0xCC_E600;
const DLG_PTRS: u32 = 0xCC_E602;
const DLG_BANK: u32 = 0xCD;
/// `DlgCursorGfx` (text.asm:1190; `$C0/8832`), 12 rows.
const DLG_CURSOR_GFX: u32 = 0xC0_8832;
/// `DlgTextRegionPtrs` (text.asm:1086; `$C0/85F3`), 8 words.
const DLG_TEXT_REGION_PTRS: u32 = 0xC0_85F3;

/// First address of the emulated work RAM block (`$7E7B00..$7E9200`): HDMA tables, HDMA data and
/// the text graphics buffers.
const RAM_BASE: usize = 0x7B00;
const RAM_LEN: usize = 0x9200 - RAM_BASE;

fn rb(rom: &Rom, addr: u32) -> u8 {
    rom.hirom_u8(addr).expect("dialogue table address inside the ROM")
}

fn rw(rom: &Rom, addr: u32) -> u16 {
    rom.hirom_u16(addr).expect("dialogue table address inside the ROM")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dialog {
    /// `$BA` dialog window state (0 closed, 1 open or opening, bit 7 closing).
    pub window: u8,
    /// `$BB` window open/close step (0..=5).
    pub open_step: u8,
    /// `$BC` window y position (1 top, `$12` bottom).
    pub window_y: u8,
    /// `$BD` current dialog byte.
    pub cur_char: u8,
    /// `$BE` next dialog byte.
    pub next_char: u8,
    /// `$BF` current x position on the dialog window.
    pub text_x: u8,
    /// `$C0` width of the current word.
    pub word_width: u8,
    /// `$C1` text tile pointer (vram offset from `$3800`).
    pub tile_ptr: u16,
    /// `$C3` vram offset of the tile to transfer.
    pub xfer_ptr: u16,
    /// `$C5` nonzero when text graphics need to be copied to vram.
    pub xfer_pending: u8,
    /// `$C8` max x position on the dialog window.
    pub max_x: u8,
    /// `$C9-$CB` pointer to the current dialog byte.
    pub text_ptr: u32,
    /// `$CC` dialog window region left to clear.
    pub clear_region: u8,
    /// `$CD/$CE` letter to draw.
    pub letter: u16,
    /// `$CF` text buffer position (`$80` = empty).
    pub buf_pos: u8,
    /// `$D0` dialog index.
    pub index: u16,
    /// `$D3` keypress state.
    pub key_state: u8,
    /// `$0564` text only (no window).
    pub text_only: u8,
    /// `$0565` wallpaper index.
    pub wallpaper: u8,
    /// `$0567` map name dialog counter.
    pub map_title_counter: u8,
    /// `$0568` dialog flags (1 text active, `$80` text done).
    pub flags: u8,
    /// `$0569` pause counter.
    pub pause: u16,
    /// `$056B` keypress counter.
    pub key_timer: u16,
    /// `$056D` multiple choice selection is changing.
    pub choice_changing: u8,
    /// `$056E` current multiple choice selection.
    pub choice: u8,
    /// `$056F` max multiple choice selection.
    pub num_choices: u8,
    /// `$0570` multiple choice indicator positions.
    pub choice_pos: [u16; 8],
    /// `$0580` current multiple choice indicator position.
    pub cursor_pos: u16,
    /// `$0582` multiple choice cursor needs to be copied to vram.
    pub cursor_pending: u8,
    /// `$0583` item index for the item name escape code.
    pub item_index: u8,
    /// `$0584` spell index for the spell name escape code.
    pub spell_index: u8,
    /// `$0754..$075B` decimal digits written by `HexToDec` (the text reads `$0755..$075B`).
    pub dec_digits: [u8; 8],
    /// `$1D55` font color.
    pub font_color: u16,
    /// `$1D57` window palettes, 7 colors for each of 8 wallpapers.
    pub window_pal: Vec<u16>,
    /// `$1602 + n*$25` character names (6 letters each, `$FF` padded).
    pub char_names: [[u8; 6]; 16],
    /// `$7E7B00..$7E9200`.
    ram: Vec<u8>,
    /// HDMA table pointers as `InitHDMA` left them; a strip whose pointer still has this value is
    /// showing the map, not the dialog window.
    hdma_default: Vec<u8>,
}

impl Default for Dialog {
    /// All-zero state with no ROM data; `Dialog::new` is what the engine uses.
    fn default() -> Self {
        Self::blank()
    }
}

impl Dialog {
    pub fn new(rom: &Rom) -> Self {
        let mut d = Self::blank();
        d.init_save_slot(rom);
        d
    }

    fn blank() -> Self {
        Self {
            window: 0,
            open_step: 0,
            window_y: 0,
            cur_char: 0,
            next_char: 0,
            text_x: 0,
            word_width: 0,
            tile_ptr: 0,
            xfer_ptr: 0,
            xfer_pending: 0,
            max_x: 0,
            text_ptr: 0,
            clear_region: 0,
            letter: 0,
            buf_pos: 0,
            index: 0,
            key_state: 0,
            text_only: 0,
            wallpaper: 0,
            map_title_counter: 0,
            flags: 0,
            pause: 0,
            key_timer: 0,
            choice_changing: 0,
            choice: 0,
            num_choices: 0,
            choice_pos: [0; 8],
            cursor_pos: 0,
            cursor_pending: 0,
            item_index: 0,
            spell_index: 0,
            dec_digits: [0; 8],
            font_color: 0,
            window_pal: vec![0; 56],
            char_names: [[0xFF; 6]; 16],
            ram: vec![0; RAM_LEN],
            hdma_default: Vec::new(),
        }
    }

    /// `InitSaveSlot` / `InitWindowPal` (menu/menu_sram.asm:83-89, menu/menu_gfx.asm:189-200):
    /// font color `$7FFF`, and 7 colors per wallpaper copied from `WindowPal+2`.
    pub fn init_save_slot(&mut self, rom: &Rom) {
        self.font_color = 0x7FFF;
        // InitWindowPal: x and y both advance by 2 per color, with no skip between wallpapers.
        for i in 0..56u32 {
            self.window_pal[i as usize] = rw(rom, 0xED_1C00 + 2 + i * 2);
        }
    }

    pub(crate) fn r8(&self, addr: usize) -> u8 {
        self.ram[addr - RAM_BASE]
    }

    pub(crate) fn w8(&mut self, addr: usize, v: u8) {
        self.ram[addr - RAM_BASE] = v;
    }

    pub(crate) fn r16(&self, addr: usize) -> u16 {
        u16::from_le_bytes([self.r8(addr), self.r8(addr + 1)])
    }

    pub(crate) fn w16(&mut self, addr: usize, v: u16) {
        self.w8(addr, v as u8);
        self.w8(addr + 1, (v >> 8) as u8);
    }

    /// Bytes of the emulated work RAM block starting at `addr` (for state dumps).
    pub fn ram_slice(&self, addr: usize, len: usize) -> &[u8] {
        &self.ram[addr - RAM_BASE..addr - RAM_BASE + len]
    }

    fn text_byte(&self, rom: &Rom, y: u32) -> u8 {
        rb(rom, (self.text_ptr + y) & 0xFF_FFFF)
    }

    // ---------------------------------------------------------------------------------------
    // text.asm
    // ---------------------------------------------------------------------------------------

    /// `InitDlgText` (text.asm:30).
    pub fn init_dlg_text(&mut self, vram: &mut [u16]) {
        self.flags = 0;
        self.xfer_pending = 0;
        self.clear_region = 0;
        self.key_state = 0;
        self.text_ptr = DLG_BANK << 16;
        self.choice_changing = 0;
        self.choice = 0;
        self.num_choices = 0;
        self.cursor_pending = 0;
        self.index = 0;
        self.buf_pos = 0x80;
        self.tile_ptr = 0;
        self.xfer_ptr = 0;
        self.pause = 0;
        self.key_timer = 0;
        self.text_x = 4;
        self.word_width = 0;
        self.max_x = 0xE0;
        // clear current character graphics buffer ($9003, $80 bytes)
        for a in 0x9003..0x9083 {
            self.w8(a, 0);
        }
        self.clear_text_gfx_buf();
        Self::clear_dlg_text_vram(vram);
    }

    /// `GetDlgPtr` (text.asm:76).
    pub fn get_dlg_ptr(&mut self, rom: &Rom) {
        let lo = rw(rom, DLG_PTRS + (self.index as u32) * 2) as u32;
        let mut bank = DLG_BANK;
        if self.index >= rw(rom, DLG_BANK_INC) {
            bank += 1;
        }
        self.text_ptr = (bank << 16) | lo;
        self.flags = 1;
    }

    /// `CalcTextWidth` (text.asm:189): width of the word that starts at the current dialog byte.
    fn calc_text_width(&mut self, rom: &Rom) {
        let saved_buf_pos = self.buf_pos;
        let saved_ptr = self.text_ptr;
        self.word_width = 0;
        let add = |w: &mut u8, letter: u8| {
            *w = w.wrapping_add(rb(rom, FONT_WIDTH + letter as u32));
        };
        loop {
            let c = self.text_byte(rom, 0);
            if c & 0x80 != 0 {
                // dte
                let x = ((c & 0x7F) as u32) * 2;
                if self.buf_pos != 0x80 {
                    // second letter of a pair that is already half drawn
                    self.buf_pos = 0x80;
                } else {
                    let first = rb(rom, DTE_TBL + x);
                    if first == 0x7F {
                        break;
                    }
                    add(&mut self.word_width, first);
                }
                let second = rb(rom, DTE_TBL + x + 1);
                if second == 0x7F {
                    break;
                }
                add(&mut self.word_width, second);
            } else if c < 0x20 {
                // EscapeCode
                if c == 0x1A {
                    // CalcItemWidth
                    if self.buf_pos & 0x80 == 0 {
                        break;
                    }
                    let base = ITEM_NAME + 1 + (self.item_index as u32) * ITEM_NAME_SIZE;
                    for i in 0..ITEM_NAME_SIZE - 1 {
                        let l = rb(rom, base + i);
                        if l == 0xFF {
                            break;
                        }
                        add(&mut self.word_width, l.wrapping_sub(0x60));
                    }
                    break;
                }
                if !(0x02..0x10).contains(&c) {
                    break;
                }
                // character name
                if self.buf_pos & 0x80 == 0 {
                    break;
                }
                let name = self.char_names[(c - 2) as usize];
                for l in name {
                    if l == 0xFF {
                        break;
                    }
                    add(&mut self.word_width, l.wrapping_sub(0x60));
                }
                break;
            } else {
                if c == 0x7F {
                    break;
                }
                add(&mut self.word_width, c);
            }
            self.text_ptr = (self.text_ptr + 1) & 0xFF_FFFF;
        }
        self.text_ptr = saved_ptr;
        self.buf_pos = saved_buf_pos;
    }

    /// `UpdateDlgText` (text.asm:325). `a_held` is `$06` bit 7; `dir` is `$07 & $0F`
    /// (right 1, left 2, down 4, up 8).
    pub fn update_dlg_text(&mut self, rom: &Rom, a_held: bool, dir: u8) {
        // text.asm:326-334 writes the font colors to the palette buffers; `font_cgram` exposes them.
        // text.asm:336-340: map name window counter. The map title window is not ported.
        if self.map_title_counter != 0 {
            self.map_title_counter -= 1;
        }
        if self.flags == 0 {
            return;
        }
        if self.pause != 0 {
            self.pause -= 1;
            return;
        }
        if self.key_timer != 0 {
            if self.key_timer & 0x7FFF == 0 {
                self.key_timer &= 0x00FF; // stz $056c
                self.key_state = 0;
                self.num_choices = 0;
            } else {
                self.key_timer -= 1;
            }
        }
        // _81af
        if self.key_state != 0 {
            if self.num_choices >= 2 {
                self.xfer_ptr = self.choice_pos[self.choice as usize];
                let mut redraw = true;
                if dir & 0x0F == 0 {
                    self.choice_changing = 0;
                } else if self.choice_changing != 0 {
                    redraw = false; // bne _821f
                } else if dir & 0x0A != 0 {
                    // up or left
                    if self.choice != 0 {
                        self.choice -= 1;
                        self.choice_changing = 1;
                    }
                } else if dir & 0x05 != 0 {
                    // down or right
                    if self.choice + 1 != self.num_choices {
                        self.choice += 1;
                        self.choice_changing = 1;
                    }
                }
                if redraw {
                    // _8209
                    self.draw_dlg_cursor(rom);
                    self.cursor_pos = self.choice_pos[self.choice as usize];
                    self.cursor_pending = self.cursor_pending.wrapping_add(1);
                }
            }
            // _821f
            if self.key_state != 1 {
                // waiting for the button to be released
                if !a_held {
                    self.key_state -= 1;
                }
            } else if a_held {
                self.key_state -= 1;
                self.num_choices = 0;
                self.key_timer &= 0x00FF; // stz $056c
            }
            return;
        }
        // _823b
        if self.clear_region != 0 {
            self.clear_region -= 1;
            return;
        }
        // _8242
        if self.flags & 0x80 != 0 {
            self.window = self.flags;
            self.flags = 0;
            return;
        }
        self.update_dlg_text_one_line(rom);
    }

    /// Advance the dialog pointer (`_829d` / `_82a1`, text.asm:501-513).
    fn inc_ptr(&mut self, n: u32) {
        self.text_ptr = (self.text_ptr + n) & 0xFF_FFFF;
    }

    /// `_8263` (text.asm:446): draw the next letter from the text buffer.
    fn draw_from_buf(&mut self, rom: &Rom) {
        let x = self.buf_pos as usize;
        self.letter = self.r8(0x9183 + x) as u16;
        if self.r8(0x9184 + x) != 0 {
            self.draw_dlg_text(rom);
            self.buf_pos = self.buf_pos.wrapping_add(1);
        } else {
            // _827a: that was the last letter in the buffer
            self.buf_pos = 0x80;
            self.draw_dlg_text(rom);
            self.inc_ptr(1);
        }
    }

    /// `UpdateDlgTextOneLine` (text.asm:437).
    pub fn update_dlg_text_one_line(&mut self, rom: &Rom) {
        self.calc_text_width(rom);
        let (sum, carry) = self.text_x.overflowing_add(self.word_width);
        if carry || sum >= self.max_x {
            self.new_line(rom);
            return;
        }
        if self.buf_pos & 0x80 == 0 {
            self.draw_from_buf(rom);
            return;
        }
        // _8284
        self.cur_char = self.text_byte(rom, 0);
        self.next_char = self.text_byte(rom, 1);
        let c = self.cur_char;
        if c & 0x80 != 0 {
            // _8466: dte
            let y = ((c & 0x7F) as u32) * 2;
            self.w8(0x9183, rb(rom, DTE_TBL + y));
            self.w8(0x9184, rb(rom, DTE_TBL + y + 1));
            self.w8(0x9185, 0);
            self.buf_pos = 0;
            self.draw_from_buf(rom);
            return;
        }
        if c >= 0x20 {
            self.draw_normal_letter(rom);
            return;
        }
        match c {
            // _82b5: end of message
            0x00 => {
                self.new_page(rom);
                self.flags = 0x80;
            }
            // _82c2: new line
            0x01 => {
                self.new_line(rom);
                self.inc_ptr(1);
            }
            // _82cc: character name
            0x02..=0x0F => {
                let name = self.char_names[(c - 2) as usize];
                let mut x = 0usize;
                loop {
                    let l = name[x].wrapping_sub(0x60);
                    self.w8(0x9183 + x, l);
                    if l == 0x9F {
                        break;
                    }
                    x += 1;
                    if x == 6 {
                        break;
                    }
                }
                self.w8(0x9183 + x, 0);
                self.buf_pos = 0;
                self.draw_from_buf(rom);
            }
            // _8302: pause for 1 second
            0x10 => {
                self.pause = 60;
                self.inc_ptr(1);
            }
            // _830f: pause for x/4 seconds
            0x11 => {
                self.pause = (self.next_char as u16) * 15;
                self.inc_ptr(2);
            }
            // _832a: wait for keypress, timer is 1 frame only
            0x12 => {
                self.key_timer = 0x8001;
                self.inc_ptr(1);
            }
            // _8337: new page
            0x13 => {
                self.new_page(rom);
                self.inc_ptr(1);
            }
            // _8341: tab (x spaces). The loop stores before it tests, like the original.
            0x14 => {
                let n = self.next_char as usize;
                assert!(n != 0 && n < 0x7C, "tab of {n} spaces would run off the text buffer");
                let mut x = 0usize;
                loop {
                    self.w8(0x9183 + x, 0x7F);
                    x += 1;
                    if x == n {
                        break;
                    }
                }
                self.w8(0x9183 + x, 0);
                self.buf_pos = 0;
                self.inc_ptr(1);
            }
            // _8362: multiple choice indicator
            0x15 => {
                self.choice_pos[self.num_choices as usize] = self.tile_ptr;
                self.cur_char = 0xFF;
                self.num_choices += 1;
                self.draw_normal_letter(rom);
            }
            // _837f: pause for x/4 seconds, then wait for keypress
            0x16 => {
                self.key_timer = ((self.next_char as u16) * 15) | 0x8000;
                self.key_state = 1;
                self.inc_ptr(2);
            }
            // _83a4: gold quantity
            0x19 => {
                let mut started = false;
                let mut x = 0usize;
                for y in 0..7 {
                    let digit = self.dec_digits[1 + y];
                    if !started {
                        if digit == 0 {
                            continue;
                        }
                        started = true;
                    }
                    self.w8(0x9183 + x, digit.wrapping_add(0x54));
                    x += 1;
                }
                self.w8(0x9183 + x, 0);
                self.buf_pos = 0;
                self.draw_from_buf(rom);
            }
            // _83d3: item name
            0x1A => {
                let base = ITEM_NAME + 1 + (self.item_index as u32) * ITEM_NAME_SIZE;
                let mut y = 0usize;
                loop {
                    let l = rb(rom, base + y as u32).wrapping_sub(0x60);
                    self.w8(0x9183 + y, l);
                    if l == 0x9F {
                        break;
                    }
                    y += 1;
                    if y == (ITEM_NAME_SIZE - 1) as usize {
                        break;
                    }
                }
                self.w8(0x9183 + y, 0);
                self.buf_pos = 0;
                self.draw_from_buf(rom);
            }
            // _840f: spell name ("lda #4 ; carried over from ff6j, should be 7")
            0x1B => {
                let base = MAGIC_NAME + 1 + (self.spell_index as u32) * 4;
                let mut y = 0usize;
                loop {
                    let l = rb(rom, base + y as u32).wrapping_sub(0x60);
                    self.w8(0x9183 + y, l);
                    if l == 0x9F {
                        break;
                    }
                    y += 1;
                    if y == 4 {
                        break;
                    }
                }
                self.w8(0x9183 + y, 0);
                self.buf_pos = 0;
                self.draw_from_buf(rom);
            }
            // $17, $18 fall through the compare chain to _844b with the others
            // _844b: extra japanese characters (unused)
            _ => {
                self.letter = ((c.wrapping_sub(0x1B) as u16) << 8) | self.next_char as u16;
                self.draw_dlg_text(rom);
                self.inc_ptr(2);
            }
        }
    }

    /// `_845a` (text.asm:864): normal letter.
    fn draw_normal_letter(&mut self, rom: &Rom) {
        self.letter = self.cur_char as u16;
        self.draw_dlg_text(rom);
        self.inc_ptr(1);
    }

    /// `DrawDlgText` (text.asm:929).
    fn draw_dlg_text(&mut self, rom: &Rom) {
        let width = rb(rom, FONT_WIDTH + self.letter as u32);
        if width.wrapping_add(self.text_x) >= self.max_x {
            self.new_line(rom);
            return;
        }
        self.load_letter_gfx(rom);
        self.draw_letter();
        self.copy_dlg_text_to_buf();
        self.xfer_ptr = self.tile_ptr;
        self.xfer_pending = self.xfer_pending.wrapping_add(1);
        if ((self.text_x & 0x0F).wrapping_add(width)) & 0xF0 != 0 {
            self.shift_prev_letter();
            self.tile_ptr = self.tile_ptr.wrapping_add(0x20);
        }
        self.text_x = self.text_x.wrapping_add(width);
    }

    /// `NewLine` (text.asm:969).
    fn new_line(&mut self, rom: &Rom) {
        self.letter = 0x00FF;
        self.load_letter_gfx(rom);
        self.draw_letter();
        self.copy_dlg_text_to_buf();
        self.text_x = 4;
        self.xfer_ptr = self.tile_ptr;
        self.tile_ptr = ((self.tile_ptr & 0x0600) + 0x0200) & 0x07FF;
        self.xfer_pending = self.xfer_pending.wrapping_add(1);
        self.clear_text_gfx_buf();
        if self.tile_ptr == 0 {
            self.clear_region = 9;
            self.key_state = 2;
        }
    }

    /// `NewPage` (text.asm:1001).
    fn new_page(&mut self, rom: &Rom) {
        self.letter = 0x00FF;
        self.load_letter_gfx(rom);
        self.draw_letter();
        self.copy_dlg_text_to_buf();
        self.text_x = 4;
        self.xfer_ptr = self.tile_ptr;
        self.xfer_pending = self.xfer_pending.wrapping_add(1);
        self.tile_ptr = 0;
        self.clear_text_gfx_buf();
        self.clear_region = 9;
        self.key_state = 2;
    }

    /// `ClearDlgTextVRAM` (text.asm:1027): clear `$3800-$3fff` in vram.
    fn clear_dlg_text_vram(vram: &mut [u16]) {
        for w in &mut vram[0x3800..0x4000] {
            *w = 0;
        }
    }

    /// `ClearDlgTextRegion` (text.asm:1053), called from the NMI.
    fn clear_dlg_text_region(&mut self, rom: &Rom, vram: &mut [u16]) {
        if self.clear_region == 0 || self.clear_region == 9 {
            return;
        }
        let addr = rw(rom, DLG_TEXT_REGION_PTRS + (self.clear_region as u32 - 1) * 2) as usize;
        for w in &mut vram[addr..addr + 0xE0] {
            *w = 0;
        }
    }

    /// `TfrDlgTextGfx` (text.asm:1092), called from the NMI.
    fn tfr_dlg_text_gfx(&mut self, vram: &mut [u16]) {
        if self.xfer_pending == 0 {
            return;
        }
        self.xfer_pending = 0;
        let dst = self.xfer_ptr.wrapping_add(0x3800) as usize;
        for i in 0..0x20 {
            vram[(dst + i) & 0x7FFF] = self.r16(0x9083 + i * 2);
        }
    }

    /// `CopyDlgTextToBuf` (text.asm:1128): one 16x16 tile as four 2bpp tiles (TL, BL, TR, BR).
    fn copy_dlg_text_to_buf(&mut self) {
        for i in 0..8 {
            self.w8(0x9083 + i, 0);
        }
        for i in 0..12 {
            let a = self.r8(0x9104 + i * 2);
            self.w8(0x908B + i * 2, a);
            let b = self.r8(0x9144 + i * 2);
            self.w8(0x908C + i * 2, b);
        }
        for i in 0..8 {
            self.w8(0x90A3 + i, 0);
        }
        for i in 0..12 {
            let a = self.r8(0x9103 + i * 2);
            self.w8(0x90AB + i * 2, a);
            let b = self.r8(0x9143 + i * 2);
            self.w8(0x90AC + i * 2, b);
        }
    }

    /// `DrawDlgCursor` (text.asm:1164).
    fn draw_dlg_cursor(&mut self, rom: &Rom) {
        let mut a = 0x9083;
        for _ in 0..8 {
            self.w8(a, 0);
            a += 1;
        }
        for x in 0..12 {
            let g = rb(rom, DLG_CURSOR_GFX + x);
            self.w8(a, g);
            self.w8(a + 1, g >> 1);
            a += 2;
        }
        for _ in 0..32 {
            self.w8(a, 0);
            a += 1;
        }
    }

    /// `TfrDlgCursorGfx` (text.asm:1206), called from the NMI.
    fn tfr_dlg_cursor_gfx(&mut self, vram: &mut [u16]) {
        if self.cursor_pending == 0 {
            return;
        }
        self.cursor_pending = 0;
        let old = self.xfer_ptr.wrapping_add(0x3800) as usize;
        for i in 0..0x10 {
            vram[(old + i) & 0x7FFF] = self.r16(0x90A3 + i * 2);
        }
        let new = self.cursor_pos.wrapping_add(0x3800) as usize;
        for i in 0..0x10 {
            vram[(new + i) & 0x7FFF] = self.r16(0x9083 + i * 2);
        }
    }

    /// `ClearTextGfxBuf` (text.asm:1253): clear `$9103-$9182`.
    fn clear_text_gfx_buf(&mut self) {
        for a in 0x9103..0x9183 {
            self.w8(a, 0);
        }
    }

    /// `DrawLetter` (text.asm:1271).
    fn draw_letter(&mut self) {
        let or = |d: &mut Self, dst: usize, src: usize| {
            let v = d.r8(dst) | d.r8(src);
            d.w8(dst, v);
        };
        if self.text_x & 0x08 == 0 {
            for x in (0..0x20).step_by(2) {
                for p in [0usize, 0x40] {
                    or(self, 0x9104 + p + x, 0x9004 + p + x); // left part
                    or(self, 0x9103 + p + x, 0x9003 + p + x); // middle part
                    or(self, 0x9124 + p + x, 0x9024 + p + x); // right part
                }
            }
        } else {
            // EvenTile
            for x in (0..0x20).step_by(2) {
                for p in [0usize, 0x40] {
                    or(self, 0x9103 + p + x, 0x9004 + p + x); // left part
                    or(self, 0x9124 + p + x, 0x9003 + p + x); // right part
                    or(self, 0x9123 + p + x, 0x9024 + p + x); // middle part
                }
            }
        }
    }

    /// `ShiftPrevLetter` (text.asm:1327): copy next tile to current tile.
    fn shift_prev_letter(&mut self) {
        for x in 0..0x20 {
            let a = self.r8(0x9123 + x);
            self.w8(0x9103 + x, a);
            let b = self.r8(0x9163 + x);
            self.w8(0x9143 + x, b);
            self.w8(0x9123 + x, 0);
            self.w8(0x9163 + x, 0);
        }
    }

    /// `LoadLetterGfx` (text.asm:1352).
    fn load_letter_gfx(&mut self, rom: &Rom) {
        for a in 0x9023..0x9023 + 24 {
            self.w8(a, 0);
        }
        for a in 0x9063..0x9063 + 24 {
            self.w8(a, 0);
        }
        let gfx = FONT_GFX + (self.letter as u32) * 22;
        let pos = self.text_x & 0x07;
        if pos == 4 {
            // NoShift
            for i in 0..11usize {
                let w = rw(rom, gfx + (i as u32) * 2);
                self.w16(0x9003 + i * 2, w);
                self.w16(0x9045 + i * 2, w >> 1);
            }
        } else if pos > 4 {
            // RightShift
            let n = pos - 4;
            for i in 0..11usize {
                let mut a = rw(rom, gfx + (i as u32) * 2);
                let mut m = self.r16(0x9023 + i * 2);
                for _ in 0..n {
                    let carry = a & 1;
                    a >>= 1;
                    m = (carry << 15) | (m >> 1); // ror $9023+i*2
                }
                self.w16(0x9023 + i * 2, m);
                self.w16(0x9003 + i * 2, a);
                let carry = a & 1;
                self.w16(0x9045 + i * 2, a >> 1);
                self.w16(0x9065 + i * 2, (carry << 15) | (m >> 1));
            }
        } else {
            // LeftShift: `eor $02 / adc #5` is 4 - x because $02 holds $FF
            let n = 4 - pos;
            for i in 0..11usize {
                let a = rw(rom, gfx + (i as u32) * 2) << n;
                self.w16(0x9003 + i * 2, a);
                self.w16(0x9045 + i * 2, a >> 1);
            }
        }
    }

    /// Font palette words `UpdateDlgText` writes each frame (text.asm:326-334):
    /// colors 1 and 3 are the font color, color 2 (the shadow) is black.
    pub fn font_cgram(&self) -> [(usize, u16); 3] {
        [(1, self.font_color), (2, 0), (3, self.font_color)]
    }

    /// The three vram transfers the NMI makes for dialog text, in order (reset.asm:260-262).
    pub fn nmi(&mut self, rom: &Rom, vram: &mut [u16]) {
        self.tfr_dlg_cursor_gfx(vram);
        self.tfr_dlg_text_gfx(vram);
        self.clear_dlg_text_region(rom, vram);
    }
}

// -------------------------------------------------------------------------------------------
// window.asm
// -------------------------------------------------------------------------------------------

/// `WindowGfx` (`$ED/0000`) and `DlgWindowGfxPtrs` (window.asm:48; `$C0/2E98`).
const WINDOW_GFX: u32 = 0xED_0000;
const DLG_WINDOW_GFX_PTRS: u32 = 0xC0_2E98;
/// Tables at the end of `UpdateDlgWindow` (window.asm:441-510), 5 steps of 9 words each.
const DLG_OPEN_MASK_TBL: u32 = 0xC0_327A;
const DLG_OPEN_BG1_SCROLL_TBL: u32 = 0xC0_32D4;
const DLG_OPEN_BG3_SCROLL_TBL: u32 = 0xC0_332E;
const DLG_OPEN_WINDOW_POS_TBL: u32 = 0xC0_3388;
const DLG_OPEN_COLOR_MATH_TBL: u32 = 0xC0_33E2;
const DLG_OPEN_BG_LOC_TBL: u32 = 0xC0_343C;
const DLG_TEXT_OPEN_BG_LOC_TBL: u32 = 0xC0_3496;
const DLG_OPEN_FIXED_COLOR_TBL: u32 = 0xC0_34F0;
const DLG_OPEN_MAIN_SUB_TBL: u32 = 0xC0_354A;
const DLG_TEXT_OPEN_MAIN_SUB_TBL: u32 = 0xC0_35A4;
/// `DlgTextTiles` (window.asm:609; `$C0/36C1`) and `DlgWindowTilesTop` (window.asm:615; `$C0/3701`).
const DLG_TEXT_TILES: u32 = 0xC0_36C1;
const DLG_WINDOW_TILES_TOP: u32 = 0xC0_3701;

// HDMA tables (hdma.asm:22-104). The pointer of strip `k` is the word at `table + 1 + 3k`.
pub const HDMA_BG_LOC: usize = 0x7B9B; // channel 7: $2106-$2109
pub const HDMA_BG1_SCROLL: usize = 0x7BF6; // channel 4: $210d/$210e
pub const HDMA_BG2_SCROLL: usize = 0x7C51; // channel 0: $210f/$2110
pub const HDMA_BG3_SCROLL: usize = 0x7CAC; // channel 3: $2111/$2112
pub const HDMA_FIXED_COLOR: usize = 0x7D07; // channel 2: $2132
pub const HDMA_WINDOW_POS: usize = 0x7D62; // channel 5: $2128/$2129
pub const HDMA_MAIN_SUB: usize = 0x7DBD; // channel 6: $212c/$212d
pub const HDMA_COLOR_MATH: usize = 0x7E18; // channel 1: $2130/$2131
const HDMA_UNUSED: usize = 0x7B40;

/// Where `UpdateDlgWindow` keeps the map's pointers while the window covers a strip.
const SAVE_BG1_SCROLL: usize = 0x7ECE;
const SAVE_BG3_SCROLL: usize = 0x7F82;
const SAVE_WINDOW_POS: usize = 0x8036;
const SAVE_COLOR_MATH: usize = 0x80EA;
const SAVE_BG_LOC: usize = 0x7E74;
const SAVE_FIXED_COLOR: usize = 0x7FDC;
const SAVE_MAIN_SUB: usize = 0x8090;

impl Dialog {
    /// Body shared by `EventCmd_48` and `EventCmd_4b` (event.asm:1580-1597, 1634-1651):
    /// `+$eb = bt-ddddd dddddddd`.
    pub fn event_show(&mut self, rom: &Rom, word: u16) {
        self.index = word & 0x1FFF;
        self.window_y = if word & 0x8000 != 0 { 0x12 } else { 0x01 };
        self.text_only = ((word >> 8) as u8 & 0x40) >> 6;
        self.get_dlg_ptr(rom);
        self.window = 1;
    }

    /// `TfrWindowGfx` (window.asm:24): 28 tiles to vram `$2e00`, top bitplane forced on.
    fn tfr_window_gfx(&mut self, rom: &Rom, vram: &mut [u16]) {
        let mut x = rw(rom, DLG_WINDOW_GFX_PTRS + (self.wallpaper as u32) * 2) as u32;
        let mut dst = 0x2E00usize;
        for _ in 0..28 {
            for i in 0..8 {
                vram[dst] = rw(rom, WINDOW_GFX + x + i * 2);
                dst += 1;
            }
            for i in 0..8 {
                vram[dst] = rw(rom, WINDOW_GFX + 16 + x + i * 2) | 0xFF00;
                dst += 1;
            }
            x += 0x20;
        }
    }

    /// `InitDlgWindow` (window.asm:526). Returns the 7 wallpaper colors the routine copies to
    /// the palette buffers at `$7E72F2` / `$7E74F2` (colors 121..=127).
    pub fn init_dlg_window(&mut self, rom: &Rom, vram: &mut [u16]) -> [u16; 7] {
        self.tfr_window_gfx(rom, vram);
        let mut pal = [0u16; 7];
        for (i, c) in pal.iter_mut().enumerate() {
            *c = self.window_pal[self.wallpaper as usize * 7 + i];
        }
        // dialog window at top ($4020) and bottom ($4240) of screen
        for base in [0x4020usize, 0x4240] {
            for x in 0..0x120 {
                vram[base + x] = 0x3E00 | rb(rom, DLG_WINDOW_TILES_TOP + x as u32) as u16;
            }
        }
        let mut dst = 0x4400usize;
        let blank = |vram: &mut [u16], dst: &mut usize, n: usize| {
            for _ in 0..n {
                vram[*dst] = 0x21FF;
                *dst += 1;
            }
        };
        blank(vram, &mut dst, 0x20);
        Self::tfr_dlg_tiles(rom, vram, &mut dst);
        blank(vram, &mut dst, 0x120);
        Self::tfr_dlg_tiles(rom, vram, &mut dst);
        blank(vram, &mut dst, 0x20);
        pal
    }

    /// `TfrDlgTiles` (window.asm:588).
    fn tfr_dlg_tiles(rom: &Rom, vram: &mut [u16], dst: &mut usize) {
        let mut y = 0u8;
        loop {
            for x in 0..0x40 {
                let t = rb(rom, DLG_TEXT_TILES + x);
                let lo = if t & 0x80 != 0 { t } else { y.wrapping_add(t) };
                vram[*dst] = 0x2100 | lo as u16;
                *dst += 1;
            }
            y = y.wrapping_add(0x40);
            if y == 0 {
                break;
            }
        }
    }

    /// `UpdateDlgWindow` (window.asm:238). `ending_fade_bars` is `$1ed8 & 1`.
    pub fn update_dlg_window(&mut self, rom: &Rom, ending_fade_bars: bool) {
        if self.window == 0 {
            return;
        }
        let x0 = self.window_y.wrapping_mul(3) as usize;
        let tbl = |t: u32, y: u32| rw(rom, t + y);
        if self.window & 0x80 != 0 {
            // UpdateClose
            if self.open_step == 0 {
                // WindowClosed
                self.window = 0;
                return;
            }
            self.open_step -= 1;
            let y0 = self.open_step as u32 * 18;
            for i in 0..9usize {
                let x = x0 + i * 3;
                let y = y0 + i as u32 * 2;
                if tbl(DLG_OPEN_MASK_TBL, y) == 0 {
                    continue;
                }
                if self.text_only == 0 {
                    self.copy_ptr(SAVE_BG1_SCROLL + x, HDMA_BG1_SCROLL + 1 + x);
                    self.copy_ptr(SAVE_BG3_SCROLL + x, HDMA_BG3_SCROLL + 1 + x);
                    self.copy_ptr(SAVE_WINDOW_POS + x, HDMA_WINDOW_POS + 1 + x);
                    self.copy_ptr(SAVE_COLOR_MATH + x, HDMA_COLOR_MATH + 1 + x);
                    self.copy_ptr(SAVE_BG_LOC + x, HDMA_BG_LOC + 1 + x);
                    self.copy_ptr(SAVE_FIXED_COLOR + x, HDMA_FIXED_COLOR + 1 + x);
                    self.copy_ptr(SAVE_MAIN_SUB + x, HDMA_MAIN_SUB + 1 + x);
                } else {
                    // UpdateCloseText
                    self.copy_ptr(SAVE_BG3_SCROLL + x, HDMA_BG3_SCROLL + 1 + x);
                    self.copy_ptr(SAVE_WINDOW_POS + x, HDMA_WINDOW_POS + 1 + x);
                    self.copy_ptr(SAVE_BG_LOC + x, HDMA_BG_LOC + 1 + x);
                    self.copy_ptr(SAVE_COLOR_MATH + x, HDMA_COLOR_MATH + 1 + x);
                    self.copy_ptr(SAVE_MAIN_SUB + x, HDMA_MAIN_SUB + 1 + x);
                }
            }
            return;
        }
        if self.open_step == 5 {
            return;
        }
        let y0 = self.open_step as u32 * 18;
        for i in 0..9usize {
            let x = x0 + i * 3;
            let y = y0 + i as u32 * 2;
            let masked = tbl(DLG_OPEN_MASK_TBL, y) != 0;
            if self.text_only == 0 {
                // UpdateOpen
                if masked {
                    self.copy_ptr(HDMA_BG1_SCROLL + 1 + x, SAVE_BG1_SCROLL + x);
                    self.copy_ptr(HDMA_BG3_SCROLL + 1 + x, SAVE_BG3_SCROLL + x);
                    self.copy_ptr(HDMA_WINDOW_POS + 1 + x, SAVE_WINDOW_POS + x);
                    self.copy_ptr(HDMA_COLOR_MATH + 1 + x, SAVE_COLOR_MATH + x);
                    self.copy_ptr(HDMA_BG_LOC + 1 + x, SAVE_BG_LOC + x);
                    self.copy_ptr(HDMA_FIXED_COLOR + 1 + x, SAVE_FIXED_COLOR + x);
                    self.copy_ptr(HDMA_MAIN_SUB + 1 + x, SAVE_MAIN_SUB + x);
                }
                let bg1 = tbl(DLG_OPEN_BG1_SCROLL_TBL, y);
                if bg1 != 0 {
                    self.w16(HDMA_BG1_SCROLL + 1 + x, bg1);
                    self.w16(HDMA_BG3_SCROLL + 1 + x, tbl(DLG_OPEN_BG3_SCROLL_TBL, y));
                    self.w16(HDMA_WINDOW_POS + 1 + x, tbl(DLG_OPEN_WINDOW_POS_TBL, y));
                    self.w16(HDMA_COLOR_MATH + 1 + x, tbl(DLG_OPEN_COLOR_MATH_TBL, y));
                    self.w16(HDMA_BG_LOC + 1 + x, tbl(DLG_OPEN_BG_LOC_TBL, y));
                    self.w16(HDMA_FIXED_COLOR + 1 + x, tbl(DLG_OPEN_FIXED_COLOR_TBL, y));
                    self.w16(HDMA_MAIN_SUB + 1 + x, tbl(DLG_OPEN_MAIN_SUB_TBL, y));
                }
            } else {
                // UpdateOpenText
                if masked {
                    self.copy_ptr(HDMA_BG3_SCROLL + 1 + x, SAVE_BG3_SCROLL + x);
                    self.copy_ptr(HDMA_WINDOW_POS + 1 + x, SAVE_WINDOW_POS + x);
                    self.copy_ptr(HDMA_BG_LOC + 1 + x, SAVE_BG_LOC + x);
                    self.copy_ptr(HDMA_COLOR_MATH + 1 + x, SAVE_COLOR_MATH + x);
                    self.copy_ptr(HDMA_MAIN_SUB + 1 + x, SAVE_MAIN_SUB + x);
                }
                let bg3 = tbl(DLG_OPEN_BG3_SCROLL_TBL, y);
                if bg3 != 0 {
                    self.w16(HDMA_BG3_SCROLL + 1 + x, bg3);
                    self.w16(HDMA_WINDOW_POS + 1 + x, tbl(DLG_OPEN_WINDOW_POS_TBL, y));
                    self.w16(HDMA_BG_LOC + 1 + x, tbl(DLG_TEXT_OPEN_BG_LOC_TBL, y));
                    if !ending_fade_bars {
                        self.w16(HDMA_COLOR_MATH + 1 + x, 0x8C73);
                        self.w16(HDMA_MAIN_SUB + 1 + x, tbl(DLG_TEXT_OPEN_MAIN_SUB_TBL, y));
                    } else {
                        self.w16(HDMA_MAIN_SUB + 1 + x, 0x81A3);
                    }
                }
            }
        }
        self.open_step += 1;
    }

    fn copy_ptr(&mut self, from: usize, to: usize) {
        let v = self.r16(from);
        self.w16(to, v);
    }

    // ---------------------------------------------------------------------------------------
    // hdma.asm
    // ---------------------------------------------------------------------------------------

    /// `InitHDMA` (hdma.asm:22). `cgwsel`, `cgadsub`, `tm`, `ts` are the map's `$50`, `$4e`,
    /// `$51`, `$52`.
    pub fn init_hdma(&mut self, rom: &Rom, cgwsel: u8, cgadsub: u8, tm: u8, ts: u8) {
        const TABLES: [usize; 9] = [
            HDMA_UNUSED,
            HDMA_BG_LOC,
            HDMA_BG1_SCROLL,
            HDMA_BG2_SCROLL,
            HDMA_BG3_SCROLL,
            HDMA_FIXED_COLOR,
            HDMA_WINDOW_POS,
            HDMA_MAIN_SUB,
            HDMA_COLOR_MATH,
        ];
        for t in TABLES {
            for x in (0..0x51).step_by(3) {
                self.w8(t + x, 0x88); // 27 strips @ 8 scanlines each
            }
            self.w8(t, 0x87); // 1 strip @ 7 scanlines
            self.w8(t + 0x51, 0x80); // end of table
        }
        self.init_font_color_hdma_tbl(rom);
        self.init_scroll_hdma_tbl(rom);
        self.init_mosaic_hdma_tbl();
        self.init_color_math_hdma_tbl();
        self.init_color_math_hdma_data(cgwsel, cgadsub);
        self.update_window_hdma_tbl(false);
        self.init_window_hdma_data();
        self.init_mask_hdma_tbl();
        self.init_mask_hdma_data(tm, ts);
        self.init_fixed_color_hdma_tbl();
        self.init_fixed_color_hdma_data(rom);
        self.hdma_default = self.ram_slice(HDMA_UNUSED, 0x7E74 - HDMA_UNUSED).to_vec();
    }

    /// `InitFontColorHDMATbl` (hdma.asm:173), an unused table.
    fn init_font_color_hdma_tbl(&mut self, rom: &Rom) {
        for x in (0..0x51).step_by(3) {
            self.w16(HDMA_UNUSED + 1 + x, 0x8143);
        }
        for x in (0..0x20).step_by(2) {
            let v = rw(rom, 0xC0_3998 + x as u32); // FontColorTbl
            self.w16(0x8143 + x, v);
        }
    }

    /// `InitMaskHDMATbl` (hdma.asm:238).
    fn init_mask_hdma_tbl(&mut self) {
        for x in (0..0x51).step_by(3) {
            self.w16(HDMA_MAIN_SUB + 1 + x, 0x8163);
        }
        self.w16(HDMA_MAIN_SUB + 1, 0x8173);
    }

    /// `InitMaskHDMAData` (hdma.asm:256).
    fn init_mask_hdma_data(&mut self, tm: u8, ts: u8) {
        for i in 0..8 {
            self.w8(0x8173 + i * 2, 0);
            self.w8(0x8174 + i * 2, 0);
            self.w8(0x8183 + i * 2, 0x05);
            self.w8(0x8184 + i * 2, 0x00);
            self.w8(0x8193 + i * 2, 0x1F);
            self.w8(0x8194 + i * 2, 0x00);
            self.w8(0x8163 + i * 2, tm);
            self.w8(0x8164 + i * 2, ts);
            self.w8(0x81A3 + i * 2, 0x04);
            self.w8(0x81A4 + i * 2, 0x00);
        }
    }

    /// `UpdateWindowHDMATbl` (hdma.asm:332). Only called from `InitHDMA` here; window 2 itself
    /// is not modelled.
    fn update_window_hdma_tbl(&mut self, odd_frame: bool) {
        let mut a: u16 = if odd_frame { 0x8E53 } else { 0x8CB3 };
        for x in (0..0x4E).step_by(3) {
            if self.r16(0x7D66 + x) != 0x8CA3 {
                self.w16(0x7D66 + x, a);
            }
            a = a.wrapping_add(0x10);
        }
        self.w16(0x7D63, 0x8FF3);
    }

    /// `InitWindowHDMAData` (hdma.asm:387).
    fn init_window_hdma_data(&mut self) {
        for x in (0..0x10).step_by(2) {
            self.w16(0x8FF3 + x, 0x00FF);
            self.w16(0x8CA3 + x, 0xFF00);
        }
        for x in (0..0x1A0).step_by(2) {
            self.w16(0x8CB3 + x, 0xFF00);
            self.w16(0x8E53 + x, 0xFF00);
        }
    }

    /// `InitFixedColorHDMATbl` (hdma.asm:413).
    fn init_fixed_color_hdma_tbl(&mut self) {
        for x in (0..0x51).step_by(3) {
            self.w16(HDMA_FIXED_COLOR + 1 + x, 0x8753);
        }
    }

    /// `InitFixedColorHDMAData` (hdma.asm:428).
    fn init_fixed_color_hdma_data(&mut self, rom: &Rom) {
        for x in 0..8 {
            self.w8(0x8753 + x * 2, 0xE0);
            self.w8(0x8754 + x * 2, 0x00);
        }
        // DlgWindowFixedColorTbl ($C0/3CD7), each byte copied twice
        for x in 0..0xC8 {
            let v = rb(rom, 0xC0_3CD7 + x as u32);
            self.w8(0x8943 + x * 2, v);
            self.w8(0x8944 + x * 2, v);
        }
        // FadeBarsFixedColorTbl ($C0/3CC7), forward then reversed
        for x in 0..0x10 {
            let v = rb(rom, 0xC0_3CC7 + x as u32);
            self.w8(0x8903 + x * 2, v);
            self.w8(0x8904 + x * 2, v);
            let r = rb(rom, 0xC0_3CC7 + (0x0F - x) as u32);
            self.w8(0x8923 + x * 2, r);
            self.w8(0x8924 + x * 2, r);
        }
    }

    /// `InitColorMathHDMATbl` (hdma.asm:517).
    fn init_color_math_hdma_tbl(&mut self) {
        for x in (0..0x51).step_by(3) {
            self.w16(HDMA_COLOR_MATH + 1 + x, 0x8C63);
        }
    }

    /// `InitColorMathHDMAData` (hdma.asm:535).
    fn init_color_math_hdma_data(&mut self, cgwsel: u8, cgadsub: u8) {
        for x in (0..0x10).step_by(2) {
            self.w8(0x8C63 + x, cgwsel);
            self.w8(0x8C73 + x, cgwsel);
            self.w8(0x8C64 + x, cgadsub);
            self.w8(0x8C74 + x, 0);
            for i in 0..25 {
                self.w8(0x8AD3 + i * 16 + x, 0x20);
            }
            self.w8(0x8C83 + x, 0x20);
            self.w8(0x8C93 + x, 0x20);
        }
        for x in (0..8).step_by(2) {
            for (base, n) in [(0x8AD4, 9), (0x8B64, 7), (0x8BD4, 5), (0x8C24, 3), (0x8C54, 1)] {
                for i in 0..n {
                    self.w8(base + i * 8 + x, 0x01);
                }
            }
            self.w8(0x8C84 + x, 0x1F);
            self.w8(0x8C8C + x, 0x1F);
            for (base, n) in [(0x8B1C, 9), (0x8B9C, 7), (0x8BFC, 5), (0x8C3C, 3), (0x8C5C, 1)] {
                for i in 0..n {
                    self.w8(base + i * 8 + x, 0x81);
                }
            }
            self.w8(0x8C94 + x, 0x9F);
            self.w8(0x8C9C + x, 0x9F);
        }
    }

    /// `InitMosaicHDMATbl` (hdma.asm:623).
    fn init_mosaic_hdma_tbl(&mut self) {
        for x in (0..0x51).step_by(3) {
            self.w16(HDMA_BG_LOC + 1 + x, 0x8233);
        }
        for x in (0..0x20).step_by(4) {
            // mosaic
            for a in [0x81B3, 0x81D3, 0x8213, 0x8253] {
                self.w8(a + x, 0x00);
            }
            for a in [0x81F3, 0x8233] {
                self.w8(a + x, 0x0F);
            }
            // bg1 tilemap location
            for a in [0x81B4, 0x81F4] {
                self.w8(a + x, 0x40);
            }
            for a in [0x8214, 0x8234, 0x81D4, 0x8254] {
                self.w8(a + x, 0x48);
            }
            // bg2 tilemap location
            for a in [0x81D5, 0x8215, 0x8235, 0x8255] {
                self.w8(a + x, 0x50);
            }
            // bg3 tilemap location
            for a in [0x81B6, 0x81D6, 0x81F6, 0x8256] {
                self.w8(a + x, 0x44);
            }
            for a in [0x8216, 0x8236] {
                self.w8(a + x, 0x58);
            }
        }
    }

    /// `InitScrollHDMATbl` (hdma.asm:784).
    fn init_scroll_hdma_tbl(&mut self, rom: &Rom) {
        for x in (0..0x4E).step_by(6) {
            self.w16(0x7BFA + x, 0x8273);
            self.w16(0x7BFD + x, 0x8293);
            self.w16(0x7C55 + x, 0x82B3);
            self.w16(0x7C58 + x, 0x82D3);
            self.w16(0x7CB0 + x, 0x82F3);
            self.w16(0x7CB3 + x, 0x82F3);
        }
        // bg1 scroll hdma data for dialog window
        for x in (0..0x220).step_by(2) {
            self.w16(0x8313 + x, 0);
        }
        for x in 0..0x80 {
            let v = rb(rom, 0xC0_4236 + x as u32) as u16; // DlgWindowBG1ScrollTbl
            self.w16(0x8335 + x * 4, v);
        }
        // bg3 scroll hdma data for dialog window
        for n in 0..0x48 {
            let v = rw(rom, 0xC0_4116 + n as u32 * 2) & 0x00FF; // DlgWindowBG3ScrollTbl
            self.w16(0x85F3 + n * 4, 0);
            self.w16(0x85F5 + n * 4, v);
        }
        // bg3 scroll hdma data for map name window
        for n in 0..0x20 {
            let v = rw(rom, 0xC0_41F2 + n as u32 * 2) & 0x00FF; // MapTitleBG3ScrollTbl
            self.w16(0x8573 + n * 4, 0);
            self.w16(0x8575 + n * 4, v);
        }
        // bg1 scroll hdma data for map name window
        for x in (0..0x20).step_by(2) {
            self.w16(0x8533 + x, 0);
        }
        for x in (0..0x20).step_by(4) {
            self.w16(0x8553 + x, 0);
            self.w16(0x8555 + x, 0x0028);
            // bg3 scroll data (unused)
            self.w16(0x8715 + x, 0x00B0);
            self.w16(0x8713 + x, 0);
            // bg3 scroll data for horizontal fade bars (from ending)
            self.w16(0x8735 + x, 0x00B8);
            self.w16(0x8733 + x, 0);
        }
    }

    /// Pointer of strip `k` (0..=26) in an HDMA table, and whether it still has the value
    /// `InitHDMA` gave it.
    pub fn hdma_strip(&self, table: usize, k: usize) -> (u16, bool) {
        let a = table + 1 + 3 * k;
        let ptr = self.r16(a);
        let d = a - HDMA_UNUSED;
        let default = u16::from_le_bytes([self.hdma_default[d], self.hdma_default[d + 1]]);
        (ptr, ptr == default)
    }
}

impl Dialog {
    /// Puts the dialog window on screen: for every HDMA strip whose table pointer `UpdateDlgWindow`
    /// changed, the 8 scanlines of register data it points at are given to the renderer.
    ///
    /// Each table (hdma.asm:22-104) has one 7-line entry then 27 8-line entries, all in repeat
    /// mode with indirect data, so line `j` of strip `k` reads `ptr + j * bytes_per_line`.
    /// Strip 0 is output rows 0..=6 and strip `k` is rows `8k-1..=8k+6`.
    ///
    /// Strips still showing the map are left to the field renderer, which does not run from
    /// these tables. Not applied: BG2 scroll (the dialog never changes it) and the window 2
    /// position (every strip the dialog uses has it covering the whole line).
    pub fn apply_hdma(&self, ppu: &mut ff6_ppu::SPpu) {
        if self.hdma_default.is_empty() {
            return;
        }
        // $2132 keeps its value between scanlines; the NMI resets it to $e0 (reset.asm:263-264).
        let mut fixed = [0u8; 3];
        for k in 0..27usize {
            let lines = if k == 0 { 7 } else { 8 };
            let row0 = if k == 0 { 0 } else { 8 * k - 1 };
            let (bg_loc, bg_loc_map) = self.hdma_strip(HDMA_BG_LOC, k);
            let (bg1_scroll, bg1_scroll_map) = self.hdma_strip(HDMA_BG1_SCROLL, k);
            let (bg3_scroll, bg3_scroll_map) = self.hdma_strip(HDMA_BG3_SCROLL, k);
            let (fixed_color, fixed_color_map) = self.hdma_strip(HDMA_FIXED_COLOR, k);
            let (main_sub, main_sub_map) = self.hdma_strip(HDMA_MAIN_SUB, k);
            let (color_math, color_math_map) = self.hdma_strip(HDMA_COLOR_MATH, k);
            for j in 0..lines {
                // Both bytes of the line are written to $2132, even on strips showing the map.
                for b in 0..2 {
                    let v = self.r8(fixed_color as usize + j * 2 + b);
                    for (ch, c) in fixed.iter_mut().enumerate() {
                        if v & (0x20 << ch) != 0 {
                            *c = v & 0x1F;
                        }
                    }
                }
                let Some(h) = ppu.hdma.get_mut(row0 + j) else {
                    continue;
                };
                if !fixed_color_map {
                    h.fixed_color = Some((fixed[0], fixed[1], fixed[2]));
                }
                if !bg_loc_map {
                    let a = bg_loc as usize + j * 4;
                    h.mosaic = Some(ff6_ppu::MosaicState::from_reg(self.r8(a)));
                    for bg in 0..3 {
                        h.bg_map_base[bg] = Some(((self.r8(a + 1 + bg) & 0xFC) as u16) << 8);
                    }
                }
                if !bg1_scroll_map {
                    let a = bg1_scroll as usize + j * 4;
                    h.bg_hofs[0] = Some(self.r16(a) as i16 as i32);
                    h.bg_vofs[0] = Some(self.r16(a + 2) as i16 as i32);
                }
                if !bg3_scroll_map {
                    let a = bg3_scroll as usize + j * 4;
                    h.bg_hofs[2] = Some(self.r16(a) as i16 as i32);
                    h.bg_vofs[2] = Some(self.r16(a + 2) as i16 as i32);
                }
                if !main_sub_map {
                    let a = main_sub as usize + j * 2;
                    h.layers = Some((self.r8(a), self.r8(a + 1)));
                }
                if !color_math_map {
                    let a = color_math as usize + j * 2;
                    h.color_math = Some((self.r8(a), self.r8(a + 1)));
                }
            }
        }
    }
}
