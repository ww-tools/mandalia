//! Steps: starting them, watching them, and turning how they ended into an outcome.
use crate::brief::{self, fill};
use crate::claude::{self, Ending, Reader};
use crate::docker::Spec;
use crate::git::{self, Merged, must};
use crate::run::tail;
use crate::{Engine, before, blame, locked, manifest, pictures};
use anyhow::{Context, Result};
use chrono::{DateTime, Duration as Span, Utc};
use domain::ladder::{FROM_GITHUB, Past, REPAIRS_MAIN, fingerprint, late_review, no_such_tool, ran_out_of_time, showed_nothing, without_pictures};
use domain::repeats;
use domain::results::{self, Answer, BuildAnswer, BuildOutcome, DiagnoseAnswer, Finding, ReviewAnswer};
use domain::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use store::work::{End, Start};
use store::{Attempt, Product, Ticket};
use tokio::fs;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Marks a build that only took back an earlier change.
const TAKEN_BACK: &str = "The earlier change was taken back without anything new being written.";
/// Added to why a step ended without a result.
const CUT_OFF: &str = "Helpers were still working when it ended.";
/// A step's memory, for the worker and all its helpers together.
pub(crate) const STEP_GB: u32 = 4;
/// Seconds of silence after which a finished step is ended, though its program has not ended by itself.
const REST: i64 = 30;
/// Seconds a step found past its time has for its log to be read, which says how it ended or
/// whether it has more time.
const CATCH_UP: i64 = 10;

/// How a container ended.
pub(crate) enum Ran {
    Exit(i32),
    NoMemory,
    /// Over its time, or silent for too long. The text says which.
    TooLong(String),
}

pub(crate) struct Done {
    pub outcome: Outcome,
    pub end: End,
    /// What an accepted review showed, to be kept once its result is.
    pub pictures: Option<Vec<pictures::Shot>>,
}

impl Done {
    pub(crate) fn ok() -> Done {
        Done { outcome: Outcome::Ok, end: End::default(), pictures: None }
    }
    pub(crate) fn trouble(why: impl Into<String>) -> Done {
        Done { outcome: Outcome::Environment, end: End { detail: Some(why.into()), ..End::default() }, pictures: None }
    }
    /// Back to the builder as after a clash, so that no try is counted.
    pub(crate) fn no_tool(why: String) -> Done {
        Done { outcome: Outcome::Conflict, end: End { fingerprint: Some(fingerprint("tools", &why)), detail: Some(why), ..End::default() }, pictures: None }
    }
    /// Trouble with a product's tools: the computer's, unless something does not exist.
    pub(crate) fn tool_trouble(why: &anyhow::Error) -> Done {
        match why.downcast_ref::<crate::tools::NoSuchTool>() {
            Some(no) => Done::no_tool(no.0.clone()),
            None => Done::trouble(format!("{why:#}")),
        }
    }
    pub(crate) fn work(step: &str, why: impl Into<String>) -> Done {
        let why = why.into();
        Done { outcome: Outcome::Work, end: End { fingerprint: Some(fingerprint(step, tail(&why, 1500))), detail: Some(why), ..End::default() }, pictures: None }
    }
}

/// What came back from a Claude step before its answer is used.
pub(crate) enum Said<A> {
    Answer(A),
    Done(Done),
}

impl Engine {
    pub(crate) fn step_name(&self, attempt: i64) -> String {
        format!("{}-step-{attempt}", self.config.name)
    }

    /// Starts one attempt and looks after it until it has an outcome.
    pub(crate) async fn begin(self: &Arc<Self>, s: Start) -> Result<bool> {
        let Some(a) = self.store.start(&s).await? else { return Ok(false) };
        self.tell("tickets", Some(a.product_id), a.ticket_id);
        self.tell_sorting(&a);
        self.one_more();
        self.look_after(a, false);
        Ok(true)
    }

    /// `adopted` is true for a step found running after a restart.
    pub(crate) fn look_after(self: &Arc<Self>, a: Attempt, adopted: bool) {
        if !locked(&self.live).insert(a.id) {
            return;
        }
        let e = self.clone();
        tokio::spawn(async move {
            let done = match a.plan_id {
                Some(_) => e.plan_step(&a, adopted).await,
                None if a.kind == StepKind::Sort => e.sort_step(&a, adopted).await,
                None if a.kind == StepKind::Hunt => e.hunt_step(&a, adopted).await,
                None if a.kind == StepKind::Version => e.version_step(&a).await,
                None if a.kind == StepKind::Fill => e.fill_step(&a, adopted).await,
                None => e.ticket_step(&a, adopted).await,
            };
            // A fault of ours is never held against the work.
            let done = done.unwrap_or_else(|why| Done::tool_trouble(&why));
            if let Err(why) = e.conclude(&a, done).await {
                eprintln!("attempt {}: {why:#}", a.id);
            }
            e.tidy_step(a.id).await;
            locked(&e.live).remove(&a.id);
            e.tell(if a.plan_id.is_some() { "plan" } else { "tickets" }, Some(a.product_id), a.plan_id.or(a.ticket_id));
            e.tell_sorting(&a);
            e.nudge();
        });
    }

    /// The board says while a backlog is sorted, so open pages hear when that starts and ends.
    fn tell_sorting(&self, a: &Attempt) {
        if a.kind == StepKind::Sort {
            self.tell("state", Some(a.product_id), None);
        }
    }

    async fn tidy_step(&self, id: i64) {
        let name = self.step_name(id);
        self.docker.remove(&name).await;
        crate::locked(&self.packages.fetching).remove(&id);
        crate::locked(&self.equipped).remove(&id);
        // Its sources go before its network does: Docker hands the address out again.
        self.reach_changed().await;
        self.docker.drop_network(&name, &[&format!("{}-relay", self.config.name), &format!("{}-engine", self.config.name)]).await;
        self.drop_beside(id).await;
        let _ = fs::remove_dir_all(self.run_dir(id)).await;
    }

