//! The API of docs/api.md.
use crate::server::{App, AtPhone};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Query, Request as Incoming, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Extension, Json, Router};
use chrono::Utc;
use domain::{hours::Purpose, sources::Source, *};
use engine::answers::Upload;
use serde::Deserialize;
use serde_json::{Value, json};
use store::areas::AreaEdit;
use store::milestones::{MilestoneEdit, NewMilestone};
use store::tickets::{Edit, Filter, NewTicket};
use store::{Refused, Rule, Settings, Ticket, versions::ReleaseEdit};

const PERSON: &str = "person";

/// Any error. A refusal is the person's to fix; the rest is ours.
pub struct Fail(anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail(e.into())
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let (status, code, message) = match self.0.downcast_ref::<Refused>() {
            Some(r) => {
                let s = match r.code {
                    "not_found" => StatusCode::NOT_FOUND,
                    "stale" | "version_taken" | "version_in_use" | "version_finished" | "answered" | "plan_open" | "not_draft" | "already_undone" => StatusCode::CONFLICT,
                    _ => StatusCode::UNPROCESSABLE_ENTITY,
                };
                (s, r.code, r.message.clone())
            }
            None => {
                eprintln!("api: {:#}", self.0);
                (StatusCode::INTERNAL_SERVER_ERROR, "fault", format!("mandalia had a problem: {:#}", self.0))
            }
        };
        (status, Json(json!({ "code": code, "message": message, "fix": "" }))).into_response()
    }
}

type Out = Result<Json<Value>, Fail>;
type S = State<App>;
type In = Json<Value>;

fn out(v: impl serde::Serialize) -> Out {
    Ok(Json(serde_json::to_value(v)?))
}
fn nothing() -> Out {
    Ok(Json(json!({})))
}
/// Reads a body and says plainly what is wrong with it.
fn body<T: for<'a> Deserialize<'a>>(v: Value) -> Result<T, Fail> {
    serde_json::from_value(v).or_else(|e| store::refuse("bad_request", format!("That could not be read: {e}"))).map_err(Fail)
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/state", get(state))
        .route("/products", post(add_product))
        .route("/products/adopt", post(adopt))
        .route("/products/order", post(order_products))
        .route("/products/{key}", get(product).patch(edit_product).delete(remove_product))
        .route("/products/{key}/rename", get(rename_preview))
        .route("/products/{key}/sources", post(add_source))
        .route("/products/{key}/sources/{host}", delete(remove_source))
        .route("/products/{key}/keys/{name}", post(save_key).delete(remove_key))
        .route("/products/{key}/icon", get(icon))
        .route("/products/{key}/start", post(start))
        .route("/products/{key}/stop", post(stop))
        .route("/products/{key}/hunt", post(hunt).delete(stop_hunt))
        .route("/products/{key}/publish", post(publish))
        .route("/products/{key}/plans", post(add_plan))
        .route("/products/{key}/milestones", post(add_milestone))
        .route("/products/{key}/components", post(add_component))
        .route("/components/{id}", patch(edit_area).delete(remove_area))
        .route("/products/{key}/releases", post(add_release))
        .route("/products/{key}/releases/done", post(release_done))
        .route("/releases/{id}", patch(edit_release).delete(remove_release))
        .route("/milestones/{id}", patch(edit_milestone).delete(remove_milestone))
        .route("/products/{key}/milestones/order", post(order_milestones))
        .route("/schedules/{id}", patch(edit_schedule))
        .route("/plans/{id}", get(plan))
        .route("/plans/{id}/screens/{screen}", get(screen))
        .route("/plans/{id}/answers", post(answer_plan))
        .route("/plans/{id}/changes", post(change_plan))
        .route("/plans/{id}/approve", post(approve_plan))
        .route("/plans/{id}/retry", post(retry_plan))
        .route("/plans/{id}/cancel", post(cancel_plan))
        .route("/tickets", get(tickets).post(add_ticket))
        .route("/tickets/bulk", post(bulk))
        .route("/tickets/{key}", get(ticket).patch(edit_ticket))
        .route("/tickets/{key}/move", post(move_ticket))
        .route("/tickets/{key}/product", post(change_product))
        .route("/tickets/{key}/links", post(link).delete(unlink))
        .route("/tickets/{key}/comments", post(comment).layer(DefaultBodyLimit::max(UPLOAD)))
        .route("/tickets/{key}/answer", post(answer_ticket).layer(DefaultBodyLimit::max(UPLOAD)))
        .route("/tickets/{key}/attachments", post(attach).layer(DefaultBodyLimit::max(UPLOAD)))
        .route("/tickets/{key}/undo", post(undo))
        .route("/attachments/{id}", get(attachment))
        .route("/questions/{id}/answer", post(answer).layer(DefaultBodyLimit::max(UPLOAD)))
        .route("/attempts/{id}/log", get(log))
        .route("/reports", get(report))
        .route("/views", get(views).post(save_view))
        .route("/views/{id}", delete(drop_view))
        .route("/rules", get(rules).post(save_rule))
        .route("/rules/{id}", delete(drop_rule))
        .route("/publishing", delete(dismiss_publishing))
        .route("/settings", patch(edit_settings))
        .route("/pause", post(pause))
        .route("/resume", post(resume))
        .route("/hours/{purpose}/now", post(work_now).delete(stop_working_now))
        .route("/claude/terms", post(terms))
        .route("/claude/sign-in", get(sign_in).post(start_sign_in))
        .route("/claude/sign-in/code", post(sign_in_code))
        .route("/github", get(github).delete(disconnect_github))
        .route("/github/connect", post(connect_github))
        .route("/github/place", post(choose_place))
        .route("/phone", get(phone).delete(disconnect_phone))
        .route("/phone/connect", post(connect_phone))
        .route("/backup", post(backup))
        .route("/backups", get(backups))
        .route("/update", get(update).post(install_update).delete(dismiss_update))
}

