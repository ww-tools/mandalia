//! Reading what a step wrote: the agent's result, test reports and coverage reports. All of
//! it is written by code this program does not control.

use agents::results::AgentResult;
use domain::output::AgentOutput;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The kernel's own copy of an accepted result.
pub(crate) fn agent_output(result: &AgentResult) -> Result<AgentOutput, String> {
    let (role, value) = match result {
        AgentResult::Intake(r) => ("intake", serde_json::to_value(r)),
        AgentResult::Onboard(r) => ("onboard", serde_json::to_value(r)),
        AgentResult::Implement(r) => ("implement", serde_json::to_value(r)),
        AgentResult::Review(r) => ("review", serde_json::to_value(r)),
        AgentResult::Diagnose(r) => ("diagnose", serde_json::to_value(r)),
        AgentResult::Perform(r) => ("perform", serde_json::to_value(r)),
    };
    let mut value = value.map_err(|e| e.to_string())?;
    // Two words differ between the two copies of the shapes.
    if matches!(role, "implement" | "perform") {
        rename(&mut value, "outcome", "claim");
    }
    for list in ["requests", "children"] {
        if let Some(Value::Array(items)) = value.get_mut(list) {
            for item in items {
                rename(item, "effort", "profile");
            }
        }
    }
    serde_json::from_value(json!({ "role": role, "result": value }))
        .map_err(|e| format!("the result could not be passed on: {e}"))
}

fn rename(value: &mut Value, from: &str, to: &str) {
    if let Value::Object(map) = value
        && let Some(found) = map.remove(from)
    {
        map.insert(to.to_string(), found);
    }
}

/// One test of a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case {
    pub class: String,
    pub name: String,
    pub file: String,
    pub failed: bool,
    pub skipped: bool,
}

impl Case {
    pub(crate) fn full(&self) -> String {
        if self.class.is_empty() {
            self.name.clone()
        } else {
            format!("{}::{}", self.class, self.name)
        }
    }

    /// True when the test lives in that file.
    pub(crate) fn is_in(&self, path: &str) -> bool {
        if !self.file.is_empty() {
            let file = self.file.trim_start_matches("./");
            return file == path || file.ends_with(&format!("/{path}"));
        }
        let stem = path.rsplit('/').next().unwrap_or(path);
        let stem = stem.split('.').next().unwrap_or(stem);
        !stem.is_empty()
            && self
                .class
                .split(['.', ':', '/', '\\'])
                .any(|part| part == stem)
    }

    pub fn matches(&self, selector: &str) -> bool {
        self.name == selector
            || self.full() == selector
            || self.full().ends_with(&format!("::{selector}"))
            || (!self.file.is_empty() && self.is_in(selector))
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The attributes of a tag's inside.
fn attributes(mut text: &str) -> BTreeMap<&str, String> {
    let mut found = BTreeMap::new();
    while let Some(at) = text.find('=') {
        let name = text[..at].split_whitespace().last().unwrap_or_default();
        let rest = text[at + 1..].trim_start();
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            text = rest;
            continue;
        };
        let Some(end) = rest[1..].find(quote) else {
            break;
        };
        found.insert(name, unescape(&rest[1..=end]));
        text = &rest[end + 2..];
    }
    found
}

/// The tests of a report in the common XML test format. Anything that is not understood is
/// passed over.
pub(crate) fn junit(text: &str) -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    let mut open = false;
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        // Text in comments and raw blocks is not markup.
        if let Some(end) = [("!--", "-->"), ("![CDATA[", "]]>")]
            .iter()
            .find(|(from, _)| rest.starts_with(from))
            .map(|(_, to)| rest.find(to).map_or(rest.len(), |at| at + to.len()))
        {
            rest = &rest[end..];
            continue;
        }
        let Some(end) = tag_end(rest) else {
            break;
        };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|p| !p.is_empty());
        match name.unwrap_or_default() {
            "testcase" if !tag.starts_with('/') => {
                let at = attributes(tag);
                let get = |name| at.get(name).cloned().unwrap_or_default();
                cases.push(Case {
                    class: get("classname"),
                    name: get("name"),
                    file: get("file"),
                    failed: false,
                    skipped: false,
                });
                open = !tag.ends_with('/');
            }
            "testcase" => open = false,
            "failure" | "error" if open => cases.iter_mut().rev().take(1).for_each(|c| {
                c.failed = true;
            }),
            "skipped" if open => cases.iter_mut().rev().take(1).for_each(|c| {
                c.skipped = true;
            }),
            _ => {}
        }
    }
    cases
}

