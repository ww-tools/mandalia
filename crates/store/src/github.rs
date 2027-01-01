//! What a product's row keeps of its copy on GitHub.
use crate::*;
use domain::{libraries::PackageFind, results::Ask, *};

/// What is only needed while sending.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Sending {
    /// The repository about to be made, so that one made just before a crash is known again.
    pub making: Option<String>,
    pub failing_since: Option<Time>,
    pub fails: u32,
    /// No new try before this.
    pub next: Option<Time>,
    /// No new try to rename the repository before this.
    pub rename_next: Option<Time>,
    /// What the open question is about, as fingerprints and never the values.
    pub found: Vec<String>,
    /// GitHub's main that the open question asks to bring in. A yes is for this commit only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theirs: Option<String>,
    /// What not to ask about again: that commit after "Not now", or it and main when they do not fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declined: Option<String>,
}

#[derive(Clone, Debug, Default, sqlx::FromRow)]
pub struct Mirror {
    #[sqlx(rename = "github")]
    pub on: bool,
    #[sqlx(rename = "github_id")]
    pub id: Option<i64>,
    /// `owner/name`.
    #[sqlx(rename = "github_name")]
    pub name: Option<String>,
    /// The name mandalia last gave the repository, without the owner.
    #[sqlx(rename = "github_given")]
    pub given: Option<String>,
    /// What the product's name asked for when that was last dealt with.
    #[sqlx(rename = "github_named")]
    pub named: Option<String>,
    /// The last commit GitHub was given.
    #[sqlx(rename = "github_sent")]
    pub sent: Option<String>,
    #[sqlx(rename = "github_sent_at")]
    pub sent_at: Option<Time>,
    #[sqlx(rename = "github_note")]
    pub note: Option<String>,
    #[sqlx(rename = "github_state")]
    pub state: Json<Sending>,
    #[sqlx(rename = "github_allowed")]
    pub allowed: Json<Vec<String>>,
}

impl Store {
    pub async fn mirror(&self, product: i64) -> Result<Mirror> {
        Ok(sqlx::query_as("select * from products where id = $1").bind(product).fetch_one(&self.pool).await?)
    }

    /// Keeps what sending found out. The switch and what the person allowed are not written here.
    pub async fn save_mirror(&self, product: i64, m: &Mirror) -> Result<()> {
        // A name the repository no longer has is kept: published packages are still asked for under it.
        let sql = "update products set github_old = case when github_name <> $3 then array_append(github_old, github_name) else github_old end,
             github_id = $2, github_name = $3, github_sent = $4, github_sent_at = $5, github_note = $6, github_state = $7, github_given = $8, github_named = $9 where id = $1";
        sqlx::query(sql).bind(product).bind(m.id).bind(&m.name).bind(&m.sent).bind(m.sent_at).bind(&m.note).bind(&m.state).bind(&m.given).bind(&m.named).execute(&self.pool).await?;
        Ok(())
    }

    /// Whether the person said yes to publishing this library, what stopped it, whether only the
    /// package is published, and the repository made for that.
    pub async fn publishing(&self, product: i64) -> Result<(bool, Option<String>, bool, Option<i64>, Option<String>)> {
        Ok(sqlx::query_as("select publish_package, publish_note, publish_alone, package_id, package_repo from products where id = $1").bind(product).fetch_one(&self.pool).await?)
    }

    /// The person's switch and way, when given, and what stopped the publishing.
    pub async fn set_publishing(&self, product: i64, on: Option<bool>, alone: Option<bool>, note: Option<&str>) -> Result<()> {
        let sql = "update products set publish_package = coalesce($2, publish_package), publish_alone = coalesce($3, publish_alone), publish_note = $4 where id = $1";
        sqlx::query(sql).bind(product).bind(on).bind(alone).bind(note).execute(&self.pool).await?;
        Ok(())
    }

    /// What holds the publishing of a library up.
    pub async fn package_finds(&self, product: i64) -> Result<Vec<PackageFind>> {
        let found: Json<Vec<PackageFind>> = sqlx::query_scalar("select publish_found from products where id = $1").bind(product).fetch_one(&self.pool).await?;
        Ok(found.0)
    }

    pub async fn keep_package_finds(&self, product: i64, found: &[PackageFind]) -> Result<()> {
        sqlx::query("update products set publish_found = $2 where id = $1").bind(product).bind(Json(found)).execute(&self.pool).await?;
        Ok(())
    }

