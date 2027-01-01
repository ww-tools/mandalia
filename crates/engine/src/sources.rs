//! Which step may reach which sites, handed to the relay whenever that changes.
use crate::Engine;
use crate::relay::Table;
use anyhow::{Context, Result};
use domain::StepKind;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use store::{Attempt, Product};

/// The steps that are given their product's sources. Checks and merges never are.
fn reads(kind: StepKind) -> bool {
    matches!(kind, StepKind::Plan | StepKind::Build | StepKind::Diagnose | StepKind::Review | StepKind::Sort | StepKind::Hunt)
}

/// The sources of each running step that has some, by the name of its network.
fn wanted(running: &[Attempt], sources: &HashMap<i64, Vec<String>>, network: impl Fn(i64) -> String) -> HashMap<String, Vec<String>> {
    running.iter().filter(|a| reads(a.kind)).filter_map(|a| Some((network(a.id), sources.get(&a.product_id)?.clone()))).collect()
}

fn by_address(wanted: HashMap<String, Vec<String>>, addresses: &HashMap<String, IpAddr>) -> Table {
    wanted.into_iter().filter_map(|(net, names)| Some((*addresses.get(&net)?, names))).collect()
}

impl Engine {
    /// Gives the relay the whole table anew, so that nothing from an ended step stays in it.
    pub(crate) async fn sync_relay(&self) -> Result<()> {
        let mut has = self.relay_has.lock().await;
        let products = self.store.products().await?;
        let sources = products.into_iter().filter(|c| !c.product.sources.is_empty()).map(|c| (c.product.id, c.product.sources.iter().map(|s| s.host.clone()).collect())).collect();
        let running = self.store.running().await?;
        let mut wanted = wanted(&running, &sources, |id| self.step_name(id));
        for a in &running {
            if let Some(tools) = crate::locked(&self.equipped).get(&a.id) {
                let registries = tools.registries();
                if !registries.is_empty() {
                    wanted.entry(self.step_name(a.id)).or_default().extend(registries.into_iter().map(str::to_owned));
                }
            }
            if self.fetches_packages(a.id, a.product_id, reads(a.kind)).await? {
                wanted.entry(self.step_name(a.id)).or_default().extend(crate::github::PACKAGE_HOSTS.map(str::to_owned));
            }
        }
        // The relay holds nothing and there is nothing to give it.
        if wanted.is_empty() && has.as_ref().is_some_and(Table::is_empty) {
            return Ok(());
        }
        let relay = format!("{}-relay", self.config.name);
        let table = if wanted.is_empty() { Table::new() } else { by_address(wanted, &self.docker.addresses(&relay).await?) };
        *has = None;
        let program = std::env::current_exe()?;
        let program = program.to_str().context("odd path")?;
        self.docker.tell(&relay, &[program, "relay-list"], &serde_json::to_string(&table)?).await?;
        *has = Some(table);
        Ok(())
    }

    /// Hands the relay what changed. A failure is shown, and it is tried again shortly.
    pub async fn reach_changed(&self) {
        self.phase("the way to outside sites", self.sync_relay()).await;
    }

    /// After a plan or a yes added sources: running steps get them, and a product that may now use
    /// the internet is started anew with it.
    pub async fn reach_grown(self: &Arc<Self>, before: Product) {
        self.reach_changed().await;
        let engine = self.clone();
        tokio::spawn(async move {
            let done = async {
                let after = engine.store.product_by_id(before.id).await?;
                engine.internet_changed(&before, &after).await
            };
            if let Err(why) = done.await {
                eprintln!("{}: {why:#}", before.name);
            }
        });
    }

    /// A product's network is made for with or without the internet, so it is made anew.
    pub async fn internet_changed(&self, before: &Product, after: &Product) -> Result<()> {
        if before.internet == after.internet {
            return Ok(());
        }
        self.start_anew(before, after).await
    }

    /// Removes a product's app and network, and starts it again when it ran.
    pub(crate) async fn start_anew(&self, before: &Product, after: &Product) -> Result<()> {
        let runs = before.run_state == domain::RunState::Running;
        if runs {
            self.stop_product(before).await?;
        }
        self.close(before).await;
        if runs {
            self.start_product(after).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_steps_that_read_are_given_sources_and_only_their_own() {
        use StepKind::{Build, Check, Diagnose, Hunt, Merge, Plan, Release, Review, Sort, Tickets};
        for kind in [Plan, Build, Diagnose, Review, Sort, Hunt] {
            assert!(reads(kind), "{kind:?}");
        }
        for kind in [Check, Merge, Release, Tickets] {
            assert!(!reads(kind), "{kind:?}");
        }
        let names = HashMap::from([("m-step-1".to_owned(), vec!["a.com".to_owned()]), ("m-step-2".to_owned(), vec!["b.com".to_owned()])]);
        let at: IpAddr = "172.20.0.2".parse().unwrap();
        // A step whose network the relay is not on is left out.
        assert_eq!(by_address(names, &HashMap::from([("m-step-1".to_owned(), at)])), Table::from([(at, vec!["a.com".to_owned()])]));
    }
}
