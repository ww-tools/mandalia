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

        let git = |args: &[&str]| {
            let mut c = Command::new("git");
            c.args(["-c", "user.name=t", "-c", "user.email=t@localhost"]).args(args).current_dir(&copied);
            let o = run(&mut c, "");
            assert!(o.status.success(), "{}", said(&o));
            String::from_utf8_lossy(&o.stdout).trim().to_owned()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Version 9.8.7"]);
        let version = git(&["rev-parse", "HEAD"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Newer work"]);

        let gh = r#"case "$1 $2" in
  "auth status") ;;
  "api repos/o/r/compare/"*) echo ahead ;;
  "repo view") echo PUBLIC ;;
  "release create")
    shift 3
    while [ $# -gt 0 ]; do
      case $1 in
        --repo|--title) shift 2 ;;
        --latest) shift ;;
        --target) echo "$2" > "$LOG/target"; shift 2 ;;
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

        assert_eq!(read(&log.join("target")).trim(), version);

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
        } else if (a[0] === "release" && a[1] === "list") {
          console.log(has("releases.json") ? fs.readFileSync(dir + "/releases.json", "utf8") : "[]");
        } else if (a[0] === "release" && a[1] === "create") {
          if (has("no-publish")) fail("could not upload");
          const all = JSON.parse(fs.readFileSync(dir + "/releases.json"));
          all.push({ tagName: a[2], isDraft: false, publishedAt: new Date().toISOString(), target: value("--target") });
          fs.writeFileSync(dir + "/releases.json", JSON.stringify(all)); log("publish " + a[2] + " " + value("--target"));
        } else if (a[0] === "repo") {
          console.log("PUBLIC");
        } else if (a[0] === "api") {
          const commit = /compare\/(\w+)\.\.\.main$/.exec(a[1])?.[1];
          try { git("merge-base", "--is-ancestor", commit, "main"); } catch { fail("Not Found"); }
          console.log("ahead");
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
            for d in ["gh", "tickets", "tmp", "home/someone", "work/release", "work/images/step"] {
                fs::create_dir_all(t.join(d)).unwrap();
            }
            for f in ["release/github.mjs", "release/common.mjs", "release/repository", "images/step/secrets.mjs"] {
                fs::copy(repository().join(f), t.join("work").join(f)).unwrap();
            }
            put(&t.join("gh.js"), GH);
            let own = serde_json::json!({ "products": [{ "slug": "pdf", "key": "PDF" }, { "slug": "mandalia", "key": "MDL", "old_keys": ["MAND"] }] });
            put(&t.join("tickets/status.json"), &own.to_string());
            let docker = r#"[ "$*" = "exec mandalia-engine mandalia status --json" ] && exec cat "$TICKETS/status.json"
[ "$1 $2 $3 $4 $5 $7" = "exec mandalia-engine mandalia ticket show --json" ] && cat "$TICKETS/$6.json" || { echo "No such container" >&2; exit 1; }"#;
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
            // A review's picture, which can show the person's data.
            let picture = serde_json::json!({ "name": "THE-PICTURE.png", "added_by": "review", "criterion": "THE-CRITERION" });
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
                "comments": [{ "body": "THE-COMMENT" }], "attachments": [{ "name": "THE-ATTACHMENT" }, picture], "attempts": attempts,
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
        w.good("MDL-3");
        let first = w.finished("MDL-3: Say hello", "hello.txt", "hello\n");
        let second = w.commit("Version 0.2.0", "version.txt", "0.2.0\n");
        let third = w.finished("MDL-3: Say hello again", "hello.txt", "hello again\n");
        put(&w.t.join("gh/not-yet"), "");
        let before = w.git(&["rev-parse", "main"]);

        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        let pulls = w.pulls();
        let of = |f: &str| pulls.iter().map(|p| p[f].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(of("title"), ["MDL-3: Say hello", "Version 0.2.0", "MDL-3: Say hello again"]);
        assert_eq!(of("headRefOid"), [first, second, third.clone()]);
        // The ticket was finished twice, so the second time its name is taken.
        assert_eq!(of("head"), ["mdl-3".to_owned(), "version-0.2.0".to_owned(), format!("mdl-3-{}", &third[..8])]);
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
    fn a_performance_hunts_numbers_head_its_pull_request() {
        let w = World::new("hunted");
        w.good("MDL-4");
        let file = w.t.join("tickets/MDL-4.json");
        let mut answer: serde_json::Value = serde_json::from_str(&read(&file)).unwrap();
        answer["measured"] = serde_json::json!({ "conditions": [{ "condition": "Opening the board", "before": 2.1, "after": 0.3, "unit": "seconds", "variation": 0.1 }], "risk": "low", "why_risk": "One query changes." });
        put(&file, &answer.to_string());
        w.finished("MDL-4: Load the board faster", "fast.txt", "fast\n");
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        let text = w.pulls()[0]["text"].as_str().unwrap().to_owned();
        assert!(text.starts_with("10WH (10x Win Hunt)\n\n- Opening the board: 0.3 seconds, before 2.1\nRisk left: low. One query changes.\n\nSomething is different now."), "{text}");
    }

    #[test]
    fn a_broken_off_run_goes_on_where_it_stopped() {
        for at in ["pushed", "opened", "merged"] {
            let w = World::new(at);
            w.good("MDL-1");
            w.good("MDL-2");
            w.finished("MDL-1: One", "one.txt", "one\n");
            w.finished("MDL-2: Two", "two.txt", "two\n");
            let (code, out) = w.send_with(&[], &[("GH_BREAK", at)]);
            assert_eq!(code, -1, "{at}: {out}");
            assert!(w.github(&["for-each-ref", "refs/heads/mdl-1"]).contains("mdl-1"), "{at}");

            let (code, out) = w.send();
            assert_eq!(code, 0, "{at}: {out}");
            assert_eq!(read(&w.t.join("gh/log")), "create mdl-1\nmerge mdl-1\ncreate mdl-2\nmerge mdl-2\n", "{at}");
            assert_eq!(w.refs().lines().count(), 1, "{at}: {}", w.refs());
            assert!(w.same_files(), "{at}");
        }
    }

    #[test]
    fn a_secret_stops_everything_before_the_push() {
        let w = World::new("secret");
        w.good("MDL-1");
        w.finished("MDL-1: One", "one.txt", "one\n");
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
        w.ticket("MDL-2", &format!("Write to {email}"), &[("review", "ok")]);
        w.finished("MDL-2: Two", "two.txt", "two\n");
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

    /// `package.json` and `package-lock.json` as npm writes them for the package pg, and one with
    /// password-prompt. Put together here, as this file is searched too.
    fn package_files(w: &World) {
        let (pg, prompt) = (["pg", "pass"].concat(), ["pass", "word-prompt"].concat());
        let json = format!("{{\n  \"dependencies\": {{\n    \"{pg}\": \"^1.0.5\",\n    \"{prompt}\": \"^1.1.3\"\n  }}\n}}\n");
        put(&w.work().join("package.json"), &json);
        let pg_itself = format!("\"node_modules/pg\": {{\n  \"dependencies\": {{\n    \"{pg}\": \"1.0.5\"\n  }}\n}},\n");
        let its_own = format!("\"node_modules/{pg}\": {{\n  \"version\": \"1.0.5\",\n  \"dependencies\": {{\n    \"split2\": \"^4.1.0\"\n  }}\n}},\n");
        let older = format!("\"node_modules/old-pg\": {{\n  \"dependencies\": {{\n    \"{pg}\": \"1.x\"\n  }}\n}}\n");
        w.commit("Add pg", "package-lock.json", &format!("{{\n\"packages\": {{\n{pg_itself}{its_own}{older}}}\n}}\n"));
    }

    #[test]
    fn a_package_with_a_version_is_not_taken_for_a_password() {
        let w = World::new("versions");
        package_files(&w);
        let pg = ["pg", "pass"].concat();
        w.commit("pnpm", "web/pnpm-lock.yaml", &format!("    dependencies:\n      {pg}: 1.0.5\n"));
        w.commit("Shrinkwrap", "npm-shrinkwrap.json", &format!("\"{pg}\": \">= 2.1.2 < 3.0.0\"\n\"{pg}\": \"~1.2 || 1.0.0-beta.19\"\n"));
        w.commit("Cargo", "crates/a/Cargo.toml", &format!("r{} = \">=7.3, <8\"\n", ["pass", "word"].concat()));
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        assert!(w.same_files(), "{out}");
    }

    #[test]
    fn a_password_in_a_lock_file_is_still_found() {
        let w = World::new("lock-password");
        package_files(&w);
        let line = format!("{{ \"{}\": \"{}\" }}\n", ["pass", "word"].concat(), ["hunter2", "-for-real"].concat());
        let held = w.commit("A password", "web/package-lock.json", &line);
        let refs = w.refs();
        let (code, out) = w.send();
        // It is the only finding: the versions before it are none.
        let expected = format!("there is a password in web/package-lock.json, commit {}.", &held[..8]);
        assert!(code == 1 && out.contains(&expected), "{out}");
        w.untouched(&refs);
    }

    #[test]
    fn a_foreign_change_on_github_stops_the_run() {
        let w = World::new("foreign");
        w.good("MDL-1");
        w.finished("MDL-1: One", "one.txt", "one\n");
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
        assert!(pulls[0]["text"].as_str().unwrap().contains("MDL-1: One"));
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
        w.ticket("MDL-1", "One.", &[("review", "work"), ("review", "ok"), ("review", "environment")]);
        w.finished("MDL-1: One", "one.txt", "one\n");
        w.finished("MDL-2: Two", "two.txt", "two\n");
        for attempts in [&[("review", "ok"), ("review", "work"), ("review", "stopped")][..], &[("check", "ok"), ("review", "usage")]] {
            w.ticket("MDL-2", "Two.", attempts);
            let (code, out) = w.send();
            assert!(code == 1 && out.contains("MDL-2 was not sent"), "{out}");
            // What came before it went; it did not.
            assert_eq!(w.pulls().len(), 1, "{out}");
            assert_eq!(w.refs().lines().count(), 1);
        }
    }

    #[test]
    fn a_history_with_both_keys_is_sent_to_github() {
        let w = World::new("keys");
        // From before the key changed, and after. Each is asked about by the name in its title.
        w.good("MAND-3");
        w.good("MDL-4");
        w.finished("MAND-3: Say hello", "hello.txt", "hello\n");
        w.finished("MDL-4: Say goodbye", "bye.txt", "bye\n");
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        let of = |field: &str| w.pulls().iter().map(|p| p[field].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(of("title"), ["MAND-3: Say hello", "MDL-4: Say goodbye"]);
        assert_eq!(of("head"), ["mand-3", "mdl-4"]);
        assert!(w.pulls().iter().all(|p| p["text"].as_str().unwrap().contains("Something is different now.")));
    }

    #[test]
    fn a_newer_copy_of_a_library_is_sent_without_a_review() {
        let w = World::new("copy");
        let update = |key: &str, attempts: &[(&str, &str)]| {
            w.ticket(key, "Newest Petal: rounder corners.", attempts);
            let at = w.t.join(format!("tickets/{key}.json"));
            put(&at, &read(&at).replace(r#""plain_summary":"#, r#""takes":"petal","plain_summary":"#));
        };
        update("MDL-1", &[("check", "ok"), ("merge", "ok")]);
        w.finished("MDL-1: Take in the newest Petal", "vendor/petal/a.ts", "two\n");
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        assert!(w.pulls()[0]["text"].as_str().unwrap().contains("Only the version of a library moved"));

        // Anything beside the copy was written by someone, and needs its review.
        update("MDL-2", &[("check", "ok"), ("merge", "ok")]);
        w.finished("MDL-2: Take in the newest Petal", "adapted.ts", "fitted\n");
        let (code, out) = w.send();
        assert!(code == 1 && out.contains("MDL-2 was not sent"), "{out}");
        assert_eq!(w.pulls().len(), 1);
    }

    #[test]
    fn a_newer_package_of_a_library_is_sent_without_a_review() {
        let package = |number: &str, react: &str| format!(r#"{{"dependencies":{{"petal":"https://github.com/o/petal/releases/download/v{number}/petal-{number}.tgz","react":"{react}"}}}}"#);
        let w = World::new("raise");
        w.commit("MDL-1: Add the pages", "web/package.json", &package("0.1.0", "1"));
        w.good("MDL-1");
        let update = |key: &str, text: String| {
            w.ticket(key, "Newest Petal.", &[("check", "ok"), ("merge", "ok")]);
            let at = w.t.join(format!("tickets/{key}.json"));
            put(&at, &read(&at).replace(r#""plain_summary":"#, r#""takes":"petal","plain_summary":"#));
            w.finished(&format!("{key}: Take in the newest Petal"), "web/package.json", &text);
        };
        update("MDL-2", package("0.2.0", "1"));
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
        assert!(w.pulls()[1]["text"].as_str().unwrap().contains("Only the version of a library moved"));
        // Another package changed beside it was written by someone.
        update("MDL-3", package("0.3.0", "2"));
        let (code, out) = w.send();
        assert!(code == 1 && out.contains("MDL-3 was not sent"), "{out}");
    }

    #[test]
    fn only_what_came_before_its_merge_counts_for_a_copy_of_a_library() {
        // The steps before the merge of the copy, those after it, and whether it may be sent.
        type Steps<'a> = &'a [(&'a str, &'a str)];
        let cases: [(&str, Steps, Steps, bool); 5] = [
            ("control", &[("check", "work"), ("build", "ok"), ("check", "work"), ("check", "ok")], &[("release", "ok")], true),
            // Set aside after a review, then started afresh by a newer version that fits as it is.
            ("afresh", &[("check", "work"), ("build", "ok"), ("check", "ok"), ("review", "work"), ("check", "ok")], &[("release", "ok")], true),
            // It landed but could not start, and what was then built on it did not pass.
            ("later", &[("check", "ok")], &[("release", "work"), ("build", "ok"), ("check", "ok"), ("review", "work")], true),
            ("refused", &[("check", "ok"), ("review", "work")], &[], false),
            ("unchecked", &[("review", "work"), ("check", "ok"), ("check", "work")], &[], false),
        ];
        let one = |(name, before, after, sent): (&str, Steps, Steps, bool), recorded: bool| {
            let w = World::new(&format!("counts-{name}-{recorded}"));
            w.ticket("MDL-1", "Newest Petal.", &[before, &[("merge", "ok")], after].concat());
            let commit = w.finished("MDL-1: Take in the newest Petal", "vendor/petal/a.ts", "two\n");
            let at = w.t.join("tickets/MDL-1.json");
            let mut answer: serde_json::Value = serde_json::from_str(&read(&at)).unwrap();
            answer["ticket"]["takes"] = "petal".into();
            if recorded {
                answer["attempts"][before.len()]["output_commit"] = commit.into();
            }
            put(&at, &answer.to_string());
            w.good("MDL-2");
            w.finished("MDL-2: Something else", "two.txt", "two\n");
            let (code, out) = w.send();
            assert_eq!((code, w.pulls().len()), if sent { (0, 2) } else { (1, 0) }, "{name}: {out}");
            assert!(!sent || w.pulls()[0]["text"].as_str().unwrap().contains("Only the version of a library moved"), "{name}");
            // Nothing is left to stop at the next time.
            assert_eq!(w.send().0, code, "{name}");
        };
        std::thread::scope(|all| {
            for case in cases {
                all.spawn(move || one(case, true));
                // Without a record of the merge there is no telling what came after it.
                if case.0 != "later" {
                    all.spawn(move || one(case, false));
                }
            }
        });
    }

    #[test]
    fn without_a_sign_in_or_in_a_dry_run_nothing_is_sent() {
        let w = World::new("dry");
        w.finished("MDL-1: One", "one.txt", "one\n");
        let refs = w.refs();
        let two = |(code, out): (i32, String), words: &str| {
            assert!(code == 2 && out.contains(words) && out.trim().lines().count() == 1, "{code}: {out}");
            w.untouched(&refs);
        };
        two(w.send(), "mandalia did not answer about MDL-1");
        w.good("MDL-1");
        two(w.send_with(&[], &[("MANDALIA_GITHUB_REMOTE", "/nowhere/at/all")]), "GitHub could not be reached");
        put(&w.t.join("gh/signed-out"), "");
        two(w.send(), "not signed in");
        fs::remove_file(w.t.join("gh/signed-out")).unwrap();

        let (code, out) = w.send_with(&["--dry-run"], &[]);
        assert!(code == 0 && out.contains("Would send") && out.contains("mdl-1") && out.contains("Something is different now."), "{out}");
        w.untouched(&refs);
    }

    #[test]
    fn two_runs_at_once_do_not_collide() {
        let w = World::new("lock");
        w.good("MDL-1");
        w.finished("MDL-1: One", "one.txt", "one\n");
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

        w.good("MDL-2");
        w.finished("MDL-2: Two", "two.txt", "two\n");
        assert_eq!(w.send_with(&[], &[("GH_BREAK", "pushed")]).0, -1);
        assert_eq!(fs::read_dir(w.t.join("tmp")).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with("mandalia-github-")).count(), 1);
        let (code, out) = w.send();
        assert_eq!(code, 0, "{out}");
    }

    // ---- release/auto.mjs ----------------------------------------------------------------------

    /// mandalia inside its container: its tickets and status, from files of the test.
    const MANDALIA: &str = r#"
        const fs = require("fs"), a = process.argv.slice(2), t = process.env.T;
        const read = (f, or) => (fs.existsSync(t + "/" + f) ? fs.readFileSync(t + "/" + f, "utf8") : or);
        const tickets = JSON.parse(read("tickets.json", "[]"));
        const value = (f) => a[a.indexOf(f) + 1];
        const running = () => read("installed", "0.1.0").trim();
        if (a[0] === "compose") {
          // An image that is not here is never fetched from somewhere else.
          if (a[a.indexOf("--pull") + 1] !== "never") process.exit(1);
          // Starts what .env says, and prints the password, as Compose can.
          const env = fs.readFileSync(value("--env-file"), "utf8");
          fs.writeFileSync(t + "/installed", /ENGINE_IMAGE=.*:(.*)/.exec(env)[1]);
          const theirs = ["NAME", "PORT", "PRODUCTS", "DB_PASSWORD", "ENGINE_IMAGE", "STEP_IMAGE", "DB_IMAGE", "RELEASES", "MANDALIA_FOLDER"].filter((n) => n in process.env);
          fs.appendFileSync(process.env.GH_DIR + "/log", "up " + running() + (theirs.length ? " with " + theirs : "") + "\n");
          console.log(env);
          console.error(env);
          process.exit(0);
        }
        if (a.slice(0, 3).join(" ") !== "exec mandalia-engine mandalia" || read("dead-" + running()) !== undefined) process.exit(1);
        const [what, verb, key] = a.slice(3);
        if (what === "open") {
          console.log("http://localhost:7700/enter?k=once");
        } else if (what === "status") {
          // What a test says of the product "pdf" for this version: its state, or "gone".
          const state = read("state-" + running(), "running");
          const pdf = state === "gone" ? [] : [{ slug: "pdf", run_state: state }];
          const own = { slug: "mandalia", key: "MDL", old_keys: ["MAND"], run_state: "stopped" };
          console.log(JSON.stringify({ version: running(), products: [...pdf, { slug: "old", run_state: "stopped" }, own] }));
        } else if (verb === "list") {
          // As mandalia does, the list names only the unfinished tickets one waits for.
          const open = (key) => tickets.find((o) => o.key === key)?.status !== "done";
          console.log(JSON.stringify(tickets.filter((k) => value("--status").split(",").includes(k.status)).map((k) => ({ ...k, waits_for: k.waits_for.filter(open) }))));
        } else if (verb === "show") {
          // As mandalia does, a key it had leads to the same ticket.
          const ticket = tickets.find((k) => k.key === key.replace(/^MAND-/, "MDL-"));
          const links = (ticket.waits_for ?? []).map((k) => ({ kind: "depends_on", outgoing: true, key: k }));
          const children = tickets.filter((k) => ticket.id !== undefined && k.parent_id === ticket.id);
          console.log(JSON.stringify({ ticket, links, children, attempts: [{ id: 1, kind: "review", state: "finished", outcome: "ok" }] }));
        } else if (what === "release" && verb === "done") {
          fs.writeFileSync(t + "/released.json", JSON.stringify(a.slice(5)));
        } else if (verb === "add") {
          tickets.push({ key: "MDL-" + (100 + tickets.length), title: value("--title"), body: value("--body"), type: value("--type"), priority: value("--priority"), status: "todo", waits_for: [] });
          fs.writeFileSync(t + "/tickets.json", JSON.stringify(tickets));
        } else process.exit(1);
    "#;

    const CHECK: &str = r#"echo check >> "$GH_DIR/log"
echo "MANDALIA_KEY=${MANDALIA_KEY-unset}" > "$T/seen"
# A command that never ends.
if [ -e "$T/hangs" ]; then sleep 120 & echo "$$ $!" > "$T/pids"; wait; fi
# A folder of the copy that cannot be removed.
if [ -e "$T/held" ]; then mkdir held && touch held/file && chmod 500 held && echo "the first failure" && exit 1; fi
if [ -e "$T/broken-check" ]; then
  echo "error in $HOME/someone-elses/file.rs"
  cat "$T/broken-check"
  exit 1
fi
"#;

    const BUILD: &str = r#"set -e
cd "$(dirname "$0")/.."
echo build >> "$GH_DIR/log"
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=dist/mandalia-$v
mkdir -p "$out"
cp -r install/. "$out/"
cp -r plugin "$out/"
for p in engine step db; do echo "$p" > "$out/$p.tar.gz"; done
echo "start file $v" > "$out/compose.yaml"
node -e '
const fs = require("fs"), [out, version] = process.argv.slice(1);
const sum = (f) => require("crypto").createHash("sha256").update(fs.readFileSync(out + "/" + f)).digest("hex");
fs.writeFileSync(out + "/release.json", JSON.stringify({ version, gigabytes: 1, releases: "https://github.com/ww-tools/mandalia/releases/latest/download/",
  notes: fs.readFileSync("release/notes.txt", "utf8").trim(), key: fs.readFileSync("crates/engine/release-key.pub", "utf8").trim(),
  engine: "mandalia/engine:" + version, step: "mandalia/step:" + version, db: "postgres:" + version, engine_sha256: sum("engine.tar.gz"), step_sha256: sum("step.tar.gz"), db_sha256: sum("db.tar.gz"), compose_sha256: sum("compose.yaml") }, null, 2));
' "$out" "$v"
"#;

    const INSTALL: &str = r#"here=$(cd "$(dirname "$0")" && pwd)
echo "install ${here##*/} YES=$YES NO_OPEN=$NO_OPEN NAME=${NAME-unset}" >> "$GH_DIR/log"
if [ -e "$T/broken-install" ]; then cat "$T/broken-install"; exit 1; fi
# Work that is finished while the installer runs.
if [ -e "$T/newer" ]; then
  rm "$T/newer"
  cd "$T/work" && echo newer > roles-newer.md && git add roles-newer.md && git commit -q -m "MDL-9: Newer work"
fi
[ ! -e "$T/sign-out" ] || { rm "$T/sign-out"; touch "$GH_DIR/signed-out"; }
[ -e "$T/stays-old" ] || { v=${here##*-}; echo "$v" > "$T/installed"; }
# As the installers do where mandalia is installed already.
f="$HOME/.mandalia/.env"
if [ -f "$f" ] && [ ! -e "$T/stays-old" ]; then
  cp "$f" "$f.before"
  sed "s/^ENGINE_IMAGE=.*/ENGINE_IMAGE=mandalia\/engine:$v/" "$f.before" > "$f"
  cp "$HOME/.mandalia/compose.yaml" "$f.compose"
  cp "$here/compose.yaml" "$HOME/.mandalia/compose.yaml"
fi
# The installer gives up on a slow new version that has already changed the database, and puts the
# files before back itself.
if [ -e "$T/fell-back" ]; then
  cp "$f.before" "$f"
  cp "$f.compose" "$HOME/.mandalia/compose.yaml"
  echo 0.1.0 > "$T/installed"
  touch "$T/dead-0.1.0"
  echo "mandalia did not start."
  exit 1
fi
[ ! -e "$T/old-breaks" ] || touch "$T/dead-0.1.0"
# The computer is switched off before the run can look.
[ ! -e "$T/die" ] || { rm "$T/die"; kill -9 $(ps -o ppid= -p $PPID) $PPID; }
"#;

    /// The owner's folder with version 0.1.0 published two days ago, and everything around it.
    struct Owner {
        w: World,
        port: u16,
        key: PathBuf,
    }

    impl std::ops::Deref for Owner {
        type Target = World;
        fn deref(&self) -> &World {
            &self.w
        }
    }

    /// Answers as mandalia's door does: the running product's page opens, unless a test has closed
    /// it for the version that runs. A version named in a file `pass-…` asks for a pass first, as
    /// `crates/app/src/entry.rs` does, so that nothing is heard of the product without one.
    fn door(t: PathBuf) -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().map_while(Result::ok) {
                let mut asked = [0; 2048];
                let n = std::io::Read::read(&mut s, &mut asked).unwrap_or(0);
                let asked = String::from_utf8_lossy(&asked[..n]).to_lowercase();
                let path = asked.split(' ').nth(1).unwrap_or("");
                let version = fs::read_to_string(t.join("installed")).unwrap_or_else(|_| "0.1.0".into());
                let version = version.trim();
                let product = asked.contains("host: pdf.localhost:");
                let found = !t.join(format!("closed-{version}")).exists() && product;
                let asks = t.join(format!("pass-{version}")).exists();
                let at = |status: &str, to: String| format!("{status}\r\nlocation: {to}");
                let answer = if asks && path.starts_with("/enter?k=once") {
                    "303 See Other\r\nset-cookie: mandalia=in; HttpOnly".into()
                } else if asks && path.starts_with("/pass?to=pdf") && asked.contains("cookie: mandalia=in") {
                    at("303 See Other", format!("http://pdf.localhost:{port}/_mandalia/pass?k=code"))
                } else if asks && product && path.starts_with("/_mandalia/pass?k=code") {
                    "303 See Other\r\nset-cookie: mandalia_entry=held; HttpOnly".into()
                } else if asks && product && !asked.contains("cookie: mandalia_entry=held") {
                    at("303 See Other", format!("http://localhost:{port}/pass?to=pdf&at=%2F"))
                } else if found {
                    "200 OK".into()
                } else {
                    "503 Service Unavailable".into()
                };
                let _ = s.write_all(format!("HTTP/1.1 {answer}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes());
            }
        });
        port
    }

    fn ago(hours: i64) -> String {
        (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc3339()
    }

    impl Owner {
        fn new(name: &str) -> Owner {
            let w = World::new(&format!("auto-{name}"));
            let work = w.work();
            copy(&repository().join("release"), &work.join("release"));
            put(&work.join("release/build.sh"), BUILD);
            put(&work.join("release/notes.txt"), "Old notes.\n");
            put(&work.join("check"), CHECK);
            put(&work.join("install/install.sh"), INSTALL);
            put(&work.join("install/compose.yaml"), "services: {}\n");
            put(&work.join("plugin/.claude-plugin/plugin.json"), "{ \"version\": \"0.1.0\" }\n");
            put(&work.join("Cargo.toml"), "[workspace.package]\nversion = \"0.1.0\"\n");
            let lock: String = ["app", "domain", "engine", "store"].iter().map(|p| format!("[[package]]\nname = \"{p}\"\nversion = \"0.1.0\"\n\n")).collect();
            put(&work.join("Cargo.lock"), &lock);
            put(&work.join(".gitignore"), "dist/\n");
            put(&w.t.join("mandalia.js"), MANDALIA);
            stand_ins(&w.t.join("bin"), &[("docker", "exec node \"$T/mandalia.js\" \"$@\"")]);
            let key = w.t.join("key.pem");
            fs::create_dir_all(work.join("crates/engine")).unwrap();
            let o = run(Command::new("node").args(["release/sign.mjs", "key"]).current_dir(&work).env("MANDALIA_KEY", &key), "");
            assert!(o.status.success(), "{}", said(&o));
            w.commit("Version 0.1.0", "start.txt", "release\n");
            w.github(&["fetch", "-q", "../work", "+main:main"]);
            let port = door(w.t.clone());
            let o = Owner { w, port, key };
            o.released(48);
            o
        }

        /// GitHub's releases: version 0.1.0, published so many hours ago.
        fn released(&self, hours: i64) {
            let all = serde_json::json!([{ "tagName": "v0.1.0", "isDraft": false, "publishedAt": ago(hours) }]);
            put(&self.t.join("gh/releases.json"), &all.to_string());
        }

        fn tickets(&self) -> Vec<serde_json::Value> {
            serde_json::from_str(&read(&self.t.join("tickets.json"))).unwrap_or_default()
        }

        /// Puts a ticket on the list, in place of one with the same number.
        fn set_ticket(&self, n: u32, change: serde_json::Value) {
            let key = format!("MDL-{n}");
            let mut ticket = serde_json::json!({ "key": key, "title": format!("Ticket {n}"), "type": "feature", "priority": "medium", "labels": [], "status": "done", "waits_for": [], "plain_summary": format!("Thing {n} is new. More about it.") });
            ticket.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let mut all = self.tickets();
            all.retain(|t| t["key"] != key.as_str());
            all.push(ticket);
            put(&self.t.join("tickets.json"), &serde_json::to_string(&all).unwrap());
        }

        /// A ticket that is done, with its work on main.
        fn done(&self, n: u32, file: &str, change: serde_json::Value) {
            self.set_ticket(n, change);
            self.finished(&format!("MDL-{n}: Change {n}"), file, &format!("{n}\n"));
        }

        fn auto_with(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
            let mut c = Command::new("node");
            c.arg("release/auto.mjs").args(args).current_dir(self.work());
            self.set(&mut c);
            c.env("T", &self.t).env("MANDALIA_KEY", &self.key).env("MANDALIA_RELEASE_PORT", self.port.to_string()).env("MANDALIA_RELEASE_WAIT", "1500");
            // As WSL has it.
            c.env("NAME", "a-computer");
            for (name, value) in env {
                if value.is_empty() {
                    c.env_remove(name);
                } else {
                    c.env(name, value);
                }
            }
            let o = run(&mut c, "");
            (o.status.code().unwrap_or(-1), said(&o))
        }

        fn auto(&self) -> (i32, String) {
            self.auto_with(&[], &[])
        }

        /// What a dry run decides.
        fn would(&self, words: &str) {
            let (code, out) = self.auto_with(&["--dry-run"], &[]);
            assert!(code == 0 && out.contains(words), "{words}: {out}");
        }

        fn log(&self) -> String {
            read(&self.t.join("gh/log"))
        }

        fn releases(&self) -> Vec<serde_json::Value> {
            serde_json::from_str(&read(&self.t.join("gh/releases.json"))).unwrap()
        }

        fn state(&self) -> PathBuf {
            self.t.join("home/someone/.mandalia-release")
        }

        fn head(&self) -> String {
            self.git(&["rev-parse", "main"])
        }
    }

    /// Whether a process is there and more than what is left until its parent has asked about it.
    fn running(pid: &str) -> bool {
        let o = Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
        let state = String::from_utf8_lossy(&o.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    #[test]
    fn a_test_starts_a_step_that_starts_a_child_of_its_own_lets_the_time_limit_pass_and_finds_neither_of_them_running() {
        let o = Owner::new("late");
        o.done(1, "roles/a.md", serde_json::json!({}));
        put(&o.t.join("hangs"), "");
        let (code, out) = o.auto_with(&[], &[("MANDALIA_RELEASE_STEP_LIMIT", "20000")]);
        let late = "Out of time: the check and build of version 0.2.0 did not end within 20 seconds";
        assert!(code == 1 && out.contains(late), "{out}");
        let pids = read(&o.t.join("pids"));
        let pids: Vec<&str> = pids.split_whitespace().collect();
        assert_eq!(pids.len(), 2, "{out}");
        // Ending them takes the computer a moment.
        for _ in 0..20 {
            if !pids.iter().any(|p| running(p)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        for pid in pids {
            assert!(!running(pid), "{pid} still runs");
        }
        assert!(read(&o.state().join("log")).contains(late), "{out}");
        assert!(o.tickets().iter().any(|t| t["body"].as_str().is_some_and(|b| b.contains("ran out of time") && b.contains(late))), "{out}");
        assert!(!o.state().join("copy").exists(), "{out}");
    }

    #[test]
    fn a_child_that_holds_the_output_of_an_ended_program_is_ended_at_the_time_limit() {
        let late = std::env::temp_dir().join(format!("mandalia-within-{}", std::process::id()));
        let within = concat!(env!("CARGO_MANIFEST_DIR"), "/../../release/within.mjs");
        let script = r#"node "$0" 2000 sh -c 'sleep 60 & echo $!' 3>"$1""#;
        let o = Command::new("sh").args(["-c", script, within]).arg(&late).output().unwrap();
        let pid = String::from_utf8_lossy(&o.stdout).trim().to_owned();
        assert_eq!(read(&late), "late");
        fs::remove_file(&late).unwrap();
        for _ in 0..20 {
            if !running(&pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!pid.is_empty() && !running(&pid), "{pid} still runs");
    }

    /// Runs JavaScript that has `command` of tests/command.mjs, as an argument of `before`, and gives
    /// what it printed. `$F` is a file for the ids of what it starts, which must all be ended after.
    fn leaves_nothing(name: &str, before: &[&str], script: &str) -> String {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let pids = std::env::temp_dir().join(format!("mandalia-{name}-{}", std::process::id()));
        let script = format!("const {{ command }} = await import('{root}/tests/command.mjs'); {script}");
        let node = ["node", "--input-type=module", "-e", &script];
        let all = [before, &node].concat();
        let o = Command::new("sh").args(["-c", "exec \"$@\" 3>/dev/null", "sh"]).args(all).current_dir(root).env("F", &pids).output().unwrap();
        let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let started = read(&pids);
        fs::remove_file(&pids).unwrap();
        assert_eq!(started.split_whitespace().count(), 2, "{out}");
        for _ in 0..20 {
            if !started.split_whitespace().any(running) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        for pid in started.split_whitespace() {
            assert!(!running(pid), "{pid} still runs: {out}");
        }
        out
    }

    #[test]
    fn a_scenario_command_that_never_ends_fails_by_name_and_leaves_nothing_running() {
        let script = r#"try { command('sleep 60 & echo $$ $! > "$F"; wait', { timeout: 3000 }); } catch (e) { console.log(e.message); }
            console.log(command('cat; echo "a b"', { input: 'in ' }));
            try { command('echo why >&2; exit 3'); } catch (e) { console.log(e.message); }"#;
        let out = leaves_nothing("command", &[], script);
        assert!(out.contains("no end after 3 s: sleep 60") && out.contains("in a b\n") && out.contains("Command failed: echo why >&2; exit 3\nwhy"), "{out}");
    }

    #[test]
    fn a_step_that_runs_out_of_time_during_a_scenario_command_ends_that_too() {
        // The command has a process group of its own, inside that of the step.
        leaves_nothing("nested", &["node", "release/within.mjs", "5000"], r#"command('sleep 60 & echo $$ $! > "$F"; wait')"#);
    }

    #[test]
    fn a_copy_that_cannot_be_removed_does_not_hide_the_first_failure() {
        let o = Owner::new("held");
        o.done(1, "roles/a.md", serde_json::json!({}));
        put(&o.t.join("held"), "");
        let (code, out) = o.auto();
        let held = o.state().join("copy/held");
        // Whoever may remove everything, as root does, cannot make such a folder.
        if held.exists() {
            let stays = "copy could not be removed";
            assert!(code == 1 && out.contains("the first failure") && out.find("the first failure") < out.find(stays), "{out}");
            assert!(out.trim_end().ends_with("The check or build of version 0.2.0 failed. Nothing was published."), "{out}");
            assert_eq!(o.tickets().len(), 2, "{out}");
            // The next try says the same in plain words and does not count as a failure of the release.
            let (code, out) = o.auto_with(&["--again"], &[]);
            assert!(code == 2 && out.contains(stays) && out.contains("No release can be built"), "{out}");
            Command::new("chmod").arg("700").arg(&held).status().unwrap();
        }
    }

    #[test]
    fn a_release_is_made_only_when_it_is_time() {
        let o = Owner::new("time");
        let own = ["tests/a.mjs", "web/tests/a.ts", "docs/a.md", "release/a.sh", "tools/a.sh", "check", "cargo.sh", "CLAUDE.md", ".gitattributes"];
        for (n, file) in (1..).zip(own) {
            if file == "check" {
                o.set_ticket(n, serde_json::json!({}));
                o.finished(&format!("MDL-{n}: Check"), file, &format!("{CHECK}# more\n"));
            } else {
                o.done(n, file, serde_json::json!({}));
            }
        }
        // A commit without a ticket is not one.
        o.commit("By hand", "roles/by-hand.md", "x\n");
        o.would("No release: nothing a person would notice is new since version 0.1.0.");
        for (n, file) in (20..).zip(["roles/a.md", "plugin/a.md", "template/CLAUDE.md", "images/a.sh", "install/a.sh", "web/src/a.ts"]) {
            let one = Owner::new(&format!("time-{n}"));
            one.done(n, file, serde_json::json!({}));
            one.would("Would release version 0.2.0");
        }

        o.done(30, "roles/b.md", serde_json::json!({}));
        // Work that waits for nothing unreleased does not hold it up.
        for status in ["in_progress", "in_review", "todo", "backlog", "needs_you"] {
            o.set_ticket(31, serde_json::json!({ "status": status }));
            o.would("Would release");
        }

        o.released(19);
        o.would("No release: the last one is less than 20 hours old.");
        o.released(21);
        o.would("Would release");
        o.released(1);
        // Urgent alone is not enough: it has to be a repair.
        o.done(32, "roles/c.md", serde_json::json!({ "priority": "highest" }));
        o.done(33, "roles/d.md", serde_json::json!({ "type": "bug", "priority": "high" }));
        o.would("less than 20 hours");
        o.done(34, "roles/e.md", serde_json::json!({ "type": "bug", "priority": "highest" }));
        o.would("with an urgent repair");
        o.set_ticket(34, serde_json::json!({ "labels": ["found-while-building"], "priority": "highest" }));
        o.would("with an urgent repair");
    }

    #[test]
    fn a_ticket_that_waits_for_a_set_aside_one_does_not_hold_up_a_release() {
        let o = Owner::new("waits");
        o.released(30);
        o.done(1, "roles/a.md", serde_json::json!({}));
        for aside in ["backlog", "needs_you"] {
            o.set_ticket(2, serde_json::json!({ "status": aside }));
            o.set_ticket(3, serde_json::json!({ "status": "todo", "waits_for": ["MDL-2"] }));
            o.would("Would release");
            // Through another one.
            o.set_ticket(4, serde_json::json!({ "status": "todo", "waits_for": ["MDL-3"] }));
            o.would("Would release");
        }
        // One that will be built and waits for finished work holds it up, also in a circle.
        o.set_ticket(2, serde_json::json!({ "status": "todo", "waits_for": ["MDL-4", "MDL-1"] }));
        o.would("No release: waiting for MDL-3, MDL-4, MDL-2,");

        // A plan's tickets are inside an epic, which stays open as long as one of them does.
        for (aside, epic) in [("backlog", "in_progress"), ("needs_you", "todo")] {
            o.set_ticket(2, serde_json::json!({ "status": aside, "parent_id": 5 }));
            o.set_ticket(3, serde_json::json!({ "status": "done", "parent_id": 5 }));
            o.set_ticket(4, serde_json::json!({ "status": "done" }));
            o.set_ticket(5, serde_json::json!({ "id": 5, "type": "epic", "status": epic }));
            o.would("Would release");
            // Nor does one that waits for the whole epic.
            o.set_ticket(4, serde_json::json!({ "status": "todo", "waits_for": ["MDL-5"] }));
            o.would("Would release");
        }
        // Work inside an epic still holds it up, and the line names that work, not the epic.
        o.set_ticket(2, serde_json::json!({ "status": "todo", "parent_id": 5, "waits_for": ["MDL-1"] }));
        o.would("No release: waiting for MDL-4, MDL-2,");
    }

    #[test]
    fn only_work_that_goes_on_from_unreleased_work_holds_a_release_up() {
        let o = Owner::new("holds");
        // Released already: its commit is under the published version.
        o.done(9, "roles/old.md", serde_json::json!({}));
        o.commit("Version 0.1.0", "roles/version.md", "0.1.0\n");
        o.done(1, "roles/a.md", serde_json::json!({}));
        o.released(30);
        for status in ["in_progress", "in_review", "todo"] {
            o.set_ticket(2, serde_json::json!({ "status": status, "waits_for": ["MDL-9"] }));
            o.would("MDL-1 is new, and it does not wait for MDL-2: no finished, unreleased work is needed there.");
            o.set_ticket(2, serde_json::json!({ "status": status, "waits_for": ["MDL-1"] }));
            o.would("No release: waiting for MDL-2, which goes on from finished work");
        }
        // Through one in between.
        o.set_ticket(2, serde_json::json!({ "status": "todo", "waits_for": ["MDL-3"] }));
        o.set_ticket(3, serde_json::json!({ "status": "todo", "waits_for": ["MDL-1"] }));
        o.would("No release: waiting for MDL-2, MDL-3, which go on");
        // Finished work that nobody notices counts too.
        o.done(4, "docs/d.md", serde_json::json!({}));
        o.set_ticket(3, serde_json::json!({ "status": "done" }));
        o.set_ticket(2, serde_json::json!({ "status": "in_progress", "waits_for": ["MDL-4"] }));
        o.would("No release: waiting for MDL-2,");
        // A whole epic that is finished.
        o.set_ticket(5, serde_json::json!({ "id": 5, "type": "epic" }));
        o.set_ticket(1, serde_json::json!({ "parent_id": 5 }));
        o.set_ticket(2, serde_json::json!({ "status": "in_progress", "waits_for": ["MDL-5"] }));
        o.would("No release: waiting for MDL-2,");
        // Set aside or waiting for the owner, it holds nothing up.
        for status in ["backlog", "needs_you"] {
            o.set_ticket(2, serde_json::json!({ "status": status, "waits_for": ["MDL-1"] }));
            o.would("and no work is going on.");
        }

        o.set_ticket(2, serde_json::json!({ "status": "in_progress", "waits_for": ["MDL-1"] }));
        o.released(47);
        o.would("No release: waiting for MDL-2,");
        o.released(49);
        o.would("the last release is more than 48 hours old, so it no longer waits for MDL-2.");
        // An urgent repair waits neither for it nor for the 20 hours.
        o.released(1);
        o.done(6, "roles/e.md", serde_json::json!({ "type": "bug", "priority": "highest" }));
        o.would("with an urgent repair, and an urgent repair does not wait for MDL-2.");
    }

    #[test]
    fn repairs_raise_the_last_number_and_new_things_the_middle_one() {
        let o = Owner::new("number");
        o.done(1, "roles/a.md", serde_json::json!({ "type": "bug" }));
        o.done(2, "roles/b.md", serde_json::json!({ "labels": ["found-while-building"] }));
        o.would("Would release version 0.1.1,");
        // Something new that nobody gets does not count.
        o.done(3, "docs/c.md", serde_json::json!({}));
        o.would("Would release version 0.1.1,");
        o.done(4, "roles/d.md", serde_json::json!({ "type": "task" }));
        o.would("Would release version 0.2.0,");

        put(&o.work().join("Cargo.toml"), "[workspace.package]\nversion = \"3.4.5\"\n");
        let next = |kind: &[&str]| {
            let out = run(Command::new("node").args(["release/version.mjs", "next"]).args(kind).current_dir(o.work()), "");
            (out.status.success(), String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };
        assert_eq!(next(&[]), (true, "3.5.0".into()));
        assert_eq!(next(&["new"]), (true, "3.5.0".into()));
        assert_eq!(next(&["repair"]), (true, "3.4.6".into()));
        assert!(!next(&["first"]).0);
    }

    #[test]
    fn a_release_is_made_from_a_history_with_both_keys() {
        let o = Owner::new("bothkeys");
        // Finished before the key changed: the commit names the old one, the board the new one.
        o.set_ticket(1, serde_json::json!({ "plain_summary": "Old news (MAND-1)." }));
        o.finished("MAND-1: Change 1", "roles/a.md", "1\n");
        o.done(2, "roles/b.md", serde_json::json!({ "plain_summary": "New news." }));
        // It goes on from work the history still calls MAND-1.
        o.set_ticket(3, serde_json::json!({ "status": "in_progress", "waits_for": ["MDL-1"] }));
        o.released(30);
        o.would("No release: waiting for MDL-3, which goes on from finished work");
        o.set_ticket(3, serde_json::json!({ "status": "todo", "waits_for": [] }));
        let (code, out) = o.auto();
        assert_eq!(code, 0, "{out}");
        let version = o.git(&["log", "--all", "--format=%H", "--grep", "^Version 0.2.0$"]);
        assert_eq!(o.git(&["show", &format!("{version}:release/notes.txt")]), "- Old news.\n- New news.");
        assert_eq!(read(&o.t.join("released.json")), r#"["MDL","0.2.0","MDL-1","MDL-2"]"#);
    }

    #[test]
    fn a_release_is_installed_then_sent_then_published() {
        let o = Owner::new("order");
        let email = format!("jane.doe{}{}.com", '@', "acme-works");
        o.done(1, "roles/a.md", serde_json::json!({ "plain_summary": "You can now do more (MDL-1). Press the button to see it." }));
        o.done(2, "roles/b.md", serde_json::json!({ "type": "bug", "plain_summary": format!("Mail {email} about it.") }));
        // Sent already, so that only the look at the notes is left to find the address.
        o.github(&["fetch", "-q", "../work", "+main:main"]);
        o.set_ticket(9, serde_json::json!({}));
        put(&o.t.join("newer"), "");
        let (code, out) = o.auto();
        assert_eq!(code, 0, "{out}");

        let version = o.git(&["log", "--all", "--format=%H", "--grep", "^Version 0.2.0$"]);
        let log = o.log();
        let steps: Vec<&str> = log.lines().filter(|l| !l.starts_with("create mdl-") && !l.starts_with("merge mdl-")).collect();
        let installed = "install mandalia-0.2.0 YES=1 NO_OPEN=1 NAME=unset";
        assert_eq!(steps[..3], ["check", "build", installed], "{log}");
        assert_eq!(*steps.last().unwrap(), format!("publish v0.2.0 {version}"), "{log}");
        assert!(steps[3..steps.len() - 1].iter().any(|l| l.starts_with("merge change-")), "{log}");
        assert_eq!(read(&o.t.join("seen")), "MANDALIA_KEY=unset\n");

        // Newer work arrived and is kept; the tag is on what was built, without it.
        assert_ne!(o.head(), version);
        assert_eq!(read(&o.work().join("roles-newer.md")), "newer\n");
        assert!(o.same_files(), "{out}");
        o.git(&["merge-base", "--is-ancestor", &version, "main"]);
        assert_eq!(o.git(&["ls-tree", "--name-only", &version, "roles-newer.md"]), "");
        assert_eq!(o.git(&["show", &format!("{version}:release/notes.txt")]), "- You can now do more.");
        assert_eq!(o.releases().len(), 2);
        // The board is told which tickets went out in it.
        assert!(read(&o.t.join("released.json")).starts_with(r#"["MDL","0.2.0","MDL-"#));
        assert!(!o.state().join("copy").exists());
        assert!(read(&o.state().join("log")).contains("Version 0.2.0 is released."));
        assert!(read(&o.state().join("record.json")).contains("\"failures\": 0"));

        // Nothing is new after it but the newer work, which is too soon.
        let (code, out) = o.auto();
        assert!(code == 0 && out.contains("less than 20 hours"), "{out}");
    }

    #[test]
    fn a_failed_release_publishes_nothing_and_files_one_ticket() {
        let o = Owner::new("failed");
        o.done(1, "roles/a.md", serde_json::json!({}));
        let token = format!("sk-{}-{}", "ant", "a1".repeat(20));
        let key = format!("-----BEGIN {} KEY-----\nMC4CAQAwBQYDK2Vw\n-----END {0} KEY-----", "PRIVATE");
        let home = o.t.join("home/someone").display().to_string();
        put(
            &o.t.join("broken-check"),
            &format!("token {token}\n{key}\nFAIL  an early one\n      what it said\nok    between\nFAIL  pages\nwhat the build said\nok    after\n{}at {home}/x.rs\nFAIL rust\n", "noise\n".repeat(60)),
        );
        let head = o.head();
        // The finished work is on GitHub before the check, as every finished change is.
        o.github(&["fetch", "-q", "../work", "+main:main"]);
        let refs = o.refs();
        let nothing = |o: &Owner| {
            assert_eq!(o.releases().len(), 1);
            assert_eq!(o.refs(), refs);
            assert_eq!(o.head(), head);
            assert_eq!(o.git(&["status", "--porcelain"]), "");
            assert!(!o.state().join("copy").exists());
        };
        let (code, out) = o.auto();
        assert!(code == 1 && out.contains("The check or build of version 0.2.0 failed. Nothing was published."), "{out}");
        nothing(&o);
        let filed = |o: &Owner| o.tickets().into_iter().filter(|t| t["title"] == "Fix the failed release").collect::<Vec<_>>();
        let one = filed(&o);
        assert_eq!(one.len(), 1, "{out}");
        assert_eq!([&one[0]["type"], &one[0]["priority"]], ["bug", "highest"]);
        let body = one[0]["body"].as_str().unwrap();
        assert!(body.contains("FAIL rust") && body.contains("~/x.rs"), "{body}");
        assert!(body.contains("FAIL  an early one\n      what it said\nFAIL  pages\nwhat the build said\n[…]"), "{body}");
        for secret in [token.as_str(), "MC4CAQAwBQYDK2Vw", home.as_str()] {
            assert!(!body.contains(secret) && !out.contains(secret), "{secret}: {body}\n{out}");
        }

        // The installation fails for newer work, while that ticket is still open.
        o.set_ticket(101, serde_json::json!({ "title": "A release could not be made", "status": "backlog" }));
        o.commit("By hand", "more.txt", "more\n");
        fs::remove_file(o.t.join("broken-check")).unwrap();
        put(&o.t.join("broken-install"), "Docker did not start.\n");
        let head = o.head();
        let (code, out) = o.auto();
        assert!(code == 1 && out.contains("Version 0.2.0 could not be installed"), "{out}");
        // The open one has the earlier title, and no second one is filed.
        assert_eq!(filed(&o).len(), 0);
        assert_eq!(o.head(), head);
        assert_eq!(o.releases().len(), 1);

        // Installed, but mandalia does not say the new version.
        o.commit("By hand", "still-more.txt", "more\n");
        fs::remove_file(o.t.join("broken-install")).unwrap();
        put(&o.t.join("stays-old"), "");
        let head = o.head();
        let (code, out) = o.auto();
        assert!(code == 1 && out.contains("did not come up"), "{out}");
        assert_eq!((o.head(), o.releases().len()), (head, 1), "{out}");
    }

    #[test]
    fn failed_releases_are_not_repeated_for_ever() {
        let o = Owner::new("again");
        o.done(1, "roles/a.md", serde_json::json!({}));
        put(&o.t.join("broken-check"), "FAIL\n");
        let checks = |o: &Owner| o.log().lines().filter(|l| *l == "check").count();
        let fails = |n: usize| {
            // The ticket about the last failure is done, without new work on main.
            for t in o.tickets().iter().filter(|t| t["status"] == "todo") {
                let key: u32 = t["key"].as_str().unwrap()[5..].parse().unwrap();
                o.set_ticket(key, serde_json::json!({ "status": "done" }));
            }
            let (code, out) = o.auto();
            assert_eq!(code, 1, "{out}");
            assert_eq!(checks(&o), n, "{out}");
            out
        };
        fails(1);
        o.set_ticket(101, serde_json::json!({ "status": "done" }));
        let (code, out) = o.auto();
        assert!(code == 0 && out.contains("this state of main failed before"), "{out}");
        assert_eq!(checks(&o), 1);
        for n in [2, 3] {
            o.commit("By hand", &format!("{n}.txt"), "x\n");
            let out = fails(n);
            assert_eq!(out.contains("until you run it with --again"), n == 3, "{out}");
        }
        o.commit("By hand", "4.txt", "x\n");
        let out = fails(3);
        assert!(out.contains("--again") && out.lines().count() == 1, "{out}");
        fs::remove_file(o.t.join("broken-check")).unwrap();
        o.set_ticket(101, serde_json::json!({ "status": "done" }));
        for t in o.tickets() {
            if t["status"] == "todo" {
                let key: u32 = t["key"].as_str().unwrap()[5..].parse().unwrap();
                o.set_ticket(key, serde_json::json!({ "status": "done" }));
            }
        }
        let (code, out) = o.auto_with(&["--again"], &[]);
        assert_eq!(code, 0, "{out}");
        assert_eq!(o.releases().len(), 2, "{out}");
        assert!(read(&o.state().join("record.json")).contains("\"failures\": 0"));
    }

    #[test]
    fn an_installed_release_is_published_by_the_next_run() {
        for (name, broken, flag) in [("sending", "sign-out", "signed-out"), ("publishing", "gh/no-publish", "no-publish")] {
            let o = Owner::new(name);
            o.done(1, "roles/a.md", serde_json::json!({}));
            put(&o.t.join(broken), "");
            let (code, out) = o.auto();
            assert_eq!(code, 2, "{name}: {out}");
            assert_eq!(o.releases().len(), 1, "{name}");
            assert_eq!(o.tickets().len(), 1, "{name}: no ticket is filed");
            fs::remove_file(o.t.join("gh").join(flag)).unwrap();
            // Newer work does not make it a different release.
            o.commit("By hand", "roles/later.md", "later\n");
            let (code, out) = o.auto();
            assert_eq!(code, 0, "{name}: {out}");
            let log = o.log();
            for step in ["check", "build", "install "] {
                assert_eq!(log.lines().filter(|l| l.starts_with(step)).count(), 1, "{name}: {log}");
            }
            let version = o.git(&["log", "--all", "--format=%H", "--grep", "^Version 0.2.0$"]);
            assert!(log.contains(&format!("publish v0.2.0 {version}")), "{name}: {log}");
            assert!(o.same_files(), "{name}");
        }
    }

    #[test]
    fn without_a_key_or_in_a_dry_run_nothing_is_released() {
        let o = Owner::new("key");
        o.done(1, "roles/a.md", serde_json::json!({}));
        let (head, refs) = (o.head(), o.refs());
        let (code, out) = o.auto_with(&["--dry-run"], &[]);
        assert!(code == 0 && out.contains("Would send") && out.contains("Would release version 0.2.0") && out.contains("Thing 1 is new."), "{out}");
        assert_eq!((o.head(), o.refs(), o.log()), (head.clone(), refs, String::new()));
        assert!(!o.state().exists() && o.pulls().is_empty());
        assert_eq!(o.git(&["status", "--porcelain"]), "");

        let secret = read(&o.key).lines().nth(1).unwrap().to_owned();
        let other = o.t.join("other.pem");
        let script = "const { generateKeyPairSync: make } = require('crypto'); require('fs').writeFileSync(process.argv[1], make('ed25519').privateKey.export({ type: 'pkcs8', format: 'pem' }))";
        assert!(run(Command::new("node").args(["-e", script]).arg(&other), "").status.success());
        let text = o.t.join("text.pem");
        put(&text, "not a key\n");
        let refused = |key: &str, words: &str| {
            let (code, out) = o.auto_with(&[], &[("MANDALIA_KEY", key)]);
            let last = out.trim().lines().last().unwrap();
            assert!(code == 1 && last.starts_with("No release: ") && last.contains(words), "{words}: {out}");
            assert!(!out.contains(&secret) && !out.contains("not a key\n") && (key.is_empty() || !out.contains(key)), "{out}");
            assert!(!o.log().contains("check") && o.releases().len() == 1, "{}", o.log());
        };
        refused("", "MANDALIA_KEY is not set");
        refused(&o.t.join("none.pem").display().to_string(), "no key file");
        refused(&text.display().to_string(), "is not a key");
        refused(&other.display().to_string(), "does not fit");
        o.commit("No key yet", "crates/engine/release-key.pub", "");
        refused(&o.key.display().to_string(), "is empty");
    }

    const MADE_UP: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

    impl Owner {
        /// mandalia 0.1.0 installed, and new work to release.
        fn installed(name: &str) -> Owner {
            let o = Owner::new(name);
            o.done(1, "roles/a.md", serde_json::json!({}));
            put(&o.mandalia().join(".env"), &Owner::env("0.1.0"));
            put(&o.mandalia().join("compose.yaml"), "start file 0.1.0\n");
            o
        }

        fn mandalia(&self) -> PathBuf {
            self.t.join("home/someone/.mandalia")
        }

        fn env(version: &str) -> String {
            format!("NAME=mandalia\nDB_PASSWORD={MADE_UP}\nENGINE_IMAGE=mandalia/engine:{version}\n")
        }

        /// The version whose two files are in place.
        fn has_files_of(&self, version: &str) {
            assert_eq!(read(&self.mandalia().join(".env")), Owner::env(version));
            assert_eq!(read(&self.mandalia().join("compose.yaml")), format!("start file {version}\n"));
        }

        fn starts(&self) -> Vec<String> {
            self.log().lines().filter(|l| l.starts_with("up ")).map(String::from).collect()
        }

        /// What the ticket about the failed release says.
        fn filed(&self) -> String {
            let all: Vec<_> = self.tickets().into_iter().filter(|t| t["title"] == "Fix the failed release").collect();
            assert!(all.len() < 2);
            all.first().map_or_else(String::new, |t| t["body"].as_str().unwrap().to_owned())
        }

        /// Nothing was published, the copy is gone, and the password was shown nowhere.
        fn ended_badly(&self, out: &str) {
            assert_eq!(self.releases().len(), 1, "{out}");
            assert!(!self.state().join("before").exists(), "{out}");
            for shown in [out, &self.filed(), &read(&self.state().join("log")), &read(&self.state().join("record.json"))] {
                assert!(!shown.contains(MADE_UP), "{shown}");
            }
        }
    }

    #[test]
    fn a_version_that_leaves_a_product_closed_is_put_back() {
        let o = Owner::installed("back");
        put(&o.t.join("closed-0.2.0"), "");
        // Set in the owner's shell, and not to reach Compose.
        let theirs = ["DB_PASSWORD", "ENGINE_IMAGE", "STEP_IMAGE", "DB_IMAGE", "RELEASES", "MANDALIA_FOLDER", "PORT"].map(|n| (n, "theirs"));
        let (code, out) = o.auto_with(&[], &theirs);
        assert_eq!(code, 1, "{out}");
        o.has_files_of("0.1.0");
        assert_eq!(o.starts(), ["up 0.1.0"], "{out}");
        let words = "The version before, 0.1.0, was put back. All products open again.";
        assert!(out.contains(words) && o.filed().contains(words), "{out}{}", o.filed());
        o.ended_badly(&out);

        // Closed with the version before as well.
        let o = Owner::installed("back-closed");
        put(&o.t.join("closed-0.2.0"), "");
        // Closed only once the installer has run.
        put(&o.work().join("install/install.sh"), &format!("{INSTALL}touch \"$T/closed-0.1.0\"\n"));
        o.git(&["commit", "-q", "-am", "By hand"]);
        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        o.has_files_of("0.1.0");
        assert!(o.filed().contains("was put back. These products stay closed: pdf. So the new version may not be the cause."), "{out}{}", o.filed());
        o.ended_badly(&out);
    }

    #[test]
    fn when_the_version_before_does_not_start_the_new_one_stays() {
        let o = Owner::installed("forward");
        put(&o.t.join("closed-0.2.0"), "");
        put(&o.t.join("old-breaks"), "");
        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        o.has_files_of("0.2.0");
        assert_eq!(o.starts(), ["up 0.1.0", "up 0.2.0"], "{out}");
        let words = "The version before, 0.1.0, did not start, so the new one, 0.2.0, stays. These products are closed: pdf.";
        assert!(out.contains(words) && o.filed().contains(words), "{out}{}", o.filed());
        o.ended_badly(&out);

        // The installer has put the files before back itself, so only the download still has the new
        // ones. The new version is started all the same.
        let o = Owner::installed("forward-fell-back");
        let env = |v: &str, releases: &str| format!("{}STEP_IMAGE=mandalia/step:{v}\nDB_IMAGE=postgres:{v}\nRELEASES={releases}\n", Owner::env(v));
        put(&o.mandalia().join(".env"), &env("0.1.0", "https://example.test/"));
        put(&o.t.join("fell-back"), "");
        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        assert_eq!(o.starts(), ["up 0.1.0", "up 0.2.0"], "{out}");
        let releases = "https://github.com/ww-tools/mandalia/releases/latest/download/";
        assert_eq!(read(&o.mandalia().join(".env")), env("0.2.0", releases));
        assert_eq!(read(&o.mandalia().join("compose.yaml")), "start file 0.2.0\n");
        let words = "The version before, 0.1.0, did not start, so the new one, 0.2.0, stays. All products open.";
        assert!(out.contains(words) && o.filed().contains(words), "{out}{}", o.filed());
        o.ended_badly(&out);

        // Neither starts: the ticket waits until mandalia runs again.
        let o = Owner::installed("neither");
        put(&o.t.join("dead-0.2.0"), "");
        put(&o.t.join("old-breaks"), "");
        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("mandalia is not running. Run the installer of version 0.2.0 again"), "{out}");
        assert_eq!(o.filed(), "");
        assert!(o.state().join("copy/dist/mandalia-0.2.0/install.sh").exists());
        o.has_files_of("0.2.0");
        o.ended_badly(&out);
        fs::remove_file(o.t.join("dead-0.2.0")).unwrap();
        o.auto();
        assert!(o.filed().contains("mandalia is not running"), "{}", o.filed());
    }

    impl Owner {
        /// Version 0.2.0 stayed installed after a failed release, with main still at 0.1.0, and
        /// newer work of this type is there to release.
        fn stayed(name: &str, kind: &str) -> Owner {
            let o = Owner::installed(name);
            put(&o.t.join("closed-0.2.0"), "");
            put(&o.t.join("old-breaks"), "");
            let (code, out) = o.auto();
            assert_eq!(code, 1, "{out}");
            o.has_files_of("0.2.0");
            // The ticket about it would count as work going on.
            let mut tickets = o.tickets();
            tickets.retain(|t| t["title"] != "Fix the failed release");
            put(&o.t.join("tickets.json"), &serde_json::to_string(&tickets).unwrap());
            o.set_ticket(1, serde_json::json!({ "type": kind }));
            o.done(2, "roles/b.md", serde_json::json!({ "type": kind }));
            // Only products that open before an installation are looked at after it.
            fs::remove_file(o.t.join("closed-0.2.0")).unwrap();
            o
        }
    }

    #[test]
    fn a_release_notices_a_closed_product_behind_the_pass() {
        // Which versions ask for a pass: none, only the new one, both.
        for (name, asking) in [("pass-none", &[][..]), ("pass-new", &["0.2.0"]), ("pass-both", &["0.1.0", "0.2.0"])] {
            let o = Owner::new(name);
            for version in asking {
                put(&o.t.join(format!("pass-{version}")), "");
            }
            put(&o.t.join("home/someone/.mandalia/.env"), "NAME=mandalia\nENGINE_IMAGE=mandalia/engine:0.1.0\n");
            put(&o.t.join("home/someone/.mandalia/compose.yaml"), "services: {}\n");
            put(&o.t.join("closed-0.2.0"), "");
            o.done(1, "roles/a.md", serde_json::json!({}));
            let (code, out) = o.auto();
            assert!(code == 1 && out.contains("These products do not open again: pdf."), "{name}: {out}");
            assert!(out.contains("The version before, 0.1.0, was put back. All products open again."), "{name}: {out}");
            assert_eq!(o.releases().len(), 1, "{name}");
        }
        // One that is open behind the pass is not taken for closed.
        let o = Owner::new("pass-open");
        put(&o.t.join("pass-0.2.0"), "");
        o.done(1, "roles/a.md", serde_json::json!({}));
        let (code, out) = o.auto();
        assert!(code == 0 && out.contains("Version 0.2.0 is released."), "{out}");
    }

    #[test]
    fn a_release_after_one_that_stayed_can_be_put_back() {
        let o = Owner::stayed("after-stayed", "feature");
        put(&o.t.join("closed-0.3.0"), "");
        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("Installing version 0.3.0."), "{out}");
        o.has_files_of("0.2.0");
        assert_eq!(o.starts(), ["up 0.1.0", "up 0.2.0", "up 0.2.0"], "{out}");
        let words = "The version before, 0.2.0, was put back. All products open again.";
        assert!(out.contains(words) && o.filed().contains(words), "{out}{}", o.filed());
        o.ended_badly(&out);
    }

    #[test]
    fn a_repair_after_one_that_stayed_is_not_a_lower_version() {
        let o = Owner::stayed("repair-stayed", "bug");
        o.would("Would release version 0.2.1,");
        let (code, out) = o.auto();
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("Installing version 0.2.1."), "{out}");
        o.has_files_of("0.2.1");
        assert!(o.releases().iter().any(|r| r["tagName"] == "v0.2.1"), "{:?}", o.releases());
    }

    #[test]
    fn the_next_number_is_counted_from_the_higher_version() {
        let o = Owner::new("higher");
        let next = |main: &str, args: &[&str]| {
            put(&o.work().join("Cargo.toml"), &format!("[workspace.package]\nversion = \"{main}\"\n"));
            let out = run(Command::new("node").args(["release/version.mjs", "next"]).args(args).current_dir(o.work()), "");
            (out.status.success(), said(&out).trim().to_owned())
        };
        for (main, installed, new, repair) in [
            ("0.1.0", "0.2.0", "0.3.0", "0.2.1"),
            ("0.1.0", "0.1.0", "0.2.0", "0.1.1"),
            ("0.3.0", "0.2.0", "0.4.0", "0.3.1"),
            // As numbers, not as text.
            ("3.4.5", "3.10.0", "3.11.0", "3.10.1"),
            ("3.10.0", "3.4.5", "3.11.0", "3.10.1"),
        ] {
            assert_eq!(next(main, &["new", installed]), (true, new.into()), "{main} {installed}");
            assert_eq!(next(main, &["repair", installed]), (true, repair.into()), "{main} {installed}");
        }
        for installed in ["", "0.2", "v0.2.0", "0.2.0-rc1", "0.02.0", "0.2.0.1"] {
            let (ok, out) = next("0.1.0", &["new", installed]);
            assert!(!ok && out.contains("is not a version of three numbers") && out.lines().count() == 1, "{installed}: {out}");
        }
    }

    #[test]
    fn a_broken_off_installation_still_puts_the_right_version_back() {
        let o = Owner::installed("broken-off");
        put(&o.t.join("closed-0.2.0"), "");
        put(&o.t.join("die"), "");
        let (code, out) = o.auto();
        assert_eq!(code, -1, "{out}");
        o.has_files_of("0.2.0");
        let copy = o.state().join("before/.env");
        assert_eq!(read(&copy), Owner::env("0.1.0"));
        let mode = |f: &Path| std::os::unix::fs::PermissionsExt::mode(&fs::metadata(f).unwrap().permissions()) & 0o777;
        assert_eq!([mode(&copy), mode(copy.parent().unwrap())], [0o600, 0o700]);

        let (code, out) = o.auto();
        assert_eq!(code, 1, "{out}");
        o.has_files_of("0.1.0");
        assert!(o.filed().contains("The version before, 0.1.0, was put back."), "{out}{}", o.filed());
        o.ended_badly(&out);
    }

    #[test]
    fn a_product_stopped_by_the_person_does_not_undo_a_version() {
        for state in ["stopped", "gone"] {
            let o = Owner::installed(&format!("by-person-{state}"));
            put(&o.t.join("state-0.2.0"), state);
            put(&o.t.join("closed-0.2.0"), "");
            let (code, out) = o.auto();
            assert_eq!(code, 0, "{state}: {out}");
            assert_eq!(o.releases().len(), 2, "{state}: {out}");
            o.has_files_of("0.2.0");
            assert!(o.starts().is_empty() && !o.state().join("before").exists(), "{out}");
        }
        for state in ["broken", "starting"] {
            let o = Owner::installed(&format!("by-itself-{state}"));
            put(&o.t.join("state-0.2.0"), state);
            let (code, out) = o.auto();
            assert!(code == 1 && out.contains("do not open again: pdf"), "{state}: {out}");
            o.has_files_of("0.1.0");
        }
    }

    #[test]
    fn the_installer_puts_its_start_file_back_too() {
        let t = folder("start-file");
        let here = t.join("download");
        copy(&repository().join("install"), &here);
        put(&here.join("plugin/plugin.json"), "{}");
        for part in ["engine", "step", "db"] {
            put(&here.join(format!("{part}.tar.gz")), part);
        }
        let release = format!(
            "{{\n  \"version\": \"9.8.7\",\n  \"engine\": \"new\",\n  \"engine_sha256\": \"{}\",\n  \"step_sha256\": \"{}\",\n  \"db_sha256\": \"{}\"\n}}\n",
            sum("engine"),
            sum("step"),
            sum("db")
        );
        put(&here.join("release.json"), &release);
        // mandalia answers only with the settings and the start file it had.
        let docker = "[ \"$1 $4\" != 'exec status' ] || { grep -q ENGINE_IMAGE=old \"$HOME/.mandalia/.env\" && { [ ! -e \"$HOME/had\" ] || grep -q old \"$HOME/.mandalia/compose.yaml\"; }; }";
        let path = stand_ins(&t.join("bin"), &[("docker", docker), ("sleep", ":"), ("df", "printf 'Filesystem blocks used available\\ndisk 1 1 100000000\\n'"), ("uname", "echo Linux"), ("git", ":")]);
        for had in [true, false] {
            let home = t.join(format!("home-{had}"));
            let root = home.join(".mandalia");
            put(&root.join(".env"), "ENGINE_IMAGE=old\n");
            if had {
                put(&home.join("had"), "");
                put(&root.join("compose.yaml"), "old\n");
            }
            let mut c = Command::new("sh");
            c.arg(here.join("install.sh")).env_clear().env("PATH", &path).env("HOME", &home).env("YES", "1").env("NO_OPEN", "1");
            let o = run(&mut c, "");
            let out = said(&o);
            assert!(!o.status.success() && out.contains("mandalia runs again as it was before."), "{had}: {out}");
            assert_eq!(read(&root.join(".env")), "ENGINE_IMAGE=old\n");
            if had {
                assert_eq!(read(&root.join("compose.yaml")), "old\n");
            }
        }
    }

    #[test]
    fn publishing_by_hand_still_asks() {
        let o = Owner::new("hand");
        let shell = |args: &[&str], input: &str| {
            let mut c = Command::new("sh");
            c.args(args).current_dir(o.work());
            o.set(&mut c);
            let out = run(c.env("T", &o.t).env("MANDALIA_KEY", &o.key), input);
            (out.status.success(), said(&out))
        };
        let (ok, out) = shell(&["release/update.sh"], "");
        assert!(ok, "{out}");
        let version = o.head();

        // GitHub does not have the version's commit yet.
        let (ok, out) = shell(&["release/publish.sh"], "y\n");
        assert!(!ok && out.contains("GitHub does not have the commit of version 0.2.0"), "{out}");
        assert_eq!(o.releases().len(), 1);
        o.github(&["fetch", "-q", "../work", "+main:main"]);
        o.commit("Newer", "newer.txt", "x\n");

        for no in ["n\n", ""] {
            let (ok, out) = shell(&["release/publish.sh"], no);
            assert!(ok && out.contains("Make this public? (y/n)") && out.contains("Nothing was uploaded."), "{out}");
            assert_eq!(o.releases().len(), 1);
        }
        let (ok, out) = shell(&["release/publish.sh"], "y\n");
        assert!(ok && out.contains("Make this public?"), "{out}");
        assert_eq!(o.releases()[1]["target"], version.as_str());

        o.released(48);
        let (ok, out) = shell(&["release/publish.sh", "--yes"], "");
        assert!(ok && !out.contains("Make this public?"), "{out}");
        assert_eq!(o.releases()[1]["target"], version.as_str());
    }
}