async fn state(State(a): S) -> Out {
    let (s, e) = (&a.engine.store, &a.engine);
    let (settings, mut products) = (s.settings().await?, s.products_as_shown().await?);
    products.iter_mut().for_each(|c| e.as_it_runs(c));
    // Only when the computer cannot carry one ticket for each product.
    let takes_turns = Some(e.places(&settings, products.len())).filter(|n| *n < products.len());
    let (waits_for_memory, apps) = e.in_the_way(&settings).await?;
    out(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "settings": settings,
        "products": products,
        "takes_turns": takes_turns,
        "waits_for_memory": waits_for_memory,
        "apps_in_the_way": apps,
        "questions": s.questions().await?,
        "to_try": s.milestones_to_try().await?,
        "problems": s.problems().await?,
        "usage": s.usage().await?,
        "claude": e.sign_in.status(),
        "publishing": e.publisher.now(),
        "github": { "connected": e.github.connected() },
        "updating": e.updates.now(),
        "paused_until": e.held_until().await?,
        "hours": e.hours_now(&settings).await?,
        "usual": {
            "plan": s.usual_minutes(StepKind::Plan).await?,
            "build": s.usual_minutes(StepKind::Build).await?,
            "check": s.usual_minutes(StepKind::Check).await?,
            "review": s.usual_minutes(StepKind::Review).await?,
        },
    }))
}

