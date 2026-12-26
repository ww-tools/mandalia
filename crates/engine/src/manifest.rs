//! `mandalia.json`: how a product is checked and run.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    /// What its steps need beyond Node and a browser.
    #[serde(default)]
    pub tools: Tools,
    /// Fetches its packages, with only the npm registry in reach.
    #[serde(default = "npm_ci")]
    pub install: String,
    /// Run with the name of a test; passes when that test exists and passes. Vitest and Playwright when left out.
    #[serde(default)]
    pub test: Option<String>,
    /// What a developer runs before handing in.
    #[serde(default = "npm_check")]
    pub self_check: String,
    /// Builds the pages, to try new tests on the product without the change.
    #[serde(default = "npm_build")]
    pub build: String,
    pub checks: Vec<Check>,
    pub run: Run,
    #[serde(default)]
    pub schedules: Vec<Timer>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tools {
    #[default]
    Web,
    Rust,
}

impl Tools {
    /// The image for these tools, beside the ordinary one: mandalia/step:1 and mandalia/step-rust:1.
    pub fn image(self, step: &str) -> String {
        match (self, step.split_once(':')) {
            (Tools::Web, _) => step.to_owned(),
            (Tools::Rust, Some((name, version))) => format!("{name}-rust:{version}"),
            (Tools::Rust, None) => format!("{step}-rust"),
        }
    }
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

fn npm_ci() -> String {
    "npm ci --no-audit --no-fund".into()
}

fn npm_check() -> String {
    "npm run check".into()
}

fn npm_build() -> String {
    "npm run build".into()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mandalia_and_the_template_describe_themselves_correctly() {
        let template = read(include_str!("../../../template/mandalia.json")).unwrap();
        assert_eq!((template.tools, template.build.as_str()), (Tools::Web, "npm run build"));
        assert_eq!(read(include_str!("../../../mandalia.json")).unwrap().tools.image("mandalia/step:1"), "mandalia/step-rust:1");
    }
}
