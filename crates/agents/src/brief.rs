//! The one place a brief is rendered. The runner lays out what this returns, and
//! `mandalia agents --brief` prints it, so both say the same words.

use crate::{May, Role};
use domain::command::{BriefInputs, Stood};
use domain::output::{Criterion, Finding};
use serde_json::json;

/// The most of a project's notes a brief holds, in bytes.
const NOTES_MOST: usize = 2048;

/// What a runner reads from the project's code for a step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Read<'a> {
    /// The project's notes, already cut by [`cap_notes`].
    pub notes: Option<&'a str>,
    /// The change as a patch.
    pub diff: &'a [u8],
}

/// Everything a step finds under `/in`, apart from files earlier steps produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brief {
    /// `/in/brief.md`.
    pub text: String,
    /// Every other file, by name.
    pub files: Vec<(String, Vec<u8>)>,
}

/// The start of the notes that fits, and whether anything was cut.
pub fn cap_notes(notes: &str) -> (&str, bool) {
    if notes.len() <= NOTES_MOST {
        return (notes, false);
    }
    let end = (0..=NOTES_MOST)
        .rev()
        .find(|i| notes.is_char_boundary(*i))
        .unwrap_or(0);
    (&notes[..end], true)
}

pub fn brief(role: &Role, inputs: &BriefInputs, read: &Read<'_>) -> Result<Brief, String> {
    let task = inputs.artifact.is_some();
    let parts: Vec<&str> = [
        ("request", inputs.request_id.is_some()),
        ("rework", !inputs.previous_findings.is_empty()),
        ("conflict", inputs.conflict),
        ("change", !task),
        ("task", task),
        ("artifact", task),
        ("criteria", !inputs.criteria.is_empty()),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect();
    let values: Vec<(&str, String)> = role
        .vars
        .iter()
        .map(|name| (name.as_str(), value(name, role, inputs, read)))
        .collect();
    let borrowed: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let mut text = role.render(&parts, &borrowed)?;
    append(&mut text, role, inputs, read);
    let files = role
        .inputs
        .iter()
        .filter(|name| *name != "brief.md")
        .map(|name| Ok((name.clone(), file(name, inputs, read)?)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Brief { text, files })
}

/// What any role may be told beyond its own template.
fn append(text: &mut String, role: &Role, inputs: &BriefInputs, read: &Read<'_>) {
    let mut section = |title: &str, body: &str| {
        text.push_str(&format!("\n## {title}\n{body}\n"));
    };
    if !inputs.answers.is_empty() {
        let answers = inputs.answers.iter().map(|a| {
            format!("{} Answer: {}. {}", a.question, a.option, a.note)
                .trim_end()
                .to_string()
        });
        section("Answers from the person", &list(answers));
    }
    if !inputs.refused.is_empty() {
        let why = list(inputs.refused.iter().cloned());
        section(
            "Handed back",
            &format!("The last result was refused. Fix exactly this:\n{why}"),
        );
    }
    if let Some(notes) = read.notes
        && !role.vars.iter().any(|v| v == "project_notes")
    {
        section("Project notes", notes.trim_end());
    }
    // A step with no request, of a role whose template has no place for its instruction.
    let unplaced = inputs.request_id.is_none()
        && role.id != "intake"
        && !role.vars.iter().any(|v| v == "body");
    let step = inputs
        .step_brief
        .as_deref()
        .or_else(|| unplaced.then_some(inputs.body.as_str()));
    if let Some(step) = step.filter(|s| !s.is_empty()) {
        section("This step", step);
    }
    if !inputs.inputs.is_empty() && !role.vars.iter().any(|v| v == "documents") {
        section("Files from earlier steps", &documents(inputs));
    }
}

fn list(items: impl Iterator<Item = String>) -> String {
    let lines: Vec<String> = items.map(|i| format!("- {i}")).collect();
    if lines.is_empty() {
        "- none".to_string()
    } else {
        lines.join("\n")
    }
}

/// A "done means" line: its kind says who checks it (spec 06 section 4).
/// No step of a task runs a command or a test, so a task's line does not say one will.
fn criterion(one: &Criterion, builder: bool, task: bool) -> String {
    match one {
        Criterion::Command { run, says } if task => format!("[command] {run}: {says}"),
        Criterion::Test { selector, says, .. } if task => format!("[test] {selector}: {says}"),
        Criterion::Command { run, says } => {
            format!("[command] {run} (the factory runs this): {says}")
        }
        Criterion::Test {
            selector,
            says,
            fails_on,
        } => {
            let before = fails_on
                .as_ref()
                .map_or_else(|| "the base commit".to_string(), |c| format!("commit {c}"));
            let after = if builder { "yours" } else { "the change" };
            format!("[test] {selector} (must fail on {before} and pass on {after}): {says}")
        }
        Criterion::Artifact { name, shows } => format!("[artifact] {name}: {shows}"),
        Criterion::Judgement { text } => format!("[judgement] {text}"),
    }
}

fn numbered(lines: impl Iterator<Item = String>) -> String {
    let lines: Vec<String> = lines
        .enumerate()
        .map(|(i, line)| format!("{}. {line}", i + 1))
        .collect();
    if lines.is_empty() {
        "- none".to_string()
    } else {
        lines.join("\n")
    }
}

fn stood(inputs: &BriefInputs, index: usize) -> String {
    match inputs.criteria_results.get(index) {
        Some(Stood::Passed) => "passed".to_string(),
        Some(Stood::Failed(detail)) => format!("failed: {detail}"),
        Some(Stood::ForYouToJudge) | None => "for you to judge".to_string(),
    }
}

/// A finding with its proof, not only its claim.
fn finding(f: &Finding) -> String {
    let mut text = f.claim.clone();
    if let Some(file) = &f.file {
        let line = f.line.map(|l| format!(":{l}")).unwrap_or_default();
        text.push_str(&format!(" ({file}{line})"));
    }
    if !f.evidence.trim().is_empty() {
        let evidence = f.evidence.trim().replace('\n', "\n    ");
        text.push_str(&format!("\n  Evidence: {evidence}"));
    }
    text
}

fn documents(inputs: &BriefInputs) -> String {
    list(inputs.inputs.iter().map(|f| format!("/in/{}", f.name)))
}

/// The value of one slot of a brief.
fn value(name: &str, role: &Role, inputs: &BriefInputs, read: &Read<'_>) -> String {
    let text = |found: Option<String>| found.unwrap_or_default();
    let builder = role.id == "implement";
    let task = inputs.artifact.is_some();
    let line = |c| criterion(c, builder, task);
    match name {
        "project" => text(inputs.project.as_ref().map(ToString::to_string)),
        "request_id" => text(inputs.request_id.as_ref().map(ToString::to_string)),
        "title" => inputs.title.clone(),
        "body" => inputs.body.clone(),
        "branch" => text(inputs.request_id.as_ref().map(|t| format!("t/{t}"))),
        "base" => text(inputs.base.as_ref().map(ToString::to_string)),
        "head" => text(inputs.head.as_ref().map(ToString::to_string)),
        "criteria" => numbered(inputs.criteria.iter().map(line)),
        "criteria_results" => numbered(
            inputs
                .criteria
                .iter()
                .enumerate()
                .map(|(i, c)| format!("{} -> {}", line(c), stood(inputs, i))),
        ),
        "checks" => {
            let runs: Vec<&str> = inputs.checks.iter().map(|c| c.run.as_str()).collect();
            if runs.is_empty() {
                "none are set up.".to_string()
            } else {
                runs.join(", then ")
            }
        }
        "tasks" => named_tasks(role, inputs),
        "project_notes" => text(
            read.notes
                .map(|n| format!("- Project notes:\n{}\n", n.trim_end())),
        ),
        "previous_findings" => list(inputs.previous_findings.iter().map(finding)),
        "known_classes" => list(inputs.known_classes.iter().cloned()),
        "decided_by_tools" if inputs.decided_by_tools.is_empty() => "none".to_string(),
        "decided_by_tools" => inputs.decided_by_tools.join(", "),
        "artifact" => text(inputs.artifact.clone()),
        "documents" => documents(inputs),
        "failures" => inputs.failures.to_string(),
        _ => String::new(),
    }
}

/// Listing a named task with its command is all a named task is: the role may run it.
fn named_tasks(role: &Role, inputs: &BriefInputs) -> String {
    if inputs.tasks.is_empty() || !role.may.contains(&May::RunNamedTasks) {
        return String::new();
    }
    let mut text = "- Named tasks, you may run these:\n".to_string();
    for task in &inputs.tasks {
        text.push_str(&format!("  - {}: {}\n", task.id, task.run));
    }
    text
}

fn file(name: &str, inputs: &BriefInputs, read: &Read<'_>) -> Result<Vec<u8>, String> {
    let written = |e: serde_json::Error| format!("{name} could not be written: {e}");
    match name {
        "findings.json" => serde_json::to_vec_pretty(&inputs.previous_findings).map_err(written),
        "history.json" => serde_json::to_vec_pretty(&inputs.history).map_err(written),
        "project.json" => serde_json::to_vec_pretty(&json!({
            "checks": inputs.checks,
            "named_tasks": inputs.tasks,
            "open_requests": inputs.open_requests,
        }))
        .map_err(written),
        "request.md" => Ok(request(inputs).into_bytes()),
        "diff.patch" => Ok(read.diff.to_vec()),
        _ => Err(format!("there is nothing to put in {name}")),
    }
}

/// What the person typed, and on a second round what came back the first time.
fn request(inputs: &BriefInputs) -> String {
    match &inputs.draft {
        None => inputs.body.clone(),
        Some(draft) if draft.last_round.is_empty() => draft.text.clone(),
        Some(draft) => format!("{}\n\n## Last time\n{}\n", draft.text, draft.last_round),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roles;
    use domain::command::{
        Answered, BriefCheck, BriefTask, DraftInput, OpenRequest, OutputFile, Tried,
    };
    use domain::names::ENV_PREFIX;
    use domain::output::FindingKind;
    use domain::time::Money;
    use domain::types::{BlobHash, CommitSha, GateStage, ProjectId, TicketId};
    use std::path::Path;

    fn role(id: &str) -> Role {
        roles().unwrap().into_iter().find(|r| r.id == id).unwrap()
    }

    fn first() -> BriefInputs {
        BriefInputs {
            project: Some(ProjectId::parse("app").unwrap()),
            request_id: Some(TicketId::parse("APP-7").unwrap()),
            title: "Show the total".to_string(),
            body: "The basket page shows what everything costs.".to_string(),
            criteria: vec![
                Criterion::Command {
                    run: "npm test".to_string(),
                    says: "The tests pass.".to_string(),
                },
                Criterion::Test {
                    selector: "basket.total".to_string(),
                    says: "The total adds up.".to_string(),
                    fails_on: None,
                },
                Criterion::Artifact {
                    name: "basket.png".to_string(),
                    shows: "the total under the list".to_string(),
                },
                Criterion::Judgement {
                    text: "The words are easy to read.".to_string(),
                },
            ],
            base: Some(CommitSha::parse(&"a".repeat(40)).unwrap()),
            head: Some(CommitSha::parse(&"b".repeat(40)).unwrap()),
            checks: vec![
                BriefCheck {
                    id: "types".to_string(),
                    stage: GateStage::Fast,
                    run: "npm run types".to_string(),
                },
                BriefCheck {
                    id: "tests".to_string(),
                    stage: GateStage::Full,
                    run: "npm test".to_string(),
                },
            ],
            tasks: vec![BriefTask {
                id: "seed".to_string(),
                run: "npm run seed".to_string(),
            }],
            open_requests: vec![OpenRequest {
                id: TicketId::parse("APP-3").unwrap(),
                title: "Sort the basket".to_string(),
            }],
            ..BriefInputs::default()
        }
    }

    fn found() -> Finding {
        Finding {
            kind: FindingKind::Defect,
            blocking: true,
            file: Some("src/basket.ts".to_string()),
            line: Some(12),
            claim: "The total leaves out delivery.".to_string(),
            evidence: "npm test\n1 failed".to_string(),
            class: None,
        }
    }

    /// The variants a role can meet, each with what the runner read.
    fn variants(id: &str) -> Vec<(&'static str, BriefInputs)> {
        let mut plain = first();
        if id == "intake" || id == "onboard" {
            plain.request_id = None;
            plain.title.clear();
            plain.body.clear();
            plain.criteria.clear();
            plain.head = None;
        }
        if id == "intake" {
            plain.draft = Some(DraftInput {
                text: "I want to see the total.".to_string(),
                last_round: String::new(),
            });
        }
        if id == "perform" {
            plain.artifact = Some("report.md".to_string());
        }
        if id == "diagnose" {
            plain.failures = 3;
            plain.history = vec![Tried {
                step: "implement".to_string(),
                profile: None,
                outcome: None,
                refused: Vec::new(),
                checks: Vec::new(),
                findings: vec![found()],
                cost: Money::ZERO,
            }];
        }
        if id == "review" {
            plain.criteria_results = vec![
                Stood::Passed,
                Stood::Failed("1 failed".to_string()),
                Stood::ForYouToJudge,
                Stood::ForYouToJudge,
            ];
            plain.decided_by_tools = vec!["unused-import".to_string()];
        }
        let mut out = vec![("first", plain.clone())];
        let mut with = |name, change: &dyn Fn(&mut BriefInputs)| {
            let mut inputs = plain.clone();
            change(&mut inputs);
            out.push((name, inputs));
        };
        with("handed_back", &|i| {
            i.refused = vec!["`plain_summary` holds code".to_string()];
        });
        if ["implement", "review", "perform"].contains(&id) {
            with("rework", &|i| {
                i.previous_findings = vec![found()];
                i.answers = vec![Answered {
                    question: "Include delivery?".to_string(),
                    option: "Yes".to_string(),
                    note: String::new(),
                }];
            });
        }
        if id == "implement" {
            with("conflict", &|i| i.conflict = true);
        }
        if id == "review" {
            with("task_review", &|i| {
                i.artifact = Some("report.md".to_string());
                i.head = None;
                i.criteria_results = vec![Stood::ForYouToJudge; 4];
                i.inputs = vec![OutputFile {
                    name: "report.md".to_string(),
                    blob: BlobHash::of(b"report"),
                }];
            });
        }
        // Only a task worker runs a step of a pipeline, which has no request.
        if id == "perform" {
            with("pipeline_step", &|i| {
                i.request_id = None;
                i.title = "The step tidy".to_string();
                i.body = "Tidy the list of prices.".to_string();
                i.criteria.clear();
                i.artifact = None;
            });
        }
        out
    }

    fn shown(brief: &Brief) -> String {
        let mut text = brief.text.clone();
        for (name, content) in &brief.files {
            text.push_str(&format!(
                "\n===== /in/{name}\n{}\n",
                String::from_utf8_lossy(content)
            ));
        }
        text
    }

    #[test]
    fn every_role_and_variant_has_its_golden_brief() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/goldens/briefs");
        let update = std::env::var(format!("{ENV_PREFIX}UPDATE_GOLDEN")).is_ok();
        let read = Read {
            notes: Some("Prices are in cents.\n"),
            diff: b"+total\n",
        };
        for role in roles().unwrap() {
            for (variant, inputs) in variants(&role.id) {
                let made = shown(&brief(&role, &inputs, &read).unwrap());
                assert!(!made.contains("{{") && !made.contains("[["), "{made}");
                let path = folder.join(format!("{}.{variant}.md", role.id));
                if update {
                    std::fs::create_dir_all(&folder).unwrap();
                    std::fs::write(&path, &made).unwrap();
                }
                let kept = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                assert_eq!(made, kept.replace("\r\n", "\n"), "{}", path.display());
            }
        }
    }

    #[test]
    fn text_from_a_person_opens_no_slot_and_no_part() {
        let inputs = BriefInputs {
            body: "{{criteria}} [[conflict]]kept[[/conflict]]".to_string(),
            ..first()
        };
        let made = brief(&role("implement"), &inputs, &Read::default()).unwrap();
        assert!(made.text.contains(&inputs.body), "{}", made.text);
    }

    #[test]
    fn a_brief_says_nothing_untrue_about_who_checks_or_who_asked() {
        let mut inputs = first();
        inputs.answers = vec![Answered {
            question: "Include delivery?".to_string(),
            option: "Yes".to_string(),
            note: String::new(),
        }];
        // A reviewer asked nothing.
        let made = brief(&role("review"), &inputs, &Read::default()).unwrap();
        assert!(
            made.text.contains("## Answers from the person"),
            "{}",
            made.text
        );
        // No step of a task runs a command or a test.
        inputs.artifact = Some("report.md".to_string());
        for id in ["perform", "review"] {
            let made = brief(&role(id), &inputs, &Read::default()).unwrap();
            assert!(
                !made.text.contains("the factory runs this"),
                "{}",
                made.text
            );
            assert!(!made.text.contains("must fail on"), "{}", made.text);
        }
    }

    #[test]
    fn a_pipeline_step_has_no_empty_heading() {
        let inputs = BriefInputs {
            title: "The step tidy".to_string(),
            body: "Tidy the list of prices.".to_string(),
            ..BriefInputs::default()
        };
        let made = brief(&role("perform"), &inputs, &Read::default()).unwrap();
        for filler in ["## Produces", "## Done means", "- none"] {
            assert!(!made.text.contains(filler), "{filler}: {}", made.text);
        }
    }

    #[test]
    fn long_notes_are_cut_at_a_whole_letter() {
        assert_eq!(cap_notes("short"), ("short", false));
        let long = format!("a{}", "é".repeat(2000));
        let (kept, cut) = cap_notes(&long);
        assert!(cut && kept.len() == 2047, "{}", kept.len());
    }

    #[test]
    fn a_role_that_may_not_run_tasks_is_not_told_of_them() {
        let made = brief(&role("implement"), &first(), &Read::default()).unwrap();
        assert!(made.text.contains("seed: npm run seed"));
        let mut quiet = role("implement");
        quiet.may.clear();
        let made = brief(&quiet, &first(), &Read::default()).unwrap();
        assert!(!made.text.contains("npm run seed"));
    }
}
