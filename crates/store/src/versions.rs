//! A product's releases: its versions, and what mandalia needs to place tickets in them.
use crate::tickets::given;
use crate::*;
use chrono::NaiveDate;
use domain::versions::{Item, Number};
use domain::*;
use serde::Deserialize;
use ts_rs::TS;

/// What is left out stays; a day given as null is cleared.
#[derive(Clone, Debug, Default, Deserialize, TS)]
#[ts(export, optional_fields)]
#[serde(default, deny_unknown_fields)]
pub struct ReleaseEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(deserialize_with = "given")]
    #[ts(optional, type = "string | null")]
    pub due_on: Option<Option<NaiveDate>>,
}

/// The longest a description may be.
const WORDS: usize = 200;

/// One ticket, with what a finished version says about it.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Planned {
    pub id: i64,
    pub release_id: Option<i64>,
    pub closed_at: Option<Time>,
    pub done: bool,
    pub backlog: bool,
    pub repair: bool,
    pub merged_commit: Option<String>,
    /// mandalia put it into its version, not the person.
    pub auto: bool,
    /// Noticed work that was not sorted yet.
    pub waiting_to_be_sorted: bool,
    /// `plain_summary`, or the title when there is none.
    pub says: String,
}

impl Planned {
    pub fn item(&self) -> Item {
        Item {
            id: self.id,
            version: self.release_id,
            closed: self.closed_at.map(|t| t.timestamp_micros()),
            done: self.done,
            backlog: self.backlog,
            repair: self.repair,
            merged: self.merged_commit.is_some(),
            auto: self.auto,
        }
    }
}

impl Release {
    pub fn rules(&self) -> domain::versions::Version {
        domain::versions::Version { id: self.id, number: Number::parse(&self.name), released_at: self.released_at.map(|t| t.timestamp_micros()) }
    }
}

const RELEASE: &str = "select r.*, (select count(*) from tickets t where t.release_id = r.id) as tickets from releases r where ";

impl Store {
    /// A product's versions, the highest number first; names that are no number last.
    pub async fn releases(&self, product: i64) -> Result<Vec<Release>> {
        Ok(self.numbered(product).await?.into_iter().filter(|r| !r.package_only).collect())
    }

    /// As `releases`, with the numbers only its package has.
    pub async fn numbered(&self, product: i64) -> Result<Vec<Release>> {
        let mut all: Vec<Release> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{RELEASE} r.product_id = $1 order by r.name"))).bind(product).fetch_all(&self.pool).await?;
        all.sort_by_key(|r| std::cmp::Reverse(Number::parse(&r.name)));
        Ok(all)
    }

    pub async fn release(&self, id: i64) -> Result<Release> {
        match sqlx::query_as(sqlx::AssertSqlSafe(format!("{RELEASE} r.id = $1"))).bind(id).fetch_optional(&self.pool).await? {
            Some(r) => Ok(r),
            None => refuse("not_found", "That version is gone."),
        }
    }

    /// The number as it is kept, unless another version has it or a finished one comes after it.
    async fn free_number(&self, product: i64, name: &str, but: Option<i64>) -> Result<String> {
        let Some(number) = Number::parse(name) else { return refuse("bad_version", "A version is a number, such as 0.2.0.") };
        for r in self.numbered(product).await?.iter().filter(|r| Some(r.id) != but) {
            let other = Number::parse(&r.name);
            if other == Some(number) {
                let what = if r.package_only { "Its package already has a version" } else { "There is already a version" };
                return refuse("version_taken", format!("{what} {number}."));
            }
            if let Some(other) = other.filter(|o| r.released_at.is_some() && !r.package_only && *o > number) {
                return refuse("version_passed", format!("{number} comes before {other}, which is finished."));
            }
        }
        Ok(number.to_string())
    }

    pub async fn add_release(&self, product: i64, name: &str, description: &str) -> Result<i64> {
        let name = self.free_number(product, name, None).await?;
        let description = described(description)?;
        Ok(sqlx::query_scalar("insert into releases (product_id, name, description) values ($1,$2,$3) returning id").bind(product).bind(name).bind(description).fetch_one(&self.pool).await?)
    }

