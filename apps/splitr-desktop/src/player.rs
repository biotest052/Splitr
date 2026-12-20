//! Audio output for one song: the original and its stems, mixed live.

use anyhow::{Context, Result};
use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use splitr_core::mix::Mixer;
use std::{path::PathBuf, sync::Arc};

pub struct Track {
    pub path: PathBuf,
    pub label: String,
    /// Stem name, which decides the colour; empty for the original.
    pub stem: String,
    pub muted: bool,
    pub solo: bool,
    pub volume: f32,
}

impl Track {
    pub fn new(path: PathBuf, label: impl Into<String>, stem: impl Into<String>) -> Self {
        Self {
            path,
            label: label.into(),
            stem: stem.into(),
            muted: false,
            solo: false,
            volume: 1.,
        }
    }
}

pub struct Player {
    /// The song this belongs to (the job input), or the single file previewed.
    pub source: PathBuf,
    /// A mixer view with several lanes, as opposed to a one-file preview.
    pub mixer_view: bool,
    pub tracks: Vec<Track>,
    /// `None` while the tracks are decoding.
    pub engine: Option<Engine>,
    pub serial: u64,
    /// A/B: hear the untouched original instead of the stems.
    pub original: bool,
    /// Visible part of the timeline, as fractions.
    pub view: (f32, f32),
    /// Loop in seconds.
    pub looped: Option<(f64, f64)>,
    /// Where to start once decoding finishes, and whether to play.
    pub pending: (f64, bool),
}

impl Player {
    pub fn playing(&self) -> bool {
        self.engine
            .as_ref()
            .map_or(self.pending.1, |e| e.mixer.playing())
    }

    pub fn position(&self) -> f64 {
        self.engine.as_ref().map_or(self.pending.0, |engine| {
            engine.mixer.position() as f64 / f64::from(engine.rate)
        })
    }

    pub fn set_playing(&mut self, playing: bool) {
        match &self.engine {
            Some(engine) => engine.mixer.set_playing(playing),
            None => self.pending.1 = playing,
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        match &self.engine {
            Some(engine) => engine
                .mixer
                .seek((seconds.max(0.) * f64::from(engine.rate)) as usize),
            None => self.pending.0 = seconds.max(0.),
        }
    }

    /// Pushes mute, solo, volume, A/B and loop choices to the mixer.
    pub fn apply(&self) {
        let Some(engine) = &self.engine else {
            return;
        };
        let soloed = self.tracks.iter().any(|track| track.solo);
        for (index, track) in self.tracks.iter().enumerate() {
            let audible = !self.mixer_view || self.audible(track, soloed);
            engine
                .mixer
                .set_gain(index, if audible { track.volume } else { 0. });
        }
        let frames = |seconds: f64| (seconds * f64::from(engine.rate)) as usize;
        engine
            .mixer
            .set_loop(self.looped.map(|(a, b)| (frames(a), frames(b))));
    }

    pub fn audible(&self, track: &Track, soloed: bool) -> bool {
        let is_original = track.stem.is_empty();
        if self.original {
            is_original
        } else if soloed {
            track.solo
        } else {
            !is_original && !track.muted
        }
    }
}

pub struct Engine {
    pub mixer: Arc<Mixer>,
    pub rate: u32,
    _stream: cpal::Stream,
}

fn output() -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
    let device = cpal::default_host()
        .default_output_device()
        .context("No audio output device")?;
    let config = device.default_output_config()?;
    Ok((device, config))
}

/// The sample rate tracks must be decoded at.
pub fn output_rate() -> Result<u32> {
    Ok(output()?.1.sample_rate())
}

impl Engine {
    pub fn new(tracks: Vec<Arc<Vec<i16>>>, rate: u32) -> Result<Self> {
        let (device, supported) = output()?;
        let format = supported.sample_format();
        let mut config: cpal::StreamConfig = supported.into();
        config.sample_rate = rate;
        let mixer = Arc::new(Mixer::new(tracks));
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, mixer.clone()),
            SampleFormat::I16 => build::<i16>(&device, config, mixer.clone()),
            SampleFormat::I32 => build::<i32>(&device, config, mixer.clone()),
            SampleFormat::U16 => build::<u16>(&device, config, mixer.clone()),
            other => Err(anyhow::anyhow!("Unsupported audio format {other}")),
        }?;
        stream.play()?;
        Ok(Self {
            mixer,
            rate,
            _stream: stream,
        })
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mixer: Arc<Mixer>,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let mut stereo = Vec::new();
    Ok(device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            stereo.resize(out.len() / channels * 2, 0.);
            mixer.fill(&mut stereo);
            for (frame, pair) in out.chunks_mut(channels).zip(stereo.chunks(2)) {
                if frame.len() == 1 {
                    frame[0] = T::from_sample((pair[0] + pair[1]) / 2.);
                    continue;
                }
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = T::from_sample(pair.get(channel).copied().unwrap_or(0.));
                }
            }
        },
        |error| tracing::warn!(%error, "Audio output"),
        None,
    )?)
}
