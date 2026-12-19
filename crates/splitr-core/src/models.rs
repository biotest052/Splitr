use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use tokio::process::Command;

#[derive(Clone, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub creator: String,
    pub architecture: String,
    pub filename: String,
    pub download_size: String,
    pub source: String,
    pub download: String,
    pub sha256: String,
    pub license: String,
    pub vocals_sdr: Option<Benchmark>,
    pub instrumental_sdr: Option<Benchmark>,
}

#[derive(Clone, Deserialize)]
pub struct Benchmark {
    pub db: f32,
    pub dataset: String,
    pub method: String,
    pub source: String,
}

#[derive(Deserialize)]
struct Catalog {
    schema_version: u32,
    models: Vec<Model>,
}

pub fn catalog() -> Result<Vec<Model>> {
    let catalog: Catalog = serde_json::from_str(include_str!(
        "../../../resources/model_catalog/catalog.json"
    ))?;
    ensure!(
        catalog.schema_version == 1,
        "Unsupported model catalog version"
    );
    for model in &catalog.models {
        ensure!(
            Path::new(&model.filename)
                .file_name()
                .is_some_and(|name| name == model.filename.as_str())
                && model.filename.ends_with(".onnx")
                && model.download.starts_with("https://")
                && model.sha256.len() == 64
                && model.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid catalog model {}",
            model.id
        );
    }
    Ok(catalog.models)
}

pub fn model_directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("No application data directory")?
        .join("splitr/models"))
}

impl Model {
    pub fn path(&self) -> Result<PathBuf> {
        Ok(model_directory()?.join(&self.filename))
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        ensure!(
            path.symlink_metadata()?.file_type().is_file(),
            "Model must be a regular file"
        );
        let mut input = fs::File::open(path)?;
        ensure!(
            input.metadata()?.len() <= 80_000_000,
            "Model exceeds expected size"
        );
        let mut digest = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        ensure!(
            digest
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                == self.sha256,
            "The file does not match the catalog checkpoint"
        );
        Ok(())
    }

    pub async fn install(&self, local: Option<PathBuf>) -> Result<()> {
        let destination = self.path()?;
        let directory = model_directory()?;
        fs::create_dir_all(&directory)?;
        let staging = tempfile::NamedTempFile::new_in(directory)?;
        if let Some(local) = local {
            let model = self.clone();
            return tokio::task::spawn_blocking(move || {
                model.verify(&local)?;
                fs::copy(local, staging.path())?;
                model.verify(staging.path())?;
                staging.persist_noclobber(destination)?;
                Ok(())
            })
            .await?;
        }
        let output = Command::new("curl")
            .args([
                "--disable",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-filesize",
                "80000000",
                "--output",
            ])
            .arg(staging.path())
            .arg(&self.download)
            .kill_on_drop(true)
            .output()
            .await
            .context("Install curl to download models")?;
        ensure!(
            output.status.success(),
            "Download failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        self.verify(staging.path())?;
        staging.persist_noclobber(destination)?;
        Ok(())
    }
}
