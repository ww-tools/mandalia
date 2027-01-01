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
        stage.lines().filter_map(|l| l.strip_prefix("COPY ")).any(|line| {
            let mut from: Vec<&str> = line.split_whitespace().filter(|w| !w.starts_with("--")).collect();
            let to = from.pop().unwrap().trim_start_matches("./");
            let folder = to.trim_end_matches('/');
            let folder = if folder.is_empty() || folder == "." { String::new() } else { format!("{folder}/") };
            let into_folder = to.is_empty() || to == "." || to.ends_with('/');
            // From another stage, a file lies at the same place under its `/web/`.
            from.iter().map(|s| s.trim_start_matches('/')).any(|source| match file.strip_prefix(&format!("{}/", source.trim_end_matches('/'))) {
                Some(below) => format!("{folder}{below}") == file,
                None if source != file => false,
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

    #[test]
    fn leftover_conflict_markers_fail_the_check() {
        let dir = folder("markers");
        for file in ["check", "cargo.sh"] {
            fs::copy(repository().join(file), dir.join(file)).unwrap();
        }
        for program in ["docker", "cargo", "npm", "npx"] {
            stand_in(&dir, program, "exit 0");
        }
        // Each stage would leave its watcher's `sleep 60` behind: some 700, and the tests beside this one could start nothing.
        stand_in(&dir, "sleep", "exit 1");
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
    fn the_sealed_check_tries_the_release_scripts_only_when_they_may_have_changed() {
        let dir = folder("scripts");
        for file in ["check", "cargo.sh"] {
            fs::copy(repository().join(file), dir.join(file)).unwrap();
        }
        stand_in(&dir, "cargo", r#"echo "$*" >> "$CALLS""#);
        for program in ["docker", "npm", "npx"] {
            stand_in(&dir, program, "exit 0");
        }
        // Each stage would leave its watcher's `sleep 60` behind, and this many runs fill a step's processes.
        stand_in(&dir, "sleep", "exit 1");
        let git = |args: &[&str]| {
            let made = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).current_dir(&dir).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        };
        let write = |file: &str| {
            fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
            fs::write(dir.join(file), "x\n").unwrap();
        };
        // What the stage of the Rust tests asked of cargo. The other stages fail in this bare folder.
        let tests = |form: &str| {
            let _ = fs::remove_file(dir.join("calls"));
            sh(&dir, &dir, &["check", form]);
            calls(&dir).into_iter().filter(|c| c.starts_with("test -q") && c != "test -q --no-run").collect::<Vec<_>>()
        };
        let all = ["test -q"];
        let fewer = ["test -q -- --skip installing::", "test -q -- harmless_addresses"];

        // No history to compare with.
        assert_eq!(tests("--sealed"), all);
        git(&["init", "-q", "-b", "main"]);
        fs::write(dir.join(".git/info/exclude"), "bin/\ncalls\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "start"]);
        // Main itself.
        assert_eq!(tests("--sealed"), all);

        git(&["checkout", "-q", "-b", "t"]);
        write("web/page.ts");
        assert_eq!(tests("--sealed"), fewer);
        git(&["add", "-A"]);
        git(&["commit", "-qm", "work"]);
        assert_eq!(tests("--sealed"), fewer);
        // Only a sealed check leaves anything out. Without --sealed, cargo is the one in Docker.
        assert!(tests("--fast").is_empty());

        for file in ["release/auto.mjs", "install/install.sh", "images/step/secrets.mjs", "tests/command.mjs", "crates/engine/release-key.pub", "crates/engine/src/installing.rs"] {
            // Not committed yet, and then committed.
            write(file);
            assert_eq!(tests("--sealed"), all, "{file}");
            git(&["add", "-A"]);
            git(&["commit", "-qm", "script"]);
            assert_eq!(tests("--sealed"), all, "{file}");
            git(&["reset", "-q", "--hard", "HEAD~1"]);
        }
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
        stand_in(&native, "pg_ctl", r#"for last; do :; done; echo "$last" >> "$CALLS"; [ "$last" != start ] || echo $PPID > "$2/postmaster.pid""#);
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
        // Only a server that is gone has the tests run again, once, and what went wrong is said last.
        let gone = |tests: &str| {
            let _ = fs::remove_file(dir.join("calls"));
            stand_in(&dir, "cargo", &format!(r#"echo tests >> "$CALLS"; {tests}"#));
            let out = sh(&dir, &dir, &["-c", r#"TMPDIR="$PWD/temp" sh tools/database-tests.sh --sealed"#]);
            assert_eq!(fs::read_dir(dir.join("temp")).unwrap().count(), 0);
            (out.status.success(), calls(&dir).iter().filter(|c| *c == "tests").count(), String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let fails = "echo \"thread 't' panicked at a.rs:1:\"; echo no answer; echo 'many names'; exit 101";
        let dies = format!("echo > \"$(echo temp/*/data/postmaster.pid)\"; {fails}");
        let (ok, times, said) = gone(fails);
        assert!(!ok && times == 1 && said.rfind("no answer") > said.find("many names"), "{said}");
        let (ok, times, said) = gone(&dies);
        assert!(!ok && times == 2 && said.contains("PostgreSQL went away"), "{said}");
        let (ok, times, said) = gone(&format!("[ $(grep -c tests \"$CALLS\") = 1 ] || {{ {PASSED}; exit 0; }}; {dies}"));
        assert!(ok && times == 2, "{said}");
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

    /// The step's script, with its folders moved into one of this test.
    fn step_script(dir: &Path) {
        let at = dir.to_str().unwrap().replace('\\', "/");
        let mut script = fs::read_to_string(repository().join("images/step/check.mjs")).unwrap();
        for from in ["/workspace", "/in/", "/out/", "/tmp/data"] {
            for quote in ['"', '\u{60}'] {
                script = script.replace(&format!("{quote}{from}"), &format!("{quote}{at}{from}"));
            }
        }
        fs::write(dir.join("check.mjs"), script).unwrap();
    }

    #[test]
    fn a_package_that_cannot_be_had_is_the_fault_of_the_work_and_a_broken_transfer_is_not() {
        let dir = folder("install-words");
        for d in ["workspace", "in", "out"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        step_script(&dir);
        fs::write(dir.join("in/checks.json"), r#"{"install":"cat ../in/said; exit 1"}"#).unwrap();
        let code = |said: &str| {
            fs::write(dir.join("in/said"), said).unwrap();
            // By words alone: this test's own step has a relay, which is not asked.
            Command::new("node").args(["check.mjs", "install"]).env_remove("HTTPS_PROXY").current_dir(&dir).output().unwrap().status.code()
        };
        const MAVEN: &str = "[ERROR] Failed to execute goal on project app: Could not resolve dependencies for project app:app:jar:1.0: ";
        const CENTRAL: &str = "central (https://repo.maven.apache.org/maven2)";
        const OTHER: &str = "[ERROR] Could not transfer artifact a:b:pom:1 from/to other (https://example.com/repo): ";
        for work in [
            format!("{MAVEN}Could not find artifact com.google.code.gson:gson:jar:99.0.0 in {CENTRAL} -> [Help 1]"),
            format!("{OTHER}status code: 403, reason phrase: Forbidden (403)"),
            "[ERROR] Could not transfer artifact a:b:pom:1 from/to maven-default-http-blocker (http://0.0.0.0/): Blocked".into(),
            "WARNING: Retrying after connection broken by 'ProxyError('Cannot connect to proxy.', OSError('Tunnel connection failed: 403 Forbidden'))'".into(),
            "warning: spurious network error: [56] CONNECT tunnel failed, response 403".into(),
            "Downloading six-1.17.0-py2.py3-none-any.whl (502 kB)\nERROR: No matching distribution found for flask==99.0.0".into(),
            "ERROR: No matching distribution found for networkx==99.0".into(),
            "npm error notarget No matching version found for reconnecting-websocket@99.0.0.".into(),
            "npm error code E404\nnpm error 404 Not Found - GET https://registry.npmjs.org/no-such-package-of-mine - Not found".into(),
            "go: example.com/app imports\n\tgithub.com/google/uuid/nothing: reading https://proxy.golang.org/github.com/google/uuid/@v/v9.9.9.zip: 404 Not Found".into(),
            "go: github.com/google/uuid@v9.9.9: invalid version: unknown revision v9.9.9".into(),
            // Not after the official address: a file of the product that ends too early.
            "go: errors parsing go.mod:\n/workspace/go/go.mod:3: unexpected EOF".into(),
            "Get \"https://example.com/x/@v/list\": unexpected EOF".into(),
        ] {
            assert_eq!(code(&work), Some(1), "{work}");
        }
        for trouble in [
            format!("{MAVEN}Could not transfer artifact a:b:jar:1 from/to {CENTRAL}: Connect to repo.maven.apache.org:443 failed: Connect timed out"),
            format!("{MAVEN}Could not transfer artifact a:b:jar:1 from/to {CENTRAL}: status code: 503, reason phrase: Service Unavailable (503)"),
            "curl: (6) Could not resolve host: index.crates.io".into(),
            "npm error code ECONNRESET\nnpm error network aborted".into(),
            "go: module x: reading https://proxy.golang.org/x: 502 Bad Gateway".into(),
            "go: github.com/google/uuid@v1.6.0: Get \"https://proxy.golang.org/github.com/google/uuid/@v/v1.6.0.mod\": unexpected EOF".into(),
            "go: github.com/google/uuid@v1.6.0: Get \"https://proxy.golang.org/github.com/google/uuid/@v/v1.6.0.zip\": EOF".into(),
            "go: downloading github.com/google/uuid v1.6.0\nGet \"https://proxy.golang.org/github.com/google/uuid/@v/v1.6.0.info\": Bad Gateway".into(),
            "OSError: [Errno 28] No space left on device".into(),
        ] {
            assert_eq!(code(&trouble), Some(3), "{trouble}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_outage_while_packages_are_fetched_is_never_the_fault_of_the_work() {
        let dir = folder("install-outage");
        for d in ["workspace", "in", "out"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        step_script(&dir);
        // The real relay, which this step may ask for one host that no lookup finds.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let l = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        const PERMITTED: &str = "no-such-host.example.com";
        let (_tell, table) = tokio::sync::watch::channel(crate::relay::Table::from([("127.0.0.1".parse().unwrap(), vec![PERMITTED.to_owned()])]));
        rt.spawn(crate::relay::relay(l, table));
        // Asks the relay for each host the way a tool does, and ends when it has its answer.
        let tool = r#"import { connect } from "node:net";
for (const host of process.argv.slice(2)) {
  await new Promise((done) => {
    const c = connect(Number(new URL(process.env.HTTPS_PROXY).port), "127.0.0.1", () => c.write(`CONNECT ${host}:443 HTTP/1.1\r\n\r\n`));
    c.on("data", () => c.end()).on("close", done);
  });
}
"#;
        fs::write(dir.join("workspace/tool.mjs"), tool).unwrap();
        let proxy = format!("http://127.0.0.1:{port}");
        let ends = |hosts: &str, said: &str| {
            fs::write(dir.join("in/said"), said).unwrap();
            fs::write(dir.join("in/checks.json"), serde_json::json!({ "install": format!("node tool.mjs {hosts}; cat ../in/said; exit 1") }).to_string()).unwrap();
            let out = Command::new("node").args(["check.mjs", "install"]).env("HTTPS_PROXY", &proxy).current_dir(&dir).output().unwrap();
            (out.status.code(), fs::read_to_string(dir.join("out/failure.txt")).unwrap())
        };
        const MISSING: &str = "npm error notarget No matching version found for left-pad@99.0.0.";
        const BROKEN: &str = "npm error code ECONNRESET\nnpm error network aborted";
        // What a tool prints when its proxy gives up is no guide: these words alone would blame the work.
        for said in [MISSING, "npm error Proxy connection ended before receiving CONNECT response", "go: x: Get \"https://example.com/x\": Bad Gateway", ""] {
            let (code, told) = ends(PERMITTED, said);
            assert_eq!(code, Some(3), "{said}: {told}");
            assert!(told.contains(&format!("{PERMITTED} could not be reached")), "{told}");
        }
        // Also when another host was refused beside it.
        assert_eq!(ends(&format!("evil.example.org {PERMITTED}"), MISSING).0, Some(3));
        // Only a host that is not permitted: the work asks where it may not, whatever the words say.
        for said in [MISSING, BROKEN] {
            let (code, told) = ends("evil.example.org", said);
            assert_eq!(code, Some(1), "{said}: {told}");
            assert!(told.contains("may not reach evil.example.org") && !told.contains(PERMITTED), "{told}");
        }
        // Nothing the relay knows of: the words decide, and an outage from before this install is not its own.
        assert_eq!(ends("", BROKEN).0, Some(3));
        let before = Command::new("node").args(["workspace/tool.mjs", PERMITTED]).env("HTTPS_PROXY", &proxy).current_dir(&dir).status().unwrap();
        assert!(before.success());
        assert_eq!(ends("", MISSING).0, Some(1));
        fs::remove_dir_all(dir).unwrap();
    }

    /// A made-up product in `dir` for the step's script, and a plan for it that passes.
    fn step_check(dir: &Path) -> serde_json::Value {
        step_script(dir);
        fs::copy(repository().join("images/step/finder.mjs"), dir.join("finder.mjs")).unwrap();
        for d in ["workspace/src", "in", "out"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let app = "node -e \"require('http').createServer((q, r) => r.end()).listen(process.env.PORT)\"";
        serde_json::json!({ "checks": [], "tests": [], "commands": [], "health": { "command": app, "path": "/", "port": port } })
    }

    fn run_step_check(dir: &Path) -> Output {
        Command::new("node").args(["check.mjs", "check"]).current_dir(dir).output().unwrap()
    }

    /// A library that shares `petal`, with what `check_commit` adds to the plan for it. `finder` is tried once.
    fn library_check(dir: &Path, finder: &str) -> Output {
        let mut plan = step_check(dir);
        (plan["shares"], plan["slug"]) = ("petal".into(), "petal".into());
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        fs::create_dir_all(dir.join("workspace/petal/design")).unwrap();
        fs::write(dir.join("workspace/petal/design/drift.mjs"), finder).unwrap();
        run_step_check(dir)
    }

    #[test]
    fn the_engine_hears_that_a_failed_check_is_run_once_more() {
        let dir = folder("once-more");
        let mut plan = step_check(&dir);
        plan["checks"] = serde_json::json!([{ "name": "everything", "run": "exit 1" }]);
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        let out = run_step_check(&dir);
        assert!(String::from_utf8_lossy(&out.stdout).lines().any(crate::steps::again));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_library_whose_finder_answers_differently_fails_its_check() {
        let dir = folder("answers-differently");
        for finder in [
            // Findings, and ends as if all were well.
            r#"console.log("src/Button.tsx:1: Petal has Button");"#,
            r#"console.log("Looking for own parts");"#,
            r#"if (!process.argv[2]) { console.error("Usage: drift.mjs <folder>"); process.exit(2); }"#,
            // Looks for the library from the folder it is run in, so only the main folder works.
            r#"import { readFileSync } from "node:fs"; readFileSync("vendor/petal/design/drift.mjs");"#,
            r#"console.log("exception: src/Button.tsx: no line");"#,
        ] {
            assert_eq!(library_check(&dir, finder).status.code(), Some(1), "{finder}");
            let said = fs::read_to_string(dir.join("out/failure.txt")).unwrap();
            assert!(said.contains("must exit 0 and print nothing but lines") && said.contains("ended with"), "{finder}: {said}");
            assert!(fs::read_to_string(dir.join("out/failures.json")).unwrap().contains("drift:petal"));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_library_whose_finder_answers_as_agreed_passes() {
        let dir = folder("answers-as-agreed");
        let ran = dir.join("ran");
        let note = format!("import {{ appendFileSync }} from \"node:fs\";\nappendFileSync({:?}, process.cwd() + \" \" + process.argv[1] + \"\\n\");\n", ran.to_str().unwrap());
        for says in [
            "",
            r#"console.log("exception: src/Button.tsx:1: it must stay plain");"#,
            // As Petal, as released, writes it.
            r#"console.log("exception src/Button.tsx:1: it must stay plain\n0 findings, 1 exceptions");"#,
        ] {
            let _ = fs::remove_file(&ran);
            let out = library_check(&dir, &format!("{note}{says}"));
            assert!(out.status.success(), "{says}: {}", String::from_utf8_lossy(&out.stdout));
            let ran = fs::read_to_string(&ran).unwrap();
            let lines: Vec<&str> = ran.lines().collect();
            assert_eq!(lines.len(), 2, "{ran}");
            // Both times a copy outside the product, the second time from a folder below.
            assert!(lines.iter().all(|l| l.ends_with("/vendor/petal/design/drift.mjs") && !l.contains("workspace")), "{ran}");
            assert!(lines[1].split(' ').next().unwrap().ends_with("/empty"), "{ran}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_own_copy_of_a_shared_part_fails_the_check() {
        let dir = folder("drift");
        let mut plan = step_check(&dir);
        fs::create_dir_all(dir.join("workspace/vendor/petal/design")).unwrap();
        // Stands in for Petal's finder: the shared part is Button.
        let finder = r#"import { existsSync } from "node:fs";
if (existsSync("src/Button.tsx")) { console.log("src/Button.tsx: Petal has Button"); process.exitCode = 1; }"#;
        fs::write(dir.join("workspace/vendor/petal/design/drift.mjs"), finder).unwrap();
        plan["libraries"] = serde_json::json!(["petal"]);
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        let check = || run_step_check(&dir);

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
        plan["libraries"] = serde_json::json!([]);
        fs::write(dir.join("in/checks.json"), plan.to_string()).unwrap();
        assert_eq!(check().status.code(), Some(1));
        let said = fs::read_to_string(dir.join("out/failure.txt")).unwrap();
        assert!(said.contains("src/Button.tsx") && !said.contains("findings,") && !said.contains("petal is named"), "{said}");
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
