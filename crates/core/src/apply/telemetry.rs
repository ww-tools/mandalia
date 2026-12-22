//! Input files that nobody opens (spec 09, input-opened telemetry): for the kernel's own
//! project one ticket is filed, elsewhere the figures only show it.

use super::tickets::create_ticket;
use crate::command::{NewKind, NewTicket};
use crate::model::attempt::Attempt;
use crate::model::event::{Actor, EventKind};
use crate::state::State;
use crate::time::Time;
use serde_json::json;

/// Files a ticket for each file this attempt was given and did not open, when the last
/// `unopened_after` attempts of its role that were given it did not open it either. An attempt
/// in which nothing was seen to be opened says nothing: its runtime may not show it.
pub(super) fn unopened(state: &mut State, ended: &Attempt, now: Time) {
    let Some(role) = ended.role else {
        return;
    };
    let own = state
        .project(&ended.project)
        .is_some_and(|p| p.kernel_project);
    if !own || ended.inputs_opened.is_empty() {
        return;
    }
    let needed = state.policy().unopened_after as usize;
    let mut unread: Vec<&String> = Vec::new();
    for name in &ended.inputs_offered {
        let seen: Vec<bool> = state
            .attempts()
            .values()
            .rev()
            .filter(|a| !a.is_live() && a.role == Some(role) && a.project == ended.project)
            .filter(|a| !a.inputs_opened.is_empty() && a.inputs_offered.contains(name))
            .take(needed)
            .map(|a| a.inputs_opened.contains(name))
            .collect();
        if seen.len() == needed && !seen.contains(&true) {
            unread.push(name);
        }
    }
    let role = format!("{role:?}").to_lowercase();
    for name in unread {
        let title = format!("No agent opens the file {name} given to the {role} step");
        let filed = state
            .tickets()
            .values()
            .any(|t| t.project == ended.project && t.title == title);
        if filed {
            continue;
        }
        let mut new = NewTicket::change(ended.project.clone(), &title, Vec::new());
        new.kind = NewKind::Task {
            review: false,
            artifact: "notes".to_string(),
        };
        new.body = format!(
            "The file /in/{name} was given to the last {needed} attempts of the {role} step and \
             none of them opened it. Say whether to stop giving it or to change the brief."
        );
        if let Ok(super::tickets::Created::New(id)) = create_ticket(state, new, now) {
            state.emit(
                &format!("ticket/{id}"),
                EventKind::DiscoveredFiled,
                json!({ "input": name }),
                Actor::Kernel,
                now,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brief::brief_of;
    use crate::command::{Command, Report};
    use crate::model::attempt::{Markers, NewAttempt, Outcome};
    use crate::sim::{World, agent_report};
    use crate::time::{Money, Span};
    use crate::types::{ProjectId, Role, RunId, RunnerId, StepId};

    /// An attempt of the builder that was given two files and opened one of them.
    fn end_one(w: &mut World, project: &ProjectId) {
        let id = w.state.meta_mut().counters.take_attempt();
        let mut a = Attempt::lease(NewAttempt {
            id,
            step: StepId::new(1),
            run: RunId::new(1),
            ticket: None,
            project: project.clone(),
            runner: RunnerId::parse("r1").unwrap(),
            account: None,
            profile: None,
            role: Some(Role::Implement),
            brief: String::new(),
            kernel_version: "test".into(),
            now: w.now,
            lease_ttl: Span::from_secs(1),
            hard_timeout: Span::from_secs(1),
            no_progress_timeout: Span::from_secs(1),
        });
        a.inputs_offered = vec!["brief.md".into(), "history.json".into()];
        a.inputs_opened = vec!["brief.md".into()];
        a.finish(w.now, Outcome::Ok).unwrap();
        w.state.put_attempt(id, a.clone());
        unopened(&mut w.state, &a, w.now);
    }

    fn world(kernel: bool) -> (World, ProjectId) {
        let mut w = World::new();
        let p = w.project("app", "APP", kernel);
        let mut policy = w.state.policy().clone();
        policy.unopened_after = 3;
        w.send(Command::SetPolicy(Box::new(policy)));
        (w, p)
    }

    #[test]
    fn a_file_nobody_opened_is_reported_once_for_the_kernel_project() {
        let (mut w, p) = world(true);
        end_one(&mut w, &p);
        end_one(&mut w, &p);
        assert!(w.state.tickets().is_empty());
        end_one(&mut w, &p);
        end_one(&mut w, &p);
        let titles: Vec<_> = w.state.tickets().values().map(|t| &t.title).collect();
        assert_eq!(
            titles,
            ["No agent opens the file history.json given to the implement step"]
        );
    }

    /// The builder's attempts, end to end: claimed, reported and recorded by the kernel.
    #[test]
    fn what_a_runner_reports_reaches_the_record_the_spend_row_and_the_ticket() {
        let (mut w, p) = world(true);
        let r = w.runner("r1", 8);
        for title in ["first thing", "second thing", "third thing"] {
            w.ticket(&p, title);
            let a = w.play_until(&r, "implement");
            let mut report = w.ok_report(&a.work, Money::ZERO);
            if let Report::Agent(rep) = &mut report {
                rep.inputs_offered = vec!["brief.md".into(), "history.json".into()];
                rep.inputs_opened = vec!["/in/brief.md".into()];
            }
            w.report(&r, a.attempt, report);
            let row = w.state.spend().iter().find(|s| s.attempt == a.attempt);
            assert_eq!(row.unwrap().brief, brief_of(Role::Implement));
            let kept = w.state.attempt(&a.attempt).unwrap();
            assert_eq!(kept.inputs_opened, ["brief.md"]);
            assert!(kept.cost_known);
        }
        let filed = w.state.tickets().values();
        let filed: Vec<_> = filed.filter(|t| t.title.contains("history.json")).collect();
        assert_eq!(filed.len(), 1);
    }

    #[test]
    fn only_an_attempt_that_ran_and_said_nothing_has_an_unknown_cost() {
        let (mut w, p) = world(false);
        let r = w.runner("r1", 8);
        w.ticket(&p, "lost");
        let never_started = w.next_work(&r);
        w.pass(Span::from_secs(3_600));
        w.send(Command::Tick);
        let lost = w.next_work(&r);
        w.heartbeat(&r, &[lost.attempt], &[(lost.attempt, Markers::default())]);
        w.pass(Span::from_secs(3_600));
        w.send(Command::Tick);
        let known = |id| w.state.attempt(&id).map(|a| (a.is_live(), a.cost_known));
        assert_eq!(known(never_started.attempt), Some((false, true)));
        assert_eq!(known(lost.attempt), Some((false, false)));
    }

    #[test]
    fn a_handed_back_result_is_marked_so_on_its_attempt_alone() {
        let (mut w, p) = world(false);
        let r = w.runner("r1", 8);
        w.ticket(&p, "silent");
        let mut marks = Vec::new();
        for _ in 0..2 {
            let a = w.next_work(&r);
            w.report(&r, a.attempt, agent_report(None, None));
            marks.push(w.state.attempt(&a.attempt).unwrap().handed_back);
        }
        assert_eq!(marks, [true, false]);
    }

    #[test]
    fn another_project_gets_no_ticket_for_an_unopened_file() {
        let (mut w, p) = world(false);
        for _ in 0..4 {
            end_one(&mut w, &p);
        }
        assert!(w.state.tickets().is_empty());
    }
}
