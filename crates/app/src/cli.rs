//! The command line: a client of the API, run inside the engine's container.
use anyhow::{Context, Result, bail};
use axum::body::Body;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use serde_json::{Value, json};

const HELP: &str = "mandalia turns ideas into working products.

  mandalia open                          a link that opens mandalia in the browser
  mandalia status                        what is going on
  mandalia product list
  mandalia product new \"<idea>\"
  mandalia product change <KEY> \"<what should be different>\"
  mandalia product adopt <folder> --key KEY --name \"<name>\"   takes in a project from the products folder
  mandalia product start|stop <KEY>
  mandalia ticket list [--product KEY] [--status todo,in_progress] [--search words]
  mandalia ticket show <KEY-n>
  mandalia ticket add --product KEY --title \"...\" [--body \"...\"] [--type bug] [--priority high] [--later]
  mandalia ticket edit <KEY-n> [--title ..] [--body ..] [--priority ..]
  mandalia ticket move <KEY-n> backlog|todo|done
  mandalia ticket link <KEY-n> depends_on|relates_to|duplicates <KEY-n>
  mandalia ticket comment <KEY-n> \"...\"
  mandalia questions
  mandalia answer <id> <option, counted from 1>
  mandalia pause | resume | backup | doctor

Add --json for the full answer as data. A ticket is built as soon as it can be, unless --later sets it aside in the backlog.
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
            Some(f @ ("now" | "later")) => a.flags.push((f.to_owned(), "1".into())),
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
    let token = tokio::fs::read_to_string("/data/secrets/cli").await.unwrap_or_default();
    let req = axum::http::Request::builder()
        .method(method)
        .uri(format!("http://127.0.0.1:7700/api/v1{path}"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))?;
    let Ok(res) = Client::builder(TokioExecutor::new()).build_http::<Body>().request(req).await else { return Ok(Err(Down)) };
    let ok = res.status().is_success();
    let bytes = axum::body::to_bytes(Body::new(res.into_body()), 50_000_000).await?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !ok {
        bail!("{}", v["message"].as_str().unwrap_or("mandalia refused, without saying why"));
    }
    Ok(Ok(v))
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.,".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn t(v: &Value) -> &str {
    v.as_str().unwrap_or("")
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

pub async fn run(args: &[String]) -> Result<u8> {
    let a = parse(args)?;
    let w: Vec<&str> = a.words.iter().map(String::as_str).collect();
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
        ["status" | "questions" | "doctor"] | ["product", "list"] => ("GET", "/state".into(), None),
        ["product", "new", idea] => ("POST", "/products".into(), Some(json!({ "idea": idea }))),
        ["product", "change", key, what] => ("POST", format!("/products/{}/plans", enc(key)), Some(json!({ "request": what }))),
        ["product", "adopt", folder] => {
            let b = json!({ "folder": folder, "key": a.flag("key").context("Give it a key with --key, such as PDF")?, "name": a.flag("name").context("Give it a name with --name")? });
            ("POST", "/products/adopt".into(), Some(b))
        }
        ["product", verb @ ("start" | "stop"), key] => ("POST", format!("/products/{}/{verb}", enc(key)), None),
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
            ("POST", "/tickets".into(), Some(b))
        }
        ["ticket", "edit", key] => {
            let b: serde_json::Map<String, Value> = ["title", "body", "type", "priority"].iter().filter_map(|f| a.flag(f).map(|v| ((*f).to_owned(), json!(v)))).collect();
            ("PATCH", format!("/tickets/{}", enc(key)), Some(Value::Object(b)))
        }
        ["ticket", "move", key, to] => ("POST", format!("/tickets/{}/move", enc(key)), Some(json!({ "status": to }))),
        ["ticket", "link", key, kind, to] => ("POST", format!("/tickets/{}/links", enc(key)), Some(json!({ "kind": kind, "to": to }))),
        ["ticket", "comment", key, text] => ("POST", format!("/tickets/{}/comments", enc(key)), Some(json!({ "body": text }))),
        ["answer", id, option] => {
            let n: i32 = option.parse().context("Give the number of the answer")?;
            ("POST", format!("/questions/{}/answer", enc(id)), Some(json!({ "option": n - 1 })))
        }
        [verb @ ("pause" | "resume" | "backup")] => ("POST", format!("/{verb}"), None),
        _ => {
            eprint!("That is not something mandalia knows.\n\n{HELP}");
            return Ok(1);
        }
    };
    let v = match call(method, &path, body).await? {
        Ok(v) => v,
        Err(Down) => {
            eprintln!("mandalia is not running.");
            return Ok(2);
        }
    };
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
                println!("{}", ticket_line(k));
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
        ["product", "new", _] => println!("{} was added. Its questions are in the browser: mandalia open", t(&v["key"])),
        _ => println!("Done."),
    }
    Ok(0)
}
