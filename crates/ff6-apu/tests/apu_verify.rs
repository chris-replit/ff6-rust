use ff6_apu::{
    AudioCommandLog, EnvMode, Ff6Apu, GLOBAL_COUNTER_PERIOD, SDsp, SpscRingBuffer,
    brr_clamp_and_wrap15, gaussian_interpolate, lfsr_to_signed15,
};
use ff6_rom::Rom;

fn load_vanilla_rom() -> Rom {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vanilla/ff3.sfc");
    Rom::from_file(path).expect("failed to load vanilla/ff3.sfc")
}

#[test]
fn fix1_brr_clamp_then_wrap15() {
    assert_eq!(brr_clamp_and_wrap15(16383), 16383);
    assert_eq!(brr_clamp_and_wrap15(16384), -16384);
    assert_eq!(brr_clamp_and_wrap15(20000), -12768);
    // Clamp to 32767 first, then wrap to signed 15-bit -> -1
    assert_eq!(brr_clamp_and_wrap15(40000), -1);
    // Clamp to -32768 first, then wrap to signed 15-bit -> 0
    assert_eq!(brr_clamp_and_wrap15(-40000), 0);
}

#[test]
fn fix2_global_counter_period_30720() {
    assert_eq!(GLOBAL_COUNTER_PERIOD, 30720);
    let mut dsp = SDsp::new();
    let mut ram = [0u8; 65536];
    dsp.global_counter = 0;
    dsp.step_sample(&mut ram);
    assert_eq!(dsp.global_counter, 30719);
    dsp.step_sample(&mut ram);
    assert_eq!(dsp.global_counter, 30718);
}

#[test]
fn fix3_lfsr_noise_signed15() {
    assert_eq!(lfsr_to_signed15(0x0000), 0);
    assert_eq!(lfsr_to_signed15(0x3FFF), 32766);
    assert_eq!(lfsr_to_signed15(0x4000), -32768);
    assert_eq!(lfsr_to_signed15(0x7FFF), -2);
}

#[test]
fn fix4_gaussian_wrap3_clamp_and_mask_even() {
    // Result is always even (& !1) and matches hardware wrap-then-clamp
    let out = gaussian_interpolate(0x80, 16000, 16000, 16000, 16000);
    assert_eq!(out & 1, 0);
    assert!(out > 14000 && out <= 16384);

    // Extreme values must wrap first 3 terms to i16 before adding 4th term & clamping
    let extreme = gaussian_interpolate(0x00, 32767, 32767, 32767, 32767);
    assert_eq!(extreme & 1, 0);
}

#[test]
fn fix5_non_looping_brr_drains_3_groups_before_silence() {
    let mut dsp = SDsp::new();
    let mut ram = [0u8; 65536];
    dsp.write_reg(0x6C, 0x20); // unreset, unmute, echo write off
    dsp.write_reg(0x5D, 0x02); // DIR = $0200
    // Sample 0 at $0300
    ram[0x0200] = 0x00;
    ram[0x0201] = 0x03;
    // 1-block BRR at $0300 with END=1, LOOP=0 (header = 0x01)
    ram[0x0300] = 0x01;
    for i in 1..9 {
        ram[0x0300 + i] = 0x55;
    }
    dsp.write_reg(0x04, 0x00); // SRCN = 0
    dsp.write_reg(0x02, 0x00); // PITCH lo
    dsp.write_reg(0x03, 0x10); // PITCH = 0x1000 (1 sample/step)
    dsp.write_reg(0x05, 0x00); // GAIN mode
    dsp.write_reg(0x07, 0x7F); // Direct GAIN max
    dsp.write_reg(0x4C, 0x01); // KON voice 0

    // Step past KON delay (5 samples) + first 4 samples (hits END=1 on 4th group -> sets drain_groups = 3)
    for _ in 0..10 {
        dsp.step_sample(&mut ram);
    }
    assert_ne!(dsp.endx & 1, 0, "ENDX bit 0 should be set");
    assert!(
        dsp.voices[0].drain_groups > 0 || dsp.voices[0].env > 0,
        "voice must still be draining its 12-sample ring buffer rather than instant-silencing"
    );

    // Step enough samples for all 3 drain groups (12 samples) to finish
    for _ in 0..20 {
        dsp.step_sample(&mut ram);
    }
    assert_eq!(dsp.voices[0].drain_groups, 0);
    assert_eq!(dsp.voices[0].env_mode, EnvMode::Release);
    assert_eq!(dsp.voices[0].env, 0);
}

