//! `mandalia.json`: how a product is checked and run.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub checks: Vec<Check>,
    pub run: Run,
    #[serde(default)]
    pub schedules: Vec<Timer>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    pub run: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub command: String,
    pub health: String,
    /// The folder with the finished pages, for publishing.
    pub pages: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timer {
    pub name: String,
    pub cron: String,
    #[serde(default = "utc")]
    pub timezone: String,
    pub command: String,
}

fn utc() -> String {
    "UTC".into()
}

pub const PORT: u16 = 3000;

pub fn read(text: &str) -> Result<Manifest> {
    let m: Manifest = serde_json::from_str(text).context("mandalia.json could not be read")?;
    if m.schema != 1 {
        bail!("mandalia.json has schema {}, not 1", m.schema);
    }
    if m.checks.is_empty() || !m.run.health.starts_with('/') || m.run.pages.contains("..") {
        bail!("mandalia.json needs checks, a health address starting with / and a pages folder inside the product");
    }
    for t in &m.schedules {
        crate::schedule::next(&t.cron, &t.timezone, chrono::Utc::now()).with_context(|| format!("The schedule {} is not right", t.name))?;
    }
    Ok(m)
}

pub async fn load(dir: &Path) -> Result<Manifest> {
    read(&tokio::fs::read_to_string(dir.join("mandalia.json")).await.context("mandalia.json is missing")?)
}
