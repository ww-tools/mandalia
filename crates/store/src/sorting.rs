//! What was noticed while building: which of it waits to be sorted, and what sorting decided.
use crate::tickets::{Insert, insert, insert_link, set_status};
use crate::{fields::Judged, *};
use domain::matching::{Fit, Said};
use domain::results::{self, Criterion, Sorted, Verdict};
use domain::*;
use std::cmp::Ordering;

/// Work noticed this far from the plan is kept, but only a person starts it. Without an end, every
/// ticket could bring new ones for ever.
pub const FARTHEST: i32 = 2;

/// The heading in a ticket for a check, above what sorting must not lose.
pub const CASES: &str = "## The two cases";

/// The heading in a ticket above what was found later and added to it, which sorting keeps too.
const ALSO: &str = "## Also noticed";

/// Where found work went: a new ticket, or one that was open already, then with the words that say so.
pub struct Found {
    pub id: i64,
    pub added: Option<String>,
}

/// The open ticket of `into` that fits this best, and how well. Never the one it was found in, a
/// group, or one whose work mandalia does itself.
async fn open_match(c: &mut PgConnection, from: i64, into: i64, new: &Said) -> Result<(Fit, i64)> {
    let open: Vec<(i64, String, String, Json<Vec<Criterion>>)> = sqlx::query_as(
        "select id, title, body, criteria from tickets
         where product_id = $1 and id <> $2 and status <> 'done' and type <> 'epic' and takes is null and reverts is null order by id desc",
    )
    .bind(into)
    .bind(from)
    .fetch_all(c)
    .await?;
    let fits = open.iter().map(|(id, title, body, criteria)| (Said::new(title, &told(body, criteria)).fit(new), *id));
    Ok(fits.max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal)).map_or((Fit::Nothing, 0), |(fit, id)| (fit.0, id)))
}

fn told(body: &str, criteria: &[Criterion]) -> String {
    criteria.iter().fold(body.to_owned(), |all, c| all + "\n" + &c.text)
}

