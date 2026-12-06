use ff6_rom::battle::*;
use ff6_rom::codec::gfx::*;
use ff6_rom::codec::lzss;
use ff6_rom::codec::text::*;
use ff6_rom::field::*;
use ff6_rom::sound::*;
use ff6_rom::sram::*;
use ff6_rom::{CRC32_FF3_US_1_1, Rom, RomVersion, hirom_to_file};

fn load_vanilla_rom() -> Rom {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vanilla/ff3.sfc");
    Rom::from_file(path).expect("failed to load vanilla/ff3.sfc")
}

#[test]
fn verify_rom_header_crc_and_smc_strip() {
    let rom = load_vanilla_rom();
    assert_eq!(rom.len(), 3_145_728);
    assert_eq!(rom.crc32(), CRC32_FF3_US_1_1);
    assert_eq!(rom.version(), RomVersion::Ff3Us11);
    assert!(!rom.had_smc_header());

    // Prepend 512-byte SMC header and confirm identical decode
    let mut with_smc = vec![0u8; 512];
    with_smc.extend_from_slice(rom.as_bytes());
    let rom2 = Rom::from_bytes(&with_smc).unwrap();
    assert!(rom2.had_smc_header());
    assert_eq!(rom2.crc32(), CRC32_FF3_US_1_1);
    assert_eq!(rom2.len(), 3_145_728);

    // HiROM mapping checks
    assert_eq!(hirom_to_file(0xC0_0000).unwrap(), 0x00_0000);
    assert_eq!(hirom_to_file(0xCA_0003).unwrap(), 0x0A_0003);
    assert_eq!(hirom_to_file(0xED_8F00).unwrap(), 0x2D_8F00);
    // CA/0003 New Game entry: B2 33 5E 00 FE
    assert_eq!(rom.hirom_slice(0xCA_0003, 5).unwrap(), &[0xB2, 0x33, 0x5E, 0x00, 0xFE]);
}

#[test]
fn verify_lzss_decompress_and_roundtrip() {
    let rom = load_vanilla_rom();
    // Decompress first 10 MapTileProp LZSS blocks and round-trip them
    for idx in 1..=10 {
        let decomp = decode_map_tile_prop(&rom, idx).expect("LZSS decompress");
        assert!(!decomp.is_empty());
        let recomp = lzss::compress(&decomp);
        let decomp2 = lzss::decompress(&recomp).expect("LZSS roundtrip");
        assert_eq!(decomp, decomp2, "LZSS roundtrip mismatch at tile_prop {idx}");
    }
}

