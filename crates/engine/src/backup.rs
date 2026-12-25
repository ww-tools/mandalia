//! Backups: the database, the repositories and the attachments. Never the Claude sign-in.
use crate::Engine;
use crate::run::{run, run_with};
use crate::steps::path;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::time::Duration;
use tokio::fs;

const KEEP: usize = 14;
const LONG: Duration = Duration::from_secs(900);

#[derive(Clone, Debug, Serialize)]
pub struct Backup {
    pub file: String,
    pub size: u64,
    pub at: DateTime<Utc>,
}

impl Engine {
    fn database(&self) -> String {
        std::env::var("DATABASE_URL").unwrap_or_default()
    }

    pub async fn backups(&self) -> Result<Vec<Backup>> {
        let mut all = vec![];
        let mut d = fs::read_dir(self.config.data.join("backups")).await?;
        while let Some(f) = d.next_entry().await? {
            let file = f.file_name().to_string_lossy().into_owned();
            if file.ends_with(".tar.gz") {
                let m = f.metadata().await?;
                all.push(Backup { file, size: m.len(), at: m.modified()?.into() });
            }
        }
        all.sort_by_key(|a| std::cmp::Reverse(a.at));
        Ok(all)
    }

    pub async fn back_up(&self) -> Result<String> {
        let dir = self.config.data.join("backups");
        let name = format!("mandalia-{}.tar.gz", Utc::now().format("%Y%m%d-%H%M%S"));
        let dump = dir.join("database.dump");
        let o = run("pg_dump", &["--format=custom", "--no-owner", "-f", path(&dump)?, &self.database()], LONG).await?;
        ensure!(o.ok, "The database could not be saved: {}", o.stderr.trim());
        let part = dir.join("part.tmp");
        let o = run("tar", &["-czf", path(&part)?, "-C", path(&self.config.data)?, "backups/database.dump", "repos", "attachments"], LONG).await?;
        ensure!(o.ok, "The files could not be saved: {}", o.stderr.trim());
        fs::rename(&part, dir.join(&name)).await?;
        let _ = fs::remove_file(&dump).await;
        for old in self.backups().await?.into_iter().skip(KEEP) {
            let _ = fs::remove_file(dir.join(old.file)).await;
        }
        self.store.solved("backup").await?;
        Ok(name)
    }

    /// A backup nobody has restored is only a hope: the newest goes into an empty database and is counted.
    pub async fn prove_backup(&self) -> Result<()> {
        let newest = self.backups().await?.into_iter().next().context("there is no backup")?;
        let dir = self.config.data.join("runs/restore");
        let _ = fs::remove_dir_all(&dir).await;
        fs::create_dir_all(&dir).await?;
        let o = run("tar", &["-xzf", path(&self.config.data.join("backups").join(&newest.file))?, "-C", path(&dir)?, "backups/database.dump"], LONG).await?;
        ensure!(o.ok, "{}", o.stderr);
        let url = self.database();
        let (base, _) = url.rsplit_once('/').context("odd database address")?;
        let scratch = format!("{base}/mandalia_proof");
        let sql = |db: String, q: &'static str| async move { run_with("psql", &[&db, "-tAc", q], &[], LONG).await };
        sql(url.clone(), "drop database if exists mandalia_proof").await?;
        let o = sql(url.clone(), "create database mandalia_proof").await?;
        ensure!(o.ok, "{}", o.stderr);
        let r = run("pg_restore", &["--no-owner", "-d", &scratch, path(&dir.join("backups/database.dump"))?], LONG).await?;
        let n = sql(scratch, "select (select count(*) from products) + (select count(*) from tickets) + (select count(*) from events)").await?;
        sql(url, "drop database if exists mandalia_proof").await?;
        let _ = fs::remove_dir_all(&dir).await;
        ensure!(r.ok && n.ok && n.stdout.trim().parse::<i64>().is_ok(), "The newest backup could not be restored: {}", r.stderr.trim());
        Ok(())
    }

    /// Daily, and tried out weekly.
    pub(crate) async fn keep_backups(&self) -> Result<()> {
        let newest = self.backups().await?.into_iter().next().map(|b| b.at);
        if newest.is_none_or(|t| Utc::now() - t > chrono::Duration::hours(24)) && !self.store.products().await?.is_empty() {
            let r = async {
                self.back_up().await?;
                if Utc::now().format("%u").to_string() == "1" { self.prove_backup().await } else { Ok(()) }
            }
            .await;
            if let Err(why) = r {
                self.store.problem("backup", &format!("The daily backup did not work: {why:#}"), "Check that the disk has free space, then press Back up now in Settings.").await?;
            }
        }
        Ok(())
    }
}