/// A comment from mandalia, once: a step that is tried again finds the same things.
async fn note(c: &mut PgConnection, ticket: i64, body: &str) -> Result<()> {
    sqlx::query("insert into comments (ticket_id, author, body) select $1,'mandalia',$2 where not exists (select 1 from comments where ticket_id = $1 and body = $2)")
        .bind(ticket)
        .bind(body)
        .execute(c)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Open {
    key: String,
    product_id: i64,
    title: String,
    body: String,
    criteria: Json<Vec<Criterion>>,
    parked: bool,
    untouched: bool,
}

/// Puts a finding into the open ticket `id`. Its body and conditions change only while nobody has
/// begun on it, and by work too far from the plan only while it waits for the person anyway.
async fn add_to(c: &mut PgConnection, from: &Ticket, id: i64, title: &str, body: &str, new: &Said) -> Result<String> {
    let t: Open = sqlx::query_as(
        "select p.key || '-' || t.number as key, t.product_id, t.title, t.body, t.criteria, t.parked,
           t.status in ('backlog','todo') and t.branch_commit is null and not exists (select 1 from attempts a where a.ticket_id = t.id and a.state = 'running') as untouched
         from tickets t join products p on p.id = t.product_id where t.id = $1 for update of t",
    )
    .bind(id)
    .fetch_one(&mut *c)
    .await?;
    let by: String = sqlx::query_scalar("select name from products where id = $1").bind(from.product_id).fetch_one(&mut *c).await?;
    let far = from.found_depth >= FARTHEST && !t.parked;
    let held = if far { "\n\nThis came up too far from what was planned, so it changes nothing here until you add it yourself." } else { "" };
    note(c, id, &format!("{by} noticed this too, while building {}: {title}\n\n{}{held}", from.key, body.trim())).await?;
    let heading = if t.body.contains(ALSO) { String::new() } else { format!("\n\n{ALSO}") };
    let mut longer = format!("{}{heading}\n- {title} (while building {})", t.body.trim_end(), from.key);
    let mut condition = title.to_owned();
    // The cases of a check have to reach its builder, who is not given this comment.
    let cases = body.split_once(CASES).map(|(_, cases)| cases.trim()).filter(|_| new.check);
    let adds = if let Some(cases) = cases {
        longer = format!("{longer}: the check has to fail for these cases too.\n\n{cases}");
        condition = format!("{title}: it also fails for the cases noticed while building {}", from.key);
        !t.body.contains(cases)
    } else {
        Said::new(&t.title, &told(&t.body, &t.criteria)).lacks(new) && longer.chars().count() <= results::BODY
    };
    if t.untouched && !far && adds {
        let mut criteria = t.criteria.0.clone();
        criteria.push(Criterion { kind: CriterionKind::Screen, text: condition, run: None });
        sqlx::query("update tickets set body = $2, criteria = $3, version = version + 1, updated_at = now() where id = $1").bind(id).bind(&longer).bind(Json(&criteria)).execute(&mut *c).await?;
        let changes = [changed("body", json!(t.body), json!(longer)), changed("criteria", json!(t.criteria.0), json!(criteria))];
        event(c, Some(t.product_id), Some(id), "mandalia", "ticket.edited", json!({ "changes": changes })).await?;
    }
    let said = format!("Noticed while building this: “{title}”. It was added to {} “{}”, which was already open.", t.key, t.title);
    note(c, from.id, &said).await?;
    Ok(said)
}

/// `add_found` as part of a larger change. `into` is the product whose backlog it goes to.
pub(crate) async fn insert_found(c: &mut PgConnection, from: &Ticket, into: i64, title: &str, body: &str) -> Result<Found> {
    let title = title.trim();
    if title.is_empty() {
        return refuse("empty_title", "Give the ticket a title.");
    }
    let new = Said::new(title, body);
    let (fit, near) = open_match(c, from.id, into, &new).await?;
    if fit == Fit::Clear {
        let added = add_to(c, from, near, title, body, &new).await?;
        return Ok(Found { id: near, added: Some(added) });
    }
    // Filed in another product, it says who asked: in the text for sorting, and in a comment that
    // stays when sorting rewrites the text.
    let asked: Option<String> = if into == from.product_id {
        None
    } else {
        let name: String = sqlx::query_scalar("select name from products where id = $1").bind(from.product_id).fetch_one(&mut *c).await?;
        Some(format!("{name} asked for this, while building {}.", from.key))
    };
    let body = &asked.as_ref().map_or_else(|| body.to_owned(), |a| format!("{}\n\n{a}", body.trim_end()));
    // Until it is sorted, it is judged on screen against its own title.
    let criteria = [Criterion { kind: CriterionKind::Screen, text: title.to_owned(), run: None }];
    let n = Insert { title, body, status: Status::Backlog, priority: Priority::Low, reporter: "claude", criteria: &criteria, ..Insert::default() };
    let id = insert(c, into, &n).await?;
    event(c, Some(into), Some(id), "claude", "ticket.created", json!({})).await?;
    if let Some(asked) = &asked {
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(id).bind(asked).execute(&mut *c).await?;
    }
    let depth = from.found_depth + 1;
    let far = depth > FARTHEST;
    if far {
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)")
            .bind(id)
            .bind("This came up while following up on something that was itself a follow-up. It stays here until you start it, so that work cannot go round in circles.")
            .execute(&mut *c)
            .await?;
    }
    sqlx::query("update tickets set found_depth = $2, parked = $3, labels = $4, found_from = $5 where id = $1")
        .bind(id)
        .bind(depth)
        .bind(far)
        .bind(vec!["found-while-building"])
        .bind(from.id)
        .execute(&mut *c)
        .await?;
    if fit == Fit::Unclear {
        insert_link(c, id, near, LinkKind::RelatesTo, "mandalia").await?;
    }
    Ok(Found { id, added: None })
}

impl Store {
    /// Files something noticed while building `from` in the backlog of the product `into`, or adds
    /// it to the open ticket there that covers it.
    pub async fn add_found(&self, from: &Ticket, into: i64, title: &str, body: &str) -> Result<Found> {
        let mut tx = self.pool.begin().await?;
        let found = insert_found(&mut tx, from, into, title, body).await?;
        tx.commit().await?;
        Ok(found)
    }

    /// Everything in the backlog that nobody set aside, by product.
    pub async fn unsorted(&self, product: i64) -> Result<Vec<Ticket>> {
        let all = self.tickets_where("and t.product_id = $1 and t.status = 'backlog' and not t.parked and t.assignee = 'claude' and t.type <> 'epic'", product).await?;
        Ok(all.into_iter().take(results::SORT).collect())
    }

    /// The attempts of a step that belongs to a product and no ticket, oldest first.
    pub async fn steps_of(&self, product: i64, kind: StepKind) -> Result<Vec<Attempt>> {
        Ok(sqlx::query_as("select * from attempts where product_id = $1 and kind = $2 order by id").bind(product).bind(kind).fetch_all(&self.pool).await?)
    }

