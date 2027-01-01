//! What the person answers, in a choice, in their own words or with files.
use crate::Engine;
use crate::tick::{place_for, publishes};
use anyhow::Result;
use domain::sources::Source;
use domain::{QuestionKind, Status, StepKind};

const PERSON: &str = "person";
use sha2::{Digest, Sha256};
use std::sync::Arc;
use store::tickets::{Kept, Said, Then};
use store::{Question, refuse};
use tokio::sync::MutexGuard;

/// A file as it was sent.
pub struct Upload {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl Engine {
    /// Writes the files' content, all or, when one is refused, none. Hold on to the lock until
    /// the database names them.
    async fn keep(&self, files: Vec<Upload>) -> Result<(MutexGuard<'_, ()>, Vec<Kept>)> {
        if files.len() > 10 {
            return refuse("too_many", "At most 10 files can be sent at once.");
        }
        if let Some(f) = files.iter().find(|f| f.bytes.len() > 20_000_000) {
            return refuse("too_big", format!("{} is larger than 20 MB, which is the most a file can be.", f.name));
        }
        let held = self.files.lock().await;
        let mut kept = vec![];
        for f in files {
            let hash: String = Sha256::digest(&f.bytes).iter().map(|b| format!("{b:02x}")).collect();
            tokio::fs::write(self.config.data.join("attachments").join(&hash), &f.bytes).await?;
            kept.push(Kept { name: f.name, media_type: f.media_type, size: f.bytes.len() as i64, hash });
        }
        Ok((held, kept))
    }

    /// Files added to a ticket, apart from anything written.
    pub async fn add_files(&self, ticket: i64, files: Vec<Upload>) -> Result<()> {
        let (_held, kept) = self.keep(files).await?;
        for f in &kept {
            self.store.add_attachment(ticket, f).await?;
        }
        Ok(())
    }

    /// A comment, with any files.
    pub async fn remark(&self, ticket: i64, words: &str, files: Vec<Upload>) -> Result<()> {
        if words.trim().is_empty() && files.is_empty() {
            return refuse("empty_comment", "Write something first.");
        }
        let (_held, kept) = self.keep(files).await?;
        self.store.say(None, Some(ticket), None, PERSON, &Said { words: words.trim(), files: &kept, asked: None }, Then::Stay).await
    }

    /// For a ticket that waits for the person without a question.
    pub async fn answer_ticket(&self, ticket: i64, words: &str, files: Vec<Upload>) -> Result<()> {
        let t = self.store.ticket(ticket).await?;
        if t.status != Status::NeedsYou || self.store.questions().await?.iter().any(|q| q.ticket_id == Some(ticket)) {
            return refuse("not_waiting", "This ticket does not wait for an answer of that kind. Look at it again.");
        }
        if words.trim().is_empty() && files.is_empty() {
            return refuse("empty_answer", "Write something or add a file first.");
        }
        let (_held, kept) = self.keep(files).await?;
        let said = Said { words: words.trim(), files: &kept, asked: None };
        self.store.say(None, Some(ticket), None, PERSON, &said, Then::Resume { again: true, unlink_lost: false, adds: None }).await?;
        self.tell("state", Some(t.product_id), Some(ticket));
        self.tell("tickets", Some(t.product_id), Some(ticket));
        self.nudge();
        Ok(())
    }

