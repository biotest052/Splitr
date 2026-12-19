use crate::settings::Settings;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio::process::Command;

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
}

pub fn database_path() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("No application data directory")?
        .join("splitr/history.sqlite"))
}

async fn query(database: &Path, sql: &str) -> Result<Vec<u8>> {
    fs::create_dir_all(database.parent().context("Invalid history database path")?)?;
    let output = Command::new("sqlite3")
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

pub async fn load(database: &Path) -> Result<Vec<Record>> {
    let output = query(database, "SELECT payload FROM (SELECT id, payload FROM job_history ORDER BY id DESC LIMIT 200) ORDER BY id;").await?;
    String::from_utf8(output)?
        .lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

pub async fn append(database: &Path, record: &Record) -> Result<()> {
    let encoded = serde_json::to_string(record)?.replace('\'', "''");
    query(
        database,
        &format!("INSERT INTO job_history (payload) VALUES ('{encoded}');"),
    )
    .await?;
    Ok(())
}
