use ebur128::{EbuR128, Mode};
use std::path::Path;
use windows::{
    Win32::Media::MediaFoundation::*,
    core::{HSTRING, Result},
};

const TARGET: f64 = -14.;
// Suits a modern track of -9 LUFS until the whole file can be measured.
pub const USUAL_GAIN: f64 = 0.56;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    lufs: f64,
    peak: f64,
}

impl Loudness {
    // A quiet track is raised only up to its own peak, so it never clips.
    pub fn gain(self) -> f64 {
        if !self.lufs.is_finite() || self.peak <= 0. {
            return 1.;
        }
        let gain = 10f64.powf((TARGET - self.lufs) / 20.);
        if gain > 1. {
            gain.min(self.peak.recip()).max(1.)
        } else {
            gain
        }
    }
}

// Decode the whole file faster than real time. None leaves the track unchanged.
pub fn measure(path: &Path) -> Option<Loudness> {
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
        let result = decode(path);
        let _ = MFShutdown();
        let meter = result.ok()??;
        let peak = (0..meter.channels())
            .filter_map(|channel| meter.sample_peak(channel).ok())
            .fold(0., f64::max);
        Some(Loudness {
            lufs: meter.loudness_global().ok()?,
            peak,
        })
    }
}

unsafe fn decode(path: &Path) -> Result<Option<EbuR128>> {
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
        let float = MFCreateMediaType()?;
        float.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        float.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(stream, None, &float)?;
        let format = reader.GetCurrentMediaType(stream)?;
        let Ok(mut meter) = EbuR128::new(
            format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
            format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            Mode::I | Mode::SAMPLE_PEAK,
        ) else {
            return Ok(None);
        };
        loop {
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut len))?;
                // Media Foundation returns whole float frames in the requested format.
                let frames = std::slice::from_raw_parts(data.cast::<f32>(), len as usize / 4);
                let added = meter.add_frames_f32(frames);
                buffer.Unlock()?;
                if added.is_err() {
                    return Ok(None);
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(Some(meter));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_reaches_the_target_without_clipping() {
        let gain = |lufs, peak| Loudness { lufs, peak }.gain();
        assert!((gain(-8., 1.) - 0.501).abs() < 0.001);
        assert!((gain(-20., 0.1) - 1.995).abs() < 0.001);
        assert_eq!(gain(-20., 0.8), 1.25);
        assert_eq!(gain(-20., 1.1), 1.);
        assert_eq!(gain(f64::NEG_INFINITY, 0.), 1.);
    }

    #[test]
    fn measures_a_wav_file_and_ignores_an_unreadable_one() {
        // EBU R128: a stereo 997 Hz sine at -23 dBFS measures -23 LUFS.
        let path = std::env::temp_dir().join(format!("musicx-{:016x}.wav", fastrand::u64(..)));
        let rate = 48000u32;
        let size = rate * 4 * 4;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 4).to_le_bytes());
        bytes.extend(b"\x04\0\x10\0data");
        bytes.extend(size.to_le_bytes());
        let peak = 10f64.powf(-23. / 20.);
        for i in 0..rate * 4 {
            let phase = f64::from(i) * 997. * std::f64::consts::TAU / f64::from(rate);
            let value = (phase.sin() * peak * 32767.) as i16;
            bytes.extend(value.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        let loudness = measure(&path);
        std::fs::write(&path, "not audio").unwrap();
        let broken = measure(&path);
        std::fs::remove_file(&path).unwrap();
        let loudness = loudness.unwrap();
        assert!((loudness.lufs + 23.).abs() < 0.1, "{loudness:?}");
        assert!((loudness.peak - peak).abs() < 0.001, "{loudness:?}");
        assert_eq!(broken, None);
    }
}
