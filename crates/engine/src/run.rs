//! Running programs: always with a time limit, never through a shell.
use anyhow::{Context, Result, bail};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

pub struct Out {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run(program: &str, args: &[&str], limit: Duration) -> Result<Out> {
    run_with(program, args, &[], limit).await
}

pub async fn run_with(program: &str, args: &[&str], env: &[(&str, &str)], limit: Duration) -> Result<Out> {
    go(program, args, env, None, limit).await
}

/// As `run`, with something to read on its standard input.
pub async fn run_on(program: &str, args: &[&str], input: &str, limit: Duration) -> Result<Out> {
    go(program, args, &[], Some(input), limit).await
}

async fn go(program: &str, args: &[&str], env: &[(&str, &str)], input: Option<&str>, limit: Duration) -> Result<Out> {
    let mut c = Command::new(program);
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    c.args(args).envs(env.iter().copied()).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = c.spawn().with_context(|| format!("{program} could not be started"))?;
    let feed = child.stdin.take();
    let (mut o, mut e) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let work = async {
        let (mut a, mut b) = (vec![], vec![]);
        let say = async {
            // Closed afterwards. One that stopped early says why itself.
            if let (Some(mut to), Some(input)) = (feed, input) {
                let _ = to.write_all(input.as_bytes()).await;
            }
        };
        let ((), x, y) = tokio::join!(say, o.read_to_end(&mut a), e.read_to_end(&mut b));
        x?;
        y?;
        let s = child.wait().await?;
        anyhow::Ok(Out { ok: s.success(), code: s.code(), stdout: String::from_utf8_lossy(&a).into_owned(), stderr: String::from_utf8_lossy(&b).into_owned() })
    };
    match tokio::time::timeout(limit, work).await {
        Ok(r) => r,
        Err(_) => bail!("{program} {} took longer than {} seconds", args.first().unwrap_or(&""), limit.as_secs()),
    }
}

/// The last part of a text, cut at a character.
pub fn tail(s: &str, max: usize) -> &str {
    let mut at = s.len().saturating_sub(max);
    while !s.is_char_boundary(at) {
        at += 1;
    }
    &s[at..]
}