/// Where a tag closes: the first `>` that is not inside quotes.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => return Some(at),
            None => {}
        }
    }
    None
}

/// True for a path that holds tests, by the usual ways of naming them.
pub(crate) fn is_test_file(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let file = parts.pop().unwrap_or_default();
    if parts
        .iter()
        .any(|p| matches!(*p, "tests" | "test" | "__tests__" | "spec"))
    {
        return true;
    }
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.starts_with("test_")
        || ["_test", "_spec", ".test", ".spec", "Test", "Tests"]
            .iter()
            .any(|end| stem.ends_with(end))
}

/// The lines a patch adds, by file.
pub(crate) fn added_lines(patch: &str) -> BTreeMap<String, BTreeSet<u32>> {
    let mut found: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    let mut file: Option<String> = None;
    let mut line = 0_u32;
    let mut in_hunk = false;
    for text in patch.lines() {
        if text.starts_with("diff --git ") {
            (file, in_hunk) = (None, false);
        } else if let Some(path) = text.strip_prefix("+++ b/").filter(|_| !in_hunk) {
            file = Some(path.trim_end_matches('\t').to_string());
        } else if let Some(hunk) = text.strip_prefix("@@ ") {
            let after = hunk.split(' ').find_map(|p| p.strip_prefix('+'));
            line = after
                .and_then(|a| a.split(',').next()?.parse().ok())
                .unwrap_or(0);
            in_hunk = true;
        } else if in_hunk {
            if text.starts_with('+') {
                if let Some(file) = &file {
                    found.entry(file.clone()).or_default().insert(line);
                }
                line = line.saturating_add(1);
            } else if text.starts_with(' ') {
                line = line.saturating_add(1);
            }
        }
    }
    found
}

