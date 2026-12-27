#[cfg(test)]
mod tests {
    //! The scripts of this repository's own check, run with stand-ins for npm and Docker.
    //! They are read when a test runs: the engine's image compiles the tests without them.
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
}
