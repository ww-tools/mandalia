//! `./check` is the single definition of green (spec 07 section 1): it starts
//! every named stage. Run here with a stand-in `docker` that only records.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Records each call; a `run` whose words hold `$FAIL` fails.
const DOCKER: &str = r#"#!/bin/sh
echo "$*" >> "$CALLS"
if [ -n "${FAIL:-}" ] && [ "$1" = run ]; then
  case "$*" in *"$FAIL"*) echo "stand-in failure"; exit 1 ;; esac
fi
"#;

const FAST: [(&str, &str); 4] = [
    ("rust-fetch", "sh /src/build/check.sh fetch"),
    ("interface-fetch", "npm ci"),
    ("rust", "sh /src/build/check.sh fast"),
    ("interface-check", "npm run check"),
];
const FULL: [(&str, &str); 8] = [
    ("rust-fetch", "sh /src/build/check.sh fetch"),
    ("interface-fetch", "npm ci"),
    ("browser-image", "image inspect"),
    ("rust", "sh /src/build/check.sh full"),
    ("interface-check", "npm run check"),
    ("audit", "node audit.mjs"),
    ("end-to-end", "sh /src/build/check.sh e2e"),
    ("browser", "playwright test"),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `./check` with the stand-in: did it pass, what it said, what it asked of docker.
fn check(name: &str, args: &[&str], fail: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("xtask-stages-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let docker = dir.join("docker");
    fs::write(&docker, DOCKER).unwrap();
    fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let out = Command::new("sh")
        .arg(root().join("check"))
        .args(args)
        .env("PATH", format!("{}:{path}", dir.display()))
        .env("CALLS", dir.join("calls"))
        .env("FAIL", fail)
        .output()
        .unwrap();
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), said, calls)
}

#[test]
fn check_starts_every_named_stage() {
    for (mode, args, stages) in [
        ("fast", &["--fast"][..], &FAST[..]),
        ("full", &[][..], &FULL[..]),
    ] {
        let (passed, said, calls) = check(mode, args, "");
        assert!(passed, "{said}");
        for (stage, call) in stages {
            assert!(
                said.contains(&format!("== {stage}: passed")),
                "{stage}: {said}"
            );
            assert!(calls.contains(call), "{stage}: {calls}");
        }
        if mode == "fast" {
            assert!(!calls.contains("check.sh e2e") && !calls.contains("playwright"));
            assert!(said.contains("Not run with --fast: "), "{said}");
        }
    }
}

#[test]
fn a_failed_stage_is_named_last_and_what_did_not_run_with_it() {
    let (passed, said, calls) = check("failing", &[], "npm run check");
    assert!(!passed);
    assert!(said.contains("stand-in failure"), "{said}");
    assert_eq!(
        said.lines().last(),
        Some("check FAILED: interface-check. Not run: audit end-to-end browser.")
    );
    assert!(!calls.contains("check.sh e2e"), "{calls}");
}

/// There is no `PowerShell` here, so its script is read: it hands on to the same stages.
#[test]
fn check_ps1_starts_the_same_stages() {
    let script = fs::read_to_string(root().join("check.ps1")).unwrap();
    let lines: Vec<&str> = script.lines().map(str::trim).collect();
    assert!(lines.contains(&r#"& $sh "$src/build/stages.sh" $mode"#));
    assert!(script.contains("$mode = if ($Fast) { 'fast' } else { 'full' }"));
}