#[test]
fn verify_battle_tables_against_vanilla_rom() {
    let rom = load_vanilla_rom();

    // MonsterProp: 384 entries
    let monsters = MonsterProp::decode_all(&rom).unwrap();
    assert_eq!(monsters.len(), 384);
    let guard = &monsters[0];
    assert_eq!(guard.hp, 40);
    assert_eq!(guard.level, 5);
    assert_eq!(guard.defense, 100);
    assert_eq!(guard.mag_def, 140);
    assert_eq!(guard.elem_weak, 0x08); // Poison

    let whelk = &monsters[256];
    assert_eq!(whelk.hp, 50000);
    assert_eq!(whelk.level, 4);
    assert_eq!(whelk.init_status, 0xDF);

    let non_zero_init = monsters.iter().filter(|m| m.init_status != 0).count();
    assert!(non_zero_init >= 200, "expected >=200 monsters with non-zero init_status, got {non_zero_init}");

    // AttackProp: 256 entries
    let attacks = AttackProp::decode_all(&rom).unwrap();
    assert_eq!(attacks.len(), 256);
    let fire = &attacks[0];
    assert_eq!(fire.mp_cost, 4);
    assert_eq!(fire.spell_power, 21);
    assert_eq!(fire.hit_rate, 150);
    assert_eq!(fire.element, 0x01);

    let fire_beam = &attacks[0x83];
    assert_eq!(fire_beam.mp_cost, 0);
    assert_eq!(fire_beam.spell_power, 60);
    assert_eq!(fire_beam.flags, 0x20_2000);

    // AttackAnimProp: 256 entries (#0x83 Fire Beam)
    let anim_props = AttackAnimProp::decode_all(&rom).unwrap();
    assert_eq!(anim_props.len(), 256);
    assert_eq!(anim_props[0x83].gfx1, 155);
    assert_eq!(anim_props[0x83].gfx2, 143);
    assert_eq!(anim_props[0x83].pal1, 84);
    assert_eq!(anim_props[0x83].script1, 350);
    assert_eq!(anim_props[0x83].sfx1, 0x9C);

    // All 660 AttackAnimScripts decode cleanly
    let mut non_empty_anim = 0;
    for id in 0..ATTACK_ANIM_SCRIPT_COUNT {
        let ops = decode_attack_anim_script(&rom, id).unwrap();
        if !ops.is_empty() {
            non_empty_anim += 1;
        }
    }
    assert!(non_empty_anim > 500);

    // All 384 MonsterAI scripts decode cleanly
    for id in 0..MONSTER_COUNT {
        let ai = decode_monster_ai(&rom, id).unwrap();
        assert!(!ai.main.is_empty(), "empty AI for monster {id}");
    }

    // BattleProp & BattleFormation: 576 entries
    let bprops = BattleProp::decode_all(&rom).unwrap();
    let bforms = BattleFormation::decode_all(&rom).unwrap();
    assert_eq!(bprops.len(), 576);
    assert_eq!(bforms.len(), 576);
    let _ = read_battle_music_table(&rom).unwrap();

    // ROM DTE table ($C0/DFA0, 128 pairs) & Mode 7 OpeningMarchAssets (CutsceneProg)
    let dte = ff6_rom::codec::text::decode_dte_table(&rom).unwrap();
    assert_eq!(dte[0], [0x3E, 0x7F]); // "e "
    assert_eq!(dte[3], [0x4D, 0x41]); // "th"
    assert_eq!(ff6_rom::codec::text::decode_dialog_en(&rom, &[0x83, 0x80, 0x00]), "the ");
    let march = ff6_rom::field::OpeningMarchAssets::decode(&rom).unwrap();
    assert_eq!(march.intro_frames, 202);
    assert_eq!(march.march_frames, 3300);
    assert!(march.cgram[0x11] != 0 && march.cgram[0x81] != 0);

    // CharProp: 64 entries
    let chars = CharProp::decode_all(&rom).unwrap();
    assert_eq!(chars.len(), 64);
    assert_eq!(chars[0].hp, 40);
    assert_eq!(chars[0].mp, 16);
    assert_eq!(chars[0].vigor, 31);
    assert_eq!(chars[0].mag_pwr, 39);
    assert_eq!(chars[32].hp, 68); // Wedge
    assert_eq!(chars[33].hp, 70); // Vicks

    // ItemProp: 256 entries
    let items = ItemProp::decode_all(&rom).unwrap();
    assert_eq!(items.len(), 256);
    assert_eq!(items[0].item_type, 1); // Dirk = Weapon
    assert_eq!(items[0].power, 26);
    assert_eq!(items[0].hit_rate_or_mdef, 180);
    assert_eq!(items[0].price, 150);

    // EsperProp: 27 entries
    let espers = EsperProp::decode_all(&rom).unwrap();
    assert_eq!(espers.len(), 27);
    assert_eq!(espers[0].level_bonus, 13); // Ramuh

    // Level-up & natural magic
    let (exp, hp_g, mp_g) = read_level_up_tables(&rom).unwrap();
    assert_eq!(exp.len(), 98);
    assert_eq!(hp_g.len(), 98);
    assert_eq!(mp_g.len(), 98);
    let (terra_mag, celes_mag) = read_natural_magic(&rom).unwrap();
    assert_eq!(terra_mag[0].1, 1); // Cure at Lv 1
    assert_eq!(celes_mag[0].1, 1); // Ice at Lv 1
}