// ---- products ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Idea {
    idea: String,
}
async fn add_product(State(a): S, Json(v): In) -> Out {
    let p = a.engine.store.add_product(&body::<Idea>(v)?.idea, PERSON).await?;
    a.engine.tell("state", Some(p.id), None);
    a.engine.nudge();
    out(p)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Adopt {
    folder: String,
    key: String,
    name: String,
}
async fn adopt(State(a): S, Json(v): In) -> Out {
    let x: Adopt = body(v)?;
    let p = a.engine.adopt(&x.folder, &x.key, &x.name).await?;
    a.engine.tell("state", Some(p.id), None);
    out(p)
}

async fn order_products(State(a): S, Json(v): In) -> Out {
    a.engine.store.order_products(&body::<Order>(v)?.ids).await?;
    a.engine.tell("state", None, None);
    nothing()
}

async fn product(State(a): S, phone: Option<Extension<AtPhone>>, Path(key): Path<String>) -> Out {
    let s = &a.engine.store;
    let p = s.product(&key).await?;
    let releases = s.releases(p.id).await?;
    out(json!({
        "plans": s.plans(p.id).await?,
        "milestones": s.milestones(Some(p.id)).await?,
        "components": s.areas(p.id).await?,
        // What cannot be read is left out: the page has more to show.
        "version_pages": a.engine.version_pages(&p, &releases).await.inspect_err(|e| eprintln!("versions: {}: {e:#}", p.name)).unwrap_or_default(),
        "releases": releases,
        "schedules": s.schedules(Some(p.id)).await?,
        "keys": a.engine.keys(&p).await?,
        "events": s.product_events(p.id).await?,
        "libraries": a.engine.libraries_of(&p.slug).await?,
        "address": a.engine.address_of(&p, phone.as_ref().map(|p| p.0.0.as_str())),
        "used_by": a.engine.users_of(&p).await?,
        "product": p,
    }))
}

#[derive(Deserialize)]
struct NewName {
    name: String,
}
async fn rename_preview(State(a): S, Path(key): Path<String>, Query(q): Query<NewName>) -> Out {
    out(a.engine.rename_preview(&a.engine.store.product(&key).await?, &q.name).await?)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProductEdit {
    name: Option<String>,
    /// The short name the person was told a new name gives.
    address: Option<String>,
    key: Option<String>,
    internet: Option<bool>,
    publish_auto: Option<bool>,
    github: Option<bool>,
    publish_package: Option<bool>,
    package_only: Option<bool>,
    /// Fingerprints of finds that hold a library's publishing up: the person says they are fine.
    package_fine: Option<Vec<String>>,
    hunts_itself: Option<bool>,
}
async fn edit_product(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let e: ProductEdit = body(v)?;
    let p = a.engine.store.product(&key).await?;
    // First, so that a key that is refused changes nothing else.
    if let Some(new) = &e.key {
        a.engine.store.set_key(p.id, new).await?;
        a.engine.tell("tickets", Some(p.id), None);
    }
    if let Some(name) = &e.name {
        a.engine.rename(p.id, name, e.address.as_deref()).await?;
    }
    a.engine.store.edit_product(p.id, e.internet, e.publish_auto).await?;
    a.engine.internet_changed(&p, &a.engine.store.product(&key).await?).await?;
    if let Some(on) = e.github {
        a.engine.store.switch_github(p.id, on, engine::github::GONE).await?;
        a.engine.tend_copies();
    }
    if let Some(on) = e.hunts_itself {
        a.engine.hunts_itself(&p, on).await?;
    }
    if let Some(on) = e.publish_package {
        a.engine.publish_package_switch(p.id, on, e.package_only == Some(true)).await?;
    }
    if let Some(ids) = &e.package_fine {
        a.engine.allow_package_finds(p.id, ids).await?;
    }
    a.engine.tell("state", Some(p.id), None);
    out(a.engine.store.product(&key).await?)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSource {
    host: String,
    purpose: String,
}
async fn sources_changed(a: &App, product: i64, key: &str) -> Out {
    a.engine.reach_changed().await;
    a.engine.tell("state", Some(product), None);
    out(a.engine.store.product(key).await?)
}
async fn add_source(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let n: NewSource = body(v)?;
    let p = a.engine.store.product(&key).await?;
    // Names mean the same in capitals, and some keyboards start with one.
    let source = Source { host: n.host.trim().to_lowercase(), purpose: n.purpose, key: None };
    a.engine.store.add_source(p.id, &source).await?;
    sources_changed(&a, p.id, &key).await
}
async fn remove_source(State(a): S, Path((key, host)): Path<(String, String)>) -> Out {
    let p = a.engine.store.product(&key).await?;
    a.engine.store.remove_source(p.id, &host).await?;
    a.engine.drop_unused_keys(&p).await?;
    sources_changed(&a, p.id, &key).await
}
async fn save_key(State(a): S, Path((key, name)): Path<(String, String)>, Json(v): In) -> Out {
    // Read by hand: an error of the reader would repeat what was sent.
    let value = v["value"].as_str().unwrap_or_default();
    a.engine.save_key(&a.engine.store.product(&key).await?, &name, value).await?;
    nothing()
}
async fn remove_key(State(a): S, Path((key, name)): Path<(String, String)>) -> Out {
    a.engine.remove_key(&a.engine.store.product(&key).await?, &name).await?;
    nothing()
}
async fn remove_product(State(a): S, Path(key): Path<String>) -> Out {
    let p = a.engine.store.product(&key).await?;
    let used_by = a.engine.users_of(&p).await?;
    a.engine.remove_product(&p).await?;
    out(json!({ "used_by": used_by }))
}
async fn icon(State(a): S, Path(key): Path<String>) -> Result<Response, Fail> {
    Ok(crate::proxy::picture(a.engine.icon(&a.engine.store.product(&key).await?).await))
}
async fn start(State(a): S, Path(key): Path<String>) -> Out {
    a.engine.start_with_used(&a.engine.store.product(&key).await?).await?;
    nothing()
}
async fn stop(State(a): S, Path(key): Path<String>) -> Out {
    let p = a.engine.store.product(&key).await?;
    a.engine.stop_product(&p).await?;
    out(json!({ "used_by": a.engine.users_of(&p).await? }))
}
async fn hunt(State(a): S, Path(key): Path<String>) -> Out {
    a.engine.start_hunt(&a.engine.store.product(&key).await?).await?;
    nothing()
}
async fn stop_hunt(State(a): S, Path(key): Path<String>) -> Out {
    a.engine.stop_hunt(&a.engine.store.product(&key).await?).await?;
    nothing()
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Publish {
    new_page: bool,
}
/// The body may be left out.
async fn publish(State(a): S, Path(key): Path<String>, sent: Bytes) -> Out {
    let x: Publish = if sent.is_empty() { Publish::default() } else { body(serde_json::from_slice(&sent).unwrap_or(Value::Null))? };
    a.engine.publish(&a.engine.store.product(&key).await?, x.new_page).await?;
    nothing()
}

#[derive(Deserialize)]
struct Request {
    request: String,
}
async fn add_plan(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let p = a.engine.store.product(&key).await?;
    let id = a.engine.store.add_plan(p.id, &body::<Request>(v)?.request).await?;
    a.engine.tell("state", Some(p.id), None);
    a.engine.nudge();
    out(json!({ "id": id }))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}
async fn add_milestone(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let p = a.engine.store.product(&key).await?;
    let id = a.engine.store.add_milestone(p.id, &body::<NewMilestone>(v)?).await?;
    a.engine.tell("state", Some(p.id), None);
    out(json!({ "id": id }))
}
async fn add_component(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let p = a.engine.store.product(&key).await?;
    out(json!({ "id": a.engine.store.add_component(p.id, &body::<Name>(v)?.name).await? }))
}
async fn edit_area(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    let product = a.engine.store.edit_area(id, &body::<AreaEdit>(v)?).await?;
    places_changed(&a, product)
}
#[derive(Deserialize)]
struct MoveTo {
    move_to: Option<i64>,
}
async fn remove_area(State(a): S, Path(id): Path<i64>, Query(q): Query<MoveTo>) -> Out {
    let product = a.engine.store.remove_area(id, q.move_to).await?;
    places_changed(&a, product)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRelease {
    name: String,
    #[serde(default)]
    description: String,
}
async fn add_release(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let n: NewRelease = body(v)?;
    let p = a.engine.store.product(&key).await?;
    let id = a.engine.store.add_release(p.id, &n.name, &n.description).await?;
    a.engine.tell("state", Some(p.id), None);
    out(json!({ "id": id }))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Went {
    version: String,
    tickets: Vec<String>,
}
/// For `release/auto.mjs`: mandalia's own versions are made outside it.
async fn release_done(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let w: Went = body(v)?;
    let p = a.engine.store.product(&key).await?;
    a.engine.store.release_done(p.id, &w.version, &w.tickets).await?;
    a.engine.tell("tickets", Some(p.id), None);
    a.engine.tell("state", Some(p.id), None);
    nothing()
}
async fn edit_release(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    let e: ReleaseEdit = body(v)?;
    let product = a.engine.store.release(id).await?.product_id;
    a.engine.store.edit_release(id, &e).await?;
    a.engine.tell("state", Some(product), None);
    nothing()
}
async fn remove_release(State(a): S, Path(id): Path<i64>) -> Out {
    let product = a.engine.store.release(id).await?.product_id;
    a.engine.store.remove_release(id).await?;
    a.engine.tell("state", Some(product), None);
    nothing()
}
async fn edit_milestone(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    let e: MilestoneEdit = body(v)?;
    let product = a.engine.store.milestone(id).await?.product_id;
    a.engine.store.edit_milestone(id, &e).await?;
    places_changed(&a, product)
}
#[derive(Deserialize)]
struct OpenTo {
    /// A milestone's id, or "none".
    open_to: Option<String>,
}
async fn remove_milestone(State(a): S, Path(id): Path<i64>, Query(q): Query<OpenTo>) -> Out {
    let to = match q.open_to.as_deref() {
        None => None,
        Some("none") => Some(None),
        Some(n) => Some(Some(n.parse().map_err(|_| Refused { code: "bad_request", message: "`open_to` is a milestone's id or none.".into() })?)),
    };
    let product = a.engine.store.milestone(id).await?.product_id;
    a.engine.store.remove_milestone(id, to).await?;
    places_changed(&a, product)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Order {
    ids: Vec<i64>,
}
async fn order_milestones(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let o: Order = body(v)?;
    let p = a.engine.store.product(&key).await?;
    a.engine.store.order_milestones(p.id, &o.ids).await?;
    places_changed(&a, p.id)
}
/// Tickets may have moved with it, and their dates follow.
fn places_changed(a: &App, product: i64) -> Out {
    a.engine.tell("tickets", Some(product), None);
    a.engine.tell("state", Some(product), None);
    a.engine.nudge();
    nothing()
}
#[derive(Deserialize)]
struct Switch {
    enabled: bool,
}
async fn edit_schedule(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    a.engine.store.schedule_switch(id, body::<Switch>(v)?.enabled).await?;
    nothing()
}

// ---- plans ---------------------------------------------------------------------------------

async fn plan(State(a): S, Path(id): Path<i64>) -> Out {
    let s = &a.engine.store;
    out(json!({ "plan": s.plan(id).await?, "items": s.plan_items(id).await?, "screens": s.screen_ids(id).await?, "attempts": s.attempts_of_plan(id).await? }))
}

async fn screen(State(a): S, Path((id, screen)): Path<(i64, String)>) -> Result<Response, Fail> {
    let Some(html) = a.engine.store.screen(id, &screen).await? else { return Ok(StatusCode::NOT_FOUND.into_response()) };
    // Claude drew it, so it may show itself and do nothing else.
    let policy = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; sandbox; frame-ancestors 'self'";
    Ok(([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CONTENT_SECURITY_POLICY, policy)], html).into_response())
}

fn plan_changed(a: &App, product: i64, id: i64) {
    a.engine.tell("plan", Some(product), Some(id));
    a.engine.tell("state", Some(product), None);
    a.engine.nudge();
}

#[derive(Deserialize)]
struct PlanReply {
    item: i64,
    answer: String,
}
async fn answer_plan(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    let r: PlanReply = body(v)?;
    let p = a.engine.store.plan(id).await?;
    a.engine.store.answer_item(id, r.item, &r.answer).await?;
    plan_changed(&a, p.product_id, id);
    nothing()
}
#[derive(Deserialize)]
struct Text {
    note: String,
}
async fn change_plan(State(a): S, Path(id): Path<i64>, Json(v): In) -> Out {
    a.engine.store.change_plan(id, &body::<Text>(v)?.note).await?;
    plan_changed(&a, a.engine.store.plan(id).await?.product_id, id);
    nothing()
}
async fn approve_plan(State(a): S, Path(id): Path<i64>) -> Out {
    let before = a.engine.store.product_by_id(a.engine.store.plan(id).await?.product_id).await?;
    let p = a.engine.store.approve_plan(id, PERSON).await?;
    a.engine.reach_grown(before).await;
    plan_changed(&a, p.id, id);
    out(p)
}
async fn retry_plan(State(a): S, Path(id): Path<i64>) -> Out {
    let p = a.engine.store.plan(id).await?;
    if p.state != PlanState::Failed {
        return Err(refused("not_failed", "This plan has not failed.").into());
    }
    a.engine.store.retry_plan(id, if p.approved_at.is_some() { PlanState::Ticketing } else { PlanState::Planning }).await?;
    plan_changed(&a, p.product_id, id);
    nothing()
}
async fn cancel_plan(State(a): S, Path(id): Path<i64>) -> Out {
    let p = a.engine.store.plan(id).await?;
    a.engine.cancel_plan(&p).await?;
    plan_changed(&a, p.product_id, id);
    nothing()
}

// ---- tickets -------------------------------------------------------------------------------

async fn tickets(State(a): S, Query(f): Query<Filter>) -> Out {
    out(a.engine.store.tickets(&f).await?)
}

fn ticket_changed(a: &App, t: &Ticket) {
    a.engine.tell("tickets", Some(t.product_id), Some(t.id));
    a.engine.tell("state", Some(t.product_id), None);
    a.engine.nudge();
}

async fn add_ticket(State(a): S, Json(v): In) -> Out {
    let id = a.engine.store.add_ticket(&body::<NewTicket>(v)?, PERSON).await?;
    let t = a.engine.store.ticket(id).await?;
    ticket_changed(&a, &t);
    out(t)
}

async fn ticket(State(a): S, Path(key): Path<String>) -> Out {
    let s = &a.engine.store;
    let t = s.ticket_by_key(&key).await?;
    let children: Vec<Ticket> = s.tickets(&Filter { product: t.key.rsplit_once('-').map(|k| k.0.to_owned()), ..Filter::default() }).await?.into_iter().filter(|c| c.parent_id == Some(t.id)).collect();
    let question = s.questions().await?.into_iter().find(|q| q.ticket_id == Some(t.id));
    out(json!({
        "links": s.links(t.id).await?,
        "comments": s.comments(t.id).await?,
        "attachments": s.attachments(t.id).await?,
        "attempts": s.attempts_of(t.id).await?,
        "events": s.ticket_events(t.id).await?,
        "children": children,
        "measured": s.from_hunt(&t).await?.flatten(),
        "question": question,
        "ticket": t,
    }))
}

async fn edit_ticket(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    a.engine.store.edit_ticket(t.id, &body::<Edit>(v)?, PERSON).await?;
    ticket_changed(&a, &t);
    out(a.engine.store.ticket(t.id).await?)
}

#[derive(Deserialize)]
struct Move {
    status: Status,
    resolution: Option<Resolution>,
    before: Option<String>,
}
async fn move_one(a: &App, t: &Ticket, m: &Move) -> anyhow::Result<()> {
    if a.engine.store.move_ticket(t.id, m.status, m.resolution, m.before.as_deref(), PERSON).await? {
        a.engine.stop_ticket(t.id).await?;
    }
    ticket_changed(a, t);
    Ok(())
}
async fn move_ticket(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    move_one(&a, &t, &body(v)?).await?;
    out(a.engine.store.ticket(t.id).await?)
}

#[derive(Deserialize)]
struct ProductTo {
    product: String,
}
async fn change_product(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    a.engine.store.change_product(t.id, &body::<ProductTo>(v)?.product, PERSON).await?;
    let moved = a.engine.store.ticket(t.id).await?;
    // Both products' pages change.
    ticket_changed(&a, &t);
    ticket_changed(&a, &moved);
    out(moved)
}

#[derive(Deserialize)]
struct Bulk {
    tickets: Vec<String>,
    edit: Option<Edit>,
    #[serde(rename = "move")]
    to: Option<Status>,
}
async fn bulk(State(a): S, Json(v): In) -> Out {
    let b: Bulk = body(v)?;
    let mut failed = vec![];
    for key in b.tickets.iter().take(500) {
        let one = async {
            let t = a.engine.store.ticket_by_key(key).await?;
            if let Some(e) = &b.edit {
                a.engine.store.edit_ticket(t.id, e, PERSON).await?;
            }
            if let Some(status) = b.to {
                move_one(&a, &t, &Move { status, resolution: None, before: None }).await?;
            }
            ticket_changed(&a, &t);
            anyhow::Ok(())
        };
        if let Err(why) = one.await {
            failed.push(json!({ "ticket": key, "message": why.to_string() }));
        }
    }
    out(json!({ "failed": failed }))
}

#[derive(Deserialize)]
struct LinkTo {
    to: String,
    kind: LinkKind,
}
async fn link(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let l: LinkTo = body(v)?;
    let (t, to) = (a.engine.store.ticket_by_key(&key).await?, a.engine.store.ticket_by_key(&l.to).await?);
    a.engine.store.link(t.id, to.id, l.kind, PERSON).await?;
    ticket_changed(&a, &t);
    nothing()
}
async fn unlink(State(a): S, Path(key): Path<String>, Json(v): In) -> Out {
    let l: LinkTo = body(v)?;
    let (t, to) = (a.engine.store.ticket_by_key(&key).await?, a.engine.store.ticket_by_key(&l.to).await?);
    a.engine.store.unlink(t.id, to.id, l.kind, PERSON).await?;
    ticket_changed(&a, &t);
    nothing()
}

/// Ten files of 20 MB, and what is written with them.
const UPLOAD: usize = 201_000_000;

/// What the person sends: JSON, or a form with `words`, `option` and any number of files.
#[derive(Default)]
struct Sent {
    option: Option<i32>,
    words: String,
    files: Vec<Upload>,
}

impl<S: Send + Sync> FromRequest<S> for Sent {
    type Rejection = Response;
    async fn from_request(req: Incoming, a: &S) -> Result<Sent, Response> {
        if !req.headers().get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"multipart/")) {
            let Json(v) = Json::<Value>::from_request(req, a).await.map_err(IntoResponse::into_response)?;
            let words = v["words"].as_str().or(v["body"].as_str()).unwrap_or("").to_owned();
            return Ok(Sent { option: v["option"].as_i64().and_then(|n| n.try_into().ok()), words, files: vec![] });
        }
        let mut form = Multipart::from_request(req, a).await.map_err(IntoResponse::into_response)?;
        let mut sent = Sent::default();
        while let Some(f) = form.next_field().await.map_err(IntoResponse::into_response)? {
            let field = f.name().unwrap_or("").to_owned();
            if let Some(name) = f.file_name().map(|n| n.rsplit(['/', '\\']).next().unwrap_or("file").chars().take(200).collect()) {
                let media_type = f.content_type().unwrap_or("application/octet-stream").to_owned();
                let bytes = f.bytes().await.map_err(IntoResponse::into_response)?.into();
                sent.files.push(Upload { name, media_type, bytes });
                continue;
            }
            let text = f.text().await.map_err(IntoResponse::into_response)?;
            match field.as_str() {
                "words" | "body" => sent.words = text,
                "option" => sent.option = text.parse().ok(),
                _ => {}
            }
        }
        Ok(sent)
    }
}

async fn comment(State(a): S, Path(key): Path<String>, sent: Sent) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    a.engine.remark(t.id, &sent.words, sent.files).await?;
    ticket_changed(&a, &t);
    nothing()
}

async fn answer_ticket(State(a): S, Path(key): Path<String>, sent: Sent) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    a.engine.answer_ticket(t.id, &sent.words, sent.files).await?;
    nothing()
}

async fn attach(State(a): S, Path(key): Path<String>, sent: Sent) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    a.engine.add_files(t.id, sent.files).await?;
    ticket_changed(&a, &t);
    nothing()
}
fn refused(code: &'static str, message: &str) -> anyhow::Error {
    Refused { code, message: message.into() }.into()
}

async fn attachment(State(a): S, Path(id): Path<i64>) -> Result<Response, Fail> {
    let f = a.engine.store.attachment(id).await?;
    let bytes = tokio::fs::read(a.engine.config.data.join("attachments").join(&f.hash)).await?;
    // Only pictures open in place; anything else could be a page that acts as this one.
    let shown = matches!(f.media_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp");
    let name: String = f.name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect();
    let how = format!("{}; filename=\"{name}\"", if shown { "inline" } else { "attachment" });
    Ok(([(header::CONTENT_TYPE, if shown { f.media_type } else { "application/octet-stream".into() }), (header::CONTENT_DISPOSITION, how)], Body::from(bytes)).into_response())
}

async fn undo(State(a): S, Path(key): Path<String>) -> Out {
    let t = a.engine.store.ticket_by_key(&key).await?;
    let new = a.engine.store.ticket(a.engine.store.add_undo(t.id, PERSON).await?).await?;
    ticket_changed(&a, &new);
    out(new)
}

async fn answer(State(a): S, Path(id): Path<i64>, sent: Sent) -> Out {
    let q = a.engine.store.question(id).await?;
    a.engine.answer(&q, sent.option, PERSON, &sent.words, sent.files).await?;
    nothing()
}

async fn log(State(a): S, Path(id): Path<i64>) -> Result<Response, Fail> {
    let text = tokio::fs::read_to_string(a.engine.log_path(id)).await.unwrap_or_default();
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], engine::run::tail(&text, 200_000).to_owned()).into_response())
}