    /// Every answer does something. Only a choice can say yes to what has effects outside the
    /// ticket, or drop it: words and files go to the builder.
    pub async fn answer(self: &Arc<Self>, q: &Question, option: Option<i32>, actor: &str, words: &str, files: Vec<Upload>) -> Result<()> {
        if option.is_some_and(|n| n < 0 || n as usize >= q.ask.options.len()) {
            return refuse("bad_option", "That is not one of the answers.");
        }
        let own = !words.trim().is_empty() || !files.is_empty();
        if own && q.ticket_id.is_none() {
            return refuse("choose", "This question is answered with one of its buttons.");
        }
        if !own && option.is_none() {
            return refuse("empty_answer", "Choose an answer, write something or add a file.");
        }
        if let (QuestionKind::Github, Some(p), Some(n)) = (q.kind, q.product_id, option) {
            self.may_answer_github(p, n).await?;
        }
        // Read and take the place first: a yes must not be used up and then not done.
        let publish = match q.product_id {
            Some(id) if publishes(q.kind, option.unwrap_or(-1)) => Some(self.store.product_by_id(id).await?),
            _ => None,
        };
        let place = match &publish {
            Some(p) => place_for(&self.publisher, q.kind, option.unwrap_or(-1), &p.name)?,
            None => None,
        };
        // Only the person can let a product reach one more site.
        let adds = q.ask.adds.as_ref().filter(|a| actor == PERSON && q.kind == QuestionKind::Choice && option == Some(a.option as i32));
        let adds = adds.map(|a| Source { host: a.host.clone(), purpose: a.purpose.clone(), key: None });
        let grown = match (&adds, q.product_id) {
            (Some(_), Some(p)) => Some(self.store.product_by_id(p).await?),
            _ => None,
        };
        let back = |again, unlink_lost| Then::Resume { again, unlink_lost, adds: adds.as_ref() };
        let drops = option.is_some_and(|n| match q.kind {
            QuestionKind::Choice => q.ask.drops == Some(n as usize),
            QuestionKind::Dependency => n != 0,
            QuestionKind::Stuck => n > 1,
            QuestionKind::Usage | QuestionKind::Publish | QuestionKind::PublishNew | QuestionKind::Github => false,
        });
        let then = match (q.kind, q.ticket_id) {
            (_, None) => Then::Stay,
            (QuestionKind::Stuck | QuestionKind::Dependency, Some(t)) if drops => {
                self.stop_ticket(t).await?;
                Then::Drop
            }
            _ if drops => Then::Drop,
            // Answered in the moment before it was settled. Its third answer drops the ticket, above.
            (QuestionKind::Stuck, Some(_)) if !own => Then::Stay,
            (QuestionKind::Stuck, Some(_)) => back(true, false),
            (QuestionKind::Dependency, Some(_)) => back(false, true),
            // After the search for a cause the ticket is stuck, so what the person brings is new help.
            (QuestionKind::Choice, Some(t)) => back(own && self.store.attempts_of(t).await?.last().is_some_and(|a| a.kind == StepKind::Diagnose), false),
            (QuestionKind::Usage | QuestionKind::Publish | QuestionKind::PublishNew | QuestionKind::Github, Some(_)) => Then::Stay,
        };
        let gives_up = q.kind == QuestionKind::Stuck && matches!(then, Then::Stay);
        let (held, kept) = self.keep(files).await?;
        let said = Said { words: words.trim(), files: &kept, asked: Some(&q.ask.text) };
        // Someone may have looked while the place was taken, so they are told to look again.
        self.store.say(Some(q), q.ticket_id, option, actor, &said, then).await.inspect_err(|_| self.tell("state", q.product_id, None))?;
        drop(held);
        if let Some(before) = grown {
            self.reach_grown(before).await;
        }
        match (q.kind, option) {
            (QuestionKind::Stuck, _) if gives_up => {
                if let Some(t) = q.ticket_id {
                    self.give_up(t).await?;
                }
            }
            (QuestionKind::Usage, Some(1)) => {
                let mut s = self.store.settings().await?;
                s.use_reserve_until = q.default_at;
                self.store.save_settings(&s).await?;
            }
            (QuestionKind::Publish | QuestionKind::PublishNew, Some(0)) => {
                if let (Some(place), Some(p)) = (place, publish) {
                    let p = if q.kind == QuestionKind::PublishNew { crate::artifact::without_old_page(&p) } else { p };
                    self.publish_in(place, &p);
                }
            }
            (QuestionKind::Github, Some(n)) => {
                if let Some(p) = q.product_id {
                    self.answer_github(p, n).await?;
                }
            }
            _ => {}
        }
        self.tell("state", q.product_id, q.ticket_id);
        self.tell("tickets", q.product_id, q.ticket_id);
        self.nudge();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use domain::results::{Adds, Ask, Choice, DraftTicket};
    use domain::{Priority, TicketType};
    use serde_json::json;
    use std::path::PathBuf;
    use store::work::Start;

    /// An engine with a database and a data folder of its own, and one ticket under way.
    async fn world(name: &str) -> (Arc<Engine>, PathBuf, i64, i64) {
        let server = std::env::var("TEST_DATABASE_URL").expect("run these with sh tools/database-tests.sh");
        let mut c = <sqlx::PgConnection as sqlx::Connection>::connect(&server).await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}"))).execute(&mut c).await.unwrap();
        let (address, options) = server.split_once('?').unwrap_or((&server, ""));
        let store = store::Store::open(&format!("{}/{name}?{options}", address.rsplit_once('/').unwrap().0)).await.unwrap();
        let base = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
        let _ = tokio::fs::remove_dir_all(&base).await;
        tokio::fs::create_dir_all(base.join("attachments")).await.unwrap();
        let config =
            crate::Config { name: "t".into(), data: base.clone(), products: base.clone(), step_image: "step:1".into(), template: base.clone(), scripted: true, port: 7700, claude_of: "t".into() };
        let e = Engine::new(store, config);
        let product = e.store.adopt_product("KEY", "Name", "name", "abc", true).await.unwrap().id;
        let new = serde_json::from_value(json!({ "product": "KEY", "title": "Colour", "status": "todo" })).unwrap();
        let ticket = e.store.add_ticket(&new, PERSON).await.unwrap();
        e.store.set_status(ticket, Status::InProgress, None, "mandalia").await.unwrap();
        (e, base, product, ticket)
    }