    /// "That is fine" to a find: it is remembered with what was allowed for the copy, so neither
    /// search stops at it again. Only what was found can be allowed. The note goes with the last one.
    pub async fn allow_package_finds(&self, product: i64, ids: &[String]) -> Result<()> {
        let sql = "update products set
               github_allowed = github_allowed || coalesce((select jsonb_agg(i) from jsonb_array_elements(publish_found) f, jsonb_array_elements(f->'ids') i where i #>> '{}' = any($2)), '[]'),
               publish_found = coalesce((select jsonb_agg(f) from jsonb_array_elements(publish_found) f where not (f->'ids' ?| $2)), '[]'),
               publish_note = case when exists (select 1 from jsonb_array_elements(publish_found) f where not (f->'ids' ?| $2)) then publish_note end
             where id = $1 and publish_found <> '[]'";
        sqlx::query(sql).bind(product).bind(ids).execute(&self.pool).await?;
        Ok(())
    }

    /// The libraries here that are published: each short name one has or had, with its repository.
    pub async fn published(&self) -> Result<Vec<(String, String)>> {
        let sql = "select s.slug, case when p.publish_alone then p.package_repo else p.github_name end from products p, lateral (select p.slug union all select o.slug from old_slugs o where o.product_id = p.id) s
             where p.removed_at is null and p.publish_package and case when p.publish_alone then p.package_repo else p.github_name end is not null";
        Ok(sqlx::query_as(sql).fetch_all(&self.pool).await?)
    }

    /// Every repository a product's package is or was published in, with the product.
    pub async fn package_repos(&self) -> Result<Vec<(i64, String)>> {
        let sql = "select id, github_name from products where github_name is not null union select id, package_repo from products where package_repo is not null
                   union select product_id, package_repo from releases where package_repo is not null union select id, unnest(github_old) from products";
        Ok(sqlx::query_as(sql).fetch_all(&self.pool).await?)
    }

    /// The repository made for a package that is published alone.
    pub async fn made_package(&self, product: i64, id: i64, repo: &str) -> Result<()> {
        sqlx::query("update products set package_id = $2, package_repo = $3 where id = $1").bind(product).bind(id).bind(repo).execute(&self.pool).await?;
        Ok(())
    }

    /// Gives a change of a library that runs a number of its package. False when that is taken by now.
    pub async fn number_package(&self, product: i64, number: domain::versions::Number, tree: &str, commit: &str, notes: &str) -> Result<bool> {
        let sql = "insert into releases (product_id, name, package_only, package_tree, commit_hash, notes, released_at) values ($1,$2,true,$3,$4,$5,now()) on conflict do nothing";
        Ok(sqlx::query(sql).bind(product).bind(number.to_string()).bind(tree).bind(commit).bind(notes).execute(&self.pool).await?.rows_affected() == 1)
    }

    /// What a version is as a package: the folder it holds and its file's checksum, each written
    /// once so that a number never gets other content, and whether that file is published, with the
    /// package's own repository when it first went there. Sent a second time, it is in both places.
    pub async fn package(&self, release: i64, tree: Option<&str>, sha256: Option<&str>, sent: bool, repo: Option<&str>) -> Result<()> {
        let sql = "update releases set package_tree = coalesce(package_tree, $2), package_sha256 = coalesce(package_sha256, $3), package_sent_at = case when $4 then now() else package_sent_at end, package_repo = case when $4 and package_sent_at is null then $5 else package_repo end, package_also = package_also or ($4 and package_sent_at is not null) where id = $1";
        sqlx::query(sql).bind(release).bind(tree).bind(sha256).bind(sent).bind(repo).execute(&self.pool).await?;
        Ok(())
    }

    /// The products whose copy may need sending: switched on, with a first version, and with no
    /// question about them open.
    pub async fn mirrored(&self) -> Result<Vec<Product>> {
        Ok(sqlx::query_as(
            "select * from products p where removed_at is null and github and main_commit is not null
             and not exists (select 1 from questions q where q.product_id = p.id and q.kind = 'github' and q.answered_at is null) order by id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// The products whose package may need publishing. Publishing only the package goes on while a
    /// question about the copy is open: nothing of the history leaves then.
    pub async fn publishers(&self) -> Result<Vec<Product>> {
        let sql = "select * from products p where removed_at is null and github and main_commit is not null and publish_package
             and (publish_alone or not exists (select 1 from questions q where q.product_id = p.id and q.kind = 'github' and q.answered_at is null)) order by id";
        Ok(sqlx::query_as(sql).fetch_all(&self.pool).await?)
    }

    pub async fn set_github_public(&self, product: i64, public: bool) -> Result<()> {
        sqlx::query("update products set github_public = $2 where id = $1").bind(product).bind(public).execute(&self.pool).await?;
        Ok(())
    }

    /// The person's switch, also pressed to be asked again after "Not now". Either way an open question about it is over, and the next try is at once.
    /// With `forget`, switching on starts a new repository.
    pub async fn switch_github(&self, product: i64, on: bool, forget: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "update products set github_id = case when not github and $2 and github_note = $3 then null else github_id end,
               github_name = case when not github and $2 and github_note = $3 then null else github_name end,
               github_sent = case when (not github and $2 and github_note = $3) or github_state ? 'declined' then null else github_sent end,
               github_public = github_public and not (not github and $2 and coalesce(github_note = $3, false)),
               github = $2, github_note = case when $2 then null else github_note end, github_state = github_state - 'next' - 'fails' - 'failing_since' - 'found' - 'theirs' - 'declined', updated_at = now()
               where id = $1 and (github <> $2 or ($2 and github_state ? 'declined'))",
        )
        .bind(product)
        .bind(on)
        .bind(forget)
        .execute(&mut *tx)
        .await?;
        sqlx::query("update questions set answer = 0, answered_at = now() where product_id = $1 and kind = 'github' and answered_at is null").bind(product).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// "It is not a real key": what was asked about is remembered, and sending goes on.
    pub async fn allow_github(&self, product: i64) -> Result<()> {
        sqlx::query(
            "update products set github_allowed = github_allowed || coalesce(github_state->'found', '[]'), github_note = null,
               github_state = github_state - 'found' - 'next' where id = $1",
        )
        .bind(product)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// One open question about a product's copy at a time. Nobody answers it but the person.
    pub async fn github_question(&self, product: i64, ask: &Ask, why: &str) -> Result<()> {
        sqlx::query(
            "insert into questions (product_id, kind, ask, why) select $1, $2, $3, $4
             where not exists (select 1 from questions where product_id = $1 and kind = $2 and answered_at is null)",
        )
        .bind(product)
        .bind(QuestionKind::Github)
        .bind(Json(ask))
        .bind(why)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What the newest approved plan says the product is for.
    pub async fn purpose(&self, product: i64) -> Result<String> {
        let found: Option<Option<String>> =
            sqlx::query_scalar("select document->>'purpose' from plans where product_id = $1 and approved_at is not null order by id desc limit 1").bind(product).fetch_optional(&self.pool).await?;
        Ok(found.flatten().unwrap_or_default())
    }
}