// ---- the rest ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Range {
    product: Option<String>,
    milestone: Option<i64>,
    days: Option<i32>,
    zone: Option<String>,
}
async fn report(State(a): S, Query(r): Query<Range>) -> Out {
    let product = match r.product {
        Some(key) => Some(a.engine.store.product(&key).await?.id),
        None => None,
    };
    out(a.engine.store.report(product, r.milestone, r.days.unwrap_or(30).clamp(1, 365), &r.zone.unwrap_or_default()).await?)
}
async fn dismiss_publishing(State(a): S) -> Out {
    a.engine.publisher.dismiss();
    a.engine.tell("state", None, None);
    nothing()
}
async fn views(State(a): S) -> Out {
    out(a.engine.store.views().await?)
}
#[derive(Deserialize)]
struct NewView {
    name: String,
    query: String,
}
async fn save_view(State(a): S, Json(v): In) -> Out {
    let n: NewView = body(v)?;
    a.engine.store.save_view(&n.name, &n.query).await?;
    out(a.engine.store.views().await?)
}
async fn drop_view(State(a): S, Path(id): Path<i64>) -> Out {
    a.engine.store.drop_view(id).await?;
    nothing()
}
async fn rules(State(a): S) -> Out {
    out(a.engine.store.rules().await?)
}
#[derive(Deserialize)]
struct NewRule {
    id: Option<i64>,
    name: String,
    rule: Rule,
    enabled: bool,
}
async fn save_rule(State(a): S, Json(v): In) -> Out {
    let n: NewRule = body(v)?;
    a.engine.store.save_rule(n.id, &n.name, &n.rule, n.enabled).await?;
    out(a.engine.store.rules().await?)
}
async fn drop_rule(State(a): S, Path(id): Path<i64>) -> Out {
    a.engine.store.drop_rule(id).await?;
    nothing()
}

