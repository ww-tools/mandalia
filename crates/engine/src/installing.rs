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
}
