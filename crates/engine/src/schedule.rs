//! Jobs a product asks for, run with its own data.
use crate::manifest::{PORT, Tools};
use crate::run::tail;
use crate::secrets::hide;
use crate::{Engine, docker::Spec};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use std::sync::Arc;
use std::time::Duration;
use store::Schedule;

pub fn next(cron: &str, zone: &str, after: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let c: croner::Cron = cron.parse().map_err(|e| anyhow::anyhow!("{cron} is not a time pattern: {e}"))?;
    let tz: chrono_tz::Tz = zone.parse().map_err(|_| anyhow::anyhow!("{zone} is not a time zone"))?;
    Ok(c.find_next_occurrence(&after.with_timezone(&tz), false).context("that time never comes")?.with_timezone(&Utc))
}

impl Engine {
    /// A run missed while the computer was off is caught up once.
    pub(crate) async fn timers(self: &Arc<Self>) -> Result<()> {
        for s in self.store.schedules(None).await?.into_iter().filter(|s| s.enabled) {
            let now = Utc::now();
            let due = s.next_run_at.is_some_and(|t| t <= now);
            if due || s.next_run_at.is_none() {
                self.store.schedule_next(s.id, next(&s.cron, &s.timezone, now)?).await?;
            }
            if due {
                let e = self.clone();
                tokio::spawn(async move {
                    let (ok, out) = match e.job(&s).await {
                        Ok(r) => r,
                        Err(why) => (false, format!("{why:#}")),
                    };
                    if let Err(why) = e.store.schedule_ran(s.id, ok, tail(&out, 4000)).await {
                        eprintln!("schedule {}: {why:#}", s.name);
                    }
                    e.tell("state", Some(s.product_id), None);
                });
            }
        }
        Ok(())
    }

    async fn job(&self, s: &Schedule) -> Result<(bool, String)> {
        let p = self.store.product_by_id(s.product_id).await?;
        let Some(commit) = &p.released_commit else { return Ok((false, "The product has not been finished yet.".into())) };
        let tree = crate::git::must(&self.repo(p.home()), &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        // One name for each job, so a second run cannot start while the first goes on.
        let name = format!("{}-job-{}", self.config.name, s.id);
        if self.docker.running(&name).await? {
            return Ok((false, "Skipped: the run before was still going.".into()));
        }
        self.docker.remove(&name).await;
        let m = self.manifest(&p, commit).await?;
        let image = m.tools.image(&self.config.step_image);
        if m.tools != Tools::Web && !self.docker.has_image(&image).await? {
            return Ok((false, m.tools.missing()));
        }
        let mut spec: Spec = self.app_spec(&p, &tree, &name);
        // The same tools as the app, but the ordinary size and never the graphics card.
        spec.image = image;
        if m.run.graphics_card.is_some() {
            spec.env.push(("GRAPHICS_CARD".into(), "0".into()));
        }
        spec.kind = "job";
        spec.network = Some(if self.docker.running(&self.app_name(&p)).await? { self.app_name(&p) } else { "none".into() });
        spec.command = vec!["sh".into(), "-c".into(), s.command.clone()];
        spec.env.push(("APP_URL".into(), format!("http://app:{PORT}")));
        // A job of an app that does not run has no network, and needs one to reach what it uses.
        let own = !m.uses.is_empty() && spec.network.as_deref() == Some("none");
        let engine = format!("{}-engine", self.config.name);
        if own {
            self.docker.network(&name, true, &[(&engine, "engine")]).await?;
            spec.network = Some(name.clone());
        }
        self.give_ways(&mut spec, &m.uses).await?;
        spec.secrets = self.saved_keys(&p).await?;
        self.starting_one(self.docker.start(&spec)).await?;
        let ran = self.job_end(&name).await.map(|(ok, said)| (ok, hide(&said, &spec.secrets)));
        if own {
            self.docker.drop_network(&name, &[&engine]).await;
        }
        ran
    }

    async fn job_end(&self, name: &str) -> Result<(bool, String)> {
        for _ in 0..600 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Some((code, _)) = self.docker.ended(name).await? {
                let out = self.docker.logs(name, 200).await;
                self.docker.remove(name).await;
                return Ok((code == 0, out));
            }
        }
        self.docker.remove(name).await;
        Ok((false, "Stopped after 10 minutes.".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daily_job_keeps_its_hour_when_the_clocks_change() {
        // New York moves to summer time on 14 March 2027.
        let a = next("0 8 * * *", "America/New_York", "2027-03-13T14:00:00Z".parse().unwrap()).unwrap();
        assert_eq!(a.to_rfc3339(), "2027-03-14T12:00:00+00:00");
    }
}