    async fn conclude(&self, a: &Attempt, mut d: Done) -> Result<()> {
        d.end.drop_nuls();
        // The result is nowhere else, and given up here the step would read as running for good.
        let running = loop {
            match self.store.finish(a.id, d.outcome, &d.end).await {
                Ok(running) => break running,
                Err(why) => {
                    eprintln!("attempt {}: its result is not saved yet: {why:#}", a.id);
                    // The same values would be refused for ever: say why instead, and run it again.
                    if store::work::refused(&why) {
                        d = Done::trouble(format!("Its result could not be saved: {why:#}"));
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        };
        if !running {
            return Ok(());
        }
        if let Some(found) = &d.end.findings {
            // Beside the review's own result, which stands whatever happens here.
            if let Err(why) = self.file_repeats(a, found).await {
                eprintln!("attempt {}: a check for a mistake that came back was not filed: {why:#}", a.id);
            }
        }
        // Now, before the step is tidied away.
        if let Some(shots) = &d.pictures
            && let Err(why) = self.keep_pictures(a, shots).await
        {
            eprintln!("attempt {}: the review's pictures were not kept: {why:#}", a.id);
        }
        let detail = d.end.detail.unwrap_or_default();
        if a.kind == StepKind::Hunt {
            self.hunt_ended_badly(a, d.outcome, d.end.returned, &detail).await?;
        }
        match d.outcome {
            Outcome::Environment => {
                let in_a_row = match a.ticket_id {
                    Some(t) => self.store.attempts_of(t).await?.iter().rev().take_while(|x| x.outcome == Some(Outcome::Environment)).count(),
                    None => 1,
                };
                if let Some(t) = a.ticket_id {
                    let wait = Utc::now() + Span::seconds(domain::ladder::backoff(in_a_row.saturating_sub(1)));
                    self.store.hold(t, wait, tail(&detail, 300)).await?;
                }
                if in_a_row >= 6 {
                    self.store.problem("steps", &format!("Work keeps being interrupted: {}", tail(&detail, 300)), "Check that Docker is running and has disk space. mandalia keeps trying.").await?;
                }
            }
            Outcome::SignIn => {
                self.sign_in.lost();
                self.store.problem("sign-in", "Claude's sign-in has ended, so building has stopped.", "Sign in again under Settings.").await?;
            }
            Outcome::Ok => self.store.solved("steps").await?,
            Outcome::Work if a.kind == StepKind::Sort => self.sorting_failed(a, &detail).await?,
            Outcome::Work | Outcome::Usage | Outcome::Question | Outcome::Conflict | Outcome::Stopped => {}
        }
        Ok(())
    }

    /// Stops the work on one ticket and nothing else.
    pub async fn stop_ticket(&self, ticket: i64) -> Result<()> {
        for a in self.store.running().await?.into_iter().filter(|a| a.ticket_id == Some(ticket)) {
            self.store.finish(a.id, Outcome::Stopped, &End { detail: Some("Stopped by you.".into()), ..End::default() }).await?;
            self.docker.remove(&self.step_name(a.id)).await;
        }
        Ok(())
    }

    // ---- containers ------------------------------------------------------------------------

    pub(crate) fn step_spec(&self, a: &Attempt, work: &str, read_only: bool, command: Vec<String>) -> Spec {
        let data = self.volume("data");
        Spec {
            name: self.step_name(a.id),
            kind: "step",
            image: self.config.step_image.clone(),
            labels: vec![("attempt".into(), a.id.to_string()), ("product".into(), a.product_id.to_string())],
            mounts: vec![
                (format!("{data}:{work}"), "/workspace".into(), read_only),
                (format!("{data}:runs/{}/in", a.id), "/in".into(), true),
                (format!("{data}:runs/{}/out", a.id), "/out".into(), false),
                (self.volume("cache"), "/cache".into(), false),
            ],
            env: [("HOME", "/tmp"), ("CI", "1"), ("npm_config_cache", "/cache/npm"), ("npm_config_update_notifier", "false")].map(|(a, b)| (a.into(), b.into())).to_vec(),
            cpus: 2,
            memory_gb: STEP_GB,
            workdir: "/workspace".into(),
            command,
            ..Spec::default()
        }
    }

    /// Puts a step on a network of its own with only the relay on it.
    pub(crate) async fn join_relay(&self, s: &mut Spec) -> Result<()> {
        let relay = format!("{}-relay", self.config.name);
        self.docker.network(&s.name, true, &[(&relay, "relay")]).await?;
        s.network = Some(s.name.clone());
        let at = format!("http://relay:{}", crate::relay::PORT);
        for k in ["HTTPS_PROXY", "https_proxy", "npm_config_https_proxy", "npm_config_proxy"] {
            s.env.push((k.into(), at.clone()));
        }
        // Node's own fetch and http use the proxy only when told to.
        s.env.push(("NODE_USE_ENV_PROXY".into(), "1".into()));
        // Pages opened inside the step must not go through the relay.
        s.env.push(("NO_PROXY".into(), "localhost,127.0.0.1,::1,[::1]".into()));
        // Before the step starts, so that it can reach its sources from its first moment.
        self.sync_relay().await
    }

    /// Follows a container to its end. Every line goes to the log and to `line`. The time limit
    /// counts from `since`.
    pub(crate) async fn follow_from(&self, since: DateTime<Utc>, a: &Attempt, container: &str, mut line: impl FnMut(&str) -> Option<String>) -> Result<Ran> {
        self.watch(since, Span::seconds(CATCH_UP), a, container, |l| (line(l), false, None)).await
    }

    /// As `follow_from`. `line` also tells whether silence is to be expected from here on, and how
    /// much of it means that the step is done. The time limit leaves `catch_up` to read what a step
    /// taken over had already printed.
    async fn watch(&self, since: DateTime<Utc>, catch_up: Span, a: &Attempt, container: &str, mut line: impl FnMut(&str) -> (Option<String>, bool, Option<Span>)) -> Result<Ran> {
        let hard = Span::minutes(a.kind.limits().0);
        let mut limit = since + hard;
        let mut end = limit.max(Utc::now() + catch_up);
        let (program, before) = self.docker.program.split_first().context("no docker program")?;
        let mut child =
            tokio::process::Command::new(program).args(before).args(["logs", "-f", container]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
        let mut out = BufReader::new(child.stdout.take().context("no output")?).lines();
        let mut err = BufReader::new(child.stderr.take().context("no output")?).lines();
        let mut log = fs::File::create(self.log_path(a.id)).await?;
        let (mut heard, mut tick) = (Utc::now(), Utc::now());
        let (mut out_open, mut err_open) = (true, true);
        let mut helping = false;
        let mut rest = None;
        while out_open || err_open {
            let text = tokio::select! {
                l = out.next_line(), if out_open => match l { Ok(Some(l)) => Some(l), _ => { out_open = false; None } },
                l = err.next_line(), if err_open => match l { Ok(Some(l)) => Some(l), _ => { err_open = false; None } },
                () = tokio::time::sleep(Duration::from_secs(2)) => None,
            };
            let now = Utc::now();
            // After the computer slept: that was no silence of the step.
            if now - std::mem::replace(&mut tick, now) > Span::seconds(30) {
                heard = now;
            }
            if let Some(l) = text {
                heard = now;
                // Pieces of an answer show that it is alive. The whole answer follows and is what is kept.
                if !l.starts_with(r#"{"type":"stream_event""#) {
                    log.write_all(l.as_bytes()).await?;
                    log.write_all(b"\n").await?;
                }
                // A failed check is run once more, and that run has time of its own: one more limit at most.
                if again(&l) {
                    limit = limit.max((now + hard).min(since + hard * 2));
                    end = end.max(limit);
                }
                let (said, silent, done_after) = line(&l);
                (helping, rest) = (silent, done_after);
                if let Some(said) = said {
                    self.store.progress(a.id, &said).await?;
                    self.tell("attempt", Some(a.product_id), a.plan_id.or(a.ticket_id));
                }
            }
            if rest.is_some_and(|r| now - heard > r) {
                log.flush().await?;
                self.docker.remove(container).await;
                // As if the program had ended by itself.
                return Ok(Ran::Exit(0));
            }
            if now > end {
                // Time off noted since `a` was read does not count either.
                self.store.seen().await?;
                end = end.max(limit + (self.store.attempt(a.id).await?.started_at - a.started_at));
            }
            if let Some(why) = over(a.kind, now > end, now - heard, helping) {
                log.flush().await?;
                self.docker.remove(container).await;
                return Ok(Ran::TooLong(why));
            }
        }
        log.flush().await?;
        for _ in 0..30 {
            if let Some((code, oom)) = self.docker.ended(container).await? {
                return Ok(if oom { Ran::NoMemory } else { Ran::Exit(code) });
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        anyhow::bail!("lost sight of the step")
    }

    // ---- Claude ----------------------------------------------------------------------------

    /// Runs a role and reads its answer. `n` is passed to the answer's own check.
    pub(crate) async fn ask_claude<A: Answer>(&self, a: &Attempt, adopted: bool, work: &str, read_only: bool, n: usize) -> Result<Said<A>> {
        self.ask_claude_beside(a, adopted, work, read_only, n, &[]).await
    }

    /// As `ask_claude`, with the used products running beside the step.
    pub(crate) async fn ask_claude_beside<A: Answer>(&self, a: &Attempt, adopted: bool, work: &str, read_only: bool, n: usize, uses: &[String]) -> Result<Said<A>> {
        let model = a.model.context("a Claude step without a model")?;
        let name = self.step_name(a.id);
        if adopted && self.docker.exists(&name).await? {
            // An update replaces the relay, and the new one is not yet on this step's network.
            // The step runs already: what cannot be read only keeps its registries closed.
            if let Ok(tools) = self.tools_of(a).await {
                self.note_tools(a.id, &tools);
            }
            self.docker.network(&name, true, &[(&format!("{}-relay", self.config.name), "relay")]).await?;
            self.sync_relay().await?;
        } else {
            self.docker.remove(&name).await;
            let command = if self.config.scripted { vec!["node".into(), "/opt/mandalia/scripted.mjs".into(), a.kind.to_string()] } else { claude::command(model, claude::effort(a.kind)) };
            let mut s = self.step_spec(a, work, read_only, command);
            s.env.extend(claude::env());
            if let Some(why) = self.equip_claude(&mut s, a).await? {
                self.add_to_brief(a, &why).await?;
            }
            s.mounts.push((self.volume("programs"), "/opt/claude".into(), true));
            s.mounts.push((self.volume("claude"), "/claude".into(), false));
            let places = self.places(&self.store.settings().await?, self.store.products().await?.len());
            s.cpus = step_cpus(self.spare_cpus(), places);
            self.say_size(a, s.cpus).await?;
            self.join_relay(&mut s).await?;
            self.put_libraries(a).await?;
            if let Some(why) = self.start_beside(a, &mut s, uses).await? {
                return Ok(Said::Done(Done::trouble(why)));
            }
            self.starting_one(self.docker.start(&s)).await?;
        }
        // Making its tools may have taken time, which is not the step's.
        let a = &self.store.attempt(a.id).await?;
        let mut r = Reader::default();
        let answer = self.run_dir(a.id).join("out/result.json");
        let listen = |l: &str| {
            let said = r.line(l);
            (said, r.helpers_at_work(), rest_after(&r, r.resting && answer.exists()))
        };
        let ran = self.watch(a.started_at, Span::seconds(CATCH_UP), a, &name, listen).await?;
        self.store.spent(a.id, r.spent).await?;
        for (window, used, resets) in &r.readings {
            self.store.save_usage(window, *used, *resets).await?;
        }
        if let Ran::TooLong(why) = &ran
            && !stands(&r, answer.exists())
        {
            return Ok(cut_off(Said::Done(Done::work("time", why.clone())), &r));
        }
        // With helpers at work, an ending already printed was not the last one.
        let ending = r.ending.clone().filter(|_| !(matches!(ran, Ran::NoMemory) && r.helpers_working()));
        let ended = match ending {
            Some(e) => e,
            None => match ran {
                Ran::NoMemory => Ending::Trouble("The computer ran out of memory for this step.".into()),
                Ran::Exit(_) | Ran::TooLong(_) => {
                    let log = fs::read_to_string(self.log_path(a.id)).await.unwrap_or_default();
                    Ending::Trouble(format!("Claude Code stopped without an answer: {}", tail(&log, 400)))
                }
            },
        };
        let said = match ended {
            Ending::Finished => self.read_answer(a, work, n).await?,
            Ending::Usage(until) => {
                self.store.save_usage("limit", 1.0, Some(until.unwrap_or_else(|| Utc::now() + Span::minutes(30)))).await?;
                Said::Done(Done { outcome: Outcome::Usage, end: End { detail: Some("The Claude usage limit was reached.".into()), ..End::default() }, pictures: None })
            }
            Ending::SignIn => Said::Done(Done { outcome: Outcome::SignIn, end: End::default(), pictures: None }),
            Ending::NoModel => {
                self.no_model(model).await?;
                Said::Done(Done { outcome: Outcome::Stopped, end: End { detail: Some(format!("{} is not part of this Claude plan.", model.plain_name())), ..End::default() }, pictures: None })
            }
            Ending::Trouble(why) => Said::Done(Done::trouble(why)),
            Ending::GaveUp(why) => Said::Done(Done::work("claude", why)),
        };
        Ok(cut_off(said, &r))
    }

    /// Tells the worker what it and its helpers have to work with.
    async fn say_size(&self, a: &Attempt, cpus: u32) -> Result<()> {
        let text = format!(
            "\n## Your step\nIt has {cpus} processors and {STEP_GB} GB of memory, for you and your helpers together. When compiling or full test runs side by side would not fit, run them one after another.\n"
        );
        self.add_to_brief(a, &text).await
    }

    async fn add_to_brief(&self, a: &Attempt, text: &str) -> Result<()> {
        let mut f = fs::OpenOptions::new().append(true).open(self.run_dir(a.id).join("in/brief.md")).await?;
        f.write_all(text.as_bytes()).await?;
        Ok(f.flush().await?)
    }

    /// An answer that breaks a rule is handed back once, with every reason.
    /// Sorting, tickets and filling name milestones, releases and areas the product has.
    async fn read_answer<A: Answer>(&self, a: &Attempt, work: &str, n: usize) -> Result<Said<A>> {
        // Only a builder notices work, and it may have added a library in this very step.
        let libraries = if a.kind == StepKind::Build { self.library_backlogs(&self.store.product_by_id(a.product_id).await?, &self.config.data.join(work)).await? } else { vec![] };
        let known = match a.kind {
            StepKind::Sort | StepKind::Tickets | StepKind::Fill => self.store.known(a.product_id).await?,
            StepKind::Plan | StepKind::Build | StepKind::Check | StepKind::Review | StepKind::Merge | StepKind::Release | StepKind::Version | StepKind::Diagnose | StepKind::Hunt => Default::default(),
        };
        let path = self.run_dir(a.id).join("out/result.json");
        let big = fs::metadata(&path).await.map(|m| m.len() > 5_000_000).unwrap_or(false);
        let why = match fs::read_to_string(&path).await {
            Ok(text) if !big => match results::read::<A>(&text, n, &libraries, &known) {
                Ok(x) => return Ok(Said::Answer(x)),
                Err(why) => why,
            },
            Ok(_) | Err(_) => vec!["/out/result.json was not written, or could not be read.".into()],
        };
        let earlier = match (a.ticket_id, a.plan_id) {
            (Some(t), _) => self.store.attempts_of(t).await?,
            (_, Some(p)) => self.store.attempts_of_plan(p).await?,
            _ => self.store.steps_of(a.product_id, a.kind).await?,
        };
        let second = earlier.iter().rev().find(|x| x.id < a.id).is_some_and(|x| x.returned && x.kind == a.kind && !showed_nothing(x.fingerprint.as_deref()));
        let mut d = Done::work("answer", format!("The answer broke these rules: {}", why.join(" ")));
        d.end.returned = !second;
        Ok(Said::Done(d))
    }

    /// The reasons the last answer was handed back, for the next brief.
    pub(crate) fn handed_back(earlier: &[Attempt], kind: StepKind) -> String {
        match earlier.iter().rev().find(|x| x.state == AttemptState::Finished) {
            Some(x) if x.returned && x.kind == kind => format!("\n## Your last answer was refused\n{}\nThe work itself was kept. Return a corrected answer.\n", x.detail.as_deref().unwrap_or("")),
            _ => String::new(),
        }
    }

    pub(crate) async fn put(&self, a: &Attempt, name: &str, text: &str) -> Result<()> {
        let p = self.run_dir(a.id).join("in").join(name);
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).await?;
        }
        Ok(fs::write(p, text).await?)
    }

    /// Fresh `in` and `out` folders for an attempt.
    pub(crate) async fn folders(&self, a: &Attempt) -> Result<()> {
        let dir = self.run_dir(a.id);
        let _ = fs::remove_dir_all(&dir).await;
        fs::create_dir_all(dir.join("in")).await?;
        fs::create_dir_all(dir.join("out/screens")).await?;
        own(&dir.join("out")).await
    }

    // ---- ticket steps ----------------------------------------------------------------------

    async fn ticket_step(self: &Arc<Self>, a: &Attempt, adopted: bool) -> Result<Done> {
        let t = self.store.ticket(a.ticket_id.context("no ticket")?).await?;
        let p = self.store.product_by_id(a.product_id).await?;
        match a.kind {
            StepKind::Build => self.build(a, adopted, &t, &p).await,
            StepKind::Check => self.check(a, &t, &p).await,
            StepKind::Review => self.review(a, adopted, &t, &p).await,
            StepKind::Merge => self.merge(a, &t, &p).await,
            StepKind::Release => {
                let _turn = self.turn(p.id).await;
                // Another ticket may have been added since; the newest version is the one to start.
                let newest = self.store.product_by_id(p.id).await?;
                // One that had nothing to merge has its checked version on its branch.
                let own = t.merged_commit.as_deref().or(t.branch_commit.as_deref().filter(|_| t.labels.iter().any(|l| l == FROM_GITHUB)));
                self.release(&self.to_release(newest, own).await?, false).await
            }
            StepKind::Diagnose => self.diagnose(a, adopted, &t, &p).await,
            StepKind::Plan | StepKind::Tickets | StepKind::Sort | StepKind::Version | StepKind::Fill | StepKind::Hunt => anyhow::bail!("not a step of one ticket"),
        }
    }

    pub(crate) fn work(&self, p: &Product, t: &Ticket) -> (String, PathBuf) {
        let name = begun(&self.config.data.join("work").join(p.home()), &names(p, t));
        let rel = format!("work/{}/{name}", p.home());
        (rel.clone(), self.config.data.join(rel))
    }

    /// The approved plan and its mockups, for a role to read.
    pub(crate) async fn plan_files(&self, a: &Attempt, p: &Product) -> Result<()> {
        if let Some(plan) = self.store.plans(p.id).await?.into_iter().find(|x| x.state == PlanState::Approved) {
            if let Some(d) = &plan.document {
                self.put(a, "plan.json", &serde_json::to_string_pretty(&d.0)?).await?;
            }
            for s in self.store.screen_ids(plan.id).await? {
                if let Some(html) = self.store.screen(plan.id, &s).await? {
                    self.put(a, &format!("screens/{s}.html"), &html).await?;
                }
            }
        }
        Ok(())
    }

    /// What the person wrote, answered and added to the ticket. Says whether there is anything.
    pub(crate) async fn persons_files(&self, a: &Attempt, t: &Ticket) -> Result<bool> {
        // A review's pictures are not from the person.
        let files: Vec<_> = self.store.attachments(t.id).await?.into_iter().filter(|f| f.added_by == "person").collect();
        let named = |f: &store::Attachment| format!("{}-{}", f.id, f.name.chars().map(|c| if c.is_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect::<String>());
        let mut said = vec![];
        for c in self.store.comments(t.id).await?.into_iter().filter(|c| c.author == "person") {
            let mut o = c.asked.map_or_else(String::new, |q| format!("## Answer to: {q}\n"));
            if let Some(chose) = c.chose {
                o.push_str(&format!("Chose: {chose}\n"));
            }
            o.push_str(&c.body);
            let with: Vec<String> = files.iter().filter(|f| f.comment_id == Some(c.id)).map(|f| format!("in/files/{}", named(f))).collect();
            if !with.is_empty() {
                o.push_str(&format!("\nFiles: {}", with.join(", ")));
            }
            said.push(o);
        }
        if !said.is_empty() {
            self.put(a, "person.md", &said.join("\n\n")).await?;
        }
        for f in &files {
            let to = self.run_dir(a.id).join("in/files");
            fs::create_dir_all(&to).await?;
            fs::copy(self.config.data.join("attachments").join(&f.hash), to.join(named(f))).await?;
        }
        Ok(!said.is_empty() || !files.is_empty())
    }

    /// What a build may use: what the product uses on main and in the work so far, and what the
    /// approved plan names.
    pub(crate) async fn uses_for_build(&self, p: &Product, work: &Path) -> Result<Vec<String>> {
        let mut uses = self.uses_at(p, Some("main")).await;
        uses.extend(manifest::load(work).await.map(|m| m.uses).unwrap_or_default());
        let plan = self.store.plans(p.id).await?.into_iter().find(|x| x.state == PlanState::Approved);
        uses.extend(plan.and_then(|x| x.document).map(|d| d.0.uses).unwrap_or_default());
        uses.sort();
        uses.dedup();
        uses.retain(|u| p.slugs().all(|s| s != u));
        Ok(if p.kind == ProductKind::App { uses } else { vec![] })
    }

    async fn build(&self, a: &Attempt, adopted: bool, t: &Ticket, p: &Product) -> Result<Done> {
        let repo = self.repo(p.home());
        let (rel, work) = self.work(p, t);
        let branch = format!("t/{}", t.key);
        let hunted = self.store.from_hunt(t).await?.is_some();
        let earlier = self.store.attempts_of(t.id).await?;
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            let turn = self.turn(p.id).await;
            self.take_in(p).await?;
            drop(turn);
            if !work.join(".git").exists() {
                let _ = fs::remove_dir_all(&work).await;
                fs::create_dir_all(work.parent().context("odd path")?).await?;
                must(&self.config.data, &["clone", "-q", "--no-hardlinks", "-b", "main", path(&repo)?, path(&work)?]).await?;
                let mut start = t.branch_commit.clone();
                for name in names(p, t) {
                    if start.is_none() {
                        start = git::rev(&repo, &format!("refs/heads/t/{name}")).await?;
                    }
                }
                let start = start.unwrap_or_else(|| "main".into());
                must(&work, &["checkout", "-q", "-B", &branch, &start]).await?;
            } else {
                git::disarm(&work).await?;
                must(&work, &["fetch", "-q", path(&repo)?, "+refs/heads/main:refs/remotes/origin/main"]).await?;
            }
            // Taking back an earlier change needs no thinking unless later work built on it.
            if let Some(old) = t.reverts.filter(|_| earlier.len() <= 1) {
                let commit = self.store.ticket(old).await?.merged_commit.context("nothing to undo")?;
                if git::git(&work, &["revert", "--no-edit", "-m", "1", &commit]).await?.ok {
                    let head = must(&work, &["rev-parse", "HEAD"]).await?;
                    must(&repo, &["fetch", "-q", path(&work)?, &format!("+HEAD:refs/heads/{branch}")]).await?;
                    self.store.branch(t.id, &head).await?;
                    self.store.plain_summary(t.id, "The earlier change was taken back.").await?;
                    return Ok(Done { outcome: Outcome::Ok, end: End { output_commit: Some(head), detail: Some(TAKEN_BACK.into()), ..End::default() }, pictures: None });
                }
                must(&work, &["revert", "--abort"]).await?;
            }
            own(&work).await?;
            self.folders(a).await?;
            self.plan_files(a, p).await?;
            self.put(a, "tickets.md", &self.ticket_list(p).await?).await?;
            self.persons_files(a, t).await?;
            let mut trouble = self.trouble(a, t, &earlier);
            trouble.push_str(&Self::handed_back(&earlier, StepKind::Build));
            if t.found_depth > 0 {
                trouble.push_str("\nThis ticket came out of other work. Put in `discovered` only what loses the person's work, gives a wrong result, or breaks something the plan promises.\n");
            }
            for (asked, chosen) in self.store.decisions(t.id).await? {
                trouble.push_str(&format!("\n## Decided by the person\n{asked}\nTheir answer: {chosen}\n"));
            }
            if let Some(files) = earlier
                .iter()
                .rev()
                .find(|x| x.id < a.id && x.state == AttemptState::Finished && !x.returned)
                .filter(|x| x.outcome == Some(Outcome::Conflict) && !no_such_tool(x.fingerprint.as_deref()))
                .and_then(|x| x.detail.as_deref())
            {
                trouble.push_str(&format!("\n## Your work is done, but another ticket changed the same places first\nThe places: {files}. Run `git merge origin/main`, keep what both sides meant, check, and commit. Change nothing else.\n"));
            }
            if t.reverts.is_some() {
                trouble.push_str("\nThis ticket takes back an earlier change that later work built on. Remove that change and keep the later work. A library's copy in vendor/ that it took out or replaced comes back exactly as it was before that change, with its name under \"libraries\" in mandalia.json. But when later work changed the copy again or moved the product to the package, that later state stays.\n");
            }
            if p.kind == ProductKind::Artifact {
                trouble.push_str(brief::ARTIFACT);
            }
            if hunted {
                let base = self.store.main_before(t.id).await?.unwrap_or_else(|| "origin/main".into());
                trouble.push_str(&fill(brief::MEASURE, &[("base", &base)]));
            }
            trouble.push_str(brief::from_check(&t.reporter));
            trouble.push_str(brief::HELPERS);
            trouble.push_str(&brief::sources(&p.sources));
            trouble.push_str(&self.library_brief(p.home()).await?);
            if let Some(library) = &t.takes {
                trouble.push_str(&self.library_change(a, p, library, &work).await?);
            }
            let m = self.manifest(p, "main").await?;
            if matches!(self.tools_of(a).await?, manifest::Tools::Named { .. }) {
                trouble.push_str(brief::TOOLS);
            }
            let filing = results::filing_rule(&self.library_backlogs(p, &work).await?);
            trouble.push_str(&self.used_notes(a, p, &self.uses_for_build(p, &work).await?, &asked(t), true).await?);
            let text = fill(
                brief::BUILD,
                &[
                    ("check", &m.self_check),
                    ("key", &t.key),
                    ("slug", &p.slug),
                    ("title", &t.title),
                    ("body", &t.body),
                    ("criteria", &brief::criteria(&t.criteria)),
                    ("trouble", &trouble),
                    ("rules", &(BuildAnswer::rules(&brief::names(&p.sources)) + &filing + &if hunted { results::measured_rule() } else { String::new() })),
                ],
            );
            self.put(a, "brief.md", &text).await?;
        }
        let uses = self.uses_for_build(p, &work).await?;
        let said = self.ask_claude_beside::<BuildAnswer>(a, adopted, &rel, false, usize::from(hunted), &uses).await?;
        // Whatever was made is kept, also when the answer was wrong or time ran out.
        let head = self.keep_work(&work, &repo, &branch, t).await?;
        let r = match said {
            Said::Answer(r) => r,
            Said::Done(d) => return Ok(d),
        };
        let mut summary = r.summary;
        for d in &r.discovered {
            // A library removed since the answer was read leaves it with the product that asked.
            let library = match &d.product {
                Some(slug) => self.store.product_by_slug(slug).await?,
                None => None,
            };
            let into = library.map_or(p.id, |l| l.id);
            let found = self.store.add_found(t, into, &d.title, &d.body).await?;
            if let Some(added) = &found.added {
                summary = summary + "\n" + added;
            }
            self.tell("tickets", Some(into), Some(found.id));
        }
        let end = End { output_commit: Some(head.clone()), detail: Some(summary.clone()), ..End::default() };
        match (r.outcome, r.question) {
            (BuildOutcome::Blocked, Some(q)) => {
                self.store.ask(t.id, QuestionKind::Choice, &q, &r.plain_summary).await?;
                Ok(Done { outcome: Outcome::Question, end, pictures: None })
            }
            (BuildOutcome::Failed, _) | (BuildOutcome::Blocked, None) => Ok(Done::work("build", summary)),
            (BuildOutcome::Done, _) => {
                if let Some(m) = r.measured.as_ref().filter(|_| hunted)
                    && let Some(done) = self.weigh(t, m).await?
                {
                    return Ok(done);
                }
                self.store.plain_summary(t.id, &r.plain_summary).await?;
                Ok(Done { outcome: Outcome::Ok, end, pictures: None })
            }
        }
    }

    async fn keep_work(&self, work: &Path, repo: &Path, branch: &str, t: &Ticket) -> Result<String> {
        git::disarm(work).await?;
        // What the tools of other languages fetch and build is never part of the product.
        fs::create_dir_all(work.join(".git/info")).await?;
        fs::write(work.join(".git/info/exclude"), "/.python-packages/\n__pycache__/\n/rust/target/\n/go/bin/\n/java/target/\n").await?;
        must(work, &["add", "-A"]).await?;
        if !git::git(work, &["diff", "--cached", "--quiet"]).await?.ok {
            must(work, &["commit", "-q", "-m", &format!("{}: {}", t.key, t.title)]).await?;
        }
        let head = must(work, &["rev-parse", "HEAD"]).await?;
        must(repo, &["fetch", "-q", path(work)?, &format!("+HEAD:refs/heads/{branch}")]).await?;
        self.store.branch(t.id, &head).await?;
        Ok(head)
    }

    /// What went wrong before, for the builder.
    fn trouble(&self, a: &Attempt, t: &Ticket, earlier: &[Attempt]) -> String {
        let since: Vec<&Attempt> = earlier.iter().filter(|x| x.id > t.tried_since && x.id < a.id && x.outcome == Some(Outcome::Work) && !x.returned).collect();
        let Some(last) = since.last() else { return String::new() };
        if last.kind == StepKind::Review && (ran_out_of_time(last.fingerprint.as_deref()) || showed_nothing(last.fingerprint.as_deref())) {
            return format!(
                "\n## The last try did not pass\nIt failed at: {}. No reviewer found a fault: three times, reading it over ran out of time or did not show its screens in pictures. The earlier work is still in /workspace. Look for what makes the product slow or hard to start, open and try, and fix that. If there is nothing of the kind, the work is good: leave it as it is.\n",
                last.kind
            );
        }
        let mut o = format!("\n## The last try did not pass\nIt failed at: {}. Fix this first; the earlier work is still in /workspace.\n", last.kind);
        if let Some(f) = &last.findings {
            for f in f.0.iter().filter(|f| f.blocking) {
                o.push_str(&format!("- {}\n  Proof: {}\n", f.claim, tail(&f.proof, 1500)));
            }
        } else {
            o.push_str(&format!("```\n{}\n```\n", tail(last.detail.as_deref().unwrap_or(""), 4000)));
        }
        if a.fresh {
            o.push_str(&format!("This has failed {} times. Do not repeat the same idea: find the real cause and take a different approach.\n", since.len()));
        }
        o
    }

    /// Tree, checks and their fingerprint for a commit. The same content is never checked twice.
    async fn check(&self, a: &Attempt, t: &Ticket, p: &Product) -> Result<Done> {
        let repo = self.repo(p.home());
        let earlier = self.store.attempts_of(t.id).await?;
        let from_github = t.labels.iter().any(|l| l == FROM_GITHUB);
        let taken = match &t.takes {
            // Until Claude has written something, it is main with the newest number, made anew each time.
            // A move to a package that is no longer published starts over too, from the copy.
            Some(library) if !written(&earlier, t) || self.move_is_off(t, p, library).await? => match self.take_library(t, p, library).await? {
                Some(head) => Some(head),
                None => return Ok(Done { outcome: Outcome::Stopped, end: End::default(), pictures: None }),
            },
            // Likewise main itself, which holds what came from GitHub.
            None if from_github && !written(&earlier, t) => {
                let main = must(&repo, &["rev-parse", "main"]).await?;
                must(&repo, &["update-ref", &format!("refs/heads/t/{}", t.key), &main]).await?;
                self.store.branch(t.id, &main).await?;
                Some(main)
            }
            _ => None,
        };
        let mut head = taken.clone().or_else(|| t.branch_commit.clone()).context("nothing was built")?;
        // It waited for the product to be repaired, and still holds the broken version.
        if blame::was_excused(&earlier, a.id) {
            let _turn = self.turn(p.id).await;
            self.take_in(p).await?;
            let main = must(&repo, &["rev-parse", "main"]).await?;
            if !git::is_ancestor(&repo, &main, &head).await? {
                match self.join_main(t, p, &head, &main).await? {
                    Merged::Conflict(files) => return Ok(clash(files)),
                    Merged::Commit(joined) => head = joined,
                }
            }
        }
        self.store.input_commit(a.id, &head).await?;
        if let Some(why) = self.not_taken(t, p, &head).await? {
            return Ok(Done::work("check", why));
        }
        let main = must(&repo, &["rev-parse", "main"]).await?;
        let repairs = t.labels.iter().any(|l| l == REPAIRS_MAIN);
        let same = must(&repo, &["rev-parse", &format!("{head}^{{tree}}")]).await? == must(&repo, &["rev-parse", &format!("{main}^{{tree}}")]).await?;
        // A repair that holds nothing of its own has nothing to say about a main that moved on.
        // What is on main already checks main itself: what is left is to start it.
        let landed = taken.is_some() && head == main;
        if t.reverts.is_none() && !landed && (same || (repairs && git::is_ancestor(&repo, &head, &main).await?)) {
            if repairs && let Some(d) = self.repaired_already(a, t, p, &main).await? {
                return Ok(d);
            }
            return Ok(Done::work("check", "Nothing in the product was changed."));
        }
        let (mut d, failed) = self.check_commit(a, p, &head, &t.criteria).await?;
        if d.outcome == Outcome::Ok {
            d = self.prove(a, t, p, &head).await;
        } else if let Some(failed) = failed.filter(|_| !repairs)
            && let Some(excused) = self.blame_main(a, t, p, &head, &failed, d.end.detail.as_deref().unwrap_or("")).await?
        {
            d = excused;
        }
        d.end.output_commit = Some(head);
        Ok(d)
    }

    /// Brings a ticket's branch up to the newest version, without a working copy of its own.
    async fn join_main(&self, t: &Ticket, p: &Product, head: &str, main: &str) -> Result<Merged> {
        let repo = self.repo(p.home());
        let (_, work) = self.work(p, t);
        let merged = git::merge(&repo, head, main, "Join in the newest version").await?;
        if let Merged::Commit(joined) = &merged {
            must(&repo, &["update-ref", &format!("refs/heads/t/{}", t.key), joined]).await?;
            if work.exists() {
                git::disarm(&work).await?;
                must(&work, &["fetch", "-q", path(&repo)?, joined]).await?;
                must(&work, &["reset", "-q", "--hard", joined]).await?;
            }
            self.store.branch(t.id, joined).await?;
        }
        Ok(merged)
    }

    pub(crate) async fn check_commit(&self, a: &Attempt, p: &Product, commit: &str, criteria: &[results::Criterion]) -> Result<(Done, Option<String>)> {
        let repo = self.repo(p.home());
        let tree = must(&repo, &["rev-parse", &format!("{commit}^{{tree}}")]).await?;
        let dir = self.tree_dir(&tree);
        let text = must(&repo, &["show", &format!("{commit}:mandalia.json")]).await;
        let m = match text.and_then(|t| manifest::read(&t)) {
            Ok(m) => m,
            Err(why) => return Ok((Done::work("check", format!("{why:#}")), None)),
        };
        // Before what is kept from earlier runs: the answer also depends on what each library has released.
        if let Some(why) = self.library_refusal(p.home(), commit, &m, a.ticket_id).await? {
            return Ok((Done::work("check", why), None));
        }
        if let Some(why) = self.uses_refusal(&p.slug, p.kind, &m.uses).await? {
            return Ok((Done::work("check", why), None));
        }
        if m.mandalia && !self.may_be_itself(p).await? {
            return Ok((Done::work("check", "Only the one product that holds mandalia's own code may say \"mandalia\" in mandalia.json."), None));
        }
        let files = must(&repo, &["ls-tree", "-r", "--name-only", commit]).await?;
        let files: Vec<&str> = files.lines().collect();
        let mut locks = std::collections::HashMap::new();
        for lock in m.tools.languages().flat_map(|(l, _)| l.locks()).filter(|l| files.contains(l)) {
            locks.insert(*lock, must(&repo, &["show", &format!("{commit}:{lock}")]).await?);
        }
        if let Some(why) = m.tools.lock_refusal(&files, |f| locks.get(f).cloned().unwrap_or_default()) {
            return Ok((Done::work("check", why), None));
        }
        let runs = |k: CriterionKind| criteria.iter().filter(move |c| c.kind == k).filter_map(|c| c.run.clone()).collect::<Vec<_>>();
        let mut plan = json!({
            "checks": m.checks.iter().map(|c| json!({ "name": c.name, "run": c.run })).collect::<Vec<_>>(),
            "install": m.install,
            "test": m.test,
            "tests": runs(CriterionKind::Test),
            "commands": runs(CriterionKind::Command),
            "health": { "command": m.run.command, "path": m.run.health, "port": manifest::PORT },
            "libraries": m.libraries,
            "pages": m.run.pages,
        });
        // What `check.mjs` needs to try the finder of a product that shares a folder. Others get
        // nothing new, so that their kept check results stay valid.
        m.shares.iter().for_each(|f| (plan["shares"], plan["slug"]) = (json!(f), json!(p.home())));
        let plan = plan.to_string();
        let image = self.image_of(&m.tools);
        let used = self.used_versions(&m.uses).await?;
        let config: String = Sha256::digest(format!("{plan}{image}{used}")).iter().map(|b| format!("{b:02x}")).collect();
        // A container that is there already was started before a restart. It is followed if it checks
        // just this; one stopped by an outage then ends as interrupted.
        let name = self.step_name(a.id);
        // "apart": one from before an update, which works in `trees/`, is not followed.
        let mark = |phase: &str| format!("{phase} apart {tree} {config}");
        let left = self.docker.check_of(&name).await?;
        let found = ["install", "check"].into_iter().find(|p| left == Some(mark(p)));
        if left.is_some() && found.is_none() {
            return Ok((Done::trouble("It was interrupted before it was finished."), None));
        }
        if found.is_none()
            && let Some((passed, detail)) = self.store.check_result(&tree, &config).await?
        {
            if passed && dir.exists() {
                return Ok((Done::ok(), None));
            }
            if !passed {
                let (failed, detail) = blame::kept_apart(&detail);
                return Ok((Done::work("check", detail), failed.map(str::to_owned)));
            }
        }
        if let Err(why) = self.made(&m.tools, Some(a)).await {
            return Ok((Done::tool_trouble(&why), None));
        }
        let a = &self.store.attempt(a.id).await?;
        // Never in `trees/`: a running product has its folder there mounted.
        let rel = format!("runs/{}/tree", a.id);
        let built = self.config.data.join(&rel);
        if found.is_none() {
            self.folders(a).await?;
            must(&self.config.data, &["clone", "-q", "--no-hardlinks", "--no-checkout", path(&repo)?, path(&built)?]).await?;
            must(&built, &["checkout", "-q", "--detach", commit]).await?;
            own(&built).await?;
            self.put(a, "checks.json", &plan).await?;
        }
        // Packages are fetched first. Everything after that runs with no network at all.
        self.let_fetch(a.id, p, commit).await?;
        for phase in ["install", "check"].into_iter().skip(usize::from(found == Some("check"))) {
            if found != Some(phase) {
                self.docker.remove(&name).await;
                let mut s = self.step_spec(a, &rel, false, vec!["node".into(), "/opt/mandalia/check.mjs".into(), phase.into()]);
                self.equip(&mut s, &m.tools, Some(a)).await?;
                s.labels.push(("check".into(), mark(phase)));
                if phase == "install" {
                    self.join_relay(&mut s).await?;
                } else if let Some(why) = self.start_beside(a, &mut s, &m.uses).await? {
                    return Ok((Done::trouble(why), None));
                }
                self.starting_one(self.docker.start(&s)).await?;
            } else if phase == "install" {
                // As for a Claude step: an update replaces the relay.
                self.note_tools(a.id, &m.tools);
                self.docker.network(&name, true, &[(&format!("{}-relay", self.config.name), "relay")]).await?;
                self.sync_relay().await?;
            }
            let ran = self.follow_from(a.started_at, a, &name, |l| l.strip_prefix("::").map(str::to_owned)).await?;
            let detail = fs::read_to_string(self.run_dir(a.id).join("out/failure.txt")).await.unwrap_or_default();
            match ran {
                Ran::Exit(0) => {}
                // 3: the registry or the disk, not the work.
                Ran::Exit(3) => return Ok((Done::trouble(detail), None)),
                Ran::NoMemory => return Ok((Done::trouble("The checks ran out of memory."), None)),
                Ran::TooLong(why) => return Ok((Done::work("check", format!("{why} {}", tail(&fs::read_to_string(self.log_path(a.id)).await.unwrap_or_default(), 2000))), None)),
                Ran::Exit(1) if !detail.is_empty() => {
                    let failed = self.failures(a).await.into_iter().next().map(|f| f.name);
                    // A failed install depends on the network too, not only on these files: it is tried again.
                    if phase != "install" {
                        self.store.save_check(&tree, &config, false, &blame::kept(failed.as_deref(), &detail)).await?;
                    }
                    return Ok((Done::work("check", detail), failed));
                }
                Ran::Exit(code) => return Ok((Done::trouble(format!("The checks stopped with code {code}.")), None)),
            }
        }
        // Not there when mandalia stopped right after moving it.
        if built.exists() && !(dir.exists() && self.stays(&tree).await?) {
            let _ = fs::remove_dir_all(&dir).await;
            fs::rename(&built, &dir).await?;
        }
        self.store.save_check(&tree, &config, true, "").await?;
        Ok((Done::ok(), None))
    }

    /// Whether the folder of this tree is left as it is: it passed before, or it is a released
    /// version, which running containers have mounted.
    async fn stays(&self, tree: &str) -> Result<bool> {
        if self.store.passed_before(tree).await? {
            return Ok(true);
        }
        for c in self.store.products().await? {
            if let Some(commit) = &c.product.released_commit
                && git::rev(&self.repo(c.product.home()), &format!("{commit}^{{tree}}")).await?.as_deref() == Some(tree)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn review(&self, a: &Attempt, adopted: bool, t: &Ticket, p: &Product) -> Result<Done> {
        let repo = self.repo(p.home());
        let head = t.branch_commit.clone().context("nothing was built")?;
        let tree = must(&repo, &["rev-parse", &format!("{head}^{{tree}}")]).await?;
        let past = self.store.attempts_of(t.id).await?;
        // The work itself is as it was reviewed; only other finished work was joined in, and that passed the checks.
        let written = past.iter().rev().find(|x| x.kind == StepKind::Build && x.model.is_some()).map_or(0, |x| x.id);
        if past.iter().any(|x| x.kind == StepKind::Review && x.outcome == Some(Outcome::Ok) && x.id > written && x.id > t.tried_since) {
            return Ok(Done::ok());
        }
        if past.iter().rev().find(|x| x.kind == StepKind::Build).is_some_and(|x| x.detail.as_deref() == Some(TAKEN_BACK)) {
            // A plain undo was already seen by the checks, and nothing new was written.
            return Ok(Done::ok());
        }
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            self.plan_files(a, p).await?;
            let diff = must(&repo, &["diff", "--stat", "--patch", &format!("main...{head}"), "--", ".", ":!package-lock.json"]).await?;
            self.put(a, "change.diff", &diff.chars().take(400_000).collect::<String>()).await?;
            let earlier = self.store.attempts_of(t.id).await?;
            let mut previous = String::new();
            if let Some(f) = earlier.iter().rev().filter(|x| x.kind == StepKind::Review && x.id > t.tried_since).find_map(|x| x.findings.as_ref()).filter(|f| f.iter().any(|f| f.blocking)) {
                previous.push_str("\n## Problems found last time\nCheck first that each of these is gone:\n");
                for f in f.0.iter().filter(|f| f.blocking) {
                    previous.push_str(&format!("- {}\n", f.claim));
                }
            }
            previous.push_str(&before::for_reviewer(&earlier, written.max(t.tried_since)));
            if earlier.iter().any(|x| x.kind == StepKind::Review && x.id > written.max(t.tried_since) && ran_out_of_time(x.fingerprint.as_deref())) {
                previous.push_str("\n## The last review ran out of time\nIt was not finished. Check the criteria first and take no long side trips.\n");
            }
            if earlier.iter().any(|x| x.kind == StepKind::Review && x.id > written.max(t.tried_since) && !x.returned && showed_nothing(x.fingerprint.as_deref())) {
                previous.push_str("\n## An earlier review did not show what it saw\nIt was not accepted. Save the pictures as you go and name each one in `seen`.\n");
            }
            if let Some(Some(m)) = self.store.from_hunt(t).await? {
                let base = self.store.main_before(t.id).await?.unwrap_or(must(&repo, &["merge-base", "main", &head]).await?);
                previous.push_str(&fill(brief::MEASURE_REVIEW, &[("base", &base), ("measured", &serde_json::to_string(&m)?)]));
            }
            previous.push_str(&Self::handed_back(&earlier, StepKind::Review));
            previous.push_str(&self.used_notes(a, p, &self.uses_at(p, Some(&head)).await, &asked(t), true).await?);
            if let Some(list) = self.new_exceptions(p.home(), &head).await {
                self.put(a, "exceptions.md", &list).await?;
            }
            if let Some(list) = self.found_before(t).await? {
                self.put(a, "found-before.md", &list).await?;
            }
            let m = self.manifest(p, &head).await?;
            let text = fill(
                brief::REVIEW,
                &[
                    ("minutes", &StepKind::Review.limits().0.to_string()),
                    ("run", &m.run.command),
                    ("key", &t.key),
                    ("title", &t.title),
                    ("body", &t.body),
                    ("criteria", &brief::criteria(&t.criteria)),
                    ("previous", &previous),
                    ("rules", &ReviewAnswer::rules(&[])),
                ],
            );
            let persons = if self.persons_files(a, t).await? { brief::PERSONS } else { "" };
            self.put(a, "brief.md", &(text + persons + brief::from_check(&t.reporter) + brief::HELPERS + &brief::data(&p.sources))).await?;
            // The numbers in `seen` are those of the brief, whatever is edited meanwhile.
            self.put(a, "criteria.json", &serde_json::to_string(&t.criteria.0)?).await?;
        }
        let uses = self.uses_at(p, Some(&head)).await;
        match self.ask_claude_beside::<ReviewAnswer>(a, adopted, &format!("trees/{tree}"), true, 0, &uses).await? {
            Said::Done(mut d) => {
                if ran_out_of_time(d.end.fingerprint.as_deref()) {
                    d.outcome = late_review(&self.store.past(t).await?);
                    let then = if d.outcome == Outcome::Work {
                        "but reading it over has now ended without a result three times, so this counts as a try that did not pass."
                    } else {
                        "so it is being read over again."
                    };
                    d.end.detail = d.end.detail.map(|why| format!("{why} Nothing was found wrong with the work, {then}"));
                }
                Ok(d)
            }
            Said::Answer(r) => {
                // Without proof it is only an opinion.
                let mut findings: Vec<Finding> = r.findings.into_iter().map(|f| Finding { blocking: f.blocking && !f.proof.trim().is_empty(), ..f }).collect();
                // What the reviewer was given is still there, also after a restart.
                let listed = fs::read_to_string(self.run_dir(a.id).join("in/found-before.md")).await.unwrap_or_default();
                repeats::only_listed(&mut findings, &listed);
                let bad: Vec<&str> = findings.iter().filter(|f| f.blocking).map(|f| f.claim.as_str()).collect();
                let mut d = if bad.is_empty() { Done::ok() } else { Done::work("review", bad.join("\n")) };
                let given = fs::read_to_string(self.run_dir(a.id).join("in/criteria.json")).await.ok().and_then(|c| serde_json::from_str(&c).ok());
                let criteria: Vec<results::Criterion> = given.unwrap_or_else(|| t.criteria.0.clone());
                let looked = pictures::look(&self.run_dir(a.id).join("out/screens"), &r.seen, &criteria);
                match pictures::judge(&findings, &criteria, looked) {
                    Ok(shots) => {
                        d.end.findings = Some(findings);
                        d.pictures = Some(shots);
                        Ok(d)
                    }
                    Err(why) => self.unshown(t, &why).await,
                }
            }
        }
    }

    /// A review that would pass without showing enough. That is its fault, never the build's.
    async fn unshown(&self, t: &Ticket, why: &[String]) -> Result<Done> {
        let finished = self.store.attempts_of(t.id).await?.into_iter().filter(|x| x.id > t.tried_since);
        let every: Vec<(Past, bool)> = finished.filter_map(|x| Some((Past { kind: x.kind, outcome: x.outcome?, fingerprint: x.fingerprint }, x.returned))).collect();
        let (outcome, returned) = without_pictures(&every);
        let then = match (returned, outcome) {
            (true, _) => "/out/screens is emptied between attempts, so save every picture again.",
            (false, Outcome::Work) => "Nothing was found wrong with the work, but reading it over has now ended without a result three times, so this counts as a try that did not pass.",
            (false, _) => "Nothing was found wrong with the work, so it is being read over again.",
        };
        let mut d = Done::work("pictures", format!("The review did not show what it saw. {} {then}", why.join(" ")));
        d.end.fingerprint = Some(fingerprint("pictures", "not shown"));
        d.outcome = outcome;
        d.end.returned = returned;
        Ok(d)
    }

    async fn merge(&self, a: &Attempt, t: &Ticket, p: &Product) -> Result<Done> {
        // Tickets of one product take turns here, however many are built side by side.
        let _turn = self.turn(p.id).await;
        let repo = self.repo(p.home());
        self.take_in(p).await?;
        let head = t.branch_commit.clone().context("nothing was built")?;
        let main = must(&repo, &["rev-parse", "main"]).await?;
        if (t.takes.is_some() || t.labels.iter().any(|l| l == FROM_GITHUB)) && head == main {
            // What it brings is on main already, and only the release is left. Merging main into itself
            // would add an empty commit, which nothing that sends commits on can account for.
            return Ok(Done::ok());
        }
        if !git::is_ancestor(&repo, &main, &head).await? {
            // Another ticket, or the person, changed the product meanwhile. That is joined in, then checked again.
            return match self.join_main(t, p, &head, &main).await? {
                Merged::Conflict(files) => Ok(clash(files)),
                Merged::Commit(joined) => {
                    self.store.finish(a.id, Outcome::Stopped, &End { detail: Some("Joined in the newest version; checking again.".into()), ..End::default() }).await?;
                    self.store.joined(p.id, t.id, &joined).await?;
                    Ok(Done::ok())
                }
            };
        }
        let (d, _) = self.check_commit(a, p, &head, &t.criteria).await?;
        if d.outcome != Outcome::Ok {
            return Ok(d);
        }
        // Another product may have landed its own "uses" since the checks looked.
        let uses = self.uses_at(p, Some(&head)).await;
        let _landing = if uses.is_empty() { None } else { Some(self.landing.lock().await) };
        if let Some(why) = self.uses_refusal(&p.slug, p.kind, &uses).await? {
            return Ok(Done::work("check", why));
        }
        let Merged::Commit(merged) = git::merge(&repo, &main, &head, &format!("{}: {}", t.key, t.title)).await? else { anyhow::bail!("a merge that should be plain was not") };
        // Fails when main moved in the last moment; the step is then tried again.
        must(&repo, &["update-ref", "refs/heads/main", &merged, &main]).await?;
        self.store.merged(t.id, p.id, &merged).await?;
        let mut done = Done::ok();
        done.end.output_commit = Some(merged);
        Ok(done)
    }

    async fn diagnose(&self, a: &Attempt, adopted: bool, t: &Ticket, p: &Product) -> Result<Done> {
        let (rel, work) = self.work(p, t);
        if !(adopted && self.docker.exists(&self.step_name(a.id)).await?) {
            self.folders(a).await?;
            self.plan_files(a, p).await?;
            let earlier = self.store.attempts_of(t.id).await?;
            let mut history = String::new();
            for x in earlier.iter().filter(|x| x.id < a.id && x.outcome == Some(Outcome::Work)) {
                history.push_str(&format!("- {} by {}: {}\n", x.kind, x.model.map_or("the checks", Model::plain_name), tail(x.detail.as_deref().unwrap_or(""), 1500)));
            }
            history.push_str(&Self::handed_back(&earlier, StepKind::Diagnose));
            let text = fill(
                brief::DIAGNOSE,
                &[
                    ("key", &t.key),
                    ("title", &t.title),
                    ("body", &t.body),
                    ("criteria", &brief::criteria(&t.criteria)),
                    ("history", &history),
                    ("rules", &DiagnoseAnswer::rules(&brief::names(&p.sources))),
                ],
            );
            let persons = if self.persons_files(a, t).await? { brief::PERSONS } else { "" };
            let used = self.used_notes(a, p, &self.uses_for_build(p, &work).await?, &asked(t), false).await?;
            self.put(a, "brief.md", &(text + &used + persons + brief::from_check(&t.reporter) + brief::HELPERS + &brief::data(&p.sources))).await?;
        }
        let r = match self.ask_claude::<DiagnoseAnswer>(a, adopted, &rel, true, 0).await? {
            Said::Done(d) => return Ok(d),
            Said::Answer(r) => r,
        };
        let mut d = Done::ok();
        match r {
            DiagnoseAnswer::Rewrite { why, body, criteria } => {
                self.store.comment(t.id, "claude", &why).await?;
                self.store.finish(a.id, Outcome::Ok, &End { detail: Some(why), ..End::default() }).await?;
                self.store.rewrite(t.id, &body, &criteria, domain::ladder::DIAGNOSE as i32 + 1).await?;
            }
            DiagnoseAnswer::Split { why, tickets } => {
                self.store.finish(a.id, Outcome::Ok, &End { detail: Some(why.clone()), ..End::default() }).await?;
                self.store.split(t.id, &tickets, &why).await?;
            }
            DiagnoseAnswer::Environment { why } => d = Done::trouble(why),
            DiagnoseAnswer::Ask { why, question } => {
                self.store.ask(t.id, QuestionKind::Choice, &question, &why).await?;
                d.end.detail = Some(why);
            }
        }
        Ok(d)
    }

    async fn no_model(&self, m: Model) -> Result<()> {
        self.store.problem(&format!("model-{m}"), &format!("Your Claude plan does not include {}, so another model does its work.", m.plain_name()), "Nothing to do.").await
    }

    /// The model to use, given what the plan turned out not to include.
    pub(crate) async fn usable(&self, m: Model) -> Result<Model> {
        let missing = self.store.problems().await?;
        let mut m = m;
        while missing.iter().any(|p| p.fingerprint == format!("model-{m}")) {
            match m.fallback() {
                Some(next) => m = next,
                None => break,
            }
        }
        Ok(m)
    }
}

/// Where a ticket may name another product.
fn asked(t: &Ticket) -> String {
    format!("{}\n{}", t.title, t.body)
}

/// Whether Claude wrote something for this ticket since it was last started.
pub(crate) fn written(attempts: &[Attempt], t: &Ticket) -> bool {
    attempts.iter().any(|x| x.id > t.tried_since && x.kind == StepKind::Build && x.model.is_some())
}

/// Whether `check.mjs` says here that it runs a failed check once more.
pub(crate) fn again(line: &str) -> bool {
    line.starts_with("::Trying ") && line.ends_with(" once more")
}

/// Up to 4 processors when every place could have as many, else the ordinary 2.
fn step_cpus(spare: usize, places: usize) -> u32 {
    u32::try_from(spare / places.max(1)).unwrap_or(4).clamp(2, 4)
}

/// Why a running step is to be ended, if it is. With a helper at work only its time does.
fn over(kind: StepKind, late: bool, silent: Span, helping: bool) -> Option<String> {
    let (hard, quiet) = kind.limits();
    if late {
        Some(format!("It took longer than {hard} minutes."))
    } else if !helping && silent > Span::minutes(quiet) {
        Some(format!("Nothing happened for {quiet} minutes."))
    } else {
        None
    }
}

/// Whether the ending read so far is how the step ended, should it be ended now. A finished one needs
/// its answer and no helper left to finish.
fn stands(r: &Reader, answered: bool) -> bool {
    match r.ending {
        Some(Ending::Finished) => answered && !r.helpers_working(),
        Some(_) => true,
        None => false,
    }
}

/// How long a silence shows that the step is done, though its program goes on: a command the worker
/// left running in the background keeps it. A worker that waits for such a command before it answers
/// is woken when it ends, so without the answer nothing is done.
fn rest_after(r: &Reader, answered: bool) -> Option<Span> {
    (r.resting && !r.helpers_working() && stands(r, answered)).then(|| Span::seconds(REST))
}

/// A step without a result says so when helpers were still at work.
fn cut_off<A>(mut said: Said<A>, r: &Reader) -> Said<A> {
    if let Said::Done(d) = &mut said
        && r.helpers_working()
    {
        d.end.detail = Some(d.end.detail.take().map_or_else(|| CUT_OFF.into(), |why| format!("{why} {CUT_OFF}")));
    }
    said
}

/// Two sides changed the same lines.
fn clash(files: String) -> Done {
    Done { outcome: Outcome::Conflict, end: End { detail: Some(files), ..End::default() }, pictures: None }
}

pub(crate) fn path(p: &Path) -> Result<&str> {
    p.to_str().context("odd path")
}

/// Hands a folder to the user that steps run as.
pub(crate) async fn own(dir: &Path) -> Result<()> {
    let o = crate::run::run("chown", &["-R", "-h", "1000:1000", path(dir)?], Duration::from_secs(120)).await?;
    anyhow::ensure!(o.ok, "{}", o.stderr);
    Ok(())
}

/// Until when new Claude steps wait, if they must.
pub(crate) fn held(usage: &[store::Usage], s: &store::Settings, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let free = s.use_reserve_until.is_some_and(|t| t > now);
    let line = if free { 1.0 } else { 1.0 - f64::from(s.reserve_percent) / 100.0 };
    usage.iter().filter(|u| u.used >= line && u.used > 0.0).filter_map(|u| u.resets_at).filter(|t| *t > now).max()
}

/// What a ticket is called, and was: its key now first, then with every key its product had.
pub(crate) fn names(p: &Product, t: &Ticket) -> Vec<String> {
    std::iter::once(t.key.clone()).chain(p.old_keys.iter().map(|k| format!("{k}-{}", t.number))).collect()
}

/// The name under which a ticket's work folder lies in `at`, or is to be made. One begun under an
/// earlier key stays where it is: a running step holds that path.
fn begun(at: &Path, names: &[String]) -> String {
    names.iter().find(|n| at.join(n).exists()).unwrap_or(&names[0]).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hunt::tests::{engine, product, ticket};
    use domain::ladder::{Next, next};

    /// A ticket's check, running when mandalia stops. The stand-in for docker keeps its container:
    /// `state` is what docker says of it, and its output goes on while `running` is there.
    struct Stopped {
        e: Arc<Engine>,
        id: i64,
        ticket: i64,
        head: String,
    }

    impl Stopped {
        async fn new(name: &str) -> Stopped {
            git::prepare().await.unwrap();
            let mut e = engine(name).await;
            let base = e.config.data.clone();
            let _ = fs::remove_dir_all(&base).await;
            for d in ["repos", "runs", "trees", "logs"] {
                fs::create_dir_all(base.join(d)).await.unwrap();
            }
            let script = r#"cd "${0%/*}"
case "$1 $2" in
  "run -d") for x; do case $x in mandalia.check=*) echo "${x#*=}" > what ;; esac; done; echo run >> calls ;;
  "container inspect") [ -f what ] && case "$*" in *mandalia.check*) cat what ;; *) cat state ;; esac ;;
  "logs -f") [ -f said ] && cat said; while [ -f running ]; do sleep 0.1; done ;;
esac
"#;
            fs::write(base.join("docker.sh"), script).await.unwrap();
            Arc::get_mut(&mut e).unwrap().docker.program = vec!["sh".into(), base.join("docker.sh").display().to_string()];
            let (work, repo) = (base.join("shop"), e.repo("one"));
            must(&base, &["init", "-q", "-b", "main", path(&work).unwrap()]).await.unwrap();
            let manifest = r#"{"schema":1,"checks":[{"name":"t","run":"true"}],"run":{"command":"node app.js","health":"/","pages":"dist"}}"#;
            let mut head = String::new();
            for (file, text) in [("mandalia.json", manifest), ("app.js", "new")] {
                fs::write(work.join(file), text).await.unwrap();
                must(&work, &["add", "-A"]).await.unwrap();
                must(&work, &["commit", "-q", "-m", file]).await.unwrap();
                head = must(&work, &["rev-parse", "HEAD"]).await.unwrap();
            }
            must(&base, &["clone", "-q", "--bare", path(&work).unwrap(), path(&repo).unwrap()]).await.unwrap();
            must(&repo, &["update-ref", "refs/heads/main", "main~1"]).await.unwrap();
            let p = product(&e, "ONE").await;
            let ticket = ticket(&e, &p, "Sell bread").await;
            e.store.branch(ticket, &head).await.unwrap();
            e.store.joined(p.id, ticket, &head).await.unwrap();
            let start = Start { product: p.id, plan: None, ticket: Some(ticket), kind: StepKind::Check, model: None, fresh: false };
            let a = e.store.start(&start).await.unwrap().unwrap();
            fs::write(base.join("running"), "").await.unwrap();
            fs::write(base.join("state"), "true 0 false").await.unwrap();
            // Dropped in the middle of following, as when mandalia stops.
            let ran = tokio::time::timeout(Duration::from_secs(5), e.check_commit(&a, &p, &head, &[])).await;
            assert!(ran.is_err(), "{:?}", ran.map(|r| r.map(|(d, _)| d.end.detail)));
            assert!(base.join("what").exists());
            Stopped { e, id: a.id, ticket, head }
        }