#[test]
fn verify_field_maps_parallax_shops_and_fonts() {
    let rom = load_vanilla_rom();

    // MapProp: 416 maps; Map 18 = Narshe Cliffs
    let maps = MapProp::decode_all(&rom).unwrap();
    assert_eq!(maps.len(), 416);
    let map18 = &maps[18];
    assert_eq!(map18.width, 0); // Horizontal wrap
    assert_eq!(map18.height, 23);
    assert_eq!(map18.song, 23); // Omen
    assert_eq!(map18.parallax_mode, 2);
    assert_eq!(map18.bg2_shift, [7, 7]);
    assert_eq!(map18.battle_bg, 0);

    // MapParallax: 21 modes
    let parallax = MapParallax::decode_all(&rom).unwrap();
    assert_eq!(parallax.len(), 21);
    // Mode 0 = 1:1 (16/16), Mode 2 = half-speed BG2 X
    assert_eq!(parallax[0].bg2_mult_x, 16);
    assert_ne!(parallax[2].bg2_mult_x, 16);

    // ShopProp: 128 shops; Shop #0 = Weapon shop
    let shops = ShopProp::decode_all(&rom).unwrap();
    assert_eq!(shops.len(), 128);
    assert_eq!(shops[0].shop_type, 1);
    assert_eq!(&shops[0].items[..7], &[11, 84, 44, 29, 3, 68, 69]);

    // InitNPCSwitch
    let switches = read_init_npc_switches(&rom).unwrap();
    assert_eq!(switches.len(), 128);

    // vehicle.4bpp & standing Magitek Armor frame (tile 168)
    let veh = read_vehicle_gfx(&rom).unwrap();
    assert_eq!(veh.len(), VEHICLE_GFX_LEN);
    let frame = decode_vehicle_32x32(veh, MAGITEK_LEFT_STAND_TILE, false);
    assert!(frame.iter().any(|&px| px != 0), "Magitek Armor tile 168 must be non-blank");

    // small_font.en.2bpp punctuation verification (Section 1.7)
    for ch in ['0', 'A', 'z', '!', '?', '/', ':', '-', '.', ',', '%'] {
        let glyph = decode_small_font_glyph(&rom, ch).unwrap().expect("mapped char");
        assert!(glyph.iter().any(|&p| p != 0), "small_font glyph '{ch}' must be non-blank");
    }

    // Large font verification
    let g_a = decode_large_font_glyph(&rom, 0x20).unwrap(); // 'A'
    assert!(g_a.width > 0 && g_a.rows.iter().any(|&r| r != 0));

    // BGR555 full-range scaling
    assert_eq!(bgr555_to_rgba(0x7FFF), [255, 255, 255, 255]);
    assert_eq!(bgr555_to_rgba(0x0000), [0, 0, 0, 255]);
    assert_eq!(bgr555_to_rgba(0x001F), [255, 0, 0, 255]);
    assert_eq!(bgr555_to_rgba(0x03E0), [0, 255, 0, 255]);
    assert_eq!(bgr555_to_rgba(0x7C00), [0, 0, 255, 255]);
}

#[test]
fn verify_sound_tables_and_spc_upload_blocks() {
    let rom = load_vanilla_rom();
    let blocks = read_spc_upload_blocks(&rom).unwrap();
    let dests: Vec<u16> = blocks.iter().map(|b| b.spc_dest).collect();
    assert_eq!(dests, vec![0x0200, 0x2C00, 0x4800, 0x1B00, 0x1A80, 0x1A00]);
    assert_eq!(blocks[0].data.len(), 0x17B7); // 6,071-byte SPC700 driver
    assert_eq!(blocks[1].data.len(), 0x1C00); // 7,168-byte SFX scripts in FF3 US 1.1

    let meta = SoundMetadata::decode(&rom).unwrap();
    assert_eq!(meta.num_songs, 85);
    assert_eq!(meta.samples.len(), 63);
    assert_eq!(meta.song_ptrs.len(), 85);
    assert_eq!(meta.song_instruments.len(), 85);

    // Song 23 (Omen) and Song 1 (Opening Theme) readable
    let omen = meta.read_song_data(&rom, 23).unwrap();
    assert!(!omen.is_empty());
    let sample1 = meta.read_sample_brr(&rom, 1).unwrap();
    assert!(!sample1.is_empty());
}