#[test]
fn fix6_kof_level_sensitive_and_flg_soft_reset() {
    let mut dsp = SDsp::new();
    let mut ram = [0u8; 65536];
    dsp.write_reg(0x6C, 0x20); // unreset
    dsp.write_reg(0x05, 0x00);
    dsp.write_reg(0x07, 0x7F);
    dsp.write_reg(0x4C, 0x01); // KON voice 0
    dsp.write_reg(0x5C, 0x01); // KOF held high during KON delay

    // During KON delay, voice starts in Attack; once KON delay finishes, level-sensitive KOF puts it in Release
    for _ in 0..6 {
        dsp.step_sample(&mut ram);
    }
    assert_eq!(dsp.voices[0].env_mode, EnvMode::Release);

    // Clear KOF, re-KON, then trigger FLG bit 7 soft-reset
    dsp.write_reg(0x5C, 0x00);
    dsp.write_reg(0x4C, 0x01);
    for _ in 0..6 {
        dsp.step_sample(&mut ram);
    }
    assert_eq!(dsp.voices[0].env_mode, EnvMode::Attack);
    dsp.write_reg(0x6C, 0xA0); // FLG bit 7 = soft reset
    dsp.step_sample(&mut ram);
    assert_eq!(dsp.voices[0].env_mode, EnvMode::Release);
    assert_eq!(dsp.voices[0].env, 0);
}

#[test]
fn fix7_adsr_decay_to_sustain_threshold() {
    let mut dsp = SDsp::new();
    let mut ram = [0u8; 65536];
    dsp.write_reg(0x6C, 0x20);
    dsp.write_reg(0x05, 0xFF); // ADSR enabled, AR=15, DR=7
    dsp.write_reg(0x06, 0xA0); // SL = 5 (adsr2 >> 5 == 5), SR = 0
    dsp.voices[0].env_mode = EnvMode::Decay;
    dsp.voices[0].env = 0x0600; // (env >> 8) == 6 != 5
    dsp.voices[0].kon_delay = 0;

    // Step until (env >> 8) reaches 5
    let mut transitioned = false;
    for _ in 0..500 {
        dsp.step_sample(&mut ram);
        if dsp.voices[0].env_mode == EnvMode::Sustain {
            assert_eq!(dsp.voices[0].env >> 8, 5);
            transitioned = true;
            break;
        }
    }
    assert!(
        transitioned,
        "ADSR must transition from Decay to Sustain at (env >> 8) == (adsr2 >> 5)"
    );
}

#[test]
fn real_rom_akao_driver_renders_audible_pcm() {
    let rom = load_vanilla_rom();
    let mut apu = Ff6Apu::from_rom(&rom).unwrap();
    // Play Song 23 (Omen — Narshe Cliffs / Magitek March)
    apu.play_song(&rom, 23, 0xFF).unwrap();
    assert_eq!(apu.current_song, Some(23));
    assert!(apu.log.contains(&AudioCommandLog::PlaySong {
        song_id: 23,
        volume: 0xFF
    }));

    // Render 0.5 seconds (16,000 stereo samples at 32 kHz) and verify non-silent audio
    let mut pcm = vec![0i16; 16_000 * 2];
    apu.render_i16(&mut pcm);
    let peak = pcm.iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(
        peak > 100,
        "real SPC700+S-DSP AKAO driver should render audible PCM for Omen, got peak={peak}"
    );

    // Trigger menu SFX and battle SFX
    apu.play_menu_sfx(0x20);
    apu.play_sfx(0x9C, 0x80, 0xFF);
    assert!(
        apu.log
            .contains(&AudioCommandLog::PlayMenuSfx { cmd: 0x20 })
    );
    assert!(apu.log.contains(&AudioCommandLog::PlaySfx {
        sfx_id: 0x9C,
        pan: 0x80,
        volume: 0xFF
    }));
}

#[test]
fn lock_free_spsc_ring_buffer_roundtrip() {
    let rb = SpscRingBuffer::new(1024);
    let src: Vec<f32> = (0..600).map(|i| i as f32 * 0.001).collect();
    assert_eq!(rb.push_slice(&src), 600);
    assert_eq!(rb.available_read(), 600);

    let mut dst = vec![0.0f32; 400];
    assert_eq!(rb.pop_slice(&mut dst), 400);
    assert_eq!(&dst[..], &src[..400]);

    // Push again to exercise wrap-around
    assert_eq!(rb.push_slice(&src), 600);
    let mut dst2 = vec![0.0f32; 800];
    assert_eq!(rb.pop_slice(&mut dst2), 800);
    assert_eq!(&dst2[..200], &src[400..600]);
    assert_eq!(&dst2[200..800], &src[..600]);
}