        /// Moves the attempt into the past: its start, and when mandalia was last there.
        async fn ago(&self, started: &str, seen: &str) {
            let sql = "update attempts set started_at = now() - $1::interval, last_progress_at = now() - $2::interval where id = $3";
            sqlx::query(sql).bind(started).bind(seen).bind(self.id).execute(&mut self.database().await).await.unwrap();
        }

        async fn database(&self) -> sqlx::PgConnection {
            let server = std::env::var("TEST_DATABASE_URL").unwrap();
            let (address, options) = server.split_once('?').unwrap_or((&server, ""));
            let name = self.e.config.data.file_name().unwrap().to_str().unwrap().split('-').nth(1).unwrap();
            let url = format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0);
            <sqlx::PgConnection as sqlx::Connection>::connect(&url).await.unwrap()
        }

        async fn container(&self, state: &str) {
            fs::write(self.e.config.data.join("state"), state).await.unwrap();
            if !state.starts_with("true") {
                fs::remove_file(self.e.config.data.join("running")).await.unwrap();
            }
        }

        async fn ended(&self) -> Attempt {
            for _ in 0..200 {
                let a = self.e.store.attempt(self.id).await.unwrap();
                if a.state == AttemptState::Finished {
                    fs::remove_dir_all(&self.e.config.data).await.unwrap();
                    return a;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("the check did not end");
        }

        async fn runs(&self) -> usize {
            fs::read_to_string(self.e.config.data.join("calls")).await.unwrap().lines().count()
        }
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_result_that_cannot_be_saved_is_kept_until_it_can() {
        let s = Stopped::new("unsaved").await;
        let mut c = s.database().await;
        // Refuses the one write that ends a step, and counts the tries: a sequence is not rolled back.
        let refuse = "create sequence tries; \
            create function refuse() returns trigger language plpgsql as $$ begin perform nextval('tries'); raise 'away'; end $$; \
            create trigger refuse before update on attempts for each row when (new.state = 'finished') execute function refuse()";
        sqlx::raw_sql(refuse).execute(&mut c).await.unwrap();
        s.container("false 255 false").await;
        s.e.take_up().await.unwrap();
        let tried = async |c: &mut sqlx::PgConnection| sqlx::query_scalar::<_, bool>("select is_called from tries").fetch_one(c).await.unwrap();
        for _ in 0..200 {
            if tried(&mut c).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(tried(&mut c).await);
        tokio::time::sleep(Duration::from_secs(1)).await;
        // Still looked after, with nothing tidied away.
        assert!(crate::locked(&s.e.live).contains(&s.id));
        assert!(s.e.run_dir(s.id).exists());
        sqlx::raw_sql("drop trigger refuse on attempts").execute(&mut c).await.unwrap();
        assert_eq!(s.ended().await.outcome, Some(Outcome::Environment));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_result_the_database_refuses_still_ends_its_step() {
        // NUL characters, which a review of code about them may well write, are left out.
        let s = Stopped::new("nul").await;
        let a = s.e.store.attempt(s.id).await.unwrap();
        let mut done = Done::work("check", "a\0b");
        done.end.findings = Some(vec![serde_json::from_value(serde_json::json!({ "blocking": true, "claim": "c\0d", "proof": "e\0f" })).unwrap()]);
        tokio::time::timeout(Duration::from_secs(20), s.e.conclude(&a, done)).await.expect("it is still trying").unwrap();
        let a = s.ended().await;
        let found = &a.findings.as_ref().unwrap()[0];
        assert_eq!((a.outcome, a.detail.as_deref(), found.claim.as_str(), found.proof.as_str()), (Some(Outcome::Work), Some("ab"), "cd", "ef"));

        // Any other value it will not take: the step ends with the reason and is run again.
        let s = Stopped::new("refused").await;
        let refuse = "create function refuse() returns trigger language plpgsql as $$ begin raise 'no such value' using errcode = '22000'; end $$; \
            create trigger refuse before update on attempts for each row when (new.outcome = 'work') execute function refuse()";
        sqlx::raw_sql(refuse).execute(&mut s.database().await).await.unwrap();
        let a = s.e.store.attempt(s.id).await.unwrap();
        tokio::time::timeout(Duration::from_secs(20), s.e.conclude(&a, Done::work("check", "broken"))).await.expect("it is still trying").unwrap();
        let a = s.ended().await;
        assert_eq!(a.outcome, Some(Outcome::Environment));
        assert!(a.detail.unwrap().contains("no such value"));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_check_stopped_by_an_outage_is_run_again_on_the_same_commit() {
        let s = Stopped::new("outage").await;
        s.ago("8 hours", "8 hours").await;
        s.container("false 255 false").await;
        s.e.take_up().await.unwrap();
        let a = s.ended().await;
        assert_eq!((a.outcome, a.input_commit), (Some(Outcome::Environment), Some(s.head.clone())));
        let t = s.e.store.ticket(s.ticket).await.unwrap();
        assert_eq!((next(&s.e.store.past(&t).await.unwrap(), 0), t.branch_commit), (Next::Check, Some(s.head.clone())));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_check_still_running_after_mandalia_restarted_is_followed_to_its_end() {
        let s = Stopped::new("followed").await;
        s.ago("8 hours", "8 hours").await;
        s.e.take_up().await.unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(s.e.store.attempt(s.id).await.unwrap().state, AttemptState::Running);
        // The installing ends, and the checks after it.
        let before = s.runs().await;
        s.container("false 0 false").await;
        let a = s.ended().await;
        assert_eq!((before, a.outcome), (1, Some(Outcome::Ok)), "{:?}", a.detail);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_check_that_really_runs_over_its_limit_fails() {
        let s = Stopped::new("overtime").await;
        s.ago("1 hour", "1 second").await;
        s.e.take_up().await.unwrap();
        let a = s.ended().await;
        assert_eq!(a.outcome, Some(Outcome::Work));
        assert!(a.detail.unwrap().starts_with("It took longer than 15 minutes."));
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_check_that_runs_a_failed_check_once_more_has_time_for_that_run() {
        let s = Stopped::new("oncemore").await;
        s.ago("20 minutes", "1 second").await;
        fs::write(s.e.config.data.join("said"), "::Trying everything once more\n").await.unwrap();
        s.e.take_up().await.unwrap();
        // Past the catch-up a step found over its time has anyway.
        tokio::time::sleep(Duration::from_secs(13)).await;
        assert_eq!(s.e.store.attempt(s.id).await.unwrap().state, AttemptState::Running);
        s.container("false 0 false").await;
        let a = s.ended().await;
        assert_eq!(a.outcome, Some(Outcome::Ok), "{:?}", a.detail);
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn a_second_run_gets_no_more_than_one_more_limit() {
        let s = Stopped::new("twiceover").await;
        s.ago("31 minutes", "1 second").await;
        fs::write(s.e.config.data.join("said"), "::Trying everything once more\n").await.unwrap();
        s.e.take_up().await.unwrap();
        let a = s.ended().await;
        assert_eq!(a.outcome, Some(Outcome::Work));
        assert!(a.detail.unwrap().starts_with("It took longer than"));
    }

    #[test]
    fn work_begun_under_an_old_key_is_gone_on_with() {
        let at = std::env::temp_dir().join(format!("mandalia-begun-{}", std::process::id()));
        let names = ["MDL-7".to_owned(), "MAND-7".to_owned()];
        assert_eq!(super::begun(&at, &names), "MDL-7");
        std::fs::create_dir_all(at.join("MAND-7")).unwrap();
        assert_eq!(super::begun(&at, &names), "MAND-7");
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_step_gets_more_processors_only_when_they_are_to_spare() {
        assert_eq!([step_cpus(16, 3), step_cpus(16, 8), step_cpus(12, 4), step_cpus(8, 1), step_cpus(0, 2), step_cpus(64, 0)], [4, 2, 3, 4, 2, 4]);
    }

    #[test]
    fn silence_does_not_end_a_step_while_a_helper_is_at_work() {
        let long = Span::minutes(11);
        assert_eq!(over(StepKind::Build, false, long, false).as_deref(), Some("Nothing happened for 10 minutes."));
        assert_eq!(over(StepKind::Build, false, long, true), None);
        assert_eq!(over(StepKind::Review, true, long, true).as_deref(), Some("It took longer than 20 minutes."));
    }

    const FINISHED: &str = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2}"#;
    const LIMIT: &str = r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit"}"#;
    const HELPER: &str = r#"{"type":"system","subtype":"task_started","task_id":"one","task_type":"local_agent"}"#;
    const STOPPED: &str = r#"{"type":"system","subtype":"task_notification","task_id":"one","status":"stopped"}"#;
    /// What is printed when a command in the background ends and wakes the worker.
    const WOKEN: &str = r#"{"type":"system","subtype":"task_notification","task_id":"cmd","status":"completed"}"#;

    fn read(lines: &[&str]) -> Reader {
        let mut r = Reader::default();
        for l in lines {
            r.line(l);
        }
        r
    }

    #[test]
    fn a_finished_step_does_not_wait_for_what_it_left_running() {
        let soon = Some(Span::seconds(30));
        assert_eq!(rest_after(&read(&[FINISHED]), true), soon);
        assert_eq!(rest_after(&read(&[LIMIT]), false), soon, "an error needs no answer");
        assert_eq!(rest_after(&read(&[FINISHED]), false), None, "it may be waiting for its own test run");
        assert_eq!(rest_after(&read(&[FINISHED, WOKEN]), true), None, "it is at work again");
        assert_eq!(rest_after(&read(&[FINISHED, WOKEN, FINISHED]), true), soon);
        assert_eq!(rest_after(&read(&[HELPER, FINISHED]), true), None);
        assert_eq!(rest_after(&read(&[HELPER, STOPPED, FINISHED]), true), None, "a stopped helper did not finish");
        assert_eq!(rest_after(&read(&[HELPER, LIMIT]), false), None);
        assert_eq!(rest_after(&read(&[WOKEN]), true), None);
    }

    #[test]
    fn an_answer_given_before_the_time_ran_out_is_kept() {
        assert!(stands(&read(&[FINISHED]), true));
        assert!(stands(&read(&[FINISHED, WOKEN]), true));
        assert!(stands(&read(&[LIMIT]), false), "a usage limit is not held against the ticket");
        assert!(stands(&read(&[HELPER, LIMIT]), false));
        assert!(!stands(&read(&[FINISHED]), false));
        assert!(!stands(&read(&[HELPER, FINISHED]), true));
        assert!(!stands(&read(&[WOKEN]), true));
    }

    #[test]
    fn a_step_cut_off_with_helpers_at_work_says_so() {
        let mut r = Reader::default();
        let why = |r: &Reader| match cut_off::<()>(Said::Done(Done::work("time", "It took longer than 60 minutes.")), r) {
            Said::Done(d) => d.end.detail.unwrap_or_default(),
            Said::Answer(()) => String::new(),
        };
        assert_eq!(why(&r), "It took longer than 60 minutes.");
        r.line(r#"{"type":"system","subtype":"task_started","task_id":"one","task_type":"local_agent"}"#);
        assert_eq!(why(&r), format!("It took longer than 60 minutes. {CUT_OFF}"));
    }
}
