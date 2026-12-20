use crate::{analysis, settings::write_atomically, tools};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::io::AsyncReadExt;

#[derive(Debug, Deserialize)]
pub struct AudioInfo {
    pub sample_rate: String,
    pub channels: u16,
    pub codec_name: String,
    pub duration: Option<String>,
}

impl AudioInfo {
    pub fn seconds(&self) -> Option<f64> {
        self.duration
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
    }
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<AudioInfo>,
    format: Container,
}

#[derive(Deserialize)]
struct Container {
    duration: Option<String>,
}

pub async fn inspect(path: &Path) -> Result<AudioInfo> {
    ensure!(path.is_file(), "Choose a regular audio file");
    let output = tools::command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name,sample_rate,channels,duration:format=duration",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .kill_on_drop(true)
        .output()
        .await
        .context("Install FFmpeg to inspect audio files")?;
    ensure!(output.status.success(), "This audio file could not be read");
    let probe: Probe = serde_json::from_slice(&output.stdout)?;
    let mut stream = probe
        .streams
        .into_iter()
        .next()
        .context("No audio track found")?;
    stream.duration = stream.duration.or(probe.format.duration);
    Ok(stream)
}

const EXTENSIONS: [&str; 10] = [
    "wav", "flac", "mp3", "m4a", "aac", "ogg", "opus", "aiff", "aif", "wma",
];

/// Files as given; folders are searched (not through links) for audio, up to `limit`.
pub fn expand(paths: Vec<PathBuf>, limit: usize) -> Vec<PathBuf> {
    fn walk(directory: &Path, depth: u8, found: &mut Vec<PathBuf>, limit: usize) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if found.len() >= limit {
                return;
            }
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && depth < 8 => walk(&path, depth + 1, found, limit),
                Ok(kind)
                    if kind.is_file()
                        && path.extension().is_some_and(|extension| {
                            EXTENSIONS
                                .iter()
                                .any(|known| extension.eq_ignore_ascii_case(known))
                        }) =>
                {
                    found.push(path)
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            walk(&path, 0, &mut found, limit);
        } else {
            found.push(path);
        }
    }
    found
}

/// Loudness outline of a file: `peaks` are 0.0..=1.0, evenly spaced over `seconds`.
#[derive(Debug, Default)]
pub struct Waveform {
    pub peaks: Vec<f32>,
    pub seconds: f64,
    pub bpm: Option<u16>,
    pub key: Option<String>,
}

const RATE: usize = 8000;
/// Peaks per second, enough to zoom into.
const PER_SECOND: usize = 100;

async fn decode(path: &Path, rate: usize, channels: &str) -> Result<Vec<i16>> {
    ensure!(path.is_file(), "Audio file is missing");
    let mut child = tools::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-ac", channels, "-ar"])
        .arg(rate.to_string())
        .args(["-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("Install FFmpeg to read audio files")?;
    let mut output = child
        .stdout
        .take()
        .context("Could not read decoded audio")?;
    let mut buffer = [0; 65536];
    let mut low_byte = None;
    let mut samples = Vec::new();
    // Two hours of stereo at 48 kHz.
    const MOST: usize = 2 * 60 * 60 * 48000 * 2;
    loop {
        let count = output.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        for &byte in &buffer[..count] {
            match low_byte.take() {
                None => low_byte = Some(byte),
                Some(low) => samples.push(i16::from_le_bytes([low, byte])),
            }
        }
        ensure!(samples.len() <= MOST, "This audio file is too long to load");
    }
    ensure!(
        child.wait().await?.success(),
        "This audio file could not be decoded"
    );
    ensure!(!samples.is_empty(), "This audio file is empty");
    Ok(samples)
}

/// Interleaved stereo at `rate`, for playback.
pub async fn decode_stereo(path: &Path, rate: u32) -> Result<Vec<i16>> {
    decode(path, rate as usize, "2").await
}

fn cache_file(path: &Path) -> Option<PathBuf> {
    let metadata = path.metadata().ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let mut digest = Sha256::new();
    digest.update(path.as_os_str().as_encoded_bytes());
    digest.update(metadata.len().to_le_bytes());
    digest.update(modified.as_nanos().to_le_bytes());
    let name: String = digest.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(dirs::cache_dir()?.join("splitr/waveforms").join(name))
}

// seconds (f64), bpm (u16, 0 = unknown), key length (u8), key, then one byte per peak
fn pack(wave: &Waveform) -> Vec<u8> {
    let key = wave.key.as_deref().unwrap_or("");
    let mut bytes = wave.seconds.to_le_bytes().to_vec();
    bytes.extend(wave.bpm.unwrap_or(0).to_le_bytes());
    bytes.push(key.len() as u8);
    bytes.extend(key.as_bytes());
    bytes.extend(wave.peaks.iter().map(|peak| (peak * 255.).round() as u8));
    bytes
}

fn unpack(bytes: &[u8]) -> Option<Waveform> {
    let seconds = f64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
    let bpm = u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?);
    let length = usize::from(*bytes.get(10)?);
    let key = std::str::from_utf8(bytes.get(11..11 + length)?).ok()?;
    let peaks: Vec<f32> = bytes[11 + length..]
        .iter()
        .map(|&byte| f32::from(byte) / 255.)
        .collect();
    (!peaks.is_empty() && seconds.is_finite()).then(|| Waveform {
        peaks,
        seconds,
        bpm: (bpm > 0).then_some(bpm),
        key: (!key.is_empty()).then(|| key.to_owned()),
    })
}

/// Peaks, tempo and key of a file, remembered on disk between launches.
pub async fn waveform(path: &Path) -> Result<Waveform> {
    let cache = cache_file(path);
    if let Some(wave) = cache
        .as_ref()
        .and_then(|cache| fs::read(cache).ok())
        .and_then(|bytes| unpack(&bytes))
    {
        return Ok(wave);
    }
    let samples = decode(path, RATE, "1").await?;
    let wave = tokio::task::spawn_blocking(move || {
        let peaks = samples
            .chunks(RATE / PER_SECOND)
            .map(|block| {
                f32::from(block.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0)) / 32768.
            })
            .collect();
        Waveform {
            peaks,
            seconds: samples.len() as f64 / RATE as f64,
            bpm: analysis::tempo(&samples, RATE),
            key: analysis::key(&samples, RATE),
        }
    })
    .await?;
    if let Some(cache) = cache {
        // A cache that cannot be written only costs time on the next launch.
        let _ = write_atomically(&cache, &pack(&wave));
    }
    Ok(wave)
}