    fn ask(text: &str) -> Ask {
        let choice = |label: &str| Choice { label: label.into(), effect: "so".into() };
        Ask { text: text.into(), options: vec![choice("Yes"), choice("No")], recommended: 0, drops: None, adds: None }
    }

    fn file(name: &str) -> Upload {
        Upload { name: name.into(), media_type: "image/png".into(), bytes: name.as_bytes().to_vec() }
    }

    /// Asks about the ticket and returns the question.
    async fn asked(e: &Engine, ticket: i64, ask: &Ask) -> Question {
        e.store.ask(ticket, QuestionKind::Choice, ask, "").await.unwrap();
        e.store.questions().await.unwrap().into_iter().find(|q| q.ticket_id == Some(ticket)).unwrap()
    }

    /// What the next step finds: person.md and the names of the files.
    async fn found(e: &Engine, ticket: i64) -> (String, Vec<String>) {
        let t = e.store.ticket(ticket).await.unwrap();
        let start = Start { product: t.product_id, plan: None, ticket: Some(ticket), kind: StepKind::Build, model: None, fresh: true };
        let a = e.store.start(&start).await.unwrap().unwrap();
        e.folders(&a).await.ok();
        e.persons_files(&a, &t).await.unwrap();
        e.store.finish(a.id, domain::Outcome::Stopped, &Default::default()).await.unwrap();
        let said = tokio::fs::read_to_string(e.run_dir(a.id).join("in/person.md")).await.unwrap_or_default();
        let mut names = vec![];
        if let Ok(mut d) = tokio::fs::read_dir(e.run_dir(a.id).join("in/files")).await {
            while let Some(f) = d.next_entry().await.unwrap() {
                names.push(f.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        (said, names)
    }

    async fn status(e: &Engine, ticket: i64) -> Status {
        e.store.ticket(ticket).await.unwrap().status
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn tests_cover_own_words_alone_a_file_alone_and_a_choice_with_both_put_the_ticket_back_to_work_and_the_next_step_finds_question_words_and_files_a_failure_half_way_saves_nothing() {
        let (e, base, _, t) = world("own_words").await;
        let q = asked(&e, t, &ask("Which colour?")).await;
        e.answer(&q, None, PERSON, " Teal, please ", vec![]).await.unwrap();
        assert_eq!(status(&e, t).await, Status::InProgress);
        let q = asked(&e, t, &ask("Which logo?")).await;
        e.answer(&q, None, PERSON, "", vec![file("logo.png")]).await.unwrap();
        assert_eq!(status(&e, t).await, Status::InProgress);
        let q = asked(&e, t, &ask("Round corners?")).await;
        e.answer(&q, Some(1), PERSON, "Like this", vec![file("sketch.png")]).await.unwrap();
        assert_eq!(status(&e, t).await, Status::InProgress);

        let (said, names) = found(&e, t).await;
        assert!(names.len() == 2 && names[0].ends_with("-logo.png") && names[1].ends_with("-sketch.png"), "{names:?}");
        let want = format!(
            "## Answer to: Which colour?\nTeal, please\n\n## Answer to: Which logo?\n\nFiles: in/files/{}\n\n## Answer to: Round corners?\nChose: No\nLike this\nFiles: in/files/{}",
            names[0], names[1]
        );
        assert_eq!(said, want);

        // The second file cannot be saved, after the first and the words were written.
        let q = asked(&e, t, &ask("Anything else?")).await;
        assert!(e.answer(&q, Some(0), PERSON, "More", vec![file("a.png"), file("b\0.png")]).await.is_err());
        assert_eq!(status(&e, t).await, Status::NeedsYou);
        assert_eq!((e.store.comments(t).await.unwrap().len(), e.store.attachments(t).await.unwrap().len()), (3, 2));
        assert_eq!(e.store.question(q.id).await.unwrap().answer, None);
        assert!(e.store.questions().await.unwrap().iter().any(|open| open.id == q.id));
        e.answer(&q, Some(0), PERSON, "", vec![]).await.unwrap();

        // Starting afresh keeps them, and the parts of a split ticket get them too.
        e.store.start_afresh(t).await.unwrap();
        assert_eq!(found(&e, t).await.0, want);
        let part = DraftTicket {
            title: "Part".into(),
            kind: TicketType::Task,
            epic: String::new(),
            body: "text".into(),
            priority: Priority::Medium,
            estimate: 1,
            milestone: 0,
            release: None,
            area: None,
            depends_on: vec![],
            criteria: vec![],
        };
        e.store.split(t, &[part], "Too large.").await.unwrap();
        let new = e.store.ticket_by_key("KEY-2").await.unwrap().id;
        let (said, names) = found(&e, new).await;
        assert!(said.starts_with("## Answer to: Which colour?\nTeal, please") && said.ends_with(&format!("in/files/{}", names[1])), "{said}");
        assert_eq!(names.len(), 2);

        // A ticket that waits without a question takes them too.
        e.store.set_status(new, Status::NeedsYou, None, "mandalia").await.unwrap();
        e.answer_ticket(new, "Go on", vec![]).await.unwrap();
        assert_eq!(status(&e, new).await, Status::Todo);
        tokio::fs::remove_dir_all(base).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "needs a database"]
    async fn tests_cover_that_own_words_never_publish_send_to_github_use_the_reserve_drop_a_ticket_or_let_a_product_reach_a_site() {
        let (e, base, product, t) = world("never_yes").await;
        e.store.publish_question(product, QuestionKind::Publish, &ask("Publish it?"), "").await.unwrap();
        e.store.github_question(product, &ask("Send it?"), "").await.unwrap();
        e.store.usage_question(&ask("Use the reserve?"), chrono::Utc::now() + chrono::Duration::hours(1)).await.unwrap();
        let open = e.store.questions().await.unwrap();
        assert_eq!(open.len(), 3);
        for q in &open {
            for option in [None, Some(0), Some(1)] {
                assert!(e.answer(q, option, PERSON, "yes", vec![]).await.is_err(), "{:?} {option:?}", q.kind);
                assert!(e.answer(q, option, PERSON, "", vec![file("yes.png")]).await.is_err(), "{:?} {option:?}", q.kind);
            }
        }
        assert_eq!(e.store.questions().await.unwrap().len(), 3);
        assert_eq!(e.store.settings().await.unwrap().use_reserve_until, None);
        assert!(e.publisher.now().is_none());

        // With a ticket, the words go to the builder, and nothing else happens.
        let mut more = ask("Leave it out, or reach the site?");
        more.drops = Some(0);
        more.adds = Some(Adds { option: 1, host: "example.com".into(), purpose: "to read".into() });
        let q = asked(&e, t, &more).await;
        e.answer(&q, None, PERSON, "yes, drop it and reach example.com", vec![]).await.unwrap();
        assert_eq!(status(&e, t).await, Status::InProgress);
        let p = e.store.product_by_id(product).await.unwrap();
        assert!(p.sources.0.is_empty() && !p.internet);

        // Nor does it drop a ticket that waits for one that was dropped.
        e.store.ask(t, QuestionKind::Dependency, &ask("Build it anyway?"), "").await.unwrap();
        let q = e.store.questions().await.unwrap().into_iter().find(|q| q.kind == QuestionKind::Dependency).unwrap();
        e.answer(&q, None, PERSON, "drop it", vec![]).await.unwrap();
        assert_eq!(status(&e, t).await, Status::InProgress);

        // A stuck ticket is tried again with what the person brings, not given up.
        e.store.ask(t, QuestionKind::Stuck, &ask("Stuck"), "").await.unwrap();
        let q = e.store.questions().await.unwrap().into_iter().find(|q| q.kind == QuestionKind::Stuck).unwrap();
        e.answer(&q, None, PERSON, "Try it this way", vec![]).await.unwrap();
        let after = e.store.ticket(t).await.unwrap();
        assert_eq!((after.status, after.simplified, after.parked), (Status::InProgress, false, false));
        tokio::fs::remove_dir_all(base).await.unwrap();
    }
}