#[test]
fn verify_sram_roundtrip_and_checksum() {
    let mut sram = SramFile::new_valid();
    assert!(sram.is_valid());

    let mut slot = SaveSlot::new_empty();
    slot.set_gil(123_456);
    slot.set_map_id(18);
    slot.set_party_xy(10, 12);
    slot.set_event_bit(267, true);
    slot.set_inventory_slot(0, 0, 5);
    sram.save_slot(1, &mut slot).unwrap();

    let loaded = sram.load_slot(1).unwrap();
    assert!(loaded.is_checksum_valid());
    assert_eq!(loaded.gil(), 123_456);
    assert_eq!(loaded.map_id(), 18);
    assert_eq!(loaded.party_xy(), (10, 12));
    assert!(loaded.get_event_bit(267));
    assert_eq!(loaded.inventory_slot(0), (0, 5));
}

#[test]
fn verify_monster_stencils_portraits_40x40_triggers_wob_and_battle_events() {
    let rom = load_vanilla_rom();

    // 1. Monster stencil decoding against real ROM MonsterGfxProp ($D2/7000), MonsterStencil ($D2/A820), MonsterGfx ($E9/7000)
    let gfx_prop = rom.hirom_slice(0xD2_7000, 5).unwrap(); // Monster #0 (Guard)
    let ptr_raw = u16::from_le_bytes([gfx_prop[0], gfx_prop[1]]);
    let is_3bpp = (ptr_raw & 0x8000) != 0;
    let gfx_off = ((ptr_raw & 0x7FFF) as u32) * 8;
    let is_large_16x16 = (gfx_prop[3] & 0x80) != 0;
    let stencil_id = gfx_prop[4] as u32;
    let stencil_len = if is_large_16x16 { 32 } else { 8 };
    let stencil_base = if is_large_16x16 { 0xD2_C020 } else { 0xD2_A820 };
    let stencil = rom
        .hirom_slice(stencil_base + stencil_id * (stencil_len as u32), stencil_len)
        .unwrap();
    let tile_stream = rom.hirom_slice(0xE9_7000 + gfx_off, 4096).unwrap();
    let (w, h, pixels) = decode_monster_stencil(stencil, tile_stream, is_large_16x16, is_3bpp);
    assert!(w == 64 || w == 128);
    assert_eq!(w, h);
    assert_eq!(pixels.len(), w * h);
    assert!(
        pixels.iter().any(|&p| p != 0),
        "Guard monster stencil must decode visible pixels"
    );

    // 2. 40x40 Portrait decoding ($ED/1D00) + Vicks (char 15 -> portrait 14)
    assert_eq!(character_portrait_index(0), 0);
    assert_eq!(character_portrait_index(15), 14);
    let terra_raw = rom.hirom_slice(0xED_1D00, 800).unwrap();
    let terra_40x40 = decode_portrait_40x40(terra_raw);
    assert_eq!(terra_40x40.len(), 1600);
    let lit = terra_40x40.iter().filter(|&&p| p != 0).count();
    assert!(lit > 400, "Terra 40x40 portrait must decode visible pixels, got {lit}");

    // 3. Map Event Triggers ($C4/0000) for Map 19 (Narshe Intro -> First Magitek Battle $CC/9B71)
    let triggers = decode_map_event_triggers(&rom, 19).unwrap();
    assert!(
        triggers.iter().any(|t| t.event_offset == 0x029B71),
        "Map 19 must include Narshe Intro First Battle trigger $CC/9B71"
    );

    // 4. Real ROM World of Balance Mode 7 tilemap, tiles, palette, and Airship gfx
    let wob = WorldMapRomData::decode_wob(&rom).unwrap();
    assert!(wob.tilemap.len() >= 1024);
    assert!(wob.tiles_gfx.len() >= 1024);
    assert_eq!(wob.palette_bgr555.len(), 128);
    assert!(wob.airship_gfx.len() >= 512);

    // 5. Real ROM Battle Event script decoding ($D0/9800)
    let ev0 = decode_battle_event_script(&rom, 0).unwrap();
    assert!(!ev0.is_empty() && *ev0.last().unwrap() == 0xFF);
}

