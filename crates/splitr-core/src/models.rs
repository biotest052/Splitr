use crate::{settings::Tuning, tools, worker};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub creator: String,
    pub architecture: String,
    pub filename: String,
    pub download_size: String,
    pub source: String,
    #[serde(default)]
    pub download: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub worker_files: Vec<String>,
    pub config_download: Option<String>,
    pub license: String,
    /// "vocals", "instrumental" or "multi".
    pub purpose: String,
    pub vocals_sdr: Option<Benchmark>,
    pub instrumental_sdr: Option<Benchmark>,
    /// Settings that measured closest to a reference on one test track.
    #[serde(default)]
    pub recommended: Option<Tuning>,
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
        let basename = |name: &str| Path::new(name).file_name().is_some_and(|file| file == name);
        ensure!(
            basename(&model.filename)
                && basename(&model.id)
                && model.worker_files.iter().all(|name| basename(name))
                && (model.is_worker_model() || model.filename.ends_with(".onnx"))
                && (model.download.is_empty() && model.is_worker_model()
                    || model.download.starts_with("https://")
                        && model.sha256.len() == 64
                        && model.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()))
                && model
                    .config_download
                    .as_ref()
                    .is_none_or(|url| url.starts_with("https://") && model.worker_files.len() == 2),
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
    pub fn is_worker_model(&self) -> bool {
        !self.worker_files.is_empty()
    }

    pub fn is_demucs(&self) -> bool {
        self.filename.ends_with(".yaml")
    }

    /// Stem names the worker writes for this model.
    pub fn stems(&self) -> &'static [&'static str] {
        if !self.is_demucs() {
            &["Vocals", "Instrumental"]
        } else if self.filename.ends_with("_6s.yaml") {
            &["Vocals", "Drums", "Bass", "Guitar", "Piano", "Other"]
        } else {
            &["Vocals", "Drums", "Bass", "Other"]
        }
    }

    /// Bytes this model occupies on disk.
    pub fn disk_size(&self) -> u64 {
        let files = if self.is_worker_model() {
            self.worker_files.as_slice()
        } else {
            std::slice::from_ref(&self.filename)
        };
        let Ok(directory) = self.directory() else {
            return 0;
        };
        files
            .iter()
            .filter_map(|name| directory.join(name).symlink_metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    }

    /// Deletes the downloaded files of this model only.
    pub fn remove(&self) -> Result<()> {
        if self.is_worker_model() {
            // `id` was checked to be a plain name when the catalog was read.
            fs::remove_dir_all(self.directory()?)?;
        } else {
            fs::remove_file(self.path()?)?;
        }
        Ok(())
    }

    /// Size announced by the catalog, in bytes.
    pub fn expected_size(&self) -> Option<u64> {
        let (number, unit) = self.download_size.split_once(' ')?;
        let scale = match unit {
            "MB" => 1e6,
            "GB" => 1e9,
            _ => return None,
        };
        Some((number.parse::<f64>().ok()? * scale) as u64)
    }

    pub fn directory(&self) -> Result<PathBuf> {
        let directory = model_directory()?;
        Ok(if self.is_worker_model() {
            directory.join(&self.id)
        } else {
            directory
        })
    }

    pub fn path(&self) -> Result<PathBuf> {
        Ok(self.directory()?.join(&self.filename))
    }

    pub fn verify_installation(&self) -> Result<()> {
        if self.is_worker_model() {
            self.verify_worker_files(&self.directory()?)
        } else {
            self.verify(&self.path()?)
        }
    }

    fn verify_worker_files(&self, directory: &Path) -> Result<()> {
        for name in &self.worker_files {
            let path = directory.join(name);
            let metadata = path
                .symlink_metadata()
                .with_context(|| format!("Missing model file {name}"))?;
            ensure!(metadata.file_type().is_file(), "Invalid model file {name}");
            let length = metadata.len();
            if name.ends_with(".yaml") {
                ensure!(
                    (1..=1_000_000).contains(&length),
                    "Invalid configuration size for {name}"
                );
            } else {
                ensure!(
                    (1_000_000..=2_000_000_000).contains(&length),
                    "Invalid checkpoint size for {name}"
                );
                let mut header = [0; 2];
                fs::File::open(&path)?.read_exact(&mut header)?;
                ensure!(
                    header == *b"PK" || header[0] == 0x80,
                    "Invalid checkpoint format for {name}"
                );
            }
        }
        Ok(())
    }

    async fn install_worker_model(&self, report: &mut impl FnMut(InstallProgress)) -> Result<()> {
        let root = model_directory()?;
        fs::create_dir_all(&root)?;
        let staging = tempfile::Builder::new()
            .prefix(".model-")
            .tempdir_in(&root)?;
        let watched = staging.path().to_owned();
        let download = self.fetch_worker_files(staging.path());
        tokio::pin!(download);
        let mut timer = tokio::time::interval(std::time::Duration::from_millis(500));
        loop {
            tokio::select! {
                result = &mut download => break result?,
                _ = timer.tick() => report(InstallProgress::Downloading(directory_size(&watched))),
            }
        }
        report(InstallProgress::Verifying);
        self.verify_worker_files(staging.path())?;
        let destination = self.directory()?;
        ensure!(
            !destination.exists(),
            "A model installation already exists for {}",
            self.name
        );
        fs::rename(staging.path(), destination)?;
        Ok(())
    }

    async fn fetch_worker_files(&self, staging: &Path) -> Result<()> {
        if let Some(config_url) = &self.config_download {
            let config = self
                .worker_files
                .iter()
                .find(|name| name.ends_with(".yaml"))
                .context("Missing model configuration name")?;
            self.download_asset(&self.download, &staging.join(&self.filename), "1000000000")
                .await?;
            self.verify(&staging.join(&self.filename))?;
            self.download_asset(config_url, &staging.join(config), "1000000")
                .await?;
            let manifest = serde_json::json!({
                "vr_download_list": {}, "mdx_download_list": {}, "mdx_download_vip_list": {},
                "demucs_download_list": {}, "mdx23c_download_list": {}, "mdx23c_download_vip_list": {},
                "roformer_download_list": { "Roformer Model: Gabox FV10": { (&self.filename): config } }
            });
            fs::write(
                staging.join("download_checks.json"),
                serde_json::to_vec(&manifest)?,
            )?;
        }
        let output = tools::command_path(worker::executable()?)
            .args([
                "--download_model_only",
                "--model_filename",
                &self.filename,
                "--model_file_dir",
            ])
            .arg(staging)
            .kill_on_drop(true)
            .output()
            .await
            .context("Could not start the model downloader")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail = stderr.len().saturating_sub(2200);
            anyhow::bail!(
                "Model installation failed: {}",
                &stderr[stderr.ceil_char_boundary(tail)..]
            );
        }
        Ok(())
    }

    async fn download_asset(&self, url: &str, path: &Path, max_size: &str) -> Result<()> {
        let output = tools::command("curl")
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
                max_size,
                "--output",
            ])
            .arg(path)
            .arg(url)
            .kill_on_drop(true)
            .output()
            .await?;
        ensure!(
            output.status.success(),
            "Download failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        ensure!(
            path.symlink_metadata()?.file_type().is_file(),
            "Model must be a regular file"
        );
        let mut input = fs::File::open(path)?;
        ensure!(
            input.metadata()?.len()
                <= if self.is_worker_model() {
                    1_000_000_000
                } else {
                    80_000_000
                },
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
        self.install_with_progress(local, |_| {}).await
    }

    pub async fn install_with_progress(
        &self,
        local: Option<PathBuf>,
        mut report: impl FnMut(InstallProgress),
    ) -> Result<()> {
        if self.is_worker_model() {
            ensure!(
                local.is_none(),
                "This model requires its catalog configuration and weights"
            );
            return self.install_worker_model(&mut report).await;
        }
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
        let mut command = tools::command("curl");
        command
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
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let child = command.spawn().context("Install curl to download models")?;
        let request = child.wait_with_output();
        tokio::pin!(request);
        let mut timer = tokio::time::interval(std::time::Duration::from_millis(250));
        let mut last_bytes = 0;
        let output = loop {
            tokio::select! {
                result = &mut request => break result?,
                _ = timer.tick() => {
                    let bytes = staging.as_file().metadata()?.len();
                    if bytes != last_bytes {
                        last_bytes = bytes;
                        report(InstallProgress::Downloading(bytes));
                    }
                }
            }
        };
        ensure!(
            output.status.success(),
            "Download failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        report(InstallProgress::Verifying);
        self.verify(staging.path())?;
        staging.persist_noclobber(destination)?;
        Ok(())
    }
}

fn directory_size(directory: &Path) -> u64 {
    fs::read_dir(directory).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    })
}

pub enum InstallProgress {
    Downloading(u64),
    Verifying,
}