#[test]
fn mod_audio_override_replaces_bgm_and_mixes_sfx() {
    struct TestModAudio {
        override_song: u8,
        sfx_level: f32,
        bgm_calls: usize,
        sfx_calls: usize,
    }
    impl ff6_apu::ModAudioOverride for TestModAudio {
        fn render_song_override(&mut self, song_id: u8, out: &mut [f32]) -> bool {
            self.bgm_calls += 1;
            if song_id == self.override_song {
                out.fill(0.25);
                true
            } else {
                false
            }
        }
        fn mix_sfx_overrides(&mut self, out: &mut [f32]) {
            self.sfx_calls += 1;
            for s in out.iter_mut() {
                *s = (*s + self.sfx_level).clamp(-1.0, 1.0);
            }
        }
    }

    let rom = load_vanilla_rom();
    let mut apu = Ff6Apu::from_rom(&rom).unwrap();
    let mut hook = TestModAudio {
        override_song: 23,
        sfx_level: 0.125,
        bgm_calls: 0,
        sfx_calls: 0,
    };

    // Overridden song ID 23: BGM replaced with 0.25, then +0.125 SFX mixed = 0.375
    apu.play_song(&rom, 23, 0xFF).unwrap();
    let mut buf = vec![0.0f32; 64];
    apu.render_f32_with_override(&mut buf, Some(&mut hook));
    assert_eq!(hook.bgm_calls, 1);
    assert_eq!(hook.sfx_calls, 1);
    assert!(buf.iter().all(|&s| (s - 0.375).abs() < 1e-6));

    // Un-overridden song ID 5: falls back to native SPC700+S-DSP AKAO driver, still mixes SFX
    apu.play_song(&rom, 5, 0xFF).unwrap();
    let mut native_buf = vec![0.0f32; 64];
    apu.render_f32_with_override(&mut native_buf, Some(&mut hook));
    assert_eq!(hook.bgm_calls, 2);
    assert_eq!(hook.sfx_calls, 2);
}

#[test]
fn multi_song_real_rom_akao_playback_and_sfx_trigger() {
    let rom = load_vanilla_rom();
    let mut apu = Ff6Apu::from_rom(&rom).unwrap();

    // Test Title/Omen (2), Battle Theme (36), and Narshe (57) through real SPC700+S-DSP
    let mut rms_by_song = Vec::new();
    for &song_id in &[2u8, 36u8, 57u8] {
        apu.play_song(&rom, song_id, 0xFF).unwrap();
        let mut pcm = vec![0i16; 16_000 * 2]; // 0.5s stereo at 32 kHz
        apu.render_i16(&mut pcm);
        let sum_sq: f64 = pcm.iter().map(|&s| (s as f64) * (s as f64)).sum();
        let rms = (sum_sq / pcm.len() as f64).sqrt();
        assert!(
            rms > 25.0,
            "ROM song {song_id} must produce audible stereo PCM through SPC700+S-DSP, got RMS={rms:.2}"
        );
        rms_by_song.push(rms);

        // Trigger real FF6 SFX (153, 193) mid-song and verify continued non-silent stereo output
        apu.play_sfx(153, 0xFF, 0x80);
        apu.play_sfx(193, 0xFF, 0x80);
        let mut sfx_pcm = vec![0i16; 4_000 * 2];
        apu.render_i16(&mut sfx_pcm);
        assert!(
            sfx_pcm.iter().any(|&s| s != 0),
            "APU must remain audible after SFX triggers during song {song_id}"
        );
    }
    // Distinct songs must not produce identical RMS signatures
    assert!(
        (rms_by_song[0] - rms_by_song[1]).abs() > 1.0
            || (rms_by_song[1] - rms_by_song[2]).abs() > 1.0,
        "Different ROM songs must render distinct audio waveforms: {rms_by_song:?}"
    );
}

#[test]
fn multithreaded_spsc_ring_buffer_stress() {
    use std::sync::Arc;
    use std::thread;

    const TOTAL_SAMPLES: usize = 100_000;
    let ring = Arc::new(SpscRingBuffer::new(1024));
    let prod_ring = Arc::clone(&ring);

    let producer = thread::spawn(move || {
        let mut sent = 0usize;
        let mut chunk = [0.0f32; 64];
        while sent < TOTAL_SAMPLES {
            let n = (TOTAL_SAMPLES - sent).min(chunk.len());
            for (i, slot) in chunk[..n].iter_mut().enumerate() {
                *slot = ((sent + i) % 1024) as f32 / 1024.0;
            }
            let pushed = prod_ring.push_slice(&chunk[..n]);
            sent += pushed;
            if pushed == 0 {
                thread::yield_now();
            }
        }
    });

    let mut received = 0usize;
    let mut out = [0.0f32; 96];
    while received < TOTAL_SAMPLES {
        let n = ring.pop_slice(&mut out);
        for (i, &val) in out[..n].iter().enumerate() {
            let expected = ((received + i) % 1024) as f32 / 1024.0;
            assert!(
                (val - expected).abs() < 1e-6,
                "SPSC corruption at sample {}: expected {expected}, got {val}",
                received + i
            );
        }
        received += n;
        if n == 0 {
            thread::yield_now();
        }
    }
    producer.join().unwrap();
    assert_eq!(received, TOTAL_SAMPLES);
}
