//! `mandalia replay`: the recorded steps of a data folder played again from the start, to
//! show where a problem was decided. It reads the records, so the engine must be stopped.

use crate::args::Args;
use crate::failure::Failure;
use crate::kernel::ADDRESS_FILE;
use crate::output::out;
use crate::plain::clean;
use domain::policy::Policy;
use domain::state::State;
use domain::types::{IncidentId, sha256_hex};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use store::{Layout, Options, ReplayRow, Store};

const PAGE: usize = 1_000;
/// Steps shown before the one that decided.
const BEFORE: usize = 5;

enum Wanted {
    Incident(IncidentId),
    Ticks(u64, u64),
}

fn wanted(text: &str) -> Result<Wanted, Failure> {
    if let Some((from, to)) = text.split_once("..") {
        let number = |t: &str| {
            t.parse::<u64>()
                .map_err(|_| Failure::from("a range of ticks is written like 10..20"))
        };
        return Ok(Wanted::Ticks(number(from)?, number(to)?));
    }
    IncidentId::parse(text)
        .map(Wanted::Incident)
        .map_err(|_| Failure::from("name an incident (like i-1) or a range like 10..20"))
}

fn records(data: &Path) -> Result<(State, Vec<ReplayRow>), Failure> {
    if !Layout::new(data).db_file.is_file() {
        return Err(Failure::refused("This data folder holds no records."));
    }
    let store = Store::open(data, Options::default()).map_err(|e| {
        let hint = if matches!(e, store::StoreError::Locked) {
            " Stop it first: mandalia stop"
        } else {
            ""
        };
        Failure::refused(format!("{}{hint}", e.plain()))
    })?;
    // The records are held here now, so an address left behind must not be taken for a
    // running engine.
    let _ = std::fs::remove_file(data.join(ADDRESS_FILE));
    let live = store.load().map_err(|e| Failure::from(e.plain()))?;
    let mut rows = Vec::new();
    let mut after = None;
    loop {
        let page = store
            .replay_rows(0, u64::MAX, after, PAGE)
            .map_err(|e| Failure::from(e.plain()))?;
        rows.extend(page.items);
        match page.next {
            Some(next) => after = Some(next),
            None => return Ok((live, rows)),
        }
    }
}

/// The name of a recorded input: the step of the regular check, or what was asked.
fn name(row: &ReplayRow) -> String {
    let input: Value = serde_json::from_str(&row.input).unwrap_or_default();
    if let Some(phase) = input["phase"].as_str() {
        return format!("check: {phase}");
    }
    let command = &input["command"];
    let name = command
        .as_str()
        .map(str::to_string)
        .or_else(|| command.as_object().and_then(|c| c.keys().next().cloned()));
    name.map_or_else(|| "a note".to_string(), |n| n.replace('_', " "))
}

fn step_line(number: usize, row: &ReplayRow) -> String {
    format!(
        "  step {number}  tick {}  {}  {}",
        row.tick,
        row.at.to_rfc3339(),
        name(row)
    )
}

/// Plays one recorded input on a state.
fn play(state: State, row: &ReplayRow, number: usize) -> Result<State, Failure> {
    engine::replay(state, std::slice::from_ref(row)).map_err(|_| {
        Failure::refused(format!(
            "The recorded steps stop agreeing at step {number}, so they cannot be played."
        ))
    })
}

/// The whole record played, with the number of the step after which each incident first
/// existed.
struct Played {
    end: State,
    opened: Vec<(IncidentId, usize)>,
}

fn play_all(rows: &[ReplayRow]) -> Result<Played, Failure> {
    let mut state = State::new(Policy::default());
    let mut opened: Vec<(IncidentId, usize)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        state = play(state, row, index + 1)?;
        for id in state.incidents().values().map(|i| i.id) {
            if !opened.iter().any(|(known, _)| *known == id) {
                opened.push((id, index + 1));
            }
        }
    }
    Ok(Played { end: state, opened })
}

fn fingerprint_of(state: &State, id: IncidentId) -> Option<(String, String)> {
    state
        .incidents()
        .values()
        .find(|i| i.id == id)
        .map(|i| (i.fingerprint.clone(), i.summary.clone()))
}

