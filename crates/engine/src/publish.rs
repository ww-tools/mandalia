//! Putting a finished product where others can see it. The first time always asks.
use crate::Engine;
use anyhow::Result;
use domain::{Outcome, PlanState, ProductKind};
use store::work::End;
use store::{PlanRow, Product};

impl Engine {
    pub async fn publish(&self, p: &Product) -> Result<()> {
        match p.kind {
            ProductKind::App => store::refuse("not_public", "This product runs on your own computer only. Ask for a website version to publish it."),
            ProductKind::Artifact | ProductKind::Website => store::refuse("not_yet", "Publishing is not part of this version yet. The finished pages are in the product's folder."),
        }
    }

    /// After a change of what a product may reach, its network is made anew.
    pub async fn forget_network(&self, p: &Product) {
        self.docker.drop_network(&self.app_name(p), &[&format!("{}-engine", self.config.name)]).await;
    }

    /// Stops a plan. A product that never got further than its first plan goes away with it.
    pub async fn cancel_plan(&self, plan: &PlanRow) -> Result<()> {
        for a in self.store.running().await?.into_iter().filter(|a| a.plan_id == Some(plan.id)) {
            self.store.finish(a.id, Outcome::Stopped, &End::default()).await?;
            self.docker.remove(&self.step_name(a.id)).await;
        }
        self.store.plan_state(plan.id, PlanState::Replaced, None).await?;
        let p = self.store.product_by_id(plan.product_id).await?;
        if p.main_commit.is_none() {
            self.remove_product(&p).await?;
        }
        Ok(())
    }
}
