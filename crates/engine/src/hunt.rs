//! A performance hunt: the person starts one round, which measures the product in a copy that is
//! thrown away and files what is slow as tickets.
use crate::brief::{self, fill};
use crate::sorting::rests;
use crate::steps::{Done, Said, own, path};
use crate::{Engine, git::must, run::tail};
use anyhow::Result;
use domain::results::{Answer, HuntAnswer, Measured, STILL_HIGH};
use domain::*;
use std::sync::Arc;
use store::Ticket;
use store::fields::Judged;
use store::hunts::Hunt;
use store::work::End;

const NO_WIN: &str = "Measured, and it did not make it faster.";
const WIN_LOST: &str = "It is no longer faster than before this ticket. Its change is in the product already, so repair it and keep it fast.";
use store::{Attempt, Product, refuse, work::Start};

/// Trouble that was nobody's fault, this often in a row, ends a round: each try costs much.
const TROUBLES: usize = 6;

impl Engine {
    pub async fn start_hunt(&self, p: &Product) -> Result<()> {
        if p.main_commit.is_none() || !self.store.releases(p.id).await?.iter().any(|r| r.released_at.is_some()) {
            return refuse("no_version", format!("{} has no finished version yet. A performance hunt measures one, so start it when a version is finished.", p.name));
        }
        self.store.start_hunt(p.id).await?;
        self.store.solved(&problem(p.id)).await?;
        self.tell("state", Some(p.id), None);
        self.nudge();
        Ok(())
    }

    /// Starts the step of a round that waits for a place. True when it was started.
    pub(crate) async fn hunt_next(self: &Arc<Self>, h: &Hunt) -> Result<bool> {
        let tries: Vec<Attempt> = self.store.steps_of(h.product_id, StepKind::Hunt).await?.into_iter().filter(|a| a.started_at >= h.started_at).collect();
        if rests(&tries) {
            return Ok(false);
        }
        let model = self.usable(Model::Opus).await?;
        self.begin(Start { product: h.product_id, plan: None, ticket: None, kind: StepKind::Hunt, model: Some(model), fresh: false }).await
    }