fn show_incident(
    id: IncidentId,
    live: &State,
    rows: &[ReplayRow],
    played: &Played,
) -> Result<String, Failure> {
    let Some((fingerprint, summary)) = fingerprint_of(live, id) else {
        return Err(Failure::refused("There is no such problem."));
    };
    let again = fingerprint_of(&played.end, id).filter(|(f, _)| *f == fingerprint);
    let decided = played.opened.iter().find(|(i, _)| *i == id);
    let (Some(_), Some((_, step))) = (again, decided) else {
        return Err(Failure::refused(format!(
            "Playing the record again did not give problem {id}."
        )));
    };
    out(clean(&format!(
        "Reproduced {id} ({fingerprint}): {summary}"
    )));
    out(format!("It was decided at step {step} of {}:", rows.len()));
    for number in step.saturating_sub(BEFORE).max(1)..=*step {
        if let Some(row) = rows.get(number - 1) {
            out(step_line(number, row));
        }
    }
    Ok(fingerprint)
}

fn show_ticks(from: u64, to: u64, rows: &[ReplayRow], played: &Played) -> Result<String, Failure> {
    let mut first = None;
    for (index, row) in rows.iter().enumerate() {
        if row.tick < from || row.tick > to {
            continue;
        }
        let number = index + 1;
        out(step_line(number, row));
        for (id, _) in played.opened.iter().filter(|(_, at)| *at == number) {
            if let Some((fingerprint, summary)) = fingerprint_of(&played.end, *id) {
                out(clean(&format!(
                    "    opened {id} ({fingerprint}): {summary}"
                )));
                first.get_or_insert(fingerprint);
            }
        }
    }
    Ok(first.unwrap_or_default())
}

/// A scenario file in the form the simulation kit's replay test reads.
fn save(
    folder: &Path,
    incident: &str,
    rows: &[ReplayRow],
    end: &State,
) -> Result<PathBuf, Failure> {
    let slug: String = incident
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let digest = sha256_hex(serde_json::to_string(end).unwrap_or_default().as_bytes());
    let name = format!("replayed-{slug}-{}", &digest[..8]);
    let recorded: Vec<Value> = rows
        .iter()
        .map(|r| json!({ "tick": r.tick, "at": r.at.millis(), "input": r.input }))
        .collect();
    let scenario = json!({
        "name": name,
        "what": format!("A recorded run that shows the problem {incident}."),
        "incident": incident,
        "rows": recorded,
        "digest": digest,
    });
    let unsaved = || Failure::from("the scenario file could not be written");
    let text = serde_json::to_string_pretty(&scenario).map_err(|_| unsaved())?;
    std::fs::create_dir_all(folder).map_err(|_| unsaved())?;
    let path = folder.join(format!("{name}.json"));
    std::fs::write(&path, format!("{text}\n")).map_err(|_| unsaved())?;
    Ok(path)
}

pub(crate) fn replay(mut args: Args, data: &Path) -> Result<u8, Failure> {
    let folder = args.option("--save")?.map(PathBuf::from);
    if args.list.len() != 1 {
        return Err("name one incident or one range of ticks. See: mandalia help replay".into());
    }
    let wanted = wanted(&args.list[0])?;
    let (live, rows) = records(data)?;
    // Old steps are dropped from the record; without the first one there is no place to start.
    if rows.first().is_none_or(|r| r.tick != 0) {
        return Err(Failure::refused(
            "The record no longer reaches back to the start, so it cannot be played again.",
        ));
    }
    let played = play_all(&rows)?;
    let incident = match wanted {
        Wanted::Incident(id) => show_incident(id, &live, &rows, &played)?,
        Wanted::Ticks(from, to) => show_ticks(from, to, &rows, &played)?,
    };
    if let Some(folder) = folder {
        if incident.is_empty() {
            return Err(Failure::refused(
                "A scenario is about a problem, and none was decided in that range.",
            ));
        }
        let path = save(&folder, &incident, &rows, &played.end)?;
        out(format!("Saved {}", path.display()));
        out("The file holds the words of your requests; read it before you share it.");
    }
    Ok(0)
}
