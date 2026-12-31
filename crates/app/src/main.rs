mod access;
mod api;
mod cli;
mod entry;
mod pass;
mod proxy;
mod server;

use anyhow::{Context, Result};
use engine::{Config, Engine};
use std::{path::PathBuf, process::ExitCode};

fn var(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.into())
}

fn config() -> Result<Config> {
    let name = var("MANDALIA_NAME", "mandalia");
    Ok(Config {
        claude_of: var("MANDALIA_CLAUDE_OF", &name),
        name,
        data: PathBuf::from(var("MANDALIA_DATA", "/data")),
        products: PathBuf::from(var("MANDALIA_PRODUCTS", "/products")),
        step_image: var("MANDALIA_STEP_IMAGE", "mandalia/step"),
        template: PathBuf::from(var("MANDALIA_TEMPLATE", "/opt/mandalia/template")),
        scripted: var("MANDALIA_SCRIPTED", "") == "1",
        port: var("MANDALIA_PORT", "7700").parse().context("MANDALIA_PORT is not a number")?,
    })
}

async fn serve() -> Result<()> {
    let config = config()?;
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let mut store = store::Store::open(&url).await;
    // The database may still be starting.
    for _ in 0..60 {
        if store.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        store = store::Store::open(&url).await;
    }
    let store = store?;
    let _only_one = store.lock().await?;
    let engine = Engine::new(store, config);
    engine.prepare().await?;
    engine.resume_update().await;
    tokio::spawn(pass::run(engine.clone()));
    // Before the pages are served, so that no product is asked for while it cannot be reached.
    if let Err(why) = engine.rejoin_products().await {
        eprintln!("the running products were not joined: {why:#}");
    }
    engine.resume_phone().await;
    let access = access::Access::load(&engine.config.data).await?;
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        r = engine.clone().run() => r,
        r = server::serve(engine.clone(), access) => r,
        // Steps go on in their own containers and are picked up again at the next start.
        _ = stop.recv() => Ok(()),
    }
}

/// Makes this installation's networks of these names, unless they are there. The installers and
/// tests/up.sh ask for the two it starts with, so that those get small ranges like all others.
async fn networks(parts: &[String]) -> Result<()> {
    let name = config()?.name;
    let docker = engine::docker::Docker { name: name.clone(), program: vec!["docker".into()] };
    let own = ["core".to_owned(), "out".to_owned()];
    for part in if parts.is_empty() { &own[..] } else { parts } {
        docker.network(&format!("{name}-{part}"), false, &[]).await?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("serve") => serve().await.map(|()| 0),
        // In the helper container of an update, which has no engine to talk to.
        Some("apply-update") => engine::update::apply(&args[1..]).await.map(|()| 0),
        Some("relay") => engine::relay::serve().await.map(|()| 0),
        // Run by the engine inside the relay's container, with the list on its input.
        Some("relay-list") => engine::relay::give(tokio::io::stdin()).await.map(|()| 0),
        Some("networks") => networks(&args[1..]).await.map(|()| 0),
        _ => cli::run(&args).await,
    };
    match r {
        Ok(code) => ExitCode::from(code),
        Err(why) => {
            eprintln!("{why:#}");
            ExitCode::from(1)
        }
    }
}

// Last in the file: the check of the size stops counting a file at this line.
#[cfg(test)]
mod pass_tests;
#[cfg(test)]
mod phone_tests;
