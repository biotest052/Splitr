use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Wav,
    Flac,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stems {
    Vocals,
    Instrumental,
    #[default]
    Both,
}

impl Stems {
    pub fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Vocals => &["Vocals"],
            Self::Instrumental => &["Instrumental"],
            Self::Both => &["Vocals", "Instrumental"],
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub format: Format,
    pub stems: Stems,
    pub output: Option<PathBuf>,
    pub compact_sidebar: bool,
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
        let path = Self::path()?;
        let directory = path.parent().context("Invalid settings path")?;
        fs::create_dir_all(directory)?;
        let mut staging = tempfile::NamedTempFile::new_in(directory)?;
        staging.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        staging.as_file().sync_all()?;
        staging.persist(path)?;
        Ok(())
    }
}