async fn edit_settings(State(a): S, Json(v): In) -> Out {
    let mut now = serde_json::to_value(a.engine.store.settings().await?)?;
    if let (Some(now), Value::Object(new)) = (now.as_object_mut(), v) {
        now.extend(new);
    }
    let mut s: Settings = body(now)?;
    s.hours.changed_from(&a.engine.store.settings().await?.hours);
    a.engine.store.save_settings(&s).await?;
    a.engine.tell("state", None, None);
    a.engine.nudge();
    out(s)
}
async fn set_pause(a: &App, on: bool) -> Out {
    let mut s = a.engine.store.settings().await?;
    s.paused = on;
    a.engine.store.save_settings(&s).await?;
    a.engine.tell("state", None, None);
    a.engine.nudge();
    nothing()
}
async fn pause(State(a): S) -> Out {
    set_pause(&a, true).await
}
async fn resume(State(a): S) -> Out {
    set_pause(&a, false).await
}
async fn work_now(State(a): S, Path(purpose): Path<Purpose>) -> Out {
    a.engine.work_now(purpose, true).await?;
    nothing()
}
async fn stop_working_now(State(a): S, Path(purpose): Path<Purpose>) -> Out {
    a.engine.work_now(purpose, false).await?;
    nothing()
}
async fn terms(State(a): S) -> Out {
    let mut s = a.engine.store.settings().await?;
    s.terms_accepted_at = Some(Utc::now());
    a.engine.store.save_settings(&s).await?;
    a.engine.tell("state", None, None);
    nothing()
}
async fn start_sign_in(State(a): S) -> Out {
    a.engine.start_sign_in().await?;
    nothing()
}
async fn sign_in(State(a): S) -> Out {
    out(a.engine.sign_in.progress())
}
#[derive(Deserialize)]
struct Code {
    code: String,
}
async fn sign_in_code(State(a): S, Json(v): In) -> Out {
    a.engine.give_code(&body::<Code>(v)?.code)?;
    nothing()
}
async fn github(State(a): S) -> Out {
    out(a.engine.github.shown())
}
async fn connect_github(State(a): S) -> Out {
    a.engine.connect_github().await?;
    nothing()
}
#[derive(Deserialize)]
struct Place {
    place: String,
}
async fn choose_place(State(a): S, Json(v): In) -> Out {
    a.engine.choose_place(&body::<Place>(v)?.place).await?;
    nothing()
}
async fn disconnect_github(State(a): S) -> Out {
    a.engine.disconnect_github().await?;
    nothing()
}
async fn backup(State(a): S) -> Out {
    out(json!({ "file": a.engine.back_up().await? }))
}
async fn backups(State(a): S) -> Out {
    out(a.engine.backups().await?)
}
async fn update(State(a): S) -> Out {
    out(a.engine.look().await)
}
async fn install_update(State(a): S) -> Out {
    a.engine.start_update().await?;
    nothing()
}
async fn dismiss_update(State(a): S) -> Out {
    a.engine.dismiss_update().await;
    nothing()
}

