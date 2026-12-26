//! Deterministic, offline audition of the actual game mixer. The event script
//! drives the same control surface as the player, without an audio device.
use super::engine::{MusicDecoder, MusicScene, MusicShared, Stinger};
use std::io::{self, BufWriter, Write};

const RATE: u32 = 44_100;
const SECONDS: u32 = 52;

fn header(w: &mut impl Write, frames: u32) -> io::Result<()> {
    let size = frames * 4;
    w.write_all(b"RIFF")?;
    w.write_all(&(size + 36).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&RATE.to_le_bytes())?;
    w.write_all(&(RATE * 4).to_le_bytes())?;
    w.write_all(&4u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&size.to_le_bytes())
}

pub fn render() -> io::Result<()> {
    std::fs::create_dir_all("target")?;
    let mut w = BufWriter::new(std::fs::File::create("target/score-preview.wav")?);
    header(&mut w, RATE * SECONDS)?;
    let shared = MusicShared::new();
    shared.set_master(1.);
    shared.set_volume(1.);
    shared.set_seed(11);
    shared.set_day(0.82);
    if let Some(biome) = crate::data::BIOMES.iter().position(|b| b.key == "lush") {
        shared.set_biome(biome);
    }
    let mut decoder = MusicDecoder::new(shared.clone(), RATE as f32);
    for second in 0..SECONDS {
        match second {
            0 => shared.set_scene(MusicScene::Planet),
            9 => shared.trigger_stinger(Stinger::Scan),
            13 => shared.set_scene(MusicScene::Flight),
            14..=20 => shared.set_intensity((second - 13) as f32 * 0.06),
            27 => {
                shared.set_scene(MusicScene::Space);
                shared.set_intensity(0.15);
            }
            36 => {
                shared.set_intensity(0.85);
                shared.set_scene(MusicScene::Warp);
                shared.set_warping(true);
            }
            39 => {
                shared.set_scene(MusicScene::Station);
                shared.set_warping(false);
                shared.set_intensity(0.);
            }
            41 => shared.trigger_stinger(Stinger::WarpArrival),
            _ => {}
        }
        for frame in 0..RATE {
            let left = (SECONDS - second) * RATE - frame;
            let fade = (left as f32 / (RATE * 2) as f32).min(1.);
            for _ in 0..2 {
                let sample = decoder.next().unwrap();
                if !sample.is_finite() || sample.abs() > crate::audio::MUSIC_PEAK {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "music output outside peak limit",
                    ));
                }
                w.write_all(&((sample * fade * 32767.).round() as i16).to_le_bytes())?;
            }
        }
    }
    w.flush()?;
    println!("SCORE_PREVIEW target/score-preview.wav {RATE} Hz stereo {SECONDS}s");
    Ok(())
}

#[test]
fn riff_header_includes_both_channels() {
    let mut data = Vec::new();
    header(&mut data, RATE).unwrap();
    assert_eq!(data.len(), 44);
    assert_eq!(data[40..], (RATE * 4).to_le_bytes());
}