/// The percent of the added lines that a coverage report (lcov) says were run, among those
/// it measures. `None` when it measures none of them.
pub(crate) fn coverage(lcov: &str, added: &BTreeMap<String, BTreeSet<u32>>) -> Option<u32> {
    let (mut measured, mut run) = (0_u64, 0_u64);
    let mut lines: Option<&BTreeSet<u32>> = None;
    for text in lcov.lines() {
        if let Some(path) = text.strip_prefix("SF:") {
            lines = added
                .iter()
                .find(|(file, _)| path == *file || path.ends_with(&format!("/{file}")))
                .map(|(_, l)| l);
        } else if let (Some(data), Some(lines)) = (text.strip_prefix("DA:"), lines) {
            let mut parts = data.split(',');
            let at = parts.next().and_then(|p| p.parse::<u32>().ok());
            let hits = parts.next().and_then(|p| p.parse::<u64>().ok());
            if let (Some(at), Some(hits)) = (at, hits)
                && lines.contains(&at)
            {
                measured += 1;
                run += u64::from(hits > 0);
            }
        }
    }
    (measured > 0).then(|| u32::try_from(run * 100 / measured).unwrap_or(100))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agents::ResultKind;
    use proptest::prelude::*;

    #[test]
    fn every_roles_result_becomes_the_kernels_copy() {
        let examples = [
            (
                ResultKind::Intake,
                include_str!("../../agents/examples/intake.json"),
            ),
            (
                ResultKind::Onboard,
                include_str!("../../agents/examples/onboard.json"),
            ),
            (
                ResultKind::Implement,
                include_str!("../../agents/examples/implement.json"),
            ),
            (
                ResultKind::Review,
                include_str!("../../agents/examples/review.json"),
            ),
            (
                ResultKind::Diagnose,
                include_str!("../../agents/examples/diagnose.json"),
            ),
            (
                ResultKind::Perform,
                include_str!("../../agents/examples/perform.json"),
            ),
        ];
        for (kind, text) in examples {
            let parsed = agents::results::parse(kind, text).unwrap();
            let out = agent_output(&parsed).unwrap();
            assert_eq!(
                out.role(),
                match kind {
                    ResultKind::Intake => domain::types::Role::Intake,
                    ResultKind::Onboard => domain::types::Role::Onboard,
                    ResultKind::Implement => domain::types::Role::Implement,
                    ResultKind::Review => domain::types::Role::Review,
                    ResultKind::Diagnose => domain::types::Role::Diagnose,
                    ResultKind::Perform => domain::types::Role::Perform,
                }
            );
        }
        let split = r#"{"action":"split","why":"Too big.","children":[
            {"title":"a","plain_summary":"a","body":"a","effort":"small",
             "criteria":[{"kind":"command","run":"true","says":"ok"}]},
            {"title":"b","plain_summary":"b","body":"b","effort":"large","after":[0],
             "criteria":[{"kind":"test","selector":"t","says":"ok"}]}]}"#;
        let parsed = agents::results::parse(ResultKind::Diagnose, split).unwrap();
        agent_output(&parsed).unwrap();
    }

    const REPORT: &str = r#"<?xml version="1.0"?><testsuites><testsuite name="s">
        <testcase classname="math" name="adds &amp; sums" file="tests/math.sh"/>
        <testcase classname="math" name="breaks"><failure message="a > b">no</failure></testcase>
        <!-- <testcase name="not one"/> -->
        <testcase name="later"><skipped/></testcase></testsuite></testsuites>"#;

    #[test]
    fn a_test_report_reads() {
        let cases = junit(REPORT);
        let seen: Vec<(String, bool, bool)> = cases
            .iter()
            .map(|c| (c.full(), c.failed, c.skipped))
            .collect();
        assert_eq!(
            seen,
            [
                ("math::adds & sums".to_string(), false, false),
                ("math::breaks".to_string(), true, false),
                ("later".to_string(), false, true),
            ]
        );
        assert!(cases[0].is_in("tests/math.sh") && !cases[0].is_in("tests/other.sh"));
        assert!(cases[1].is_in("src/math.rs") && cases[1].matches("breaks"));
    }

    #[test]
    fn test_files_are_known_by_their_names() {
        for yes in [
            "tests/a.rs",
            "src/a_test.go",
            "web/a.spec.ts",
            "test_a.py",
            "FooTest.java",
        ] {
            assert!(is_test_file(yes), "{yes}");
        }
        for no in ["src/a.rs", "contest.py", "latest.md"] {
            assert!(!is_test_file(no), "{no}");
        }
    }

    #[test]
    fn coverage_counts_only_the_added_lines() {
        let patch =
            "diff --git a/x.py b/x.py\n--- a/x.py\n+++ b/x.py\n@@ -1,1 +1,3 @@\n a\n+b\n+c\n";
        let added = added_lines(patch);
        assert_eq!(added["x.py"], BTreeSet::from([2, 3]));
        let lcov = "SF:/workspace/x.py\nDA:1,0\nDA:2,4\nDA:3,0\nend_of_record\n";
        assert_eq!(coverage(lcov, &added), Some(50));
        assert_eq!(coverage("SF:y\nDA:1,1\n", &added), None);
    }

    proptest! {
        #[test]
        fn fuzz_step_reports(text in "[<>/a-z=\"' !\\[\\]\\-+@0-9,:\n]{0,300}") {
            let _ = junit(&text);
            let _ = coverage(&text, &added_lines(&text));
            let _ = added_lines(&format!("+++ b/a\n@@ -1 +4294967295 @@\n+x\n+{text}"));
        }
    }
}
