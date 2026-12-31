#[cfg(test)]
mod tests {
    //! The scripts of this repository's own check, run with stand-ins for npm and Docker,
    //! and what its images copy.
    //! All are read when a test runs: the engine's image compiles the tests without them.
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::{env, fs};

    fn repository() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn folder(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        dir
    }

    /// Written by another process: a program this one still holds open for writing,
    /// in a child another test has just started, cannot be run.
    fn stand_in(dir: &Path, name: &str, script: &str) {
        let made = Command::new("sh").args(["-c", r#"printf '#!/bin/sh\n%s\n' "$1" > "$2" && chmod +x "$2""#, "sh"]).arg(script).arg(dir.join("bin").join(name)).status().unwrap();
        assert!(made.success());
    }

    /// Runs `sh` in `cwd`, with the stand-ins of `dir` found first.
    fn sh(dir: &Path, cwd: &Path, args: &[&str]) -> Output {
        let mut path = vec![dir.join("bin")];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap()));
        Command::new("sh").args(args).current_dir(cwd).env("PATH", env::join_paths(path).unwrap()).env("CALLS", dir.join("calls")).stdin(Stdio::null()).output().unwrap()
    }

    fn calls(dir: &Path) -> Vec<String> {
        let text = fs::read_to_string(dir.join("calls")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// The Rust files below `dir`.
    fn sources(dir: &Path) -> Vec<PathBuf> {
        let below = |p: PathBuf| if p.is_dir() { sources(&p) } else { vec![p] };
        fs::read_dir(dir).unwrap().flat_map(|e| below(e.unwrap().path())).filter(|p| p.extension().is_some_and(|x| x == "rs")).collect()
    }

    /// The files outside crates/ that are built into the program, as paths from the repository.
    /// Without `tests`, a file is read only up to its tests.
    fn built_in(tests: bool) -> BTreeSet<String> {
        let root = repository().canonicalize().unwrap();
        let mut found = BTreeSet::new();
        for source in sources(&root.join("crates")) {
            let text = fs::read_to_string(&source).unwrap();
            let code: Vec<&str> = text.lines().take_while(|l| tests || !l.starts_with("#[cfg(test)]")).filter(|l| !l.trim_start().starts_with("//")).collect();
            let code = code.join("\n");
            for name in ["include_str", "include_bytes"] {
                for after in code.split(&format!("{name}!(")).skip(1) {
                    let written = after.trim_start().strip_prefix('"').and_then(|a| a.split_once('"'));
                    let (path, _) = written.unwrap_or_else(|| panic!("{}: write the path of {name}! as plain text", source.display()));
                    let file = source.parent().unwrap().join(path).canonicalize().unwrap();
                    let file = file.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
                    if !file.starts_with("crates/") {
                        found.insert(file);
                    }
                }
            }
        }
        found
    }

    /// Whether the stage of this Dockerfile that runs cargo has `file` in its place.
    fn copies(dockerfile: &str, file: &str) -> bool {
        let stage = dockerfile.split("\nFROM ").find(|s| s.contains("cargo build ") || s.contains("cargo clippy ")).unwrap();
        stage.lines().filter_map(|l| l.strip_prefix("COPY ")).filter(|l| !l.contains("--from=")).any(|line| {
            let mut from: Vec<&str> = line.split_whitespace().filter(|w| !w.starts_with("--")).collect();
            let to = from.pop().unwrap().trim_start_matches("./");
            let folder = to.trim_end_matches('/');
            let folder = if folder.is_empty() || folder == "." { String::new() } else { format!("{folder}/") };
            let into_folder = to.is_empty() || to == "." || to.ends_with('/');
            from.iter().any(|source| match file.strip_prefix(&format!("{}/", source.trim_end_matches('/'))) {
                Some(below) => format!("{folder}{below}") == file,
                None if *source != file => false,
                None if into_folder => format!("{folder}{}", file.rsplit('/').next().unwrap()) == file,
                None => to == file,
            })
        })
    }

    #[test]
    fn the_images_copy_every_file_that_is_built_in() {
        // The step image builds the tests too, the engine's image only the program.
        for (image, tests) in [("images/step-rust.Dockerfile", true), ("images/engine.Dockerfile", false)] {
            let dockerfile = fs::read_to_string(repository().join(image)).unwrap();
            let files = built_in(tests);
            let missing: Vec<&String> = files.iter().filter(|f| !copies(&dockerfile, f)).collect();
            assert!(!files.is_empty() && missing.is_empty(), "{image} does not copy {missing:?}, which Rust code reads");
        }
    }

    #[test]
    fn packages_are_fetched_only_when_the_list_changed() {
        let dir = folder("fill");
        let script = repository().join("web/scripts/fill-modules.sh");
        fs::copy(script, dir.join("fill-modules.sh")).unwrap();
        let npm = r#"echo "$*" >> "$CALLS""#;
        stand_in(&dir, "npm", npm);
        let lock = |text: &str| fs::write(dir.join("package-lock.json"), text).unwrap();
        let fill = || sh(&dir, &dir, &["fill-modules.sh"]).status.success();

        lock("one");
        assert!(fill());
        assert_eq!(calls(&dir), ["ci --no-audit --no-fund"]);
        assert!(fill());
        assert_eq!(calls(&dir).len(), 1);
        lock("two");
        assert!(fill());
        assert_eq!(calls(&dir).len(), 2);

        stand_in(&dir, "npm", &format!("{npm}\nexit 1"));
        lock("three");
        assert!(!fill());
        assert_eq!(calls(&dir).len(), 3);
        // Even back at the list that was fetched last: the failed run left the folder unknown.
        lock("two");
        assert!(!fill());
        assert_eq!(calls(&dir).len(), 4);
        stand_in(&dir, "npm", npm);
        assert!(fill());
        assert_eq!(calls(&dir).len(), 5);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_checks_fetch_packages_before_they_use_them() {
        let dir = folder("check");
        for file in ["check", "cargo.sh"] {
            fs::copy(repository().join(file), dir.join(file)).unwrap();
        }
        // The filling takes a moment, so a stage that does not wait for it is written down first.
        let docker = |end: &str| {
            let script = format!(
                r#"case "$*" in *fill-modules.sh*) sleep 1; echo "$*" >> "$CALLS"; {end};; esac
echo "$*" >> "$CALLS""#
            );
            stand_in(&dir, "docker", &script);
        };
        let check = || {
            let _ = fs::remove_file(dir.join("calls"));
            sh(&dir, &dir, &["check", "--fast"])
        };
        let at = |end: &str| calls(&dir).iter().position(|c| c.ends_with(end));

        docker("exit 0");
        check();
        let filled = at("node:26-trixie-slim sh scripts/fill-modules.sh").unwrap();
        assert!(filled < at("npm run lint").unwrap());
        assert!(filled < at("npm test").unwrap());

        docker("echo no-such-package; exit 1");
        let out = check();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(!out.status.success());
        assert!(said.contains("FAIL  packages"), "{said}");
        assert_eq!(said.matches("no-such-package").count(), 1, "{said}");
        assert!(at("sh scripts/fill-modules.sh").is_some());
        assert_eq!(at("npm run lint"), None);
        assert_eq!(at("npm test"), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_scenario_runs_in_exactly_one_group() {
        let read = |file: &str| fs::read_to_string(repository().join(file)).unwrap();
        let (check, scenarios) = (read("check"), read("tests/scenarios.mjs"));
        let titles: Vec<&str> = scenarios.lines().filter_map(|l| l.strip_prefix("  async \"")?.split_once("\"()").map(|t| t.0)).collect();
        // The words of each group: what stands in quotes on its line.
        let groups: Vec<Vec<&str>> = check.lines().filter(|l| l.trim_start().starts_with("stage scenarios-")).map(|l| l.split('"').skip(1).step_by(2).collect()).collect();
        assert!(!titles.is_empty() && !groups.is_empty());
        let wrong: Vec<_> = titles.iter().map(|t| (t, groups.iter().filter(|g| g.iter().any(|w| t.contains(w))).count())).filter(|(_, n)| *n != 1).collect();
        assert!(wrong.is_empty(), "scenarios, and in how many groups of check each is: {wrong:?}");
        let idle: Vec<_> = groups.iter().flatten().filter(|w| !titles.iter().any(|t| t.contains(**w))).collect();
        assert!(idle.is_empty(), "words in check that match no scenario: {idle:?}");
    }

    /// The real runner with one scenario, against a stand-in for mandalia with an open ticket, a plan being
    /// written, a hunt and a pause that ends some looks after the ticket is closed.
    #[test]
    fn a_failed_scenario_leaves_nothing_open_and_one_that_passes_is_left_alone() {
        let script = r#"
            const { createServer } = await import("node:http");
            const { spawn } = await import("node:child_process");
            const works = process.argv[1] === "works";
            const settings = {}, calls = [];
            let [open, planning, hunt, pause] = [true, true, true, 3];
            const server = createServer(async (q, r) => {
              let text = "";
              for await (const part of q) text += part;
              const at = `${q.method} ${q.url.replace("/api/v1", "")}`;
              const say = (v, status = 200) => r.writeHead(status).end(JSON.stringify(v));
              if (at === "PATCH /settings") return works ? say(Object.assign(settings, JSON.parse(text))) : say({ message: "broken" }, 500);
              if (at === "GET /state") {
                if (!open && pause) pause--;
                return say({ settings, paused_until: pause ? "soon" : null, products: [{ key: "TST", plan_id: 7, plan_state: planning ? "planning" : null, hunting: hunt }] });
              }
              if (at === "GET /tickets") return say([{ key: "TST-1", status: "done" }, { key: "TST-2", status: open ? "in_progress" : "done" }]);
              calls.push(`${at} ${text}`.trim());
              if (at === "POST /tickets/bulk") open = false;
              if (at === "POST /plans/7/cancel") planning = false;
              if (at === "DELETE /products/TST/hunt" && !hunt) return say({ code: "not_hunting", message: "none" }, 409);
              if (at === "DELETE /products/TST/hunt") hunt = false;
              say({ failed: [] });
            });
            await new Promise((done) => server.listen(0, "127.0.0.1", done));
            const run = spawn(process.execPath, ["tests/scenarios.mjs", server.address().port, "token", "theme of Petal"], { stdio: ["ignore", "inherit", "inherit"] });
            const code = await new Promise((done) => run.on("close", done));
            console.log(JSON.stringify({ code, pause, calls: [...new Set(calls)] }));
            server.close();"#;
        let run = |how: &str| {
            let o = Command::new("node").args(["--input-type=module", "-e", script, how]).current_dir(repository()).output().unwrap();
            format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
        };
        let failed = run("fails");
        assert!(failed.starts_with("FAIL  every theme of Petal is saved\n      PATCH /settings: 500 broken\n{"), "{failed}");
        let calls = r#"["POST /tickets/bulk {\"tickets\":[\"TST-2\"],\"move\":\"done\"}","POST /plans/7/cancel {}","DELETE /products/TST/hunt"]"#;
        assert!(failed.contains(&format!(r#"{{"code":1,"pause":0,"calls":{calls}}}"#)), "{failed}");
        let passed = run("works");
        assert!(passed.starts_with("ok    every theme") && passed.contains(r#"{"code":0,"pause":3,"calls":[]}"#), "{passed}");
    }

    #[test]
    fn leftover_conflict_markers_fail_the_check() {
        let dir = folder("markers");
        for file in ["check", "cargo.sh"] {
            fs::copy(repository().join(file), dir.join(file)).unwrap();
        }
        for program in ["docker", "cargo", "npm", "npx"] {
            stand_in(&dir, program, "exit 0");
        }
        let git = |args: &[&str]| {
            let made = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).current_dir(&dir).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        };
        let commit = || {
            git(&["add", "-A"]);
            git(&["commit", "-qm", "work"]);
        };
        let write = |file: &str, text: &str| fs::write(dir.join(file), text).unwrap();
        // The other stages fail in this bare folder, so only what is said about this one counts.
        // In all three forms of the check.
        let check = |result: &str, named: &[&str]| {
            for args in [&["check", "--fast"][..], &["check", "--sealed"], &["check"]] {
                let out = sh(&dir, &dir, args);
                let said = String::from_utf8_lossy(&out.stdout);
                for part in [result].iter().chain(named) {
                    assert!(said.contains(part), "{args:?} does not say {part}: {said}");
                }
            }
        };

        // Not a repository: the search cannot look, which is not a pass.
        check("FAIL  markers", &[]);

        let [ours, base, middle, theirs] = ["<", "|", "=", ">"].map(|c| c.repeat(7));
        // Lines that only look alike, a picture and an ignored folder.
        git(&["init", "-q"]);
        write(".gitignore", "node_modules\n");
        write("alike.md", &format!("{middle}=\n{middle} title\n {ours}\n{ours}<\n{theirs}text\n"));
        write("picture.png", &format!("\0\n{middle}\n"));
        fs::create_dir(dir.join("node_modules")).unwrap();
        write("node_modules/theirs.md", &format!("{middle}\n"));
        commit();
        check("ok    markers", &[]);

        write("merged.md", &format!("{ours} HEAD\none\n{base}\r\n{middle}\ntwo\n{theirs} other\r\n"));
        let lines = ["merged.md:1:", "merged.md:3:", "merged.md:4:", "merged.md:6:"];
        check("FAIL  markers", &lines);
        commit();
        check("FAIL  markers", &lines);

        // Each marker is enough by itself, with either line ending and at the end of a file.
        for marker in [&ours, &base, &middle, &theirs] {
            for end in ["", "\n", "\r\n"] {
                write("merged.md", &format!("text\n{marker}{end}"));
                check("FAIL  markers", &["merged.md:2:"]);
            }
        }

        fs::remove_file(dir.join("merged.md")).unwrap();
        check("ok    markers", &[]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sealed_check_that_passed_is_not_run_again_on_the_same_files() {
        let dir = folder("again");
        for sub in ["tools", "web/src", "crates/a/src"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        fs::copy(repository().join("check"), dir.join("check")).unwrap();
        for file in ["tools/database-tests.sh", "web/src/a.ts", "crates/a/src/a.rs"] {
            fs::write(dir.join(file), "true\n").unwrap();
        }
        // What the stand-ins write down is no file of the repository.
        fs::write(dir.join(".gitignore"), "calls\nbin\n").unwrap();
        stand_in(&dir, "cargo", r#"[ "$1" != metadata ] || echo '{"packages":[]}'"#);
        stand_in(&dir, "npm", r#"echo "$*" >> "$CALLS""#);
        stand_in(&dir, "npx", "exit 0");
        assert!(sh(&dir, &dir, &["-c", "git init -q"]).status.success());
        // Each run that goes through the stages adds the same calls of npm.
        let check = || {
            let out = sh(&dir, &dir, &["check", "--sealed"]);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            calls(&dir).len()
        };
        let once = check();
        assert!(once > 0);
        assert_eq!(check(), once);
        fs::write(dir.join("web/src/a.ts"), "changed\n").unwrap();
        assert_eq!(check(), 2 * once);
        fs::remove_dir_all(dir).unwrap();
    }

    /// A folder with the script of the database tests and nothing of a repository.
    fn database(name: &str) -> PathBuf {
        let dir = folder(name);
        fs::create_dir_all(dir.join("tools")).unwrap();
        for file in ["check", "cargo.sh", "tools/database-tests.sh"] {
            fs::copy(repository().join(file), dir.join(file)).unwrap();
        }
        dir
    }

    const PASSED: &str = "echo 'test result: ok. 3 passed; 0 failed'";

    #[test]
    fn the_database_container_is_removed_on_every_way_out() {
        let dir = database("database-docker");
        // `server` is what starting PostgreSQL does, `tests` what cargo's container does.
        let docker = |server: &str, tests: &str| {
            let script = format!(
                r#"echo "$*" >> "$CALLS"
case "$*" in
"run -d "*) {server};;
"run --rm "*" test --workspace -- --ignored") for a; do case $a in TEST_OLD_MIGRATIONS=/src/*) cat "${{a#*/src/}}"/* >> "$CALLS";; esac; done; {tests};;
esac"#
            );
            stand_in(&dir, "docker", &script);
        };
        let run = |args: &[&str]| {
            let _ = fs::remove_file(dir.join("calls"));
            let out = sh(&dir, &dir, args);
            let left: Vec<_> = fs::read_dir(&dir).unwrap().filter_map(|e| e.unwrap().file_name().into_string().ok()).filter(|n| n.starts_with(".database-tests")).collect();
            assert!(left.is_empty(), "{left:?}");
            (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
        };
        // The one container that was asked for is removed, with its volume.
        let removed = || {
            let calls = calls(&dir);
            let made = calls.iter().find(|c| c.starts_with("run -d ")).unwrap();
            let name = made.split_whitespace().nth(3).unwrap();
            assert!(made.contains(&format!("--label mandalia.name={name} ")), "{made}");
            assert_eq!(calls.last().unwrap(), &format!("rm -f -v {name}"), "{calls:?}");
        };
        let script = ["tools/database-tests.sh"];

        docker("exit 0", PASSED);
        let (ok, said) = run(&script);
        assert!(ok && said.contains("Left out"), "{said}");
        removed();
        // The check shows what was left out although the stage passes.
        let (_, said) = run(&["check", "--fast"]);
        assert!(said.contains("ok    database") && said.contains("\nLeft out"), "{said}");

        for (server, tests, why) in
            [("exit 1", PASSED, "PostgreSQL cannot start"), ("exit 0", "exit 101", "The database tests failed."), ("exit 0", "echo 'test result: ok. 0 passed; 0 failed'", "No database test ran.")]
        {
            docker(server, tests);
            let (ok, said) = run(&script);
            assert!(!ok && said.contains(why), "{said}");
            removed();
        }

        // With a release in the history, its migrations are handed over and not today's.
        let git = |args: &[&str]| {
            let made = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).current_dir(&dir).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        };
        fs::create_dir_all(dir.join("crates/store/migrations")).unwrap();
        let migration = |text: &str| fs::write(dir.join("crates/store/migrations/0001_a.sql"), text).unwrap();
        git(&["init", "-q", "-b", "main"]);
        for (text, subject) in [("released\n", "Version 1.2.3"), ("changed\n", "Version of the list changed")] {
            migration(text);
            git(&["add", "crates"]);
            git(&["commit", "-qm", subject]);
        }
        docker("exit 0", PASSED);
        let (ok, said) = run(&script);
        assert!(ok && !said.contains("Left out"), "{said}");
        assert!(calls(&dir).iter().any(|c| c == "released") && !calls(&dir).iter().any(|c| c == "changed"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_sealed_database_is_stopped_and_removed_and_never_a_real_one() {
        let dir = database("database-sealed");
        let native = dir.join("web/node_modules/@embedded-postgres/linux-x64/native");
        fs::create_dir_all(native.join("bin")).unwrap();
        fs::create_dir_all(dir.join("temp")).unwrap();
        stand_in(&native, "initdb", r#"mkdir "$2""#);
        stand_in(&native, "pg_ctl", r#"for last; do :; done; echo "$last" >> "$CALLS"; [ "$last" != start ] || touch "$2/postmaster.pid""#);
        let run = |tests: &str| {
            let _ = fs::remove_file(dir.join("calls"));
            stand_in(&dir, "cargo", &format!(r#"echo "real=$DATABASE_URL at=${{TEST_DATABASE_URL##*@}}" >> "$CALLS"; {tests}"#));
            let out = sh(&dir, &dir, &["-c", r#"DATABASE_URL=postgres://real TMPDIR="$PWD/temp" sh tools/database-tests.sh --sealed"#]);
            assert_eq!(fs::read_dir(dir.join("temp")).unwrap().count(), 0);
            let calls = calls(&dir);
            assert!(calls[1].starts_with("real= at=127.0.0.1:"), "{calls:?}");
            assert_eq!((calls[0].as_str(), calls[2].as_str()), ("start", "stop"), "{calls:?}");
            out.status.success()
        };
        assert!(run(PASSED));
        assert!(!run("exit 101"));
        assert!(!run("echo 'test result: ok. 0 passed'"));
        // Neither a folder that cannot be made nor a server that does not start is passed over.
        for program in ["initdb", "pg_ctl"] {
            stand_in(&native, program, "exit 1");
            let out = sh(&dir, &dir, &["-c", r#"TMPDIR="$PWD/temp" sh tools/database-tests.sh --sealed"#]);
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(!out.status.success() && said.contains("PostgreSQL cannot start"), "{said}");
            assert_eq!(fs::read_dir(dir.join("temp")).unwrap().count(), 0);
            stand_in(&native, "initdb", r#"mkdir "$2""#);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_own_copy_of_a_shared_part_fails_the_check() {
        let dir = folder("drift");
        let at = dir.to_str().unwrap().replace('\\', "/");
        // The step's script, with its folders moved into one of this test.
        let mut script = fs::read_to_string(repository().join("images/step/check.mjs")).unwrap();
        for from in ["/workspace", "/in/", "/out/", "/tmp/data"] {
            for quote in ['"', '\u{60}'] {
                script = script.replace(&format!("{quote}{from}"), &format!("{quote}{at}{from}"));
            }
        }
        fs::write(dir.join("check.mjs"), script).unwrap();
        fs::copy(repository().join("images/step/finder.mjs"), dir.join("finder.mjs")).unwrap();
        for d in ["workspace/vendor/petal/design", "workspace/src", "in", "out"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        // Stands in for Petal's finder: the shared part is Button.
        let finder = r#"import { existsSync } from "node:fs";
if (existsSync("src/Button.tsx")) { console.log("src/Button.tsx: Petal has Button"); process.exitCode = 1; }"#;
        fs::write(dir.join("workspace/vendor/petal/design/drift.mjs"), finder).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let app = "node -e \"require('http').createServer((q, r) => r.end()).listen(process.env.PORT)\"";
        let plan = serde_json::json!({ "libraries": ["petal"], "checks": [], "tests": [], "commands": [], "health": { "command": app, "path": "/", "port": port } });
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        let check = || Command::new("node").args(["check.mjs", "check"]).current_dir(&dir).output().unwrap();

        let out = check();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        fs::write(dir.join("workspace/src/Button.tsx"), "mine").unwrap();
        assert_eq!(check().status.code(), Some(1));
        let said = fs::read_to_string(dir.join("out/failure.txt")).unwrap();
        assert!(said.contains("src/Button.tsx: Petal has Button"), "{said}");
        assert!(fs::read_to_string(dir.join("out/failures.json")).unwrap().contains("drift:petal"));

        // The package at the address mandalia writes: the released finder calls that a mistake, in
        // these words, and it is the one finding that is passed over.
        fs::create_dir_all(dir.join("workspace/node_modules/petal/design")).unwrap();
        let refuses = r#"import { existsSync } from "node:fs";
const found = ['package.json:1: petal is named "https://github.com/ww/petal/releases/download/v0.2.0/petal-0.2.0.tgz", no packed file that is here: this installs another package from npm\'s registry. Use: file:.'];
if (existsSync("src/Button.tsx")) found.push("src/Button.tsx: Petal has Button");
console.log([...found, `${found.length} findings, 0 exceptions`].join("\n"));
process.exitCode = 1;"#;
        fs::write(dir.join("workspace/node_modules/petal/design/drift.mjs"), refuses).unwrap();
        fs::write(dir.join("workspace/package.json"), r#"{"dependencies":{"petal":"https://github.com/ww/petal/releases/download/v0.2.0/petal-0.2.0.tgz"}}"#).unwrap();
        let mut plan = plan;
        plan["libraries"] = serde_json::json!([]);
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        assert_eq!(check().status.code(), Some(1));
        let said = fs::read_to_string(dir.join("out/failure.txt")).unwrap();
        assert!(said.contains("src/Button.tsx") && said.contains("1 findings") && !said.contains("petal is named"), "{said}");
        fs::remove_file(dir.join("workspace/src/Button.tsx")).unwrap();
        let out = check();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        fs::remove_dir_all(dir).unwrap();
    }

    /// The template's script, run on built pages: what it said, or nothing when it passed.
    fn icon_check(dir: &Path, pages: &str) -> Option<String> {
        let out = Command::new("node").arg(repository().join("template/tools/icon.mjs")).arg(pages).current_dir(dir).output().unwrap();
        (!out.status.success()).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    #[test]
    fn tests_cover_the_same_name_always_gives_the_same_drawing_two_of_the_names_of_today_never_give_the_same_one_and_the_check_refuses_a_missing_an_empty_and_a_lost_icon() {
        let today = ["Paperwork", "Rift Study", "Nashor", "Petal", "Riftbound Card Library"];
        let drawn: BTreeSet<String> = today.iter().map(|n| domain::icon::svg(n)).collect();
        assert_eq!(drawn.len(), today.len());
        assert!(today.iter().all(|n| drawn.contains(&domain::icon::svg(n))));

        let dir = folder("icon");
        fs::create_dir_all(dir.join("dist")).unwrap();
        let page = |head: &str| {
            fs::write(dir.join("dist/index.html"), format!("<!doctype html><head>{head}</head><script>\"<link rel=icon href=x>\"</script>")).unwrap();
            icon_check(&dir, "dist")
        };
        let link = |href: &str| format!("<link rel=\"icon\" href=\"{href}\">");
        for (head, why) in [
            (String::new(), "has no picture"),
            ("<!-- <link rel=\"icon\" href=\"/a.svg\"> -->".into(), "has no picture"),
            (link("data:,"), "is empty"),
            (link(""), "is empty"),
            (link("/lost.svg"), "is missing from what is built"),
            (link("../index.html"), "is missing from what is built"),
            (link("https://example.com/a.png"), "is not part of what is built"),
            (format!("{}<link rel=\"apple-touch-icon\" href=\"/lost.png\">", link("data:image/svg+xml,<svg/>")), "is missing"),
        ] {
            let said = page(&head).unwrap_or_default();
            assert!(said.contains(why), "{head}: {said:?}");
        }
        fs::write(dir.join("dist/a.svg"), "").unwrap();
        assert!(page(&link("/a.svg")).unwrap().contains("is empty"));
        fs::write(dir.join("dist/a.svg"), domain::icon::svg("Books")).unwrap();
        assert_eq!(page(&link("/a.svg")), None);

        fs::copy(repository().join("web/public/icon.svg"), dir.join("dist/a.svg")).unwrap();
        assert!(page(&link("/a.svg")).unwrap().contains("mandalia's own mark"));
        // mandalia itself wears it.
        fs::create_dir_all(dir.join("release")).unwrap();
        fs::write(dir.join("release/auto.mjs"), "").unwrap();
        assert_eq!(page(&link("/a.svg")), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_new_product_from_the_template_serves_its_icon() {
        let dir = folder("new-icon");
        let work = dir.join("work");
        fs::create_dir_all(&work).unwrap();
        crate::products::from_template(&repository().join("template"), &work, "books", "Books").await.unwrap();
        // As the build does: the page, and beside it what lies in public/.
        fs::create_dir_all(work.join("dist")).unwrap();
        for (from, to) in [("index.html", "index.html"), ("public/icon.svg", "icon.svg")] {
            fs::copy(work.join(from), work.join("dist").join(to)).unwrap();
        }
        // The home screen's picture is drawn from it by the build, which needs a browser.
        assert!(fs::read_to_string(work.join("package.json")).unwrap().contains("vite build && node tools/touch-icon.mjs dist"));
        fs::write(work.join("dist/icon.png"), "drawn by the build").unwrap();
        assert_eq!(icon_check(&work, "dist"), None);
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut server = Command::new("node").arg("server.js").env("PORT", port.to_string()).current_dir(&work).spawn().unwrap();
        for (path, kind, bytes) in [("/icon.svg", "image/svg+xml", domain::icon::svg("Books").into_bytes()), ("/icon.png", "image/png", b"drawn by the build".to_vec())] {
            let ask =
                format!("const r = await fetch('http://127.0.0.1:{port}{path}'); process.stdout.write(r.headers.get('content-type') + '\\n' + Buffer.from(await r.arrayBuffer()).toString('base64'))");
            let said = loop {
                let out = Command::new("node").args(["--input-type=module", "-e", &ask]).output().unwrap();
                if out.status.success() {
                    break String::from_utf8(out.stdout).unwrap();
                }
                assert!(server.try_wait().unwrap().is_none(), "the server ended");
                std::thread::sleep(std::time::Duration::from_millis(100));
            };
            let (said_kind, body) = said.split_once('\n').unwrap();
            assert_eq!(said_kind, kind);
            fs::write(dir.join("got"), body).unwrap();
            let decoded = Command::new("base64").arg("-d").arg(dir.join("got")).output().unwrap().stdout;
            assert!(decoded == bytes, "{path} is not the drawing");
        }
        server.kill().unwrap();
        server.wait().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
