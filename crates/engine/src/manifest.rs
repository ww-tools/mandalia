//! `mandalia.json`: how a product is checked and run.
use anyhow::{Context, Result, bail};
pub use domain::tools::Tools;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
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
    pub test: Option<String>,
    /// What a developer runs before handing in.
    #[serde(default = "npm_check")]
    pub self_check: String,
    /// Builds the pages, to try new tests on the product without the change.
    #[serde(default = "npm_build")]
    pub build: String,
    /// The folder other products receive; only a library has one.
    pub shares: Option<String>,
    /// Libraries an old product still holds as a copy in `vendor/<slug>`: read, never written.
    #[serde(default)]
    pub libraries: Vec<String>,
    /// The product is mandalia itself: for the person it is the running app.
    #[serde(default)]
    pub mandalia: bool,
    pub checks: Vec<Check>,
    pub run: Run,
    #[serde(default)]
    pub schedules: Vec<Timer>,
    /// Short names of the other products this one uses.
    #[serde(default)]
    pub uses: Vec<String>,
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
    /// More than the ordinary 1 processor. All three may be left out.
    #[serde(default, deserialize_with = "processors")]
    pub processors: Option<u32>,
    /// Gigabytes of memory, more than the ordinary 1.
    #[serde(default, deserialize_with = "memory_gb")]
    pub memory_gb: Option<u32>,
    #[serde(default, deserialize_with = "graphics_card")]
    pub graphics_card: Option<bool>,
}

fn whole<'de, D: Deserializer<'de>>(d: D, name: &str) -> Result<Option<u32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    match v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| (1..=1024).contains(n)) {
        Some(n) => Ok(Some(n)),
        None => Err(D::Error::custom(format!("\"{name}\" under \"run\" must be a whole number from 1 to 1024, not {v}"))),
    }
}

fn processors<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    whole(d, "processors")
}

fn memory_gb<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    whole(d, "memory_gb")
}

fn graphics_card<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    v.as_bool().map(Some).ok_or_else(|| D::Error::custom(format!("\"graphics_card\" under \"run\" must be true or false, not {v}")))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timer {
    pub name: String,
    pub cron: String,
    #[serde(default = "utc")]
    pub timezone: String,
    pub command: String,
    /// Makes it a check: it lists what is waiting, and mandalia files a ticket with these words.
    pub files_ticket: Option<domain::wanted::FilesTicket>,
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
    let mut m: Manifest = serde_json::from_str(text).context("mandalia.json could not be read")?;
    if m.schema != 1 {
        bail!("mandalia.json has schema {}, not 1", m.schema);
    }
    if m.checks.is_empty() || !m.run.health.starts_with('/') || m.run.pages.contains("..") {
        bail!("mandalia.json needs checks, a health address starting with / and a pages folder inside the product");
    }
    if let Some(folder) = m.shares.as_deref().filter(|f| !domain::libraries::is_folder(f)) {
        bail!("\"shares\" in mandalia.json must be a folder inside the product, such as petal, not {folder:?}");
    }
    if let Some(name) = m.libraries.iter().find(|n| !domain::libraries::is_slug(n)) {
        bail!("\"libraries\" in mandalia.json takes short names, such as petal, not {name:?}");
    }
    for t in &m.schedules {
        crate::schedule::next(&t.cron, &t.timezone, chrono::Utc::now()).with_context(|| format!("The schedule {} is not right", t.name))?;
        if t.files_ticket.as_ref().is_some_and(|f| !f.is_right()) {
            bail!("\"files_ticket\" of the schedule {} needs a title, a body, criteria and a limit from 1 to {}", t.name, domain::wanted::MOST);
        }
    }
    let mut seen = std::collections::HashSet::new();
    m.uses.retain(|u| seen.insert(u.clone()));
    Ok(m)
}

pub async fn load(dir: &Path) -> Result<Manifest> {
    read(&tokio::fs::read_to_string(dir.join("mandalia.json")).await.context("mandalia.json is missing")?)
}

/// Writes a plan's tools into a new product's `mandalia.json`, keeping the rest as it is laid out.
pub async fn name_tools(dir: &Path, tools: &Tools) -> Result<()> {
    if *tools == Tools::Web {
        return Ok(());
    }
    let file = dir.join("mandalia.json");
    let text = tokio::fs::read_to_string(&file).await.context("mandalia.json is missing")?;
    let new = text.replacen("\"schema\": 1,", &format!("\"schema\": 1,\n  \"tools\": {},", serde_json::to_string(tools)?), 1);
    anyhow::ensure!(read(&new)?.tools == *tools, "the plan's tools could not be written into mandalia.json");
    Ok(tokio::fs::write(&file, new).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mandalia_and_the_template_describe_themselves_correctly() {
        let template = read(include_str!("../../../template/mandalia.json")).unwrap();
        assert_eq!((template.tools, template.build.as_str()), (Tools::Web, "npm run build"));
        assert_eq!(read(include_str!("../../../mandalia.json")).unwrap().tools, Tools::Rust);
    }

    #[tokio::test]
    async fn a_new_product_names_the_tools_of_its_plan() {
        let dir = std::env::temp_dir().join(format!("mandalia-name-tools-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        tokio::fs::write(dir.join("mandalia.json"), include_str!("../../../template/mandalia.json")).await.unwrap();
        let tools: Tools = serde_json::from_str(r#"{"languages":{"python":"3.13.11"}}"#).unwrap();
        name_tools(&dir, &tools).await.unwrap();
        assert_eq!(load(&dir).await.unwrap().tools, tools);
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    fn with(tools: &str, run: &str) -> Result<Manifest> {
        read(&format!(r#"{{"schema":1,{tools}"checks":[{{"name":"t","run":"t"}}],"run":{{"command":"c","health":"/h","pages":"dist"{run}}}}}"#))
    }

    #[test]
    fn a_file_from_before_reads_as_it_did() {
        let m = with("", "").unwrap();
        assert_eq!((m.tools, m.run.processors, m.run.memory_gb, m.run.graphics_card), (Tools::Web, None, None, None));
    }

    #[test]
    fn a_product_can_ask_for_more_and_nonsense_is_refused_by_name() {
        let m = with(r#""tools":"rust-ml","#, r#","processors":4,"memory_gb":8,"graphics_card":true"#).unwrap();
        assert_eq!((m.tools, m.run.processors, m.run.memory_gb, m.run.graphics_card), (Tools::RustMl, Some(4), Some(8), Some(true)));
        for (key, value) in
            [("processors", "0"), ("processors", "1.5"), ("memory_gb", "-4"), ("memory_gb", r#""8g""#), ("memory_gb", "5000"), ("graphics_card", r#""yes""#), ("graphics_card", "null"), ("disk", "3")]
        {
            let why = format!("{:#}", with("", &format!(r#","{key}":{value}"#)).unwrap_err());
            assert!(why.contains(key), "{why}");
        }
        let why = format!("{:#}", with(r#""tools":"cobol","#, "").unwrap_err());
        assert!(why.contains("cobol") && why.contains("rust-ml"), "{why}");
    }
}
