//! Reads what a role wrote to `/out/result.json` into the domain's result types
//! (`domain::output`), where their rules live.

use crate::ResultKind;
use domain::output::AgentOutput;

/// Reads what a role wrote to `/out/result.json`. A result that does not have
/// the role's shape, or breaks one of its rules, is refused with every reason,
/// which the kernel hands back to the agent once before counting a failure.
pub fn parse(kind: ResultKind, json: &str) -> Result<AgentOutput, Vec<String>> {
    let shape = |e: serde_json::Error| vec![format!("not a {} result: {e}", kind.as_str())];
    let result = match kind {
        ResultKind::Intake => AgentOutput::Intake(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Onboard => AgentOutput::Onboard(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Implement => AgentOutput::Implement(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Review => AgentOutput::Review(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Diagnose => AgentOutput::Diagnose(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Perform => AgentOutput::Perform(serde_json::from_str(json).map_err(shape)?),
    };
    let problems = result.problems();
    if problems.is_empty() {
        Ok(result)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::output::{
        AgentClaim, CheckKind, Criterion, DiagnoseOutput, Discovered, DraftRequest, Evidence,
        Finding, FindingKind, ImplementOutput, IntakeOutput, OnboardOutput, PerformOutput,
        ProposedCheck, Question, ReviewOutput,
    };
    use domain::types::{CommitSha, GateStage, Profile};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    use serde::Serialize;
    use std::cell::Cell;

    #[test]
    fn a_draft_without_anything_the_factory_can_run_is_refused() {
        let json = r#"{"outcome":"draft","requests":[{"title":"Make it nicer",
            "plain_summary":"It looks nicer.","body":"Improve the look.",
            "criteria":[{"kind":"judgement","text":"It looks nicer."}],"effort":"small"}]}"#;
        let problems = parse(ResultKind::Intake, json).unwrap_err();
        assert!(problems[0].contains("a command or a test"), "{problems:?}");
    }

    #[test]
    fn a_draft_may_only_wait_for_an_earlier_request() {
        let json = r#"{"outcome":"draft","requests":[{"title":"A","plain_summary":"A.",
            "body":"A","criteria":[{"kind":"command","run":"true","says":"It runs."}],
            "effort":"small","after":[0]}]}"#;
        let problems = parse(ResultKind::Intake, json).unwrap_err();
        assert!(problems[0].contains("earlier request"), "{problems:?}");
    }

    #[test]
    fn text_for_a_person_may_not_hold_code() {
        let json = r#"{"outcome":"done","summary":"Did it.",
            "plain_summary":"Run `pnpm dev` to see it."}"#;
        let problems = parse(ResultKind::Implement, json).unwrap_err();
        assert!(problems[0].contains("plain words"), "{problems:?}");
    }

    #[test]
    fn a_blocked_result_must_ask_and_an_unknown_field_is_refused() {
        let blocked = r#"{"outcome":"blocked","summary":"Cannot continue."}"#;
        assert!(parse(ResultKind::Implement, blocked).is_err());
        let extra = r#"{"outcome":"failed","summary":"x","mood":"sorry"}"#;
        let problems = parse(ResultKind::Implement, extra).unwrap_err();
        assert!(
            problems[0].contains("not a implement result"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_diagnosis_is_exactly_one_action() {
        let two = r#"{"action":"cancel","why":"Not needed.","what":"also this"}"#;
        assert!(parse(ResultKind::Diagnose, two).is_err());
        let none = r#"{"why":"Not needed."}"#;
        assert!(parse(ResultKind::Diagnose, none).is_err());
        let one_child = r#"{"action":"split","why":"Too big.","children":[{"title":"A",
            "plain_summary":"A.","body":"A","criteria":[{"kind":"command","run":"true",
            "says":"It runs."}],"effort":"small"}]}"#;
        assert!(parse(ResultKind::Diagnose, one_child).is_err());
    }

    #[test]
    fn a_proposed_image_needs_a_version_and_a_task_names_plain_files() {
        let image = r#"{"image":"node","checks":[],"notes":"No checks found."}"#;
        assert!(parse(ResultKind::Onboard, image).is_err());
        let path = r#"{"outcome":"done","summary":"s","plain_summary":"p",
            "artifacts":["../secrets.txt"]}"#;
        assert!(parse(ResultKind::Perform, path).is_err());
    }

    // Results of every shape, mostly well made and now and then broken in one place, so
    // that the parser accepts many and refuses many.

    fn text() -> impl Strategy<Value = String> {
        prop_oneof![
            60 => "[A-Za-z][a-z .]{0,20}",
            1 => Just(String::new()),
            1 => Just("  ".to_string()),
            1 => Just("Run `it`.".to_string()),
            1 => Just("~~~\nx\n~~~".to_string()),
            1 => Just("x".repeat(81)),
            1 => Just("x".repeat(401)),
        ]
    }

    fn name() -> impl Strategy<Value = String> {
        prop_oneof![
            20 => "[a-z]{1,8}(\\.md)?",
            1 => Just("a/b".to_string()),
            1 => Just(".env".to_string()),
            1 => Just("a\\b".to_string()),
            1 => Just(String::new()),
        ]
    }

    fn few<S: Strategy>(item: S, most: usize) -> impl Strategy<Value = Vec<S::Value>> {
        proptest::collection::vec(item, 0..=most)
    }

    fn criterion() -> impl Strategy<Value = Criterion> {
        prop_oneof![
            4 => (text(), text()).prop_map(|(run, says)| Criterion::Command { run, says }),
            2 => (text(), text(), any::<bool>()).prop_map(|(selector, says, at)| {
                Criterion::Test { selector, says, fails_on: at.then(CommitSha::zero) }
            }),
            1 => (name(), text()).prop_map(|(name, shows)| Criterion::Artifact { name, shows }),
            1 => text().prop_map(|text| Criterion::Judgement { text }),
        ]
    }

    fn question() -> impl Strategy<Value = Question> {
        (
            text(),
            few(text(), 4),
            0..3_usize,
            any::<bool>(),
            few(text(), 2),
        )
            .prop_map(
                |(text, options, recommended, reversible, effects)| Question {
                    text,
                    options,
                    recommended,
                    reversible,
                    effects,
                },
            )
    }

    fn request() -> impl Strategy<Value = DraftRequest> {
        (
            text(),
            text(),
            text(),
            few(criterion(), 3),
            few(0..3_usize, 1),
        )
            .prop_map(
                |(title, plain_summary, body, criteria, after)| DraftRequest {
                    title,
                    plain_summary,
                    body,
                    criteria,
                    profile: Profile::Small,
                    after,
                },
            )
    }

    fn claim() -> impl Strategy<Value = AgentClaim> {
        prop_oneof![
            Just(AgentClaim::Done),
            Just(AgentClaim::Blocked),
            Just(AgentClaim::Failed),
        ]
    }

    fn finding() -> impl Strategy<Value = Finding> {
        let class = prop_oneof![
            8 => Just(None),
            4 => "[a-z0-9]{1,8}(-[a-z0-9]{1,8}){0,3}".prop_map(Some),
            1 => "[A-Za-z _-]{0,50}".prop_map(Some),
        ];
        let at = (
            proptest::option::of(name()),
            proptest::option::of(0..99_u32),
        );
        (any::<bool>(), at, text(), text(), class).prop_map(
            |(blocking, (file, line), claim, evidence, class)| Finding {
                kind: FindingKind::Defect,
                blocking,
                file,
                line,
                claim,
                evidence,
                class,
            },
        )
    }

    fn check() -> impl Strategy<Value = ProposedCheck> {
        let id = prop_oneof![12 => "[a-z]{1,6}", 1 => "[A-Z _]{0,4}"];
        let stage = prop_oneof![
            12 => Just(GateStage::Fast),
            1 => Just(GateStage::Merge),
        ];
        (id, stage, text(), text()).prop_map(|(id, stage, run, what)| ProposedCheck {
            id,
            stage,
            run,
            what,
            kind: CheckKind::Tests,
        })
    }

    fn json(value: &impl Serialize) -> String {
        serde_json::to_string(value).unwrap()
    }

    fn result() -> impl Strategy<Value = (ResultKind, String)> {
        let found = || {
            few(
                (text(), text()).prop_map(|(title, body)| Discovered {
                    kind: domain::output::WorkKind::Change,
                    title,
                    body,
                }),
                1,
            )
        };
        let intake = prop_oneof![
            few(request(), 10).prop_map(|requests| IntakeOutput::Draft { requests }),
            few(question(), 5).prop_map(|questions| IntakeOutput::Ask { questions }),
        ];
        let image = prop_oneof![8 => Just("a:1"), 1 => Just("a")];
        let onboard = (image, few(text(), 2), few(check(), 3), text()).prop_map(
            |(image, setup, checks, notes)| OnboardOutput {
                image: image.to_string(),
                setup,
                checks,
                notes,
            },
        );
        let evidence = few(
            text().prop_map(|claim| Evidence {
                claim,
                command: String::new(),
                output: String::new(),
            }),
            2,
        );
        let implement = (
            claim(),
            text(),
            text(),
            evidence,
            few(question(), 2),
            found(),
        )
            .prop_map(
                |(claim, summary, plain_summary, evidence, questions, discovered)| {
                    ImplementOutput {
                        claim,
                        summary,
                        plain_summary,
                        evidence,
                        questions,
                        discovered,
                    }
                },
            );
        let perform = (
            claim(),
            text(),
            text(),
            few(name(), 2),
            few(question(), 2),
            found(),
        )
            .prop_map(
                |(claim, summary, plain_summary, artifacts, questions, discovered)| PerformOutput {
                    claim,
                    summary,
                    plain_summary,
                    artifacts,
                    questions,
                    discovered,
                },
            );
        let diagnose = prop_oneof![
            (text(), text(), few(criterion(), 3)).prop_map(|(why, body, criteria)| {
                DiagnoseOutput::Rewrite {
                    why,
                    body,
                    criteria,
                    effort: None,
                }
            }),
            (text(), few(request(), 3))
                .prop_map(|(why, children)| DiagnoseOutput::Split { why, children }),
            text().prop_map(|what| DiagnoseOutput::Environment { what }),
            text().prop_map(|why| DiagnoseOutput::Cancel { why }),
            (text(), question()).prop_map(|(why, question)| DiagnoseOutput::Park { why, question }),
        ];
        prop_oneof![
            intake.prop_map(|r| (ResultKind::Intake, json(&r))),
            onboard.prop_map(|r| (ResultKind::Onboard, json(&r))),
            implement.prop_map(|r| (ResultKind::Implement, json(&r))),
            few(finding(), 3)
                .prop_map(|findings| (ResultKind::Review, json(&ReviewOutput { findings }))),
            diagnose.prop_map(|r| (ResultKind::Diagnose, json(&r))),
            perform.prop_map(|r| (ResultKind::Perform, json(&r))),
        ]
    }

    // The rules of 12-agents.md section 4, written a second time and apart from the code
    // that enforces them.

    fn said(text: &str) -> bool {
        !text.trim().is_empty()
    }

    fn readable(text: &str) -> bool {
        said(text) && text.chars().count() <= 400 && !text.contains('`') && !text.contains("~~~")
    }

    fn plain_file(name: &str) -> bool {
        said(name) && !name.starts_with('.') && !name.contains('/') && !name.contains('\\')
    }

    fn sound_criteria(all: &[Criterion]) -> bool {
        let runs = all
            .iter()
            .any(|c| matches!(c, Criterion::Command { .. } | Criterion::Test { .. }));
        runs && all.iter().all(|c| match c {
            Criterion::Command { run, says } => said(run) && readable(says),
            Criterion::Test { selector, says, .. } => said(selector) && readable(says),
            Criterion::Artifact { name, shows } => plain_file(name) && readable(shows),
            Criterion::Judgement { text } => readable(text),
        })
    }

    fn sound_draft(all: &[DraftRequest], least: usize) -> bool {
        (least..=8).contains(&all.len())
            && all.iter().enumerate().all(|(i, r)| {
                said(&r.title)
                    && r.title.chars().count() <= 80
                    && readable(&r.plain_summary)
                    && said(&r.body)
                    && sound_criteria(&r.criteria)
                    && r.after.iter().all(|&a| a < i)
            })
    }

    fn sound_question(q: &Question) -> bool {
        let distinct: std::collections::BTreeSet<&String> = q.options.iter().collect();
        readable(&q.text)
            && q.options.len() >= 2
            && distinct.len() == q.options.len()
            && q.options.iter().all(|o| readable(o))
            && q.recommended < q.options.len()
            && (q.effects.is_empty() || q.effects.len() == q.options.len())
            && q.effects.iter().all(|e| readable(e))
    }

    fn sound_work(claim: AgentClaim, plain: &str, asked: &[Question]) -> bool {
        asked.len() <= 4
            && asked.iter().all(sound_question)
            && (claim != AgentClaim::Blocked || !asked.is_empty())
            && (readable(plain) || (claim != AgentClaim::Done && plain.is_empty()))
    }

    fn sound(result: &AgentOutput) -> bool {
        match result {
            AgentOutput::Intake(IntakeOutput::Draft { requests }) => {
                sound_draft(requests, 1)
                    && requests.iter().flat_map(|r| &r.criteria).all(|c| {
                        !matches!(
                            c,
                            Criterion::Test {
                                fails_on: Some(_),
                                ..
                            }
                        )
                    })
            }
            AgentOutput::Intake(IntakeOutput::Ask { questions }) => {
                (1..=4).contains(&questions.len()) && questions.iter().all(sound_question)
            }
            AgentOutput::Onboard(o) => {
                let ids: std::collections::BTreeSet<&String> =
                    o.checks.iter().map(|c| &c.id).collect();
                o.image.contains([':', '@'])
                    && o.setup.iter().all(|c| said(c))
                    && ids.len() == o.checks.len()
                    && o.checks.iter().all(|c| {
                        said(&c.id)
                            && c.id
                                .bytes()
                                .all(|b| b"abcdefghijklmnopqrstuvwxyz0123456789-".contains(&b))
                            && c.stage != GateStage::Merge
                            && said(&c.run)
                            && readable(&c.what)
                    })
                    && (!o.checks.is_empty() || readable(&o.notes))
            }
            AgentOutput::Implement(o) => {
                said(&o.summary)
                    && sound_work(o.claim, &o.plain_summary, &o.questions)
                    && o.evidence.iter().all(|e| said(&e.claim))
                    && o.discovered.iter().all(|d| said(&d.title) && said(&d.body))
            }
            AgentOutput::Review(o) => o.findings.iter().all(|f| {
                let slug = f.class.as_ref().is_none_or(|c| {
                    c.len() <= 40
                        && !c.starts_with('-')
                        && !c.ends_with('-')
                        && !c.contains("--")
                        && said(c)
                        && c.bytes()
                            .all(|b| b"abcdefghijklmnopqrstuvwxyz0123456789-".contains(&b))
                });
                said(&f.claim) && (f.line.is_none() || f.file.is_some()) && slug
            }),
            AgentOutput::Diagnose(DiagnoseOutput::Rewrite {
                why,
                body,
                criteria,
                effort: _,
            }) => readable(why) && said(body) && sound_criteria(criteria),
            AgentOutput::Diagnose(DiagnoseOutput::Split { why, children }) => {
                readable(why) && sound_draft(children, 2)
            }
            AgentOutput::Diagnose(DiagnoseOutput::Environment { what }) => readable(what),
            AgentOutput::Diagnose(DiagnoseOutput::Cancel { why }) => readable(why),
            AgentOutput::Diagnose(DiagnoseOutput::Park { why, question }) => {
                readable(why) && sound_question(question)
            }
            AgentOutput::Perform(o) => {
                said(&o.summary)
                    && sound_work(o.claim, &o.plain_summary, &o.questions)
                    && (o.claim != AgentClaim::Done || !o.artifacts.is_empty())
                    && o.artifacts.iter().all(|a| plain_file(a))
                    && o.discovered.iter().all(|d| said(&d.title) && said(&d.body))
            }
        }
    }

    #[test]
    fn g3_whatever_the_parser_accepts_keeps_every_rule() {
        let accepted: [Cell<u32>; 6] = Default::default();
        let refused: [Cell<u32>; 6] = Default::default();
        // Few drafts pass every rule (about one in fifty), so this many cases keep each count far
        // from its floor whatever the random seed.
        let mut runner = TestRunner::new(Config::with_cases(24_000));
        runner
            .run(&result(), |(kind, text)| {
                let at = ResultKind::ALL.iter().position(|k| *k == kind).unwrap();
                match parse(kind, &text) {
                    Ok(out) => {
                        prop_assert!(sound(&out), "accepted: {text}");
                        accepted[at].set(accepted[at].get() + 1);
                    }
                    Err(reasons) => {
                        prop_assert!(!reasons.is_empty());
                        // Every generated result has the right shape: a rule refused it.
                        prop_assert!(!reasons[0].starts_with("not a "), "{reasons:?}");
                        refused[at].set(refused[at].get() + 1);
                    }
                }
                Ok(())
            })
            .unwrap();
        for (at, kind) in ResultKind::ALL.iter().enumerate() {
            let (yes, no) = (accepted[at].get(), refused[at].get());
            assert!(
                yes > 20 && no > 20,
                "{kind:?}: {yes} accepted, {no} refused"
            );
        }
    }

    proptest! {
        #![proptest_config(Config::with_cases(2000))]

        #[test]
        fn fuzz_agent_results(
            bytes in proptest::collection::vec(any::<u8>(), 0..400),
            at in any::<prop::sample::Index>(),
            cut in 0..40_usize,
        ) {
            let examples = [
                include_str!("../examples/intake.json"),
                include_str!("../examples/onboard.json"),
                include_str!("../examples/implement.json"),
                include_str!("../examples/review.json"),
                include_str!("../examples/diagnose.json"),
                include_str!("../examples/perform.json"),
            ];
            let noise = String::from_utf8_lossy(&bytes);
            for (kind, example) in ResultKind::ALL.into_iter().zip(examples) {
                let _ = parse(kind, &noise);
                // A real result with a stretch of it replaced reaches further in.
                let mut torn = example.as_bytes().to_vec();
                let from = at.index(torn.len());
                let to = torn.len().min(from + cut);
                torn.splice(from..to, bytes.iter().take(cut).copied());
                let _ = parse(kind, &String::from_utf8_lossy(&torn));
            }
        }
    }

    #[test]
    fn the_recorded_planner_and_setup_answers_are_accepted() {
        let planner = [
            include_str!("../examples/recorded/intake.clear.json"),
            include_str!("../examples/recorded/intake.vague.json"),
            include_str!("../examples/recorded/intake.oversized.json"),
            include_str!("../examples/recorded/intake.duplicate.json"),
        ];
        let setup = [
            include_str!("../examples/recorded/onboard.tests.json"),
            include_str!("../examples/recorded/onboard.no_tests.json"),
            include_str!("../examples/recorded/onboard.missing_tool.json"),
        ];
        for text in planner {
            parse(ResultKind::Intake, text).unwrap();
        }
        for text in setup {
            parse(ResultKind::Onboard, text).unwrap();
        }
    }
}