// ---- the phone ------------------------------------------------------------------------------

async fn phone(State(a): S) -> Out {
    out(a.engine.phone_shown())
}

async fn connect_phone(State(a): S) -> Out {
    a.engine.connect_phone().await?;
    nothing()
}

async fn disconnect_phone(State(a): S) -> Out {
    a.engine.disconnect_phone().await?;
    nothing()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn what_the_command_sends_is_read_as_words_a_choice_and_files() {
        let body = crate::cli::form("E", &[("words", "Blue"), ("option", "1")], &[("shots/a.png".into(), vec![0, 13, 10, 255]), ("b.txt".into(), b"two".to_vec())]);
        let req = Incoming::builder().header("content-type", "multipart/form-data; boundary=E").body(Body::from(body)).unwrap();
        let sent = Sent::from_request(req, &()).await.ok().unwrap();
        assert_eq!((sent.words.as_str(), sent.option), ("Blue", Some(1)));
        let files: Vec<_> = sent.files.iter().map(|f| (f.name.as_str(), f.media_type.as_str(), f.bytes.as_slice())).collect();
        assert_eq!(files, [("a.png", "image/png", &[0, 13, 10, 255][..]), ("b.txt", "application/octet-stream", &b"two"[..])]);
        let json = Incoming::builder().header("content-type", "application/json").body(Body::from(r#"{"option":0}"#)).unwrap();
        let sent = Sent::from_request(json, &()).await.ok().unwrap();
        assert_eq!((sent.words.as_str(), sent.option, sent.files.len()), ("", Some(0), 0));
    }
}
