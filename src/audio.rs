//! In-app playback of audio and voice messages.
//!
//! Voice messages are Opus in an Ogg container, which Symphonia can split into packets but
//! not decode; those packets go to a separate Opus decoder. Output is plain samples.

use std::{
    fs::File,
    num::NonZero,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use opus_decoder::OpusDecoder;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, buffer::SamplesBuffer};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::CODEC_TYPE_OPUS,
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// Decoded audio is held in memory; this is about 350 MB of stereo at 48 kHz.
const MAX_SAMPLES: usize = 48_000 * 2 * 15 * 60;

pub struct Pcm {
    samples: Vec<f32>,
    channels: u16,
    rate: u32,
}

pub fn decode(path: &Path) -> Result<Pcm> {
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .context("unsupported audio file")?
        .format;
    let track = format.default_track().context("no audio track")?;
    let track_id = track.id;
    if track.codec_params.codec == CODEC_TYPE_OPUS {
        let channels = track.codec_params.channels.map_or(1, |c| c.count());
        // Samples the encoder added at the start, recorded in the stream header.
        let skip = track
            .codec_params
            .extra_data
            .as_deref()
            .and_then(|header| header.get(10..12))
            .map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
        return decode_opus(format.as_mut(), track_id, channels, skip);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .context("unsupported audio codec")?;

    let mut pcm = Pcm {
        samples: Vec::new(),
        channels: 0,
        rate: 0,
    };
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            // Symphonia reports the end of the file as an unexpected end of stream.
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged packet is skipped rather than ending playback.
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        let spec = *decoded.spec();
        pcm.channels = u16::try_from(spec.channels.count())?;
        pcm.rate = spec.rate;
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        pcm.samples.extend_from_slice(buffer.samples());
        if pcm.samples.len() > MAX_SAMPLES {
            bail!("the recording is too long to play here");
        }
    }
    if pcm.samples.is_empty() {
        bail!("the file holds no audio");
    }
    Ok(pcm)
}

fn decode_opus(
    format: &mut dyn FormatReader,
    track_id: u32,
    channels: usize,
    skip: usize,
) -> Result<Pcm> {
    const RATE: u32 = 48_000;
    let mut decoder =
        OpusDecoder::new(RATE, channels).map_err(|e| anyhow!("opus decoder: {e:?}"))?;
    let mut frame = vec![0.0; OpusDecoder::MAX_FRAME_SIZE_48K * channels];
    let mut samples = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        // A damaged packet is skipped rather than ending playback.
        if let Ok(frames) = decoder.decode_float(&packet.data, &mut frame, false) {
            samples.extend_from_slice(&frame[..frames * channels]);
        }
        if samples.len() > MAX_SAMPLES {
            bail!("the recording is too long to play here");
        }
    }
    samples.drain(..(skip * channels).min(samples.len()));
    if samples.is_empty() {
        bail!("the file holds no audio");
    }
    Ok(Pcm {
        samples,
        channels: u16::try_from(channels)?,
        rate: RATE,
    })
}

impl Pcm {
    pub fn duration(&self) -> Duration {
        let frames = self.samples.len() as f64 / f64::from(self.channels.max(1));
        Duration::from_secs_f64(frames / f64::from(self.rate.max(1)))
    }
}

/// What the bubble of the current recording shows.
#[derive(Clone)]
pub struct Playback {
    pub id: String,
    pub position: Duration,
    pub duration: Duration,
    pub playing: bool,
}

struct Current {
    id: String,
    /// Kept to restart or seek after the player has run out.
    samples: SamplesBuffer,
    duration: Duration,
    player: Player,
}

type Decoded = (String, Result<Pcm>);

/// Plays one recording at a time.
pub struct AudioPlayer {
    output: Option<MixerDeviceSink>,
    current: Option<Current>,
    loading: Option<mpsc::Receiver<Decoded>>,
}

impl AudioPlayer {
    pub fn new() -> Self {
        Self {
            output: None,
            current: None,
            loading: None,
        }
    }

    /// Plays or pauses `id`, decoding its file first if it is not the current one.
    pub fn toggle(&mut self, id: &str, path: PathBuf, wake: eframe::egui::Context) {
        if let Some(current) = self.current.as_ref().filter(|c| c.id == id) {
            if current.player.empty() {
                current.player.append(current.samples.clone());
                current.player.play();
            } else if current.player.is_paused() {
                current.player.play();
            } else {
                current.player.pause();
            }
            return;
        }
        self.current = None;
        let (sender, receiver) = mpsc::channel();
        self.loading = Some(receiver);
        let id = id.to_owned();
        std::thread::spawn(move || {
            // Fails when another recording was chosen meanwhile.
            let _ = sender.send((id, decode(&path)));
            wake.request_repaint();
        });
    }

    pub fn seek(&mut self, id: &str, fraction: f32) {
        let Some(current) = self.current.as_ref().filter(|c| c.id == id) else {
            return;
        };
        if current.player.empty() {
            current.player.append(current.samples.clone());
            current.player.pause();
        }
        let position = current.duration.mul_f32(fraction.clamp(0.0, 1.0));
        if let Err(error) = current.player.try_seek(position) {
            log::warn!("could not seek: {error}");
        }
    }

    /// Starts a recording that finished decoding.
    pub fn poll(&mut self) -> Result<()> {
        let Some(receiver) = &self.loading else {
            return Ok(());
        };
        let (id, decoded) = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.loading = None;
                bail!("the file could not be decoded");
            }
        };
        self.loading = None;
        let pcm = decoded?;
        if self.output.is_none() {
            let mut output =
                DeviceSinkBuilder::open_default_sink().context("no audio output device")?;
            output.log_on_drop(false);
            self.output = Some(output);
        }
        let Some(output) = &self.output else {
            return Ok(());
        };
        let duration = pcm.duration();
        let channels = NonZero::new(pcm.channels).ok_or_else(|| anyhow!("no audio channels"))?;
        let rate = NonZero::new(pcm.rate).ok_or_else(|| anyhow!("no sample rate"))?;
        let samples = SamplesBuffer::new(channels, rate, pcm.samples);
        let player = Player::connect_new(output.mixer());
        player.append(samples.clone());
        self.current = Some(Current {
            id,
            samples,
            duration,
            player,
        });
        Ok(())
    }

    pub fn state(&self) -> Option<Playback> {
        self.current.as_ref().map(|current| {
            let finished = current.player.empty();
            Playback {
                id: current.id.clone(),
                position: if finished {
                    Duration::ZERO
                } else {
                    current.player.get_pos().min(current.duration)
                },
                duration: current.duration,
                playing: !finished && !current.player.is_paused(),
            }
        })
    }

    pub fn stop(&mut self) {
        self.current = None;
        self.loading = None;
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    /// Run with `WA_AUDIO_SAMPLE=<file> cargo test -- --ignored`.
    #[test]
    #[ignore = "needs an audio file"]
    fn decodes_the_sample() {
        let path = std::env::var("WA_AUDIO_SAMPLE").unwrap();
        let pcm = decode(path.as_ref()).unwrap();
        let seconds = pcm.duration().as_secs_f32();
        println!("{} Hz, {} channels, {seconds:.2} s", pcm.rate, pcm.channels);
        if let Ok(out) = std::env::var("WA_AUDIO_DUMP") {
            let bytes: Vec<u8> = pcm.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            std::fs::write(out, bytes).unwrap();
        }
        assert!(seconds > 0.5);
    }
}
