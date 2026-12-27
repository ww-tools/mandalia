#[cfg(test)]
mod tests {
    //! The scripts a release is published and installed with, run with stand-ins for every program
    //! that would reach outside. They are read when the test runs: the step image has no `release/`.
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mandalia-installing-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn repository() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn put(file: &Path, content: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    fn read(file: &Path) -> String {
        fs::read_to_string(file).unwrap_or_default()
    }

    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().map(Result::unwrap) {
            if e.path().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    fn run(command: &mut Command, input: &str) -> Output {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    fn said(o: &Output) -> String {
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    }

    /// Programs that stand first in PATH. A child writes them, so that no test running at the same
    /// time inherits them open for writing, which would keep them from being started.
    fn stand_ins(at: &Path, programs: &[(&str, &str)]) -> String {
        fs::create_dir_all(at).unwrap();
        for (name, body) in programs {
            let file = at.join(name);
            let o = run(Command::new("sh").args(["-c", "cat > \"$1\" && chmod +x \"$1\"", "sh"]).arg(&file), &format!("#!/bin/sh\n{body}\n"));
            assert!(o.status.success(), "{}", said(&o));
        }
        format!("{}:{}", at.display(), std::env::var("PATH").unwrap())
    }

    /// Prints each file of a zip as its name, a tab and its content in hex, after checking it.
    const UNZIP: &str = r#"
        const z = require("fs").readFileSync(process.argv[1]), { inflateRawSync, crc32 } = require("zlib");
        const end = z.length - 22;
        let at = z.readUInt32LE(end + 16);
        for (let i = 0; i < z.readUInt16LE(end + 10); i++) {
          const length = z.readUInt16LE(at + 28), local = z.readUInt32LE(at + 42);
          const start = local + 30 + z.readUInt16LE(local + 26) + z.readUInt16LE(local + 28);
          const data = inflateRawSync(z.subarray(start, start + z.readUInt32LE(at + 20)));
          if (crc32(data) !== z.readUInt32LE(at + 16) || data.length !== z.readUInt32LE(at + 24)) throw new Error("damaged");
          console.log(z.toString("utf8", at + 46, at + 46 + length) + "\t" + data.toString("hex"));
          at += 46 + length + z.readUInt16LE(at + 30) + z.readUInt16LE(at + 32);
        }
    "#;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn sum(content: &str) -> String {
        hex(&Sha256::digest(content))
    }

    #[test]
    fn a_release_has_one_download_for_a_new_person() {
        let t = folder("publish");
        let (copied, log, key) = (t.join("mandalia"), t.join("log"), t.join("key.pem"));
        copy(&repository().join("release"), &copied.join("release"));
        copy(&repository().join("install"), &copied.join("install"));
        put(&copied.join("Cargo.toml"), "version = \"9.8.7\"\n");
        fs::create_dir_all(copied.join("crates/engine")).unwrap();
        fs::create_dir_all(&log).unwrap();
        let o = run(Command::new("node").args(["release/sign.mjs", "key"]).current_dir(&copied).env("MANDALIA_KEY", &key), "");
        assert!(o.status.success(), "{}", said(&o));

        let out = copied.join("dist/mandalia-9.8.7");
        copy(&copied.join("install"), &out);
        put(&out.join("plugin/.claude-plugin/plugin.json"), "{}");
        put(&out.join("plugin/skills/idea/SKILL.md"), "An idea.\n".repeat(50).as_str());
        for part in ["engine", "step", "db"] {
            put(&out.join(format!("{part}.tar.gz")), part);
        }
        let public = read(&copied.join("crates/engine/release-key.pub"));
        let release = serde_json::json!({
            "version": "9.8.7", "gigabytes": 1.4, "releases": "https://github.com/o/r/releases/latest/download/",
            "notes": "Something is new.", "key": public.trim(), "engine_sha256": sum("engine"), "step_sha256": sum("step"),
            "db_sha256": sum("db"), "compose_sha256": sum(&read(&out.join("compose.yaml"))),
        });
        put(&out.join("release.json"), &serde_json::to_string_pretty(&release).unwrap());

        let gh = r#"case "$1 $2" in
  "auth status") ;;
  "repo view") echo PUBLIC ;;
  "release create")
    shift 3
    while [ $# -gt 0 ]; do
      case $1 in
        --repo|--title) shift 2 ;;
        --latest) shift ;;
        --notes-file) cp "$2" "$LOG/page"; shift 2 ;;
        *) echo "${1##*/}" >> "$LOG/names"; cp "$1" "$LOG/"; shift ;;
      esac
    done ;;
  *) exit 1 ;;
