//! The command line: a client of the API, run inside the engine's container.
use anyhow::{Context, Result, bail};
use axum::body::Body;
use domain::hours::{When, WorkHours};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use serde_json::{Value, json};

const HELP: &str = "mandalia turns ideas into working products.

  mandalia open                          a link that opens mandalia in the browser
  mandalia status                        what is going on
  mandalia hours                         the work hours, and what waits for them
  mandalia product list
  mandalia product new \"<idea>\"
  mandalia product change <KEY> \"<what should be different>\"
  mandalia product adopt <folder> --key KEY --name \"<name>\"   takes in a project from the products folder
  mandalia product start|stop <KEY>
  mandalia product hunt <KEY>            looks for speed-ups in rounds and files tickets; uses much of your Claude plan
  mandalia product hunt <KEY> --stop     starts no new round; tickets under way finish
  mandalia ticket list [--product KEY] [--status todo,in_progress] [--search words] [--missing]
  mandalia ticket show <KEY-n>
  mandalia ticket add --product KEY --title \"...\" [--body \"...\"] [--type bug] [--priority high] [--later]
  mandalia ticket edit <KEY-n> [--title ..] [--body ..] [--type ..] [--priority ..]
      add and edit also take [--size 1|2|3|5|8] [--milestone name] [--release 0.2.0] [--area name] [--due 2027-01-31]
  mandalia ticket move <KEY-n> backlog|todo|done
  mandalia ticket link <KEY-n> depends_on|relates_to|duplicates <KEY-n>
  mandalia ticket comment <KEY-n> \"...\" [--file name]
  mandalia ticket answer <KEY-n> [--text \"...\"] [--file name]   for one that waits for you without a question
  mandalia questions
  mandalia answer <id> [option, counted from 1] [--text \"...\"] [--file name]
  mandalia pause | resume | backup | doctor

Add --json for the full answer as data. A ticket is built as soon as it can be, unless --later sets it aside in the backlog.
Every ticket gets every field: what you leave out mandalia fills in within a minute or so, and what you set it never changes.
--missing lists the tickets that still lack one.
--file names a file in your products folder, and can be given up to 10 times.
";

struct Args {
    words: Vec<String>,
    flags: Vec<(String, String)>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut a = Args { words: vec![], flags: vec![], json: false };
    let mut i = args.iter();
    while let Some(x) = i.next() {
        match x.strip_prefix("--") {
            Some("json") => a.json = true,
            // `--now` is what older instructions say; it is how it works anyway.
            Some(f @ ("now" | "later" | "missing" | "stop")) => a.flags.push((f.to_owned(), "1".into())),
            Some(f) => a.flags.push((f.to_owned(), i.next().with_context(|| format!("--{f} needs a value"))?.clone())),
            None => a.words.push(x.clone()),
        }
    }
    Ok(a)
}

impl Args {
    fn flag(&self, name: &str) -> Option<&str> {
        self.flags.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// 2 when mandalia does not answer.
struct Down;

async fn call(method: &str, path: &str, body: Option<Value>) -> Result<Result<Value, Down>> {
    send(method, path, "application/json", body.map_or_else(Vec::new, |b| b.to_string().into_bytes())).await
}

async fn send(method: &str, path: &str, kind: &str, body: Vec<u8>) -> Result<Result<Value, Down>> {
    let token = tokio::fs::read_to_string("/data/secrets/cli").await.unwrap_or_default();
    let req = axum::http::Request::builder()
        .method(method)
        .uri(format!("http://127.0.0.1:7700/api/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", kind)
        .body(Body::from(body))?;
    let Ok(res) = Client::builder(TokioExecutor::new()).build_http::<Body>().request(req).await else { return Ok(Err(Down)) };
    let ok = res.status().is_success();
    let bytes = axum::body::to_bytes(Body::new(res.into_body()), 50_000_000).await?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !ok {
        bail!("{}", v["message"].as_str().unwrap_or("mandalia refused, without saying why"));
    }
    Ok(Ok(v))
}

pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.,".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn t(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// The fields named by `--size`, `--milestone`, `--release`, `--area` and `--due`, as the API
/// takes them. `product` is the answer about the product, asked for only when a name is given.
fn named(a: &Args, product: &Value) -> Result<serde_json::Map<String, Value>> {
    let mut b = serde_json::Map::new();
    if let Some(size) = a.flag("size") {
        b.insert("estimate".into(), json!(size.parse::<i32>().context("--size is 1, 2, 3, 5 or 8")?));
    }
    if let Some(due) = a.flag("due") {
        b.insert("due_on".into(), json!(due));
    }
    for (flag, list, field) in [("milestone", "milestones", "milestone_id"), ("release", "releases", "release_id"), ("area", "components", "component_id")] {
        let Some(name) = a.flag(flag) else { continue };
        let all: Vec<&Value> = product[list].as_array().into_iter().flatten().collect();
        let wanted = name.trim().to_lowercase();
        let wanted = if flag == "release" { wanted.trim_start_matches('v').to_owned() } else { wanted };
        let Some(found) = all.iter().find(|x| t(&x["name"]).to_lowercase() == wanted) else {
            let there: Vec<&str> = all.iter().map(|x| t(&x["name"])).collect();
            bail!("There is no {flag} {name}. There is: {}.", if there.is_empty() { "none yet".to_owned() } else { there.join(", ") });
        };
        b.insert(field.into(), found["id"].clone());
    }
    Ok(b)
}

/// Whether a flag names something in one of the product's lists.
fn names(a: &Args) -> bool {
    ["milestone", "release", "area"].iter().any(|f| a.flag(f).is_some())
}

/// The letters of the product a ticket is in now, from the answer about the ticket.
fn product_of(answer: &Value) -> Option<String> {
    t(&answer["ticket"]["key"]).rsplit_once('-').map(|k| k.0.to_owned())
}

/// The product's lists, when a flag names something in one.
async fn lists(a: &Args, key: &str) -> Result<Result<Value, Down>> {
    if !names(a) {
        return Ok(Ok(Value::Null));
    }
    call("GET", &format!("/products/{}", enc(&key.to_uppercase())), None).await
}

fn ticket_line(k: &Value) -> String {
    let waits: Vec<&str> = k["waits_for"].as_array().into_iter().flatten().map(t).collect();
    let more = match (k["progress"].as_str(), waits.is_empty()) {
        (Some(p), _) => format!("  ({p})"),
        (None, false) => format!("  (waits for {})", waits.join(", ")),
        (None, true) => String::new(),
    };
    format!("{:<9} {:<12} {:<8} {}{more}", t(&k["key"]), t(&k["status"]), t(&k["priority"]), t(&k["title"]))
}

/// Its number after the name, once it has one.
fn version_of(p: &Value) -> String {
    p["version"].as_str().map_or_else(String::new, |v| format!("  {}", domain::versions::label(v, p["later"].as_i64().unwrap_or(0))))
}

/// What the person says, as a form: fields, then the files by name.
pub(crate) fn form(edge: &str, fields: &[(&str, &str)], files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut body = vec![];
    let mut part = |head: String, content: &[u8]| {
        body.extend(format!("--{edge}\r\nContent-Disposition: form-data; {head}\r\n\r\n").into_bytes());
        body.extend(content);
        body.extend(b"\r\n");
    };
    for (name, value) in fields {
        part(format!("name=\"{name}\""), value.as_bytes());
    }
    for (name, content) in files {
        let kind = match name.rsplit_once('.').map(|x| x.1.to_lowercase()).as_deref() {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            _ => "application/octet-stream",
        };
        part(format!("name=\"file\"; filename=\"{}\"\r\nContent-Type: {kind}", name.replace(['"', '\r', '\n'], "_")), content);
    }
    body.extend(format!("--{edge}--\r\n").into_bytes());
    body
}

/// What is said, and the code to end with, when nothing answers.
fn not_running() -> Result<u8> {
    eprintln!("mandalia is not running.");
    Ok(2)
}

pub async fn run(args: &[String]) -> Result<u8> {
    let a = parse(args)?;
    let w: Vec<&str> = a.words.iter().map(String::as_str).collect();
    // For `ticket add` and `edit`, the product whose names may be given.
    let of = match w[..] {
        ["ticket", "add"] => a.flag("product").map(str::to_owned),
        // Of the ticket found, not of the letters asked for: an old number leads into another product.
        ["ticket", "edit", key] if names(&a) => match call("GET", &format!("/tickets/{}", enc(key)), None).await? {
            Ok(v) => product_of(&v),
            Err(Down) => return not_running(),
        },
        _ => None,
    };
    let product = match of {
        Some(key) => match lists(&a, &key).await? {
            Ok(v) => v,
            Err(Down) => return not_running(),
        },
        None => Value::Null,
    };
    // What goes as a form instead of `body`.
    let mut said: Vec<(&str, String)> = a.flag("text").map(|t| ("words", t.to_owned())).into_iter().collect();
    let (method, path, body): (&str, String, Option<Value>) = match w[..] {
        [] | ["help"] => {
            print!("{HELP}");
            return Ok(0);
        }
        ["version"] => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        ["open"] => ("POST", "/links".into(), None),
        ["status" | "hours" | "questions" | "doctor"] | ["product", "list"] => ("GET", "/state".into(), None),
        ["product", "new", idea] => ("POST", "/products".into(), Some(json!({ "idea": idea }))),
        ["product", "change", key, what] => ("POST", format!("/products/{}/plans", enc(key)), Some(json!({ "request": what }))),
        ["product", "adopt", folder] => {
            let b = json!({ "folder": folder, "key": a.flag("key").context("Give it a key with --key, such as PDF")?, "name": a.flag("name").context("Give it a name with --name")? });
            ("POST", "/products/adopt".into(), Some(b))
        }
        ["product", "hunt", key] if a.flag("stop").is_some() => ("DELETE", format!("/products/{}/hunt", enc(key)), None),
        ["product", verb @ ("start" | "stop" | "hunt"), key] => ("POST", format!("/products/{}/{verb}", enc(key)), None),
        ["ticket", "list"] => {
            let q: Vec<String> = [("product", "product"), ("status", "status"), ("search", "q")]
                .iter()
                .filter_map(|(f, k)| a.flag(f).map(|v| format!("{k}={}", enc(&if *k == "product" { v.to_uppercase() } else { v.to_owned() }))))
                .collect();
            ("GET", format!("/tickets?{}", q.join("&")), None)
        }
        ["ticket", "show", key] => ("GET", format!("/tickets/{}", enc(key)), None),
        ["ticket", "add"] => {
            let mut b = json!({ "product": a.flag("product").context("Say which product with --product KEY")?, "title": a.flag("title").context("Give a title with --title")?, "status": if a.flag("later").is_some() { "backlog" } else { "todo" } });
            for f in ["body", "type", "priority"] {
                if let Some(v) = a.flag(f) {
                    b[f] = json!(v);
                }
            }
            for (k, v) in named(&a, &product)? {
                b[k] = v;
            }
            ("POST", "/tickets".into(), Some(b))
        }
        ["ticket", "edit", key] => {
            let mut b = named(&a, &product)?;
            b.extend(["title", "body", "type", "priority"].iter().filter_map(|f| a.flag(f).map(|v| ((*f).to_owned(), json!(v)))));
            ("PATCH", format!("/tickets/{}", enc(key)), Some(Value::Object(b)))
        }
        ["ticket", "move", key, to] => ("POST", format!("/tickets/{}/move", enc(key)), Some(json!({ "status": to }))),
        ["ticket", "link", key, kind, to] => ("POST", format!("/tickets/{}/links", enc(key)), Some(json!({ "kind": kind, "to": to }))),
        ["ticket", "comment", key, text] => {
            said.push(("words", text.to_owned()));
            ("POST", format!("/tickets/{}/comments", enc(key)), None)
        }
        ["ticket", "answer", key] => ("POST", format!("/tickets/{}/answer", enc(key)), None),
        // For `release/auto.mjs`, so not in the help.
        ["release", "done", key, version, ref tickets @ ..] => ("POST", format!("/products/{}/releases/done", enc(&key.to_uppercase())), Some(json!({ "version": version, "tickets": tickets }))),
        ["answer", id, ref option @ ..] if option.len() < 2 => {
            for option in option {
                let n: i32 = option.parse().context("Give the number of the answer")?;
                said.push(("option", (n - 1).to_string()));
            }
            ("POST", format!("/questions/{}/answer", enc(id)), None)
        }
        [verb @ ("pause" | "resume" | "backup")] => ("POST", format!("/{verb}"), None),
        _ => {
            eprint!("That is not something mandalia knows.\n\n{HELP}");
            return Ok(1);
        }
    };
    let answers = matches!(w[..], ["answer", ..] | ["ticket", "answer" | "comment", ..]);
    let answered = if answers {
        let mut files = vec![];
        for (_, name) in a.flags.iter().filter(|(k, _)| k == "file") {
            let file = std::path::Path::new("/products").join(name);
            let content = tokio::fs::read(&file).await.with_context(|| format!("{name} could not be read. It has to be in your products folder."))?;
            files.push((file.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned()), content));
        }
        let edge = crate::access::secret();
        let fields: Vec<(&str, &str)> = said.iter().map(|(k, v)| (*k, v.as_str())).collect();
        send(method, &path, &format!("multipart/form-data; boundary={edge}"), form(&edge, &fields, &files)).await?
    } else {
        call(method, &path, body).await?
    };
    let Ok(mut v) = answered else { return not_running() };
    if w == ["ticket", "list"]
        && a.flag("missing").is_some()
        && let Some(all) = v.as_array_mut()
    {
        all.retain(|k| k["lacks"].as_array().is_some_and(|l| !l.is_empty()));
    }
    if a.json {
        println!("{v:#}");
        return Ok(0);
    }
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    match w[..] {
        ["open"] => println!("{}", t(&v["link"])),
        ["status" | "doctor"] => {
            println!("mandalia {}{}", t(&v["version"]), if v["settings"]["paused"] == true { ", paused" } else { "" });
            println!("Claude: {}", if v["claude"]["signed_in"] == true { "signed in" } else { "not signed in" });
            for p in list("products") {
                println!("{:<7} {:<9} {} open, {} done  {}{}", t(&p["key"]), t(&p["run_state"]), p["open"], p["done"], t(&p["name"]), version_of(&p));
            }
            for p in list("problems") {
                println!("Problem: {} {}", t(&p["message"]), t(&p["fix"]));
            }
            println!("{} waiting for you", list("questions").len());
        }
        ["product", "list"] => {
            for p in list("products") {
                println!("{:<7} {:<9} {}{}", t(&p["key"]), t(&p["run_state"]), t(&p["name"]), version_of(&p));
            }
        }
        ["hours"] => print!("{}", hours(&v)?),
        ["questions"] => {
            for q in list("questions") {
                println!("{}  {} {}", q["id"], t(&q["ticket_key"]), t(&q["ask"]["text"]));
                for (i, o) in q["ask"]["options"].as_array().into_iter().flatten().enumerate() {
                    println!("    {}. {}{}  {}", i + 1, t(&o["label"]), if q["ask"]["recommended"] == i { " (recommended)" } else { "" }, t(&o["effect"]));
                    if q["ask"]["adds"]["option"] == i {
                        println!("       Lets it reach the site {}", t(&q["ask"]["adds"]["host"]));
                    }
                }
            }
        }
        ["ticket", "list"] => {
            for k in v.as_array().into_iter().flatten() {
                let lacks: Vec<String> = k["lacks"].as_array().into_iter().flatten().filter(|_| a.flag("missing").is_some()).map(|f| t(f).replace('_', " ")).collect();
                let lacks = if lacks.is_empty() { String::new() } else { format!("  (empty: {})", lacks.join(", ")) };
                println!("{}{lacks}", ticket_line(k));
            }
        }
        ["ticket", "show", _] => {
            let k = &v["ticket"];
            println!("{}\n\n{}\n", ticket_line(k), t(&k["body"]));
            for c in k["criteria"].as_array().into_iter().flatten() {
                println!("- {}", t(&c["text"]));
            }
            if let Some(s) = k["plain_summary"].as_str() {
                println!("\n{s}");
            }
        }
        ["ticket", "add" | "edit" | "move", ..] => println!("{}", ticket_line(&v)),
        ["product", "stop", _] => {
            println!("Done.");
            let users = list("used_by");
            if !users.is_empty() {
                println!("These use it and cannot reach it until it is started again: {}", users.iter().map(t).collect::<Vec<_>>().join(", "));
            }
        }
        ["product", "hunt", _] if a.flag("stop").is_some() => println!("The performance hunt starts no new round. Tickets under way finish."),
        ["product", "hunt", _] => println!("A performance hunt has started. What it finds arrives as tickets labelled 10WH."),
        ["product", "adopt", _] => println!("{} was taken in with the key {}.", t(&v["name"]), t(&v["key"])),
        ["product", "new", _] => println!("{} was added. Its questions are in the browser: mandalia open", t(&v["key"])),
        _ => println!("Done."),
    }
    Ok(0)
}

/// The two rows of work hours, each with what waits for it.
fn hours(v: &Value) -> Result<String> {
    let w: WorkHours = serde_json::from_value(v["settings"]["hours"].clone())?;
    let zone = if w.zone.is_empty() { "UTC" } else { &w.zone };
    let mut out = format!("Time zone: {zone}\n");
    for (name, key, h) in [("Tickets", "tickets", &w.tickets), ("Performance hunts", "hunts", &w.hunts)] {
        let now = &v["hours"][key];
        let chosen = match h.when {
            When::Any => "any time",
            When::Chosen => "chosen hours",
            When::Never => "never",
        };
        let state = match now["next"].as_str().and_then(|at| at.parse().ok()) {
            _ if now["open"] == true => ", open now".to_owned(),
            Some(next) => format!(", goes on {}", domain::hours::local(zone, next)),
            None => String::new(),
        };
        out += &format!("{name}: {chosen}{state}, {} waiting\n", now["waiting"]);
        if h.when == When::Chosen {
            for (day, hours) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().zip(&h.days) {
                let mut hours = hours.clone();
                hours.sort_unstable();
                let mut runs: Vec<(u8, u8)> = vec![];
                for h in hours {
                    match runs.last_mut() {
                        Some(run) if run.1 >= h => run.1 = h + 1,
                        _ => runs.push((h, h + 1)),
                    }
                }
                let runs: Vec<String> = runs.iter().map(|(from, to)| format!("{from:02}-{to:02}")).collect();
                out += &format!("  {day} {}\n", if runs.is_empty() { "never".to_owned() } else { runs.join(", ") });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hours_are_listed_by_day_with_what_waits() {
        let v = json!({
            "settings": { "hours": { "zone": "Europe/Berlin", "tickets": { "when": "chosen", "days": [[23, 0, 1, 22], [], [], [], [], [], []] } } },
            "hours": { "tickets": { "open": false, "next": "2026-12-30T21:00:00Z", "waiting": 2 }, "hunts": { "open": false, "next": null, "waiting": 0 } },
        });
        let text = hours(&v).unwrap_or_default();
        for line in ["Time zone: Europe/Berlin", "Tickets: chosen hours, goes on Wed 22:00, 2 waiting", "  Mon 00-02, 22-24", "  Tue never", "Performance hunts: never, 0 waiting"] {
            assert!(text.lines().any(|l| l == line), "{line}: {text}");
        }
    }

    #[test]
    fn words_and_files_go_as_a_form() {
        let body = String::from_utf8(form("E", &[("words", "Blue")], &[("a.PNG".into(), b"x".to_vec())])).unwrap_or_default();
        assert!(body.contains("name=\"words\"\r\n\r\nBlue\r\n--E"), "{body}");
        assert!(body.contains("filename=\"a.PNG\"\r\nContent-Type: image/png\r\n\r\nx\r\n--E--"), "{body}");
    }

    #[test]
    fn fields_are_set_by_name() {
        let product = json!({ "milestones": [{ "id": 3, "name": "First" }], "releases": [{ "id": 5, "name": "0.2.0" }], "components": [{ "id": 7, "name": "Board" }] });
        let words = |line: &str| parse(&line.split(' ').map(str::to_owned).collect::<Vec<_>>()).unwrap();
        let got = named(&words("--size 3 --milestone first --release v0.2.0 --area BOARD --due 2027-01-31"), &product).unwrap();
        assert_eq!(Value::Object(got), json!({ "estimate": 3, "milestone_id": 3, "release_id": 5, "component_id": 7, "due_on": "2027-01-31" }));
        let why = named(&words("--area Settings"), &product).unwrap_err().to_string();
        assert_eq!(why, "There is no area Settings. There is: Board.");
        // A moved ticket asked for by its old number: the names are those of the product it is in.
        assert!(names(&words("--area Books")) && !names(&words("--priority high")));
        assert_eq!(product_of(&json!({ "ticket": { "key": "BOOK-11", "old_keys": ["PDF-12"] } })).as_deref(), Some("BOOK"));
        assert!(words("--missing").flag("missing").is_some() && named(&words("--size big"), &product).is_err());
    }
}