    pub async fn edit_release(&self, id: i64, e: &ReleaseEdit) -> Result<()> {
        let r = self.release(id).await?;
        if e.due_on.is_some() && r.released_at.is_some() {
            return refuse("version_finished", format!("{} is out, so its day stays.", r.name));
        }
        let name = match e.name.as_deref().filter(|n| n.trim() != r.name) {
            // The number is in the product and on its tag.
            Some(_) if r.released_at.is_some() => return refuse("version_finished", format!("{} is out, so its number stays.", r.name)),
            Some(n) => Some(self.free_number(r.product_id, n, Some(id)).await?),
            None => None,
        };
        let description = e.description.as_deref().map(described).transpose()?;
        sqlx::query("update releases set name = coalesce($2, name), description = coalesce($3, description), due_on = $4 where id = $1")
            .bind(id)
            .bind(name)
            .bind(description)
            .bind(e.due_on.unwrap_or(r.due_on))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn remove_release(&self, id: i64) -> Result<()> {
        let r = self.release(id).await?;
        if r.released_at.is_some() {
            return refuse("version_finished", format!("{} is out, so it stays.", r.name));
        }
        // In one statement, so that no ticket slips in between.
        let n = sqlx::query("delete from releases where id = $1 and not exists (select 1 from tickets where release_id = $1)").bind(id).execute(&self.pool).await?;
        if n.rows_affected() == 0 {
            return refuse("version_in_use", format!("{} still has tickets. Move them to another version first.", r.name));
        }
        Ok(())
    }

    /// Every ticket of a product that is not an epic.
    pub async fn planned(&self, product: i64) -> Result<Vec<Planned>> {
        Ok(sqlx::query_as(
            "select t.id, t.release_id, t.closed_at, coalesce(t.status = 'done' and t.resolution = 'done', false) as done, t.status = 'backlog' as backlog,
               t.type = 'bug' or $2 = any(t.labels) as repair, t.merged_commit, not 'release_id' = any(t.set_by_person) as auto,
               t.status = 'backlog' and not t.parked and t.assignee = 'claude' and p.main_commit is not null as waiting_to_be_sorted,
               coalesce(nullif(trim(t.plain_summary), ''), t.title) as says
             from tickets t join products p on p.id = t.product_id where t.product_id = $1 and t.type <> 'epic' order by t.closed_at, t.id",
        )
        .bind(product)
        .bind(domain::ladder::REPAIRS_MAIN)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn versions_from(&self, product: i64) -> Result<Time> {
        Ok(sqlx::query_scalar("select versions_from from products where id = $1").bind(product).fetch_one(&self.pool).await?)
    }

    /// The version of this number, made when there is none. A number only the package has is passed over.
    pub async fn made_release(&self, product: i64, mut number: Number) -> Result<i64> {
        while self.numbered(product).await?.iter().any(|r| r.package_only && Number::parse(&r.name) == Some(number)) {
            number.2 += 1;
        }
        let sql = "insert into releases (product_id, name) values ($1,$2) on conflict (product_id, name) do update set name = excluded.name returning id";
        Ok(sqlx::query_scalar(sql).bind(product).bind(number.to_string()).fetch_one(&self.pool).await?)
    }

    /// mandalia's own planning: no new version of the ticket, so nothing someone is typing is refused.
    /// Only from the version it was read in: the person may have set one meanwhile.
    pub async fn plan_into(&self, ticket: i64, from: Option<i64>, release: i64) -> Result<()> {
        sqlx::query("update tickets set release_id = $2 where id = $1 and release_id is not distinct from $3").bind(ticket).bind(release).bind(from).execute(&self.pool).await?;
        Ok(())
    }

    /// `commit` is the version's; its tag is there unless someone else's has the number. None for an old
    /// version that could not be placed.
    pub async fn finish_release(&self, id: i64, notes: &str, commit: Option<&str>, at: Option<Time>) -> Result<()> {
        let sql = "update releases set released_at = coalesce($4, now()), notes = $2, commit_hash = $3 where id = $1 and released_at is null";
        sqlx::query(sql).bind(id).bind(notes).bind(commit).bind(at).execute(&self.pool).await?;
        Ok(())
    }

    /// How the last try to write a version ended: the outcome, the main it started from, and when.
    pub async fn last_version_try(&self, product: i64) -> Result<Option<(Option<Outcome>, Option<String>, Option<Time>)>> {
        Ok(sqlx::query_as("select outcome, input_commit, finished_at from attempts where product_id = $1 and kind = 'version' order by id desc limit 1")
            .bind(product)
            .fetch_optional(&self.pool)
            .await?)
    }
}

fn described(text: &str) -> Result<&str> {
    let text = text.trim();
    if text.chars().count() > WORDS {
        return refuse("long_description", format!("Say it in {WORDS} characters or fewer."));
    }
    Ok(text)
}