esac"#;
        let path = stand_ins(&t.join("bin"), &[("gh", gh)]);
        let o = run(Command::new("sh").arg("release/publish.sh").arg(&out).current_dir(&copied).env("PATH", path).env("MANDALIA_KEY", &key).env("LOG", &log), "y\n");
        assert!(o.status.success(), "{}", said(&o));
        let published = said(&o);

        let mut names: Vec<String> = read(&log.join("names")).lines().map(String::from).collect();
        names.sort();
        assert_eq!(names, ["compose.yaml", "db.tar.gz", "engine.tar.gz", "mandalia-setup.zip", "release.json", "release.json.sig", "step.tar.gz"]);

        let o = run(Command::new("node").args(["-e", UNZIP]).arg(log.join("mandalia-setup.zip")), "");
        assert!(o.status.success(), "{}", said(&o));
        let listed = String::from_utf8(o.stdout).unwrap();
        let mut inside: Vec<(&str, &str)> = listed.lines().map(|l| l.split_once('\t').unwrap()).collect();
        inside.sort_unstable();
        let mut wanted: Vec<String> = fs::read_dir(copied.join("install")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        wanted.extend(["release.json", "plugin/.claude-plugin/plugin.json", "plugin/skills/idea/SKILL.md"].map(String::from));
        assert!(["install.cmd", "install.ps1", "install.sh", "compose.yaml"].iter().all(|n| wanted.iter().any(|w| w == n)));
        let mut wanted: Vec<(String, String)> = wanted.iter().map(|n| (format!("mandalia-9.8.7/{n}"), hex(&fs::read(out.join(n)).unwrap()))).collect();
        wanted.sort();
        assert_eq!(inside, wanted.iter().map(|(n, c)| (n.as_str(), c.as_str())).collect::<Vec<_>>());

        // How to install is on the page and shown before the question, not in what mandalia shows.
        let page = read(&log.join("page"));
        let asked = published.find("Make this public?").unwrap();
        assert!(published.find("## Installing for the first time").is_some_and(|i| i < asked), "{published}");
        assert!(page.starts_with("Something is new.\n\n## Installing for the first time\n"), "{page}");
        for words in ["mandalia-setup.zip", "install.cmd", "sh install.sh", "1.4 GB", "button in Settings"] {
            assert!(page.contains(words), "{words}: {page}");
        }
        assert!(!read(&out.join("release.json")).contains("Installing"));
    }

    #[test]
    fn what_is_set_in_the_shell_does_not_reach_compose() {
        let t = folder("shell");
        // Every name compose.yaml is filled in with, so that a new one cannot be forgotten.
        let yaml = read(&repository().join("install/compose.yaml"));
        let mut names: Vec<&str> = yaml.split("${").skip(1).map(|r| r.split(['}', ':']).next().unwrap()).collect();
        names.sort_unstable();
        names.dedup();
        let installer = read(&repository().join("install/install.sh"));
        let start = installer.lines().find(|l| l.starts_with("start() {")).unwrap();
        let shows: String = names.iter().map(|n| format!("echo \"{n}=${{{n}-unset}}\" >> \"$LOG\"\n")).collect();
        let path = stand_ins(&t.join("bin"), &[("docker", &shows)]);
        let script = format!("set -eu\nroot=r envfile=e\n{start}\nstart\necho \"$NAME\"");
        let mut c = Command::new("sh");
        c.args(["-c", &script]).env("PATH", path).env("LOG", t.join("log")).envs(names.iter().map(|n| (n, "theirs")));
        let o = run(&mut c, "");
        // The shell keeps what it had.
        assert!(o.status.success() && said(&o).trim() == "theirs", "{}", said(&o));
        assert_eq!(read(&t.join("log")), names.iter().map(|n| format!("{n}=unset\n")).collect::<String>());
    }

    #[test]
    fn the_installer_fetches_what_is_missing() {
        let t = folder("install");
        let (served, log) = (t.join("served"), t.join("log"));
        for part in ["engine", "step", "db"] {
            put(&served.join(format!("{part}.tar.gz")), part);
        }
        let path = stand_ins(
            &t.join("bin"),
            &[
                ("docker", "echo \"docker $*\" >> \"$LOG\""),
                ("curl", "while [ $# -gt 1 ]; do [ \"$1\" != -o ] || to=$2; shift; done\necho \"curl $1\" >> \"$LOG\"\ncp \"$SERVED/${1##*/}\" \"$to\""),
                ("df", "printf 'Filesystem blocks used available\\ndisk 1 1 100000000\\n'"),
                ("uname", "echo Darwin"),
                ("git", ":"),
                ("claude", ":"),
            ],
        );
        // A download as a new person unpacks it, installed with a HOME of its own.
        let unpacked = |name: &str, releases: &str| {
            let here = t.join(name);
            copy(&repository().join("install"), &here);
            put(&here.join("plugin/plugin.json"), "{}");
            let release = format!(
                "{{\n  \"version\": \"9.8.7\",\n  \"gigabytes\": 1.4,\n  \"releases\": \"{releases}\",\n  \"engine_sha256\": \"{}\",\n  \"step_sha256\": \"{}\",\n  \"db_sha256\": \"{}\"\n}}\n",
                sum("engine"),
                sum("step"),
                sum("db")
            );
            put(&here.join("release.json"), &release);
            here
        };
        let install = |here: &Path| {
            let _ = fs::remove_file(&log);
            let home = here.with_extension("home");
            fs::create_dir_all(&home).unwrap();
            let mut c = Command::new("sh");
            c.arg(here.join("install.sh")).env_clear().env("PATH", &path).env("HOME", &home).env("YES", "1").env("NO_OPEN", "1");
            let o = run(c.env("LOG", &log).env("SERVED", &served), "");
            (o.status.success(), said(&o), read(&log))
        };
        let lines = |log: &str, start: &str| log.lines().filter_map(|l| l.strip_prefix(start)).map(String::from).collect::<Vec<_>>();
        let github = "https://github.com/o/r/releases/latest/download/";

        let here = unpacked("some", github);
        put(&here.join("engine.tar.gz"), "engine");
        let (ok, out, calls) = install(&here);
        assert!(ok, "{out}");
        assert!(out.contains("- download mandalia (about 1.4 GB)"), "{out}");
        let own = "https://github.com/o/r/releases/download/v9.8.7/";
        assert_eq!(lines(&calls, "curl "), [format!("{own}step.tar.gz"), format!("{own}db.tar.gz")]);
        assert_eq!(lines(&calls, "docker load -q -i ").len(), 3, "{calls}");
        assert_eq!(read(&here.join("db.tar.gz")), "db");

        // Nothing is fetched twice, and nothing is said about a download.
        let (ok, out, calls) = install(&here);
        assert!(ok, "{out}");
        assert!(!calls.contains("curl ") && !out.contains("download"), "{out}{calls}");

        let here = unpacked("elsewhere", "https://example.test/files/");
        let (ok, out, calls) = install(&here);
        assert!(ok, "{out}");
        assert_eq!(lines(&calls, "curl ")[0], "https://example.test/files/engine.tar.gz");

        put(&served.join("step.tar.gz"), "something else");
        let here = unpacked("damaged", github);
        let (ok, out, calls) = install(&here);
        assert!(!ok && out.contains("step.tar.gz is damaged"), "{out}");
        assert!(lines(&calls, "docker load").len() == 1, "{calls}");
        assert!(!here.join("step.tar.gz").exists() && !here.join("step.tar.gz.part").exists());

        fs::remove_file(served.join("step.tar.gz")).unwrap();
        for (name, releases) in [("offline", github), ("nowhere", "")] {
            let here = unpacked(name, releases);
            put(&here.join("engine.tar.gz"), "engine");
            let (ok, out, _) = install(&here);
            assert!(!ok && out.contains("step.tar.gz could not be downloaded. Check the internet connection, then run this again."), "{out}");
            assert!(!here.join("step.tar.gz.part").exists());
        }
    }

    // ---- release/github.mjs ------------------------------------------------------------------

    /// GitHub's program, for one repository that is a bare one on disk. It keeps its pull requests
    /// in a file, really merges, and can end the run that called it at a chosen moment.
    const GH: &str = r#"
        const fs = require("fs"), { execFileSync } = require("child_process");
        const dir = process.env.GH_DIR, a = process.argv.slice(2), has = (f) => fs.existsSync(dir + "/" + f);
        const value = (f) => a[a.indexOf(f) + 1];
        const git = (...l) => execFileSync("git", ["-C", process.env.MANDALIA_GITHUB_REMOTE, ...l], { encoding: "utf8" }).trim();
        const pulls = has("pulls.json") ? JSON.parse(fs.readFileSync(dir + "/pulls.json")) : [];
        const save = () => fs.writeFileSync(dir + "/pulls.json", JSON.stringify(pulls));
        const log = (l) => fs.appendFileSync(dir + "/log", l + "\n");
        // As a computer that is switched off: the run that called is gone at once.
        const die = (at) => { if (process.env.GH_BREAK === at) { process.kill(process.ppid, "SIGKILL"); process.exit(1); } };
        const fail = (why) => { console.error(why); process.exit(1); };
        if (a[0] === "auth") {
          if (has("signed-out")) fail("You are not logged in");
          if (has("hold")) { fs.writeFileSync(dir + "/held", ""); while (has("hold")) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20); }
        } else if (a[1] === "list") {
          console.log(JSON.stringify(pulls.filter((p) => p.head === value("--head"))));
        } else if (a[1] === "view") {
          console.log(JSON.stringify(pulls[a[2] - 1]));
        } else if (a[1] === "create") {
          die("pushed");
          const head = value("--head"), text = fs.readFileSync(0, "utf8");
          pulls.push({ number: pulls.length + 1, state: "OPEN", head, headRefOid: git("rev-parse", "refs/heads/" + head), baseRefName: value("--base"), title: value("--title"), text });
          save(); log("create " + head); die("opened");
        } else if (a[1] === "merge") {
          const p = pulls[a[2] - 1];
          if (has("not-yet")) { fs.rmSync(dir + "/not-yet"); fail("Pull request is not mergeable yet"); }
          if (!a.includes("--merge") || git("rev-parse", "refs/heads/" + p.head) !== value("--match-head-commit")) fail("Head branch was modified");
          const main = git("rev-parse", "main"), tree = git("merge-tree", "--write-tree", main, p.headRefOid).split("\n")[0];
          git("update-ref", "refs/heads/main", git("commit-tree", tree, "-p", main, "-p", p.headRefOid, "-m", "Merge pull request #" + p.number));
          p.state = "MERGED"; save(); log("merge " + p.head); die("merged");
        } else fail("unknown");
    "#;

    /// The owner's folder with release/, GitHub beside it, and stand-ins for gh and mandalia.
    struct World {
        t: PathBuf,
        path: String,
    }

    impl World {
        fn new(name: &str) -> World {
            let t = folder(&format!("github-{name}"));
            for d in ["gh", "tickets", "tmp", "home/someone", "work/release"] {
                fs::create_dir_all(t.join(d)).unwrap();
            }
            for f in ["github.mjs", "repository"] {
                fs::copy(repository().join("release").join(f), t.join("work/release").join(f)).unwrap();
            }
            put(&t.join("gh.js"), GH);
            let docker = r#"[ "$1 $2 $3 $4 $5 $7" = "exec mandalia-engine mandalia ticket show --json" ] && cat "$TICKETS/$6.json" || { echo "No such container" >&2; exit 1; }"#;
            let path = stand_ins(&t.join("bin"), &[("gh", "exec node \"$GH_DIR/../gh.js\" \"$@\""), ("docker", docker)]);
            let w = World { t, path };
            put(&w.work().join("mandalia.json"), r#"{ "checks": [{ "name": "all the checks", "run": "true" }] }"#);
            w.git(&["init", "-q", "-b", "main"]);
            w.commit("Start", "start.txt", "start\n");
            w.git(&["clone", "-q", "--bare", ".", "../github.git"]);
            w
        }

        fn work(&self) -> PathBuf {
            self.t.join("work")
        }

        fn set(&self, c: &mut Command) {
            c.env("PATH", &self.path).env("HOME", self.t.join("home/someone")).env("TMPDIR", self.t.join("tmp"));
            c.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null");
            for who in ["AUTHOR", "COMMITTER"] {
                c.env(format!("GIT_{who}_NAME"), "mandalia").env(format!("GIT_{who}_EMAIL"), "mandalia@localhost");
            }
            c.env("GH_DIR", self.t.join("gh")).env("TICKETS", self.t.join("tickets"));
            c.env("MANDALIA_GITHUB_REMOTE", self.t.join("github.git")).env("MANDALIA_GITHUB_WAIT", "10").env_remove("MANDALIA_NAME");
        }

        fn git_in(&self, at: &Path, args: &[&str]) -> String {
            let mut c = Command::new("git");
            c.args(args).current_dir(at);
            self.set(&mut c);
            let o = run(&mut c, "");
            assert!(o.status.success(), "git {args:?}: {}", said(&o));
            String::from_utf8_lossy(&o.stdout).trim().to_owned()
        }

        fn git(&self, args: &[&str]) -> String {
            self.git_in(&self.work(), args)
        }

        fn github(&self, args: &[&str]) -> String {
            self.git_in(&self.t.join("github.git"), args)
        }

        fn commit(&self, title: &str, file: &str, content: &str) -> String {
            put(&self.work().join(file), content);
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "--allow-empty", "-m", title]);
            self.git(&["rev-parse", "HEAD"])
        }

        /// A ticket's work as mandalia puts it on main: a commit beside it, then a merge.
        fn finished(&self, title: &str, file: &str, content: &str) -> String {
            self.git(&["checkout", "-q", "-b", "t"]);
            self.commit(title, file, content);
            self.git(&["checkout", "-q", "main"]);
            self.git(&["merge", "-q", "--no-ff", "-m", title, "t"]);
            self.git(&["branch", "-q", "-D", "t"]);
            self.git(&["rev-parse", "HEAD"])
        }

        /// What mandalia says of a ticket: its attempts, oldest first, as (kind, outcome).
        fn ticket(&self, key: &str, summary: &str, attempts: &[(&str, &str)]) {
            let attempts: Vec<_> = attempts
                .iter()
                .enumerate()
                .map(|(id, (kind, outcome))| {
                    let findings = [serde_json::json!({ "blocking": false, "claim": "A name could be clearer.", "proof": "THE-PROOF" })];
                    serde_json::json!({ "id": id, "kind": kind, "state": "finished", "outcome": outcome, "findings": findings })
                })
                .collect();
            let answer = serde_json::json!({
                "ticket": { "key": key, "body": "THE-BODY", "plain_summary": summary },
                "comments": [{ "body": "THE-COMMENT" }], "attachments": [{ "name": "THE-ATTACHMENT" }], "attempts": attempts,
            });
            put(&self.t.join(format!("tickets/{key}.json")), &answer.to_string());
        }

        fn good(&self, key: &str) {
            self.ticket(key, "Something is different now.", &[("check", "ok"), ("review", "ok")]);
        }

        fn command(&self, args: &[&str]) -> Command {
            let mut c = Command::new("node");
            c.arg("release/github.mjs").args(args).current_dir(self.work());
            self.set(&mut c);
            c
        }

        /// The exit code, or -1 when the run was killed, and everything it said.
        fn send_with(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
            let o = run(self.command(args).envs(env.iter().copied()), "");
            (o.status.code().unwrap_or(-1), said(&o))
        }

        fn send(&self) -> (i32, String) {
            self.send_with(&[], &[])
        }

        fn pulls(&self) -> Vec<serde_json::Value> {
            serde_json::from_str(&read(&self.t.join("gh/pulls.json"))).unwrap_or_default()
        }

        fn refs(&self) -> String {
            self.github(&["for-each-ref", "--format=%(refname:short) %(objectname)"])
        }

        fn same_files(&self) -> bool {
            self.github(&["rev-parse", "main^{tree}"]) == self.git(&["rev-parse", "main^{tree}"])
        }

        /// Nothing was opened, and GitHub has its main alone, where it was.
        fn untouched(&self, refs: &str) {
            assert_eq!(self.refs(), refs);
            assert_eq!(self.pulls().len(), 0);
        }
    }

    #[test]
    fn three_changes_become_three_merged_pull_requests() {
        let w = World::new("three");
        w.good("MAND-3");
        let first = w.finished("MAND-3: Say hello", "hello.txt", "hello\n");
        let second = w.commit("Version 0.2.0", "version.txt", "0.2.0\n");
        let third = w.finished("MAND-3: Say hello again", "hello.txt", "hello again\n");
        put(&w.t.join("gh/not-yet"), "");
        let before = w.git(&["rev-parse", "main"]);

        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        let pulls = w.pulls();
        let of = |f: &str| pulls.iter().map(|p| p[f].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(of("title"), ["MAND-3: Say hello", "Version 0.2.0", "MAND-3: Say hello again"]);
        assert_eq!(of("headRefOid"), [first, second, third.clone()]);
        // The ticket was finished twice, so the second time its name is taken.
        assert_eq!(of("head"), ["mand-3".to_owned(), "version-0.2.0".to_owned(), format!("mand-3-{}", &third[..8])]);
        assert_eq!(of("state"), ["MERGED"; 3]);
        assert!(w.same_files());
        assert_eq!(w.refs().lines().count(), 1, "{}", w.refs());
        assert_eq!([w.git(&["rev-parse", "main"]), w.git(&["status", "--porcelain"])], [before, String::new()]);

        let text = &of("text")[0];
        for words in ["Something is different now.", "Checks passed: all the checks.", "A name could be clearer."] {
            assert!(text.contains(words), "{text}");
        }
        assert!(!text.contains("THE-"), "{text}");
        assert!(of("text")[1].contains("no ticket"));

        // Nothing is left to do.
        let (code, out) = w.send();
        assert!(code == 0 && out.contains("GitHub has everything"), "{out}");
        assert_eq!(w.pulls().len(), 3);
    }

    #[test]
    fn a_broken_off_run_goes_on_where_it_stopped() {
        for at in ["pushed", "opened", "merged"] {
            let w = World::new(at);
            w.good("MAND-1");
            w.good("MAND-2");
            w.finished("MAND-1: One", "one.txt", "one\n");
            w.finished("MAND-2: Two", "two.txt", "two\n");
            let (code, out) = w.send_with(&[], &[("GH_BREAK", at)]);
            assert_eq!(code, -1, "{at}: {out}");
            assert!(w.github(&["for-each-ref", "refs/heads/mand-1"]).contains("mand-1"), "{at}");

            let (code, out) = w.send();
            assert_eq!(code, 0, "{at}: {out}");
            assert_eq!(read(&w.t.join("gh/log")), "create mand-1\nmerge mand-1\ncreate mand-2\nmerge mand-2\n", "{at}");
            assert_eq!(w.refs().lines().count(), 1, "{at}: {}", w.refs());
            assert!(w.same_files(), "{at}");
        }
    }

    #[test]
    fn a_secret_stops_everything_before_the_push() {
        let w = World::new("secret");
        w.good("MAND-1");
        w.finished("MAND-1: One", "one.txt", "one\n");
        let clean = w.git(&["rev-parse", "main"]);
        let refs = w.refs();
        // Put together here, so that this file holds none of them.
        let key = format!("-----BEGIN {} KEY-----", "PRIVATE");
        let home = w.t.join("home/someone").display().to_string();
        let windows = home.replace('/', "\\").to_uppercase();
        let email = format!("jane.doe{}{}.com", '@', "acme-works");
        let token = format!("sk-{}-{}", "ant", "a1".repeat(20));
        let password = format!("{}word = \"{}\"", "pass", "hunter2hunter2");
        let setting = format!("DB_{}WORD={}", "PASS", "hunter2hunter2");
        // Other forms a password or a token takes, each in the kind of file it would be in.
        let (p, v) = (format!("{}word", "pass"), format!("{}2{}2", "hunter", "hunter"));
        let upper = p.to_uppercase();
        let forms = [
            ("s.txt", format!("{}-1-A0123456789-1234567890123-abcdef0123456789", "xapp")),
            ("s.sh", format!("{p}={v}")),
            ("s.sh", format!("tool --{p}={v}")),
            ("s.sh", format!("tool --{p} {v}")),
            ("s.rs", format!("let {p} = String::from(\"{v}\");")),
            ("s.rs", format!("const {upper}: &'static str = \"{v}\";")),
            ("s.rs", format!("Command::new(\"db\").env(\"DB_{upper}\", \"{v}\");")),
            ("s.rs", format!("let url = \"host=db {p}={v}\";")),
            ("s.js", format!("if ({p} === '{v}') go();")),
            ("s.js", format!("if ('{v}' === {p}) go();")),
            ("s.js", format!("const {p} = process.env.X || '{v}';")),
            ("s.js", format!("const db{upper} = \"$ecret-{v}\";")),
            ("s.js", format!("const db{upper} = \"$ecret{v}\";")),
            ("s.txt", format!("aws_{}_access_key = {}", "secret", "aB3/".repeat(10))),
            ("s.md", format!("{p}: {v}")),
            ("Dockerfile", format!("ENV DB_{upper} {v}")),
            ("s.txt", format!("{}c-123456789012-123456789012-1234567890123-ab12", "xox")),
            ("s.txt", format!("{}d-AbCdEf0123456789%2FAbCdEf0123456789", "xox")),
            ("s.rs", format!("let o = PgConnectOptions::new().username(\"app\").{p}(\"{v}\");")),
            ("s.rs", format!("url.set_{p}(Some(\"{v}\"));")),
            ("s.env", format!("DB_{}={v}", &upper[..4])),
            ("s.js", format!("const db{} = '{v}';", "Pass")),
            ("s.js", format!("const mail = {{ user: 'app', {}: '{v}' }};", &p[..4])),
            ("s.yaml", format!("  db_{}: {v}", &p[..4])),
        ];
        let stopped = |names: &str, value: &str| {
            let (code, out) = w.send();
            assert_eq!(code, 1, "{names}: {out}");
            assert!(out.contains(names) && out.contains("commit ") && !out.contains(value), "{names}: {out}");
            assert_eq!(out.trim().lines().count(), 1, "{out}");
            w.untouched(&refs);
            w.git(&["reset", "-q", "--hard", &clean]);
        };
        for value in [&key, &home, &windows, &email, &token, &password, &setting] {
            w.commit("A note", "notes/deep.txt", &format!("first\n{value}\n"));
            stopped("notes/deep.txt", value);
        }
        for (file, line) in &forms {
            w.commit("A note", file, &format!("{line}\n"));
            stopped(file, line);
        }
        // Taken out again, inside a branch that was joined: it goes along all the same.
        w.git(&["checkout", "-q", "-b", "side"]);
        w.commit("In", "side.txt", &email);
        w.commit("Out", "side.txt", "nothing\n");
        w.git(&["checkout", "-q", "main"]);
        w.git(&["merge", "-q", "--no-ff", "-m", "Join in the newest version", "side"]);
        stopped("side.txt", &email);
        w.commit(&format!("Thanks {email}"), "x.txt", "x\n");
        stopped("the message", &email);
        w.commit("A file", &format!("{email}.txt"), "x\n");
        stopped("a file name", &email);
        put(&w.work().join("x.txt"), "x\n");
        w.git(&["add", "-A"]);
        w.git(&["commit", "-q", "-m", "By hand", &format!("--author=Jane <{email}>")]);
        stopped("the author's address", &email);
        w.ticket("MAND-2", &format!("Write to {email}"), &[("review", "ok")]);
        w.finished("MAND-2: Two", "two.txt", "two\n");
        stopped("the pull request text", &email);
    }

    #[test]
    fn harmless_addresses_and_test_passwords_are_let_through() {
        let w = World::new("harmless");
        // Everything the project holds today, as one change.
        fn all(from: &Path, to: &Path) {
            for e in fs::read_dir(from).unwrap().map(Result::unwrap) {
                let name = e.file_name();
                if ["target", "node_modules", "dist", ".git", "test-results"].iter().any(|n| name == *n) {
                } else if e.file_type().unwrap().is_dir() {
                    all(&e.path(), &to.join(name));
                } else if e.file_type().unwrap().is_file() {
                    fs::create_dir_all(to).unwrap();
                    fs::copy(e.path(), to.join(name)).unwrap();
                }
            }
        }
        all(&repository(), &w.work().join("product"));
        let lines = "claude@localhost mandalia@localhost t@t a@example.com b@mail.test c@x.invalid\n\
            noreply@anthropic.com 1+someone@users.noreply.github.com git@github.com:o/r.git icon@2x.png\n\
            postgres://postgres:${DB_PASSWORD}@db/mandalia\nPOSTGRES_PASSWORD: \"${DB_PASSWORD}\"\nDB_PASSWORD=$password\n";
        w.commit("Harmless", "notes.txt", lines);
        // Code that only speaks of a password.
        w.commit(
            "Code",
            "form.js",
            "if (typeof password === 'string') go(password=next);\nconst t = show ? 'text' : 'password';\nconst apiKey = store.getItem('key-name');\n\
            const compass = 'north'; const bypass = 'never'; const passed = 'all of them';\nt.pass('it works');\nform.password(next);\n",
        );
        w.commit("A script", "run.sh", "password=\"$1\"\nPASSWORD=$(cat \"$file\")\npassword_file=/run/it\ndocker login --password-stdin ghcr.io\n");
        w.commit("A test", "tests/up.sh", "docker run -e POSTGRES_PASSWORD=test db\n");
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        assert!(w.same_files() && w.pulls().len() == 4, "{out}");
    }

    #[test]
    fn a_foreign_change_on_github_stops_the_run() {
        let w = World::new("foreign");
        w.good("MAND-1");
        w.finished("MAND-1: One", "one.txt", "one\n");
        let elsewhere = w.t.join("elsewhere");
        w.git(&["clone", "-q", "../github.git", "../elsewhere"]);
        put(&elsewhere.join("theirs.txt"), "theirs\n");
        w.git_in(&elsewhere, &["add", "-A"]);
        w.git_in(&elsewhere, &["commit", "-q", "-m", "Changed on GitHub"]);
        w.git_in(&elsewhere, &["push", "-q", "origin", "main"]);
        let refs = w.refs();
        let (code, out) = w.send();
        assert!(code == 1 && out.contains("Someone changed files on GitHub"), "{out}");
        w.untouched(&refs);

        // Once it is joined in here, the older change cannot be merged alone and goes along.
        w.git(&["fetch", "-q", "../github.git", "main"]);
        w.git(&["merge", "-q", "--no-ff", "-m", "Join in the changes made in the folder", "FETCH_HEAD"]);
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        let pulls = w.pulls();
        assert_eq!(pulls.len(), 1, "{out}");
        assert!(pulls[0]["text"].as_str().unwrap().contains("MAND-1: One"));
        assert!(w.same_files());

        // A main that has nothing to do with this one.
        let lone = w.github(&["commit-tree", "-m", "Another", "main^{tree}"]);
        w.github(&["update-ref", "refs/heads/main", &lone]);
        w.commit("More", "more.txt", "more\n");
        let refs = w.refs();
        let (code, out) = w.send();
        assert!(code == 1 && out.contains("shares no history"), "{out}");
        assert_eq!(w.refs(), refs);
    }

    #[test]
    fn a_ticket_without_a_good_review_is_not_sent() {
        let w = World::new("review");
        w.ticket("MAND-1", "One.", &[("review", "work"), ("review", "ok"), ("review", "environment")]);
        w.finished("MAND-1: One", "one.txt", "one\n");
        w.finished("MAND-2: Two", "two.txt", "two\n");
        for attempts in [&[("review", "ok"), ("review", "work"), ("review", "stopped")][..], &[("check", "ok"), ("review", "usage")]] {
            w.ticket("MAND-2", "Two.", attempts);
            let (code, out) = w.send();
            assert!(code == 1 && out.contains("MAND-2 was not sent"), "{out}");
            // What came before it went; it did not.
            assert_eq!(w.pulls().len(), 1, "{out}");
            assert_eq!(w.refs().lines().count(), 1);
        }
    }

    #[test]
    fn without_a_sign_in_or_in_a_dry_run_nothing_is_sent() {
        let w = World::new("dry");
        w.finished("MAND-1: One", "one.txt", "one\n");
        let refs = w.refs();
        let two = |(code, out): (i32, String), words: &str| {
            assert!(code == 2 && out.contains(words) && out.trim().lines().count() == 1, "{code}: {out}");
            w.untouched(&refs);
        };
        two(w.send(), "mandalia did not answer about MAND-1");
        w.good("MAND-1");
        two(w.send_with(&[], &[("MANDALIA_GITHUB_REMOTE", "/nowhere/at/all")]), "GitHub could not be reached");
        put(&w.t.join("gh/signed-out"), "");
        two(w.send(), "not signed in");
        fs::remove_file(w.t.join("gh/signed-out")).unwrap();

        let (code, out) = w.send_with(&["--dry-run"], &[]);
        assert!(code == 0 && out.contains("Would send") && out.contains("mand-1") && out.contains("Something is different now."), "{out}");
        w.untouched(&refs);
    }

    #[test]
    fn two_runs_at_once_do_not_collide() {
        let w = World::new("lock");
        w.good("MAND-1");
        w.finished("MAND-1: One", "one.txt", "one\n");
        put(&w.t.join("gh/hold"), "");
        let mut first = w.command(&[]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        for _ in 0..1000 {
            if w.t.join("gh/held").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (code, out) = w.send();
        // Ended before anything is asserted, so that no run is left waiting.
        fs::remove_file(w.t.join("gh/hold")).unwrap();
        let done = first.wait().unwrap();
        assert!(code == 1 && out.contains("Another run"), "{out}");
        assert!(done.success() && w.pulls().len() == 1);

        w.good("MAND-2");
        w.finished("MAND-2: Two", "two.txt", "two\n");
        assert_eq!(w.send_with(&[], &[("GH_BREAK", "pushed")]).0, -1);
        assert_eq!(fs::read_dir(w.t.join("tmp")).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with("mandalia-github-")).count(), 1);
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
    }
}
