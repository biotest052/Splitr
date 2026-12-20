use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// 16-bit WAV. The name is kept so older history rows still load.
    #[default]
    Wav,
    Wav24,
    WavFloat,
    Flac,
    Mp3,
}

impl Format {
    pub const ALL: [Self; 5] = [
        Self::Wav,
        Self::Wav24,
        Self::WavFloat,
        Self::Flac,
        Self::Mp3,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wav => "16-bit WAV",
            Self::Wav24 => "24-bit",
            Self::WavFloat => "32-bit float",
            Self::Flac => "FLAC",
            Self::Mp3 => "MP3",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav | Self::Wav24 | Self::WavFloat => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
        }
    }

    /// Needs more than 16 bits from the worker.
    pub fn is_high_resolution(self) -> bool {
        matches!(self, Self::Wav24 | Self::WavFloat)
    }

    pub(crate) fn encoder(self) -> &'static [&'static str] {
        match self {
            Self::Wav => &["-c:a", "pcm_s16le"],
            Self::Wav24 => &["-c:a", "pcm_s24le"],
            Self::WavFloat => &["-c:a", "pcm_f32le"],
            Self::Flac => &["-c:a", "flac"],
            Self::Mp3 => &["-c:a", "libmp3lame", "-b:a", "320k"],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stems {
    Vocals,
    Instrumental,
    #[default]
    Both,
    /// Every stem the model produces (four or six, Demucs only).
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    Fast,
    #[default]
    Balanced,
    Best,
}

/// How more than one selected model is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelMode {
    #[default]
    Single,
    /// One job that averages every model's stems.
    Ensemble,
    /// One job per model, to listen side by side.
    Compare,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub format: Format,
    pub stems: Stems,
    pub output: Option<PathBuf>,
    pub compact_sidebar: bool,
    pub preset: Preset,
    /// Stem file name; `{song}`, `{stem}` and `{model}` are replaced.
    pub template: String,
    pub open_folder: bool,
    pub notify: bool,
    pub light_theme: bool,
    pub model: Option<String>,
    pub mode: ModelMode,
    pub extra_models: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: Format::default(),
            stems: Stems::default(),
            output: None,
            compact_sidebar: false,
            preset: Preset::default(),
            template: "{stem}".into(),
            open_folder: true,
            notify: true,
            light_theme: false,
            model: None,
            mode: ModelMode::default(),
            extra_models: Vec::new(),
        }
    }
}

/// Writes a file so that readers see either the old or the new content.
pub(crate) fn write_atomically(path: &std::path::Path, content: &[u8]) -> Result<()> {
    let directory = path.parent().context("Invalid file path")?;
    fs::create_dir_all(directory)?;
    let mut staging = tempfile::NamedTempFile::new_in(directory)?;
    staging.write_all(content)?;
    staging.as_file().sync_all()?;
    staging.persist(path)?;
    Ok(())
}

impl Settings {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("No application configuration directory")?
            .join("splitr/settings.toml"))
    }

    pub fn load() -> Result<Self> {
        match fs::read_to_string(Self::path()?) {
            Ok(content) => Ok(toml::from_str(&content)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        write_atomically(&Self::path()?, toml::to_string_pretty(self)?.as_bytes())
    }
}
