//! Products, plans and the interview.
use crate::addresses::slugs_taken;
use crate::keys::{rename, taken};
use crate::tickets::{Insert, insert};
use crate::{fields::Judged, *};
use domain::results::{Ask, DraftTicket, PLAIN, Plan};
use domain::sources::{Source, check_host, check_key};
use domain::{keys::choose, *};
use std::collections::HashMap;

const PRODUCT: &str = "select p.*, array(select o.key from old_keys o where o.product_id = p.id order by o.key) as old_keys, array(select s.slug from old_slugs s where s.product_id = p.id order by s.slug) as old_slugs from products p where removed_at is null ";

pub fn slug(name: &str) -> String {
    plain(name).unwrap_or_else(|| "product".into())
}

/// The name as an address has it. None when nothing is left of it.
pub fn plain(name: &str) -> Option<String> {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    (!s.is_empty()).then(|| s.chars().take(40).collect())
}

impl Store {
    pub async fn products(&self) -> Result<Vec<ProductCard>> {
        self.cards("p.id").await
    }

    /// For the person's eyes. The engine goes through them as `products` gives them, by id.
    pub async fn products_as_shown(&self) -> Result<Vec<ProductCard>> {
        self.cards("p.place, p.id").await
    }

    async fn cards(&self, order: &str) -> Result<Vec<ProductCard>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(
            [
                "select p.*, array(select o.key from old_keys o where o.product_id = p.id order by o.key) as old_keys, array(select s.slug from old_slugs s where s.product_id = p.id order by s.slug) as old_slugs,
              (select count(*) from tickets t where t.product_id = p.id and t.status <> 'done' and t.type <> 'epic') as open,
              (select count(*) from tickets t where t.product_id = p.id and t.status = 'done' and t.resolution = 'done' and t.type <> 'epic') as done,
              (select count(*) from questions q where q.product_id = p.id and q.answered_at is null) as needs_you,
              l.id as plan_id, l.state as plan_state,
              exists (select 1 from attempts a where a.product_id = p.id and a.kind = 'sort' and a.state = 'running') as sorting,
              exists (select 1 from attempts a where a.product_id = p.id and a.kind = 'hunt' and a.state = 'running') as hunting,
              (select max(h.finished_at) from hunts h where h.product_id = p.id) as hunted_at,
              v.name as version,
              (select count(*) from tickets t left join releases r on r.id = t.release_id
                 where t.product_id = p.id and t.type <> 'epic' and t.status = 'done' and t.resolution = 'done' and t.merged_commit is not null
                 and t.closed_at > v.released_at and r.released_at is null) as later
             from products p left join lateral (select id, state from plans where product_id = p.id and state not in ('approved','replaced') order by id desc limit 1) l on true
               left join lateral (select name, released_at from releases where product_id = p.id and released_at is not null and not package_only and name ~ '^[0-9]{1,9}(\\.[0-9]{1,9}){2}$'
                 order by string_to_array(name, '.')::bigint[] desc limit 1) v on true
             where p.removed_at is null order by ",
                order,
            ]
            .concat(),
        ))
        .fetch_all(&self.pool)
        .await?)
    }

    /// The order the person sees. One that is not named goes to the end. One statement, so the last of two wins.
    pub async fn order_products(&self, ids: &[i64]) -> Result<()> {
        sqlx::query("update products set place = array_position($1, id)").bind(ids).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn product(&self, key: &str) -> Result<Product> {
        found(sqlx::query_as(sqlx::AssertSqlSafe(format!("{PRODUCT} and id = product_of($1)"))).bind(key).fetch_optional(&self.pool).await?, format!("There is no product {key}."))
    }

    pub async fn product_by_id(&self, id: i64) -> Result<Product> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{PRODUCT} and id = $1"))).bind(id).fetch_one(&self.pool).await?)
    }

    pub async fn product_by_slug(&self, slug: &str) -> Result<Option<Product>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{PRODUCT} and (slug = $1 or id = (select product_id from old_slugs where slug = $1)) order by slug = $1 desc limit 1")))
            .bind(slug)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// A new idea. It keeps a working name until its plan is approved.
    pub async fn add_product(&self, idea: &str, actor: &str) -> Result<Product> {
        if idea.trim().chars().count() < 4 {
            return refuse("empty_idea", "Say in a few words what you want to make.");
        }
        let mut tx = self.pool.begin().await?;
        let n: i64 = sqlx::query_scalar("select nextval('products_id_seq')").fetch_one(&mut *tx).await?;
        let words: String = idea.split_whitespace().take(5).collect::<Vec<_>>().join(" ").chars().take(40).collect();
        let used = taken(&mut tx, n).await?;
        let working = choose("", &words, |k| used.contains(k));
        sqlx::query("insert into products (id, key, slug, name, idea) values ($1,$2,$3,$4,$5)").bind(n).bind(working).bind(format!("new-{n}")).bind(words).bind(idea.trim()).execute(&mut *tx).await?;
        sqlx::query("insert into plans (product_id, request, state) values ($1,$2,'interview')").bind(n).bind(idea.trim()).execute(&mut *tx).await?;
        event(&mut tx, Some(n), None, actor, "product.created", json!({ "idea": idea.trim() })).await?;
        tx.commit().await?;
        self.product_by_id(n).await
    }

    /// A product that was made elsewhere. It has no plan and has not been started here yet.
    /// `github` is its switch for the copy there.
    pub async fn adopt_product(&self, wanted: &str, folder: &str, name: &str, commit: &str, github: bool) -> Result<Product> {
        let mut tx = self.pool.begin().await?;
        if slugs_taken(&mut tx, 0).await?.contains(folder) {
            return refuse("taken", "There is or was a product with this folder.");
        }
        // Another is chosen when the wanted key is, or was, a product's.
        let used = taken(&mut tx, 0).await?;
        let key = choose(wanted, name, |k| used.contains(k));
        let id: i64 = sqlx::query_scalar("insert into products (key, slug, name, idea, main_commit, github) values ($1,$2,$3,'',$4,$5) returning id")
            .bind(key)
            .bind(folder)
            .bind(name)
            .bind(commit)
            .bind(github)
            .fetch_one(&mut *tx)
            .await?;
        event(&mut tx, Some(id), None, "person", "product.adopted", json!({})).await?;
        tx.commit().await?;
        self.product_by_id(id).await
    }

    /// A change to a product that already exists.
    pub async fn add_plan(&self, product: i64, request: &str) -> Result<i64> {
        if request.trim().chars().count() < 4 {
            return refuse("empty_idea", "Say in a few words what you want to change.");
        }
        let busy: bool = sqlx::query_scalar("select exists (select 1 from plans where product_id = $1 and state not in ('approved','replaced','failed'))").bind(product).fetch_one(&self.pool).await?;
        if busy {
            return refuse("plan_open", "Another plan for this product is still open. Finish or cancel it first.");
        }
        sqlx::query("update plans set state = 'replaced' where product_id = $1 and state = 'failed'").bind(product).execute(&self.pool).await?;
        Ok(sqlx::query_scalar("insert into plans (product_id, request, state) values ($1,$2,'interview') returning id").bind(product).bind(request.trim()).fetch_one(&self.pool).await?)
    }

    pub async fn plan(&self, id: i64) -> Result<PlanRow> {
        found(sqlx::query_as("select * from plans where id = $1").bind(id).fetch_optional(&self.pool).await?, "That plan is gone.")
    }

    pub async fn plans(&self, product: i64) -> Result<Vec<PlanRow>> {
        Ok(sqlx::query_as("select * from plans where product_id = $1 order by id desc").bind(product).fetch_all(&self.pool).await?)
    }

    pub async fn plan_items(&self, plan: i64) -> Result<Vec<InterviewItem>> {
        Ok(sqlx::query_as("select * from interview_items where plan_id = $1 order by round, position").bind(plan).fetch_all(&self.pool).await?)
    }

    pub async fn screen_ids(&self, plan: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar("select id from screens where plan_id = $1 order by id").bind(plan).fetch_all(&self.pool).await?)
    }

    pub async fn screen(&self, plan: i64, id: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("select html from screens where plan_id = $1 and id = $2").bind(plan).bind(id).fetch_optional(&self.pool).await?)
    }

    pub async fn add_round(&self, plan: i64, asks: &[Ask]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let round: i32 = sqlx::query_scalar("select coalesce(max(round),0)+1 from interview_items where plan_id = $1").bind(plan).fetch_one(&mut *tx).await?;
        for (i, a) in asks.iter().enumerate() {
            sqlx::query("insert into interview_items (plan_id, round, position, ask) values ($1,$2,$3,$4)").bind(plan).bind(round).bind(i as i32).bind(Json(a)).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn answer_item(&self, plan: i64, item: i64, answer: &str) -> Result<()> {
        if answer.trim().is_empty() {
            return refuse("empty_answer", "Choose an answer or write your own.");
        }
        sqlx::query("update interview_items set answer = $3 where id = $2 and plan_id = $1").bind(plan).bind(item).bind(answer.trim()).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn save_plan(&self, id: i64, plan: &Plan, screens: &[(String, String)]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("update plans set document = $2, state = 'draft', problem = null where id = $1").bind(id).bind(Json(plan)).execute(&mut *tx).await?;
        sqlx::query("delete from screens where plan_id = $1").bind(id).execute(&mut *tx).await?;
        for (s, html) in screens {
            sqlx::query("insert into screens values ($1,$2,$3)").bind(id).bind(s).bind(html).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn plan_state(&self, id: i64, state: PlanState, problem: Option<&str>) -> Result<()> {
        sqlx::query("update plans set state = $2, problem = $3 where id = $1").bind(id).bind(state).bind(problem).execute(&self.pool).await?;
        Ok(())
    }

    /// Sends a draft back with what the person wants changed.
    pub async fn change_plan(&self, id: i64, note: &str) -> Result<()> {
        if note.trim().is_empty() {
            return refuse("empty_note", "Say what should be different.");
        }
        let n = sqlx::query("update plans set state = 'planning', notes = notes || to_jsonb($2::text) where id = $1 and state = 'draft'").bind(id).bind(note.trim()).execute(&self.pool).await?;
        if n.rows_affected() == 0 {
            return refuse("not_draft", "This plan is not waiting for you.");
        }
        Ok(())
    }

    /// The person's yes. A new product takes its name, key and folder name here.
    pub async fn approve_plan(&self, id: i64, actor: &str) -> Result<Product> {
        let plan = self.plan(id).await?;
        let (PlanState::Draft, Some(doc)) = (plan.state, &plan.document) else {
            return refuse("not_draft", "This plan is not waiting for you.");
        };
        let p = self.product_by_id(plan.product_id).await?;
        let mut tx = self.pool.begin().await?;
        if p.run_state == RunState::New && p.main_commit.is_none() {
            let slugs = slugs_taken(&mut tx, p.id).await?;
            let mut name = slug(&doc.name);
            for n in 2.. {
                if !slugs.contains(&name) {
                    break;
                }
                name = format!("{}-{n}", slug(&doc.name));
            }
            let used = taken(&mut tx, p.id).await?;
            let key = choose(&doc.key, &doc.name, |k| used.contains(k));
            rename(&mut tx, p.id, &key, "mandalia").await?;
            sqlx::query("update products set slug = $2, name = $3, kind = $4, internet = $5, updated_at = now() where id = $1")
                .bind(p.id)
                .bind(name)
                .bind(&doc.name)
                .bind(doc.kind)
                .bind(doc.internet)
                .execute(&mut *tx)
                .await?;
        }
        add_sources(&mut tx, p.id, &doc.sources, doc.internet || !doc.sources.is_empty()).await?;
        sqlx::query("update plans set state = 'ticketing', approved_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
        event(&mut tx, Some(p.id), None, actor, "plan.approved", json!({ "plan": id })).await?;
        tx.commit().await?;
        self.product_by_id(p.id).await
    }

    /// From the settings page. A site that is there already takes the new words.
    pub async fn add_source(&self, product: i64, source: &Source) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        add_sources(&mut tx, product, std::slice::from_ref(source), false).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn remove_source(&self, product: i64, host: &str) -> Result<()> {
        sqlx::query("update products set sources = coalesce((select jsonb_agg(s) from jsonb_array_elements(sources) s where s->>'host' <> $2), '[]'), updated_at = now() where id = $1")
            .bind(product)
            .bind(host)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Turns the planner's list into epics, milestones and tickets, all or nothing.
    pub async fn add_planned(&self, plan: &PlanRow, drafts: &[DraftTicket]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let mut miles = vec![];
        if let Some(doc) = &plan.document {
            let base: i32 = sqlx::query_scalar("select coalesce(max(position),0) from milestones where product_id = $1").bind(plan.product_id).fetch_one(&mut *tx).await?;
            for (i, m) in doc.milestones.iter().enumerate() {
                let id: i64 = sqlx::query_scalar("insert into milestones (product_id, name, try_it, position) values ($1,$2,$3,$4) returning id")
                    .bind(plan.product_id)
                    .bind(&m.name)
                    .bind(&m.try_it)
                    .bind(base + 1 + i as i32)
                    .fetch_one(&mut *tx)
                    .await?;
                miles.push(id);
            }
        }
        let new = add_drafts(&mut tx, plan.product_id, drafts, &miles, None).await?;
        sqlx::query("update plans set state = 'approved', problem = null where id = $1").bind(plan.id).execute(&mut *tx).await?;
        tx.commit().await?;
        for (id, d) in new.into_iter().zip(drafts) {
            self.assign(id, Judged { release: d.release.as_ref(), area: d.area.as_ref(), ..Judged::default() }).await?;
        }
        Ok(())
    }

    /// Replaces one ticket with smaller ones. Whatever waited for it now waits for all of them.
    pub async fn split(&self, id: i64, drafts: &[DraftTicket], why: &str) -> Result<()> {
        let t = self.ticket(id).await?;
        let mut tx = self.pool.begin().await?;
        let miles: Vec<i64> = t.milestone_id.into_iter().collect();
        let new = add_drafts(&mut tx, t.product_id, drafts, &miles, Some(&t)).await?;
        for n in &new {
            sqlx::query("update tickets set release_id = $2, component_id = $3 where id = $1").bind(n).bind(t.release_id).bind(t.component_id).execute(&mut *tx).await?;
            // Parts of a ticket that was made simpler are not made simpler again.
            sqlx::query("update tickets set found_depth = $2, simplified = (select simplified from tickets where id = $3) where id = $1")
                .bind(n)
                .bind(t.found_depth)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            // What the person wrote and added goes along to every part.
            sqlx::query(
                "with old as (select id, nextval('comments_id_seq') as new from (select id from comments where ticket_id = $1 and author = 'person' order by id) c),
                 words as (insert into comments (id, ticket_id, author, body, asked, chose, created_at) select old.new, $2, author, body, asked, chose, created_at from comments join old using (id))
                 insert into attachments (ticket_id, comment_id, name, media_type, size, hash, created_at)
                 select $2, old.new, name, media_type, size, hash, created_at from attachments a left join old on old.id = a.comment_id where a.ticket_id = $1 and a.added_by = 'person' order by a.id",
            )
            .bind(id)
            .bind(n)
            .execute(&mut *tx)
            .await?;
            // What repairs the product stays a repair, in however many parts.
            if t.labels.iter().any(|l| l == domain::ladder::REPAIRS_MAIN) {
                sqlx::query("update tickets set labels = array_append(labels, $2) where id = $1 and not $2 = any(labels)").bind(n).bind(domain::ladder::REPAIRS_MAIN).execute(&mut *tx).await?;
            }
            sqlx::query("insert into ticket_links select from_ticket, $2, kind from ticket_links where to_ticket = $1 and kind = 'depends_on' on conflict do nothing")
                .bind(id)
                .bind(n)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("delete from ticket_links where to_ticket = $1 and kind = 'depends_on'").bind(id).execute(&mut *tx).await?;
        sqlx::query("insert into comments (ticket_id, author, body) values ($1,'mandalia',$2)").bind(id).bind(format!("Split into {} smaller tickets. {why}", new.len())).execute(&mut *tx).await?;
        crate::tickets::set_status(&mut tx, &t, Status::Done, Some(Resolution::Dropped), "mandalia").await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn remove_product(&self, id: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        // Its key stays used.
        sqlx::query("insert into old_keys (key, product_id) select key, id from products where id = $1 on conflict do nothing").bind(id).execute(&mut *tx).await?;
        sqlx::query("update products set removed_at = now(), key = key || '~' || id, slug = slug || '~' || id where id = $1").bind(id).execute(&mut *tx).await?;
        // Its hunt ends with it: nobody could stop it any more.
        sqlx::query("update hunts set stopped = true, finished_at = coalesce(finished_at, now()), closed_at = now() where product_id = $1 and closed_at is null").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn components(&self, product: i64) -> Result<Vec<Named>> {
        Ok(sqlx::query_as("select id, name from components where product_id = $1 order by name").bind(product).fetch_all(&self.pool).await?)
    }

    pub async fn add_component(&self, product: i64, name: &str) -> Result<i64> {
        if name.trim().is_empty() {
            return refuse("empty_name", "Give it a name.");
        }
        Ok(sqlx::query_scalar("insert into components (product_id, name) values ($1,$2) on conflict (product_id, name) do update set name = excluded.name returning id")
            .bind(product)
            .bind(name.trim())
            .fetch_one(&self.pool)
            .await?)
    }
}

/// The one place sources are added. `internet` also switches the internet on; it never switches it off.
pub(crate) async fn add_sources(c: &mut PgConnection, product: i64, new: &[Source], internet: bool) -> Result<()> {
    let (Json(mut all), kind): (Json<Vec<Source>>, ProductKind) = sqlx::query_as("select sources, kind from products where id = $1 for update").bind(product).fetch_one(&mut *c).await?;
    for s in new {
        if let Err(why) = check_host(&s.host) {
            return refuse("bad_source", why);
        }
        let purpose = s.purpose.trim();
        if purpose.is_empty() || purpose.chars().count() > PLAIN {
            return refuse("bad_source", "Say in one sentence what the site is for.");
        }
        if let Some(Err(why)) = s.key.as_ref().map(|k| check_key(k, kind)) {
            return refuse("bad_source", why);
        }
        let s = Source { purpose: purpose.to_owned(), ..s.clone() };
        match all.iter_mut().find(|x| x.host == s.host) {
            // New words from the settings or a builder's question do not take its key away.
            Some(x) => *x = Source { key: s.key.clone().or_else(|| x.key.take()), ..s },
            None => all.push(s),
        }
    }
    sqlx::query("update products set sources = $2, internet = internet or $3, updated_at = now() where id = $1").bind(product).bind(Json(all)).bind(internet).execute(c).await?;
    Ok(())
}

async fn add_drafts(c: &mut PgConnection, product: i64, drafts: &[DraftTicket], miles: &[i64], replaces: Option<&Ticket>) -> Result<Vec<i64>> {
    let mut epics: HashMap<String, i64> = HashMap::new();
    let mut ids = vec![];
    for d in drafts {
        let parent = match replaces {
            Some(t) => t.parent_id,
            None => match epics.get(&d.epic) {
                Some(e) => Some(*e),
                None => {
                    let e = insert(c, product, &Insert { kind: TicketType::Epic, title: &d.epic, ..Insert::default() }).await?;
                    epics.insert(d.epic.clone(), e);
                    Some(e)
                }
            },
        };
        let id = insert(
            c,
            product,
            &Insert {
                kind: d.kind,
                title: &d.title,
                body: &d.body,
                priority: d.priority,
                estimate: Some(d.estimate),
                milestone: miles.get(d.milestone).copied(),
                parent,
                criteria: &d.criteria,
                ..Insert::default()
            },
        )
        .await?;
        for i in &d.depends_on {
            if let Some(dep) = ids.get(*i) {
                sqlx::query("insert into ticket_links values ($1,$2,'depends_on') on conflict do nothing").bind(id).bind(*dep).execute(&mut *c).await?;
            }
        }
        event(c, Some(product), Some(id), "mandalia", "ticket.created", json!({})).await?;
        ids.push(id);
    }
    Ok(ids)
}

impl Store {
    pub async fn edit_product(&self, id: i64, internet: Option<bool>, publish_auto: Option<bool>) -> Result<()> {
        sqlx::query("update products set internet = coalesce($2, internet), publish_auto = coalesce($3, publish_auto), updated_at = now() where id = $1")
            .bind(id)
            .bind(internet)
            .bind(publish_auto)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Earlier failures stop counting, so that it gets its three tries again.
    pub async fn retry_plan(&self, id: i64, state: PlanState) -> Result<()> {
        sqlx::query("update attempts set returned = true where plan_id = $1 and outcome = 'work'").bind(id).execute(&self.pool).await?;
        self.plan_state(id, state, None).await
    }
}