    /// Carries out what sorting decided and ends its attempt, all at once: a restart can neither lose nor repeat it.
    pub async fn apply_sorting(&self, a: &Attempt, items: &[Sorted]) -> Result<()> {
        let mut found = vec![];
        for i in items {
            let t = self.ticket_by_key(&i.ticket).await?;
            let mut others = vec![];
            for k in i.into.iter().chain(&i.depends_on) {
                others.push(self.ticket_by_key(k).await?.id);
            }
            found.push((i, t, others));
        }
        // Before the verdicts: until then the background look leaves these alone, so it cannot
        // take a milestone or area from where they came from ahead of what Claude chose.
        for (i, t, _) in &found {
            if t.status == Status::Backlog && !t.parked {
                self.assign(t.id, Judged { size: i.size, milestone: i.milestone.as_ref(), release: i.release.as_ref(), area: i.area.as_ref() }).await?;
            }
        }
        let mut tx = self.pool.begin().await?;
        let mine = sqlx::query("update attempts set state = 'finished', outcome = 'ok', progress = null, finished_at = now() where id = $1 and state = 'running'").bind(a.id).execute(&mut *tx).await?;
        if mine.rows_affected() == 0 {
            return Ok(());
        }
        for (i, t, others) in found {
            // The person may have moved it, or set it aside, in the meantime. Then theirs counts.
            let still: Option<i64> = sqlx::query_scalar("select id from tickets where id = $1 and status = 'backlog' and not parked for update").bind(t.id).fetch_optional(&mut *tx).await?;
            if still.is_none() {
                continue;
            }
            sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(t.id).bind(i.why.trim()).execute(&mut *tx).await?;
            if matches!(i.verdict, Verdict::Build | Verdict::Ask) {
                let mut body = i.body.clone().unwrap_or_else(|| t.body.clone());
                // A check for a mistake that came back keeps both cases and their proof, however it was rewritten.
                let repeat: bool = sqlx::query_scalar("select exists (select 1 from repeated_findings where ticket_id = $1)").bind(t.id).fetch_one(&mut *tx).await?;
                if let Some(at) = t.body.find(CASES).filter(|at| repeat && !body.contains(&t.body[*at..])) {
                    body = format!("{}\n\n{}", body.trim_end(), &t.body[at..]);
                }
                // What was found later and added here is not sorting's to leave out, also what came
                // in while it ran: `t` is read now.
                if let Some(at) = t.body.find(ALSO).filter(|at| !body.contains(&t.body[*at..])) {
                    body = format!("{}\n\n{}", body.trim_end(), &t.body[at..]);
                }
                sqlx::query("update tickets set body = $2, criteria = $3, priority = $4, title = coalesce($5, title) where id = $1")
                    .bind(t.id)
                    .bind(body)
                    .bind(Json(&i.criteria))
                    .bind(i.priority.unwrap_or(t.priority))
                    .bind(i.title.as_deref().map(str::trim))
                    .execute(&mut *tx)
                    .await?;
                for o in &others {
                    insert_link(&mut tx, t.id, *o, LinkKind::DependsOn, "mandalia").await?;
                }
            }
            match (i.verdict, &i.question) {
                (Verdict::Ask, Some(q)) => {
                    sqlx::query("insert into questions (product_id, ticket_id, kind, ask, why) values ($1,$2,'choice',$3,$4) on conflict do nothing")
                        .bind(t.product_id)
                        .bind(t.id)
                        .bind(Json(q))
                        .bind(i.why.trim())
                        .execute(&mut *tx)
                        .await?;
                    // Answered, it goes on to be built and not back to be sorted.
                    sqlx::query("update tickets set resume_status = 'todo' where id = $1").bind(t.id).execute(&mut *tx).await?;
                    set_status(&mut tx, &t, Status::NeedsYou, None, "mandalia").await?;
                }
                (Verdict::Build | Verdict::Ask, _) => set_status(&mut tx, &t, Status::Todo, None, "mandalia").await?,
                (Verdict::Same, _) => {
                    for o in &others {
                        insert_link(&mut tx, t.id, *o, LinkKind::Duplicates, "mandalia").await?;
                    }
                    set_status(&mut tx, &t, Status::Done, Some(Resolution::Duplicate), "mandalia").await?;
                }
                (Verdict::Drop, _) => set_status(&mut tx, &t, Status::Done, Some(Resolution::Dropped), "mandalia").await?,
            }
        }
        tx.commit().await?;
        Ok(())
    }
}
