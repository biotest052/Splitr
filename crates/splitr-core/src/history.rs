use crate::settings::{Settings, write_atomically};
use crate::tools;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
pub enum Outcome {
    Completed(Vec<PathBuf>),
    Failed(String),
    Cancelled,
}

#[derive(Serialize, Deserialize)]
pub struct Record {
    pub input: PathBuf,
    pub model_id: String,
    pub settings: Settings,
    pub outcome: Outcome,
    /// Other models of an ensemble.
    #[serde(default)]
    pub ensemble: Vec<String>,
    /// Stem name for each completed file.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Wall-clock and audio length, for speed estimates.
    #[serde(default)]
    pub took_seconds: Option<f64>,
    #[serde(default)]
    pub audio_seconds: Option<f64>,
    #[serde(default)]
    pub peak_memory: Option<u64>,
}

/// A job that had not finished when the app closed.
#[derive(Serialize, Deserialize)]
pub struct Queued {
    pub input: PathBuf,
    pub models: Vec<String>,
    pub settings: Settings,
}

fn data_file(name: &str) -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("No application data directory")?
        .join("splitr")
        .join(name))
}

pub fn database_path() -> Result<PathBuf> {
    data_file("history.sqlite")
}

pub fn queue_path() -> Result<PathBuf> {
    data_file("queue.json")
}

pub fn save_queue(path: &Path, queue: &[Queued]) -> Result<()> {
    write_atomically(path, &serde_json::to_vec(queue)?)
}

pub fn load_queue(path: &Path) -> Result<Vec<Queued>> {
    match fs::read(path) {
        Ok(content) => Ok(serde_json::from_slice(&content)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

async fn query(database: &Path, sql: &str) -> Result<Vec<u8>> {
    fs::create_dir_all(database.parent().context("Invalid history database path")?)?;
    let output = tools::command("sqlite3")
        .args(["-batch", "-bail", "-cmd", ".timeout 5000"])
        .arg(database)
        .arg(format!("CREATE TABLE IF NOT EXISTS job_history (id INTEGER PRIMARY KEY, payload TEXT NOT NULL); {sql}"))
        .kill_on_drop(true)
        .output()
        .await
        .context("Install sqlite3 to persist job history")?;
    ensure!(
        output.status.success(),
        "Job history database failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

/// The newest 200 jobs, oldest first, with their row ids.
pub async fn load(database: &Path) -> Result<Vec<(i64, Record)>> {
    let output = query(database, "SELECT id || char(9) || payload FROM (SELECT id, payload FROM job_history ORDER BY id DESC LIMIT 200) ORDER BY id;").await?;
    // Skip rows this version cannot read instead of hiding the whole history.
    Ok(String::from_utf8(output)?
        .lines()
        .filter_map(|line| {
            let (id, payload) = line.split_once('\t')?;
            Some((id.parse().ok()?, serde_json::from_str(payload).ok()?))
        })
        .collect())
}

/// Adds a row and returns its id.
pub async fn append(database: &Path, record: &Record) -> Result<i64> {
    let encoded = serde_json::to_string(record)?.replace('\'', "''");
    let output = query(
        database,
        &format!(
            "INSERT INTO job_history (payload) VALUES ('{encoded}'); SELECT last_insert_rowid();"
        ),
    )
    .await?;
    Ok(String::from_utf8(output)?.trim().parse()?)
}

pub async fn delete(database: &Path, id: i64) -> Result<()> {
    query(
        database,
        &format!("DELETE FROM job_history WHERE id = {id};"),
    )
    .await?;
    Ok(())
}

pub async fn clear(database: &Path) -> Result<()> {
    query(database, "DELETE FROM job_history;").await?;
    Ok(())
}