    pub(crate) async fn hunt_step(&self, a: &Attempt, adopted: bool) -> Result<Done> {
        let p = self.store.product_by_id(a.product_id).await?;
        let (rel, dir) = (format!("runs/{}/product", a.id), self.run_dir(a.id).join("product"));
        let uses = self.uses_at(&p, p.main_commit.as_deref()).await;
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            self.plan_files(a, &p).await?;
            must(&self.config.data, &["clone", "-q", "--no-hardlinks", "-b", "main", path(&self.repo(p.home()))?, path(&dir)?]).await?;
            self.store.input_commit(a.id, &must(&dir, &["rev-parse", "HEAD"]).await?).await?;
            own(&dir).await?;
            let libraries = self.library_boards(&p, &dir).await?;
            self.put(a, "tickets.md", &self.hunt_tickets(&p, &libraries).await?).await?;
            self.put(a, "found-before.md", &self.found_list(&p).await?).await?;
            let rules = HuntAnswer::rules(&[]) + &self.store.known(p.id).await?.rules(true);
            let text = fill(brief::HUNT, &[("name", &p.name), ("slug", &p.slug), ("rules", &rules)]) + &brief::data(&p.sources);
            let used = self.used_notes(a, &uses, true).await?;
            let earlier = self.store.steps_of(p.id, StepKind::Hunt).await?;
            self.put(a, "brief.md", &(text + &used + &Self::handed_back(&earlier, StepKind::Hunt))).await?;
        }
        let answer = match self.ask_claude_beside::<HuntAnswer>(a, adopted, &rel, false, 0, &uses).await? {
            Said::Done(d) => return Ok(d),
            Said::Answer(r) => r,
        };
        let libraries = self.library_boards(&p, &dir).await?;
        let (good, refused) = answer.sort_out(&libraries.iter().map(|l| l.0.clone()).collect::<Vec<_>>());
        let found: Vec<_> = good
            .into_iter()
            .map(|f| {
                let into = libraries.iter().find(|l| f.product.as_ref() == Some(&l.0)).map_or(p.id, |l| l.1.id);
                (f, into)
            })
            .collect();
        let used: Vec<i64> = libraries.iter().map(|l| l.1.id).collect();
        for (ticket, at) in self.store.file_hunt(a, &found, &used, &refused).await? {
            let (f, into) = &found[at];
            // The milestones, releases and areas named are those of the product that was measured.
            if *into == p.id {
                self.store.assign(ticket, Judged { size: f.size, milestone: f.milestone.as_ref(), release: f.release.as_ref(), area: f.area.as_ref() }).await?;
            }
            self.tell("tickets", Some(*into), Some(ticket));
        }
        self.tell("state", Some(p.id), None);
        Ok(Done::ok())
    }

    /// What becomes of a hunt's ticket whose builder is done, by what it measured. None: it goes on
    /// to the checks and the review. One that was merged and is being repaired is never dropped, since
    /// its change would stay, and the numbers of what was merged are kept until better ones go on.
    pub(crate) async fn weigh(&self, t: &Ticket, m: &Measured) -> Result<Option<Done>> {
        let merged = self.store.main_before(t.id).await?.is_some();
        let back = if m.won() { m.holds_back() } else { merged.then(|| WIN_LOST.into()) };
        if !merged || back.is_none() {
            self.store.keep_measured(t.id, m).await?;
        }
        if m.won() || merged {
            return Ok(back.map(|why| Done::work("build", why)));
        }
        self.store.drop_unproven(t.id, NO_WIN, NO_WIN).await?;
        self.tell("tickets", Some(t.product_id), Some(t.id));
        // Stopped counts for nothing: should the person bring the ticket back, it is built again.
        Ok(Some(Done { outcome: Outcome::Stopped, end: End { detail: Some(NO_WIN.into()), ..End::default() }, pictures: None }))
    }

    /// A hunt's ticket whose tries are used up over its risk or its second measurement is dropped:
    /// a simpler version of a speed-up is none, and the matter is technical. False for any other, and
    /// for one whose change is in the product already.
    pub(crate) async fn drop_at_the_end(&self, t: &Ticket) -> Result<bool> {
        if self.store.from_hunt(t).await?.is_none() || self.store.main_before(t.id).await?.is_some() {
            return Ok(false);
        }
        let Some(last) = self.store.attempts_of(t.id).await?.into_iter().rev().find(|a| a.id > t.tried_since && a.outcome == Some(Outcome::Work)) else { return Ok(false) };
        let said = last.detail.unwrap_or_default();
        let why = if said.contains(STILL_HIGH) {
            "Dropped: after several tries the risk of this speed-up was still high."
        } else if last.findings.is_some_and(|f| f.0.iter().any(|f| f.blocking)) {
            "Dropped: after several tries this speed-up still did not pass its review."
        } else {
            return Ok(false);
        };
        self.store.drop_unproven(t.id, why, &format!("{why}\n\nThe last problem was:\n{}", tail(&said, 400))).await?;
        self.tell("state", Some(t.product_id), Some(t.id));
        self.tell("tickets", Some(t.product_id), Some(t.id));
        self.nudge();
        Ok(true)
    }

    /// The libraries of `p` whose boards a hunt files on, each under the name `product` takes.
    async fn library_boards(&self, p: &Product, dir: &std::path::Path) -> Result<Vec<(String, Product)>> {
        let mut all = vec![];
        for slug in self.library_backlogs(p, dir).await? {
            all.extend(self.store.product_by_slug(&slug).await?.map(|library| (slug, library)));
        }
        Ok(all)
    }

    /// The tickets that may cover a finding: the product's, then those of each of its libraries.
    async fn hunt_tickets(&self, p: &Product, libraries: &[(String, Product)]) -> Result<String> {
        let mut all = self.ticket_list(p).await?;
        for (slug, library) in libraries {
            all += &format!("\n## Tickets of the library {slug}\n{}", self.ticket_list(library).await?);
        }
        Ok(all)
    }

    /// Ends the round, and says so, when its step failed for good.
    pub(crate) async fn hunt_ended_badly(&self, a: &Attempt, outcome: Outcome, returned: bool, detail: &str) -> Result<()> {
        let tries = self.store.steps_of(a.product_id, StepKind::Hunt).await?;
        let troubles = tries.iter().rev().take_while(|x| x.outcome == Some(Outcome::Environment)).count();
        if !(outcome == Outcome::Work && !returned || troubles >= TROUBLES) {
            return Ok(());
        }
        let p = self.store.product_by_id(a.product_id).await?;
        self.store.give_up_hunt(p.id, detail).await?;
        let what = format!("The performance hunt of {} did not finish: {}", p.name, tail(detail, 300));
        self.store.problem(&problem(p.id), &what, "Nothing was filed. You can start it again.").await
    }

    /// One line for each speed-up found before, with its numbers.
    async fn found_list(&self, p: &Product) -> Result<String> {
        let number = |n: Option<f64>| n.map_or_else(|| "?".into(), |n| n.to_string());
        let all = self.store.found_before(p.id).await?;
        Ok(all
            .iter()
            .map(|(f, key)| {
                let (key, today, expected) = (key.as_deref().unwrap_or("no ticket"), number(f.today), number(f.expected));
                format!("- {} ({key}): {}, then {today} {}, expected {expected}. Measured with: {}\n", f.title, f.measured, f.unit, f.method)
            })
            .collect())
    }
}