#[test]
fn exhaustive_rom_tables_and_sound_assets_sweep() {
    let rom = load_vanilla_rom();

    // Every monster (384), attack (256), item (256), shop (128), map (416), esper (27)
    let monsters = MonsterProp::decode_all(&rom).unwrap();
    assert_eq!(monsters.len(), 384);
    assert!(monsters.iter().any(|m| m.hp > 30_000));

    let attacks = AttackProp::decode_all(&rom).unwrap();
    assert_eq!(attacks.len(), 256);

    let items = ItemProp::decode_all(&rom).unwrap();
    assert_eq!(items.len(), 256);

    let shops = ShopProp::decode_all(&rom).unwrap();
    assert_eq!(shops.len(), 128);

    let maps = MapProp::decode_all(&rom).unwrap();
    assert_eq!(maps.len(), 416);

    // Every song (0..85) and every BRR sample (1..=63) decodes without out-of-bounds panics
    let meta = SoundMetadata::decode(&rom).unwrap();
    let mut non_empty_songs = 0usize;
    for song_id in 0..meta.num_songs as usize {
        if let Ok(data) = meta.read_song_data(&rom, song_id) {
            if !data.is_empty() {
                non_empty_songs += 1;
            }
        }
    }
    assert!(non_empty_songs >= 80, "expected >=80 readable ROM songs, got {non_empty_songs}");

    let mut non_empty_samples = 0usize;
    for sample_id in 1..=meta.samples.len() {
        if let Ok(brr) = meta.read_sample_brr(&rom, sample_id) {
            if !brr.is_empty() {
                non_empty_samples += 1;
            }
        }
    }
    assert!(non_empty_samples >= 50, "expected >=50 readable BRR samples, got {non_empty_samples}");

    // All 14 playable portraits decode to 1600 pixels with visible art
    for char_id in 0..14u8 {
        let p_idx = character_portrait_index(char_id) as u32;
        let raw = rom.hirom_slice(0xED_1D00 + p_idx * 800, 800).unwrap();
        let px = decode_portrait_40x40(raw);
        assert_eq!(px.len(), 1600);
        assert!(px.iter().any(|&c| c != 0), "portrait {char_id} must be non-blank");
    }
}

#[test]
fn sram_multi_slot_roundtrip_and_bitflip_corruption_detection() {
    let mut sram = SramFile::new_valid();
    for slot_idx in 1..=3usize {
        let mut slot = SaveSlot::new_empty();
        slot.set_gil(10_000 * slot_idx as u32);
        slot.set_map_id(18 + slot_idx as u16);
        slot.set_party_xy(5 + slot_idx as u8, 7 + slot_idx as u8);
        slot.set_event_bit(100 + slot_idx * 17, true);
        sram.save_slot(slot_idx, &mut slot).unwrap();
    }
    let bytes = sram.raw.clone();
    let reloaded = SramFile::from_bytes(&bytes).unwrap();
    assert!(reloaded.is_valid());
    for slot_idx in 1..=3usize {
        let slot = reloaded.load_slot(slot_idx).unwrap();
        assert!(slot.is_checksum_valid(), "slot {slot_idx} checksum must be valid");
        assert_eq!(slot.gil(), 10_000 * slot_idx as u32);
        assert_eq!(slot.map_id(), 18 + slot_idx as u16);
        assert_eq!(slot.party_xy(), (5 + slot_idx as u8, 7 + slot_idx as u8));
        assert!(slot.get_event_bit(100 + slot_idx * 17));
    }

    // Flipping a single bit inside Slot 1 payload must invalidate Slot 1's checksum!
    let mut corrupted = bytes;
    corrupted[0x0042] ^= 0x01;
    let bad = SramFile::from_bytes(&corrupted).unwrap();
    assert!(
        !bad.load_slot(1).unwrap().is_checksum_valid(),
        "Single-bit corruption in SRAM Slot 1 must fail checksum verification"
    );
    // Slots 2 and 3 remain intact
    assert!(bad.load_slot(2).unwrap().is_checksum_valid());
    assert!(bad.load_slot(3).unwrap().is_checksum_valid());
}