fn problem(product: i64) -> String {
    format!("hunt-{product}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tick::Beat;
    use domain::ladder::{self, Next};
    use domain::results::HuntFinding;
    use domain::{Resolution, Status};
    use std::sync::atomic::Ordering;
    use store::Store;
    use store::tickets::{Filter, NewTicket};

    /// An engine over an empty database. No step of it gets as far as a container.
    pub(crate) async fn engine(name: &str) -> Arc<Engine> {
        let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
        let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
        let (address, options) = server.split_once('?').unwrap_or((&server, ""));
        let store = Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
        let config =
            crate::Config { name: "t".into(), data: base.clone(), products: base.clone(), step_image: "step:1".into(), template: base.clone(), scripted: true, port: 7700, claude_of: "t".into() };
        let mut e = Engine::new(store, config);
        Arc::get_mut(&mut e).unwrap().docker.program = vec!["false".into()];
        e
    }

    pub(crate) async fn product(e: &Engine, key: &str) -> Product {
        e.store.adopt_product(key, &key.to_lowercase(), key, "c0").await.unwrap()
    }

    /// A product with a finished version, which a hunt asks for.
    async fn finished(e: &Engine, key: &str) -> Product {
        let p = product(e, key).await;
        e.store.finished_through(p.id, "0.1.0", &[]).await.unwrap();
        p
    }

    pub(crate) async fn ticket(e: &Engine, p: &Product, title: &str) -> i64 {
        let n: NewTicket = serde_json::from_value(serde_json::json!({ "product": p.key, "title": title, "status": "todo" })).unwrap();
        e.store.add_ticket(&n, "person").await.unwrap()
    }

    async fn hunting(e: &Engine, p: &Product) -> Attempt {
        e.store.start(&Start { product: p.id, plan: None, ticket: None, kind: StepKind::Hunt, model: Some(Model::Opus), fresh: false }).await.unwrap().unwrap()
    }

    /// A ticket that a hunt filed, under way, and what its builder measured: (before, after) of the
    /// ticket's own condition and of a bad one, and the risk left.
    async fn hunted(e: &Engine, key: &str) -> Ticket {
        let p = finished(e, key).await;
        e.start_hunt(&p).await.unwrap();
        let a = hunting(e, &p).await;
        let finding: HuntFinding = serde_json::from_value(serde_json::json!({ "title": "Load the board faster", "body": "10WH", "win": "high", "risk": "low" })).unwrap();
        let filed = e.store.file_hunt(&a, &[(finding, p.id)], &[], &[]).await.unwrap();
        e.store.set_status(filed[0].0, Status::InProgress, None, "mandalia").await.unwrap();
        e.store.ticket(filed[0].0).await.unwrap()
    }

    fn measured(own: (f64, f64), bad: (f64, f64), risk: &str) -> Measured {
        let one = |condition: &str, (before, after): (f64, f64)| serde_json::json!({ "condition": condition, "before": before, "after": after, "unit": "seconds", "variation": 0.1 });
        serde_json::from_value(serde_json::json!({ "conditions": [one("Opening the board", own), one("On a slow processor", bad)], "risk": risk, "why_risk": "The order could change." })).unwrap()
    }

    /// What the engine records when a builder is done with those numbers.
    async fn built(e: &Engine, t: &Ticket, m: &Measured) -> Option<Done> {
        let start = Start { product: t.product_id, plan: None, ticket: Some(t.id), kind: StepKind::Build, model: Some(Model::Sonnet), fresh: false };
        let a = e.store.start(&start).await.unwrap().unwrap();
        let done = e.weigh(t, m).await.unwrap();
        let (outcome, end) = done.as_ref().map_or((Outcome::Ok, End::default()), |d| (d.outcome, d.end.clone()));
        e.store.finish(a.id, outcome, &end).await.unwrap();
        done
    }

    /// What the ticket does next.
    async fn next(e: &Engine, t: &Ticket) -> Next {
        ladder::next_measured(&e.store.past(t).await.unwrap(), 0)
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_change_without_a_win_is_not_merged() {
        let e = engine("no_win").await;
        let t = hunted(&e, "ONE").await;
        // Faster by less than two runs of the same code lie apart, however risky.
        built(&e, &t, &measured((2.1, 2.05), (4.0, 1.0), "high")).await.unwrap();
        let after = e.store.ticket(t.id).await.unwrap();
        assert_eq!((after.status, after.resolution), (Status::Done, Some(Resolution::Dropped)));
        assert_eq!(after.plain_summary.as_deref(), Some("Measured, and it did not make it faster."));
        assert_eq!(after.merged_commit, None);
        assert_eq!(e.store.from_hunt(&after).await.unwrap().unwrap().unwrap().conditions[0].after, 2.05);
        // Nothing more happens to it, on this model or a stronger one, and the person is not asked.
        e.advance(&mut Beat::new(0)).await.unwrap();
        assert!(e.store.running().await.unwrap().is_empty() && e.store.questions().await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_high_risk_goes_back_to_the_builder() {
        let e = engine("high_risk").await;
        let t = hunted(&e, "ONE").await;
        let done = built(&e, &t, &measured((2.1, 0.3), (4.0, 4.0), "high")).await.unwrap();
        assert_eq!(done.outcome, Outcome::Work);
        assert_eq!(done.end.detail.as_deref(), Some("The risk is still high: The order could change."));
        assert!(matches!(next(&e, &t).await, Next::Build { .. }));
        // A bad condition that got worse goes back too.
        let worse = built(&e, &t, &measured((2.1, 0.3), (4.0, 6.0), "low")).await.unwrap();
        assert_eq!(worse.end.detail.as_deref(), Some("It got worse here: On a slow processor."));
        // Once the tries are used up it is dropped, with the reason and without a question.
        built(&e, &t, &measured((2.1, 0.3), (4.0, 4.0), "high")).await.unwrap();
        e.give_up(t.id).await.unwrap();
        let after = e.store.ticket(t.id).await.unwrap();
        assert_eq!((after.status, after.resolution), (Status::Done, Some(Resolution::Dropped)));
        assert_eq!(after.plain_summary.as_deref(), Some("Dropped: after several tries the risk of this speed-up was still high."));
        assert!(e.store.questions().await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn numbers_before_and_after_are_kept() {
        let e = engine("numbers_kept").await;
        let t = hunted(&e, "ONE").await;
        assert!(built(&e, &t, &measured((2.1, 0.3), (4.0, 3.0), "low")).await.is_none(), "a win goes on");
        assert_eq!(next(&e, &t).await, Next::Check);
        let kept = e.store.from_hunt(&t).await.unwrap().unwrap().unwrap();
        assert_eq!(kept.conditions.iter().map(|c| (c.before, c.after)).collect::<Vec<_>>(), [(2.1, 0.3), (4.0, 3.0)]);
        // A ticket the person added by hand has no finding, label or not: it is built like any other.
        let p = e.store.product_by_id(t.product_id).await.unwrap();
        let mut hand = e.store.ticket(ticket(&e, &p, "By hand").await).await.unwrap();
        hand.labels = vec!["10WH".into()];
        assert!(e.store.from_hunt(&hand).await.unwrap().is_none());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_merged_win_that_does_not_start_is_repaired_and_never_dropped() {
        let e = engine("merged_win").await;
        let t = hunted(&e, "ONE").await;
        let (repo, file) = (e.config.data.join("speed"), e.config.data.join("speed/f"));
        let _ = tokio::fs::remove_dir_all(&repo).await;
        tokio::fs::create_dir_all(&repo).await.unwrap();
        crate::git::prepare().await.unwrap();
        let git = async |args: &[&str]| must(&repo, args).await.unwrap();
        git(&["init", "-q", "-b", "main"]).await;
        let save = async |text: &str| {
            tokio::fs::write(&file, text).await.unwrap();
            git(&["add", "-A"]).await;
            git(&["commit", "-q", "-m", text]).await;
        };
        save("slow").await;
        git(&["checkout", "-q", "-b", "work"]).await;
        assert_eq!(e.store.main_before(t.id).await.unwrap(), None);
        built(&e, &t, &measured((2.1, 0.3), (4.0, 3.0), "low")).await;
        // Merged, and it does not start; so is its first repair. The second is measured like the first.
        for text in ["fast", "fast, repaired"] {
            save(text).await;
            let crate::git::Merged::Commit(merged) = crate::git::merge(&repo, "main", "work", text, &[]).await.unwrap() else { panic!("a conflict") };
            git(&["update-ref", "refs/heads/main", &merged]).await;
            e.store.merged(t.id, t.product_id, &merged).await.unwrap();
            let start = Start { product: t.product_id, plan: None, ticket: Some(t.id), kind: StepKind::Release, model: None, fresh: false };
            let a = e.store.start(&start).await.unwrap().unwrap();
            e.store.finish(a.id, Outcome::Work, &Done::work("release", "The new version did not start.").end).await.unwrap();
            assert!(matches!(next(&e, &t).await, Next::Build { .. }));
            let base = e.store.main_before(t.id).await.unwrap().unwrap();
            assert_eq!(git(&["show", &format!("{base}:f")]).await, "slow");
        }
        // A repair that lost the win goes back, and the numbers of what was merged stay.
        let t = e.store.ticket(t.id).await.unwrap();
        let lost = built(&e, &t, &measured((2.1, 2.1), (4.0, 4.0), "low")).await.unwrap();
        assert_eq!((lost.outcome, lost.end.detail.as_deref()), (Outcome::Work, Some(WIN_LOST)));
        let kept = async || e.store.from_hunt(&t).await.unwrap().unwrap().unwrap().conditions[0].after;
        assert_eq!(kept().await, 0.3);
        built(&e, &t, &measured((2.1, 0.2), (4.0, 3.0), "high")).await.unwrap();
        assert_eq!(kept().await, 0.3);
        e.give_up(t.id).await.unwrap();
        assert_eq!(e.store.ticket(t.id).await.unwrap().resolution, None);
        // One that kept it goes on as before.
        assert!(built(&e, &t, &measured((2.1, 0.4), (4.0, 3.0), "low")).await.is_none());
        assert_eq!((next(&e, &t).await, kept().await), (Next::Check, 0.4));
        tokio::fs::remove_dir_all(&repo).await.unwrap();
    }

    fn refused(r: Result<()>) -> &'static str {
        r.unwrap_err().downcast::<store::Refused>().unwrap().code
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn one_hunt_at_a_time_for_a_product() {
        let e = engine("one_hunt").await;
        let new = product(&e, "NEW").await;
        assert_eq!(refused(e.start_hunt(&new).await), "no_version");
        let (p, other) = (finished(&e, "ONE").await, finished(&e, "TWO").await);
        e.start_hunt(&p).await.unwrap();
        assert_eq!(refused(e.start_hunt(&p).await), "busy");
        e.start_hunt(&other).await.unwrap();
        assert_eq!(e.store.open_hunts().await.unwrap().len(), 2);
        // A step that failed for good ends the round; one handed back does not.
        let a = hunting(&e, &p).await;
        e.store.finish(a.id, Outcome::Work, &End::default()).await.unwrap();
        e.hunt_ended_badly(&a, Outcome::Work, true, "x").await.unwrap();
        assert_eq!(refused(e.start_hunt(&p).await), "busy");
        e.hunt_ended_badly(&a, Outcome::Work, false, "x").await.unwrap();
        e.start_hunt(&p).await.unwrap();
    }

    fn finding(title: &str, win: &str, risk: &str) -> HuntFinding {
        serde_json::from_value(serde_json::json!({
            "title": title, "place": "database", "measured": "Time to list the words", "method": "node list.js", "today": 900.5, "unit": "ms",
            "expected": 60, "bad_conditions": "4 s", "win": win, "risk": risk, "why_risk": "w", "lower_risk": "l", "body": "Add an index.", "size": 2,
            "criteria": [{ "kind": "screen", "text": "The list is there", "run": null }],
        }))
        .unwrap()
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn what_a_librarys_ticket_covers_is_not_filed_again() {
        let e = engine("hunt_library").await;
        let (p, library) = (finished(&e, "APP").await, product(&e, "PET").await);
        let old = e.store.ticket(ticket(&e, &library, "Draw only visible rows").await).await.unwrap().key;
        let libraries = [("pet".to_string(), library)];
        assert!(e.hunt_tickets(&p, &libraries).await.unwrap().contains(&format!("## Tickets of the library pet\n- {old} (")));
        e.start_hunt(&p).await.unwrap();
        let a = hunting(&e, &p).await;
        let mut covered = finding("Render the visible rows only", "high", "low");
        covered.covered_by = Some(old);
        let into = libraries[0].1.id;
        assert!(e.store.file_hunt(&a, &[(covered, into)], &[into], &[]).await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_finding_becomes_a_ranked_ticket() {
        let e = engine("ranked").await;
        let p = finished(&e, "APP").await;
        let old = ticket(&e, &p, "Cache the Word list").await;
        e.start_hunt(&p).await.unwrap();
        let a = hunting(&e, &p).await;
        let mut covered = finding("Said to be covered", "high", "low");
        covered.covered_by = Some(e.store.ticket(old).await.unwrap().key);
        let found = [finding("Index the words", "high", "low"), finding("Shrink the page", "high", "medium"), finding("cache the word list", "low", "low"), covered].map(|f| (f, p.id));
        assert_eq!(e.store.file_hunt(&a, &found, &[], &[]).await.unwrap().len(), 2);
        assert!(e.store.file_hunt(&a, &found, &[], &[]).await.unwrap().is_empty(), "filed once");

        let all = e.store.tickets(&Filter { product: Some(p.key.clone()), ..Filter::default() }).await.unwrap();
        let new: Vec<_> = all.iter().filter(|t| t.labels.iter().any(|l| l == "10WH")).map(|t| (t.title.as_str(), t.status, t.priority)).collect();
        assert_eq!(new, [("Index the words", Status::Todo, Priority::Highest), ("Shrink the page", Status::Todo, Priority::High)]);
        let body = &all.iter().find(|t| t.title == "Index the words").unwrap().body;
        for words in ["10WH (10x Win Hunt)", "Today: 900.5 ms", "Expected: 60 ms", "node list.js"] {
            assert!(body.contains(words), "{words}: {body}");
        }
        assert!(body.starts_with("10WH (10x Win Hunt)"));
        // All are kept with their numbers, also those a ticket covered already, and the round is over.
        assert_eq!(e.store.found_before(p.id).await.unwrap().len(), 4);
        assert!(e.found_list(&p).await.unwrap().contains("900.5 ms, expected 60"));
        assert!(e.store.open_hunts().await.unwrap().is_empty());
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_hunt_takes_a_place() {
        let e = engine("hunt_place").await;
        e.look_at_sign_in().await.unwrap();
        e.room.store(1, Ordering::Relaxed);
        let (p, other) = (finished(&e, "ONE").await, finished(&e, "TWO").await);
        let t = ticket(&e, &other, "Show words").await;
        e.start_hunt(&p).await.unwrap();
        let a = hunting(&e, &p).await;
        let mut beat = Beat::new(0);
        e.advance(&mut beat).await.unwrap();
        assert_eq!((e.store.running().await.unwrap().len(), e.store.ticket(t).await.unwrap().status), (1, Status::Todo));
        // With the hunt over, the place is the ticket's, and the next hunt waits for it.
        e.store.finish(a.id, Outcome::Ok, &End::default()).await.unwrap();
        e.store.give_up_hunt(p.id, "").await.unwrap();
        e.advance(&mut beat).await.unwrap();
        assert_ne!(e.store.ticket(t).await.unwrap().status, Status::Todo);
        e.start_hunt(&p).await.unwrap();
        e.advance(&mut beat).await.unwrap();
        assert!(e.store.steps_of(p.id, StepKind::Hunt).await.unwrap().iter().all(|x| x.id == a.id));
    }
}
