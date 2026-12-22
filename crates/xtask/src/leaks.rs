//! Nothing private in a tracked file: every text file git tracks is searched for
//! private keys, credentials of a known shape, paths into a person's home folder
//! and e-mail addresses. A finding names the file, the line and the kind, never
//! the text found.
//!
//! A made-up value is recognised by what it holds: the word `canary` or
//! `example`, or (a secret) fewer than eight different characters. A user name in
//! a path may also be `you`, `someone` or a single character. Any other line is
//! excused only by `leak-ok: <reason>` on that line.
//!
//! The patterns below are written so that this file does not match them.

use crate::look;
use std::path::Path;
use std::process::Command;

const MARKER: &str = "leak-ok:";
/// The token prefixes of providers that have no row in the provider table, and
/// the further kinds of those that have one.
const PREFIXES: [&str; 5] = ["sk-", "gho_", "ghu_", "ghs_", "ghr_"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    PrivateKey,
    Token,
    CloudKey,
    Bearer,
    Jwt,
    HomePath,
    Email,
}

impl Kind {
    fn said(self) -> &'static str {
        match self {
            Kind::PrivateKey => "a private key",
            Kind::Token => "a provider or forge token",
            Kind::CloudKey => "a cloud access key",
            Kind::Bearer => "a bearer token",
            Kind::Jwt => "a signed web token (JWT)",
            Kind::HomePath => "a path into a person's home folder",
            Kind::Email => "an e-mail address",
        }
    }
}

/// Reads run side by side: the time goes into waiting for a shared folder.
const READERS: usize = 8;

pub(crate) fn run(root: &Path) -> Result<(), Vec<String>> {
    let prefixes = prefixes(root)?;
    let names = tracked(root)?;
    let share = names.len().div_ceil(READERS).max(1);
    let read: Vec<_> = std::thread::scope(|scope| {
        let readers: Vec<_> = names
            .chunks(share)
            .map(|names| scope.spawn(|| search(root, names, &prefixes)))
            .collect();
        readers.into_iter().map(|reader| reader.join()).collect()
    });
    let mut problems = Vec::new();
    let mut texts = 0;
    for part in read {
        let part = part.map_err(|_| vec!["a reader stopped, so not all was checked".into()])?;
        let (found, looked) = part?;
        problems.extend(found);
        texts += looked;
    }
    if texts == 0 {
        problems.push("git tracks no text file, so nothing was checked".into());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// What these files hold, and how many of them were text.
fn search(
    root: &Path,
    names: &[String],
    prefixes: &[String],
) -> Result<(Vec<String>, usize), Vec<String>> {
    let mut problems = Vec::new();
    let mut texts = 0;
    for name in names {
        let path = root.join(name);
        let bytes = look::retried(|| std::fs::read(&path))
            .map_err(|e| vec![format!("{name}: cannot be read: {e}")])?;
        let Some(text) = text_of(&bytes) else {
            continue;
        };
        texts += 1;
        for (line, kind) in scan(&text, prefixes) {
            problems.push(format!("{name}:{line}: {}", kind.said()));
        }
    }
    Ok((problems, texts))
}

/// The text of a file, or `None` for what is not text. A zero byte alone does
/// not make it so: UTF-16 is read, marked or not, and so is UTF-8 with a stray one.
fn text_of(bytes: &[u8]) -> Option<String> {
    let wide: Option<fn([u8; 2]) -> u16> = match bytes {
        [0xff, 0xfe, ..] => Some(u16::from_le_bytes),
        [0xfe, 0xff, ..] => Some(u16::from_be_bytes),
        _ => None,
    };
    if let Some(unit) = wide {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| unit(*pair))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    if !bytes.iter().take(8000).any(|b| *b == 0) {
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    // UTF-16 without a mark is, for plain letters, UTF-8 with zeros between.
    let text = std::str::from_utf8(bytes).ok()?;
    Some(text.replace('\0', ""))
}

fn tracked(root: &Path) -> Result<Vec<String>, Vec<String>> {
    // The tree is a folder shared into the build container, owned by another user there.
    let output = Command::new("git")
        .args(["-c", "safe.directory=*", "ls-files", "-z"])
        .current_dir(root)
        .output()
        .map_err(|e| vec![format!("git ls-files: {e}")])?;
    if !output.status.success() {
        return Err(vec![format!(
            "git ls-files failed, so nothing was checked: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )]);
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_terminator('\0')
        .map(str::to_string)
        .collect())
}

/// The token shapes of the provider table, and the ones it has no row for.
fn prefixes(root: &Path) -> Result<Vec<String>, Vec<String>> {
    let dir = root.join("crates/providers/data");
    let mut found = Vec::new();
    for entry in look::folder(&dir)? {
        let table: toml::Table = look::text(&entry.path)?
            .parse()
            .map_err(|e| vec![format!("{}: {e}", entry.path.display())])?;
        let options = table.get("option").and_then(toml::Value::as_array);
        for option in options.into_iter().flatten() {
            found.extend(crate::strings(option.get("token_shapes")));
        }
    }
    let mut found = look::not_empty(found, &dir, "token shape")?;
    found.extend(PREFIXES.map(str::to_string));
    Ok(found)
}

/// What a text holds, as (line number from 1, kind), each pair once. A line that
/// ends in a backslash is also read together with what continues it.
fn scan(text: &str, prefixes: &[String]) -> Vec<(usize, Kind)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found: Vec<(usize, Kind)> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let mut kinds = line_kinds(line, prefixes);
        if private_key(&lines[at..]) {
            kinds.push(Kind::PrivateKey);
        }
        if let Some((whole, last)) = joined(&lines[at..]) {
            // What the other lines hold by themselves is reported at their own number.
            let alone: Vec<Kind> = lines[at + 1..=at + last]
                .iter()
                .flat_map(|line| line_kinds(line, prefixes))
                .collect();
            if !lines[at + 1..=at + last].iter().any(|line| excused(line)) {
                let split = line_kinds(&whole, prefixes);
                kinds.extend(split.into_iter().filter(|kind| !alone.contains(kind)));
            }
        }
        if kinds.is_empty() || excused(line) {
            continue;
        }
        kinds.sort_unstable();
        kinds.dedup();
        found.extend(kinds.into_iter().map(|kind| (at + 1, kind)));
    }
    found
}

fn line_kinds(line: &str, prefixes: &[String]) -> Vec<Kind> {
    let mut kinds = Vec::new();
    tokens(line, prefixes, &mut kinds);
    cloud_keys(line, &mut kinds);
    bearer(line, &mut kinds);
    jwt(line, &mut kinds);
    home_path(line, &mut kinds);
    email(line, &mut kinds);
    kinds
}

/// The first line and those that continue it, as one, and how many followed.
fn joined(lines: &[&str]) -> Option<(String, usize)> {
    let mut whole = lines[0].strip_suffix('\\')?.to_string();
    let mut last = 0;
    for line in lines.iter().skip(1).take(8) {
        last += 1;
        let line = line.trim_start();
        let Some(more) = line.strip_suffix('\\') else {
            whole.push_str(line);
            break;
        };
        whole.push_str(more);
    }
    (last > 0).then_some((whole, last))
}

fn excused(line: &str) -> bool {
    line.split_once(MARKER)
        .is_some_and(|(_, reason)| reason.chars().filter(|c| c.is_alphabetic()).count() >= 8)
}

fn says_made_up(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("canary") || lower.contains("example")
}

fn made_up(secret: &str) -> bool {
    let mut different: Vec<char> = secret.chars().collect();
    different.sort_unstable();
    different.dedup();
    different.len() < 8 || says_made_up(secret)
}

/// Whether a word can start at `at`: not in the middle of a longer word. The
/// letter of a written-out `\n`, `\r` or `\t` does not count as part of one.
fn starts_word(line: &str, at: usize) -> bool {
    let before = &line.as_bytes()[..at];
    match before {
        [.., b'\\', b'n' | b'r' | b't'] => true,
        [.., last] => !(last.is_ascii_alphanumeric() || b"_.-".contains(last)),
        [] => true,
    }
}

/// The longest start of `text` made of letters, digits and `extra`.
fn run_of<'a>(text: &'a str, extra: &str) -> &'a str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || extra.contains(c)))
        .unwrap_or(text.len());
    &text[..end]
}

/// Every place where `needle` starts a word, with what follows it.
fn after<'a>(line: &'a str, needle: &'a str) -> impl Iterator<Item = &'a str> {
    line.match_indices(needle)
        .filter(|(at, _)| starts_word(line, *at))
        .map(move |(at, _)| &line[at + needle.len()..])
}

fn tokens(line: &str, prefixes: &[String], kinds: &mut Vec<Kind>) {
    for prefix in prefixes {
        for rest in after(line, prefix) {
            let secret = run_of(rest, "_-");
            if secret.len() >= 16 && !made_up(secret) {
                kinds.push(Kind::Token);
            }
        }
    }
}

fn cloud_keys(line: &str, kinds: &mut Vec<Kind>) {
    // (prefix, the exact length of what follows, what else it may hold)
    for (prefix, length, extra) in [("AKIA", 16, ""), ("ASIA", 16, ""), ("AIza", 35, "_-")] {
        for rest in after(line, prefix) {
            let secret = run_of(rest, extra);
            if secret.len() == length && !made_up(secret) {
                kinds.push(Kind::CloudKey);
            }
        }
    }
}

fn bearer(line: &str, kinds: &mut Vec<Kind>) {
    // The scheme's name may be written in any case.
    let lower = line.to_ascii_lowercase();
    for (at, word) in lower.match_indices("bearer ") {
        if !starts_word(line, at) {
            continue;
        }
        let secret = run_of(line[at + word.len()..].trim_start(), "._~+/=-");
        // A token has digits; a long word in a sentence does not.
        if secret.len() >= 16 && secret.contains(|c: char| c.is_ascii_digit()) && !made_up(secret) {
            kinds.push(Kind::Bearer);
        }
    }
}

fn jwt(line: &str, kinds: &mut Vec<Kind>) {
    for rest in after(line, "eyJ") {
        let token = run_of(rest, "._-");
        let parts: Vec<&str> = token.split('.').collect();
        if let [head, body, signature, ..] = parts[..]
            && head.len() >= 8
            && body.len() >= 8
            && signature.len() >= 8
            && !made_up(token)
        {
            kinds.push(Kind::Jwt);
        }
    }
}

/// Whether the first line opens a PEM private key that has a body: a header
/// alone, as code that looks for keys writes it, is not one.
fn private_key(lines: &[&str]) -> bool {
    // Every header on the line: a certificate may come before the key.
    lines[0]
        .match_indices("-----BEGIN ")
        .any(|(at, begin)| key_body(&lines[0][at + begin.len()..], &lines[1..]))
}

fn key_body(header: &str, following: &[&str]) -> bool {
    let Some((label, rest)) = header.split_once("-----") else {
        return false;
    };
    let upper = |c: char| c.is_ascii_uppercase() || c == ' ';
    if !label.contains("PRIVATE KEY") || !label.chars().all(upper) {
        return false;
    }
    let mut body = String::new();
    for line in std::iter::once(&rest).chain(following.iter().take(8)) {
        let (line, ended) = match line.split_once("-----") {
            Some((before, _)) => (before, true),
            None => (*line, false),
        };
        let line = line.replace("\\n", " ").replace("\\r", " ");
        let base64 = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
        body.extend(line.split(|c| !base64(c)).filter(|run| run.len() >= 16));
        if ended {
            break;
        }
    }
    body.len() >= 40 && !made_up(&body)
}

/// `X:\Users\you`, `/Users/you`, `/home/you` and their spellings with doubled,
/// forward or escaped slashes, inside an address, or as a shell or a Linux layer
/// writes a Windows drive.
fn home_path(line: &str, kinds: &mut Vec<Kind>) {
    let lower = line.to_ascii_lowercase();
    let separator = |c: char| c == '/' || c == '\\';
    for word in ["users", "home"] {
        for (at, _) in lower.match_indices(word) {
            let following = &line[at + word.len()..];
            let name = following.trim_start_matches(separator);
            let before = line[..at].trim_end_matches(separator);
            if name.len() == following.len() || before.len() == at {
                continue;
            }
            let windows = word == "users" && windows_drive(before);
            let written = &line[at..at + word.len()];
            let between = line[before.len()..at].replace("\\/", "/");
            let shell = word == "users" && shell_drive(before);
            let posix = between.bytes().all(|b| b == b'/')
                && (shell
                    || (written == "Users" || written == "home")
                        && starts_word(line, before.len()));
            let layer = word == "home" && linux_layer(&lower[..before.len()]);
            if windows || posix || layer {
                person(name, kinds);
            }
        }
    }
}

/// Whether the text ends in a drive letter and its colon, as an address may encode it.
fn windows_drive(before: &str) -> bool {
    let colon = before.len().checked_sub(3).and_then(|at| before.get(at..));
    let letter = match colon {
        Some(end) if end.eq_ignore_ascii_case("%3a") => before.len().checked_sub(4),
        _ if before.ends_with(':') => before.len().checked_sub(2),
        _ => None,
    };
    letter.is_some_and(|d| before.as_bytes()[d].is_ascii_alphabetic() && starts_word(before, d))
}

/// Whether the text ends as a shell writes a drive: `/c` or `/mnt/c`.
fn shell_drive(before: &str) -> bool {
    match before.as_bytes() {
        [.., b'/', drive] if drive.is_ascii_alphabetic() => {
            let root = &before[..before.len() - 2];
            root.ends_with("/mnt") || starts_word(root, root.len())
        }
        _ => false,
    }
}

/// Whether the text is the share under which Windows shows a Linux layer's files.
fn linux_layer(before: &str) -> bool {
    ["wsl$", "wsl.localhost"].iter().any(|share| {
        before.rsplit_once(share).is_some_and(|(_, distro)| {
            let distro = distro.trim_matches('\\');
            !distro.is_empty() && !distro.contains(['\\', '/', ' '])
        })
    })
}

/// What follows a home folder's parent: a person, unless it is a stand-in.
fn person(name: &str, kinds: &mut Vec<Kind>) {
    let end = name
        .find(|c: char| !(c.is_alphanumeric() || "_.-".contains(c)))
        .unwrap_or(name.len());
    let user = name[..end].trim_end_matches('.');
    if !user.starts_with(char::is_alphanumeric) {
        return;
    }
    let stand_in = user.chars().count() == 1 || user == "you" || user == "someone";
    if !stand_in && !says_made_up(user) {
        kinds.push(Kind::HomePath);
    }
}

fn email(line: &str, kinds: &mut Vec<Kind>) {
    for (at, _) in line.match_indices('@') {
        let local_extra = |c: char| c.is_alphanumeric() || "._%+-".contains(c);
        let local = &line[line[..at].trim_end_matches(local_extra).len()..at];
        let rest = &line[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || ".-".contains(c)))
            .unwrap_or(rest.len());
        // The notice a font licence requires us to carry names its author. The
        // generated file also holds it cut short.
        if rest[end..].starts_with("), with Reserved Font") && line[..at].contains("Copyright (c)")
        {
            continue;
        }
        let domain = rest[..end].trim_end_matches('.');
        let Some((host, top)) = domain.rsplit_once('.') else {
            continue;
        };
        if local.is_empty() || top.chars().count() < 2 || !top.chars().all(char::is_alphabetic) {
            continue;
        }
        let domain = domain.to_ascii_lowercase();
        let documented = ["test", "invalid", "example"]
            .iter()
            .any(|t| top.eq_ignore_ascii_case(t))
            || ["com", "org", "net"].iter().any(|t| {
                let reserved = format!("example.{t}");
                domain == reserved || domain.ends_with(&format!(".{reserved}"))
            });
        // `git@host:path` is an address of a repository, and `icon@2x.png` a file.
        let not_mail = local == "git"
            || host
                .strip_suffix('x')
                .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
        let no_reply =
            ["noreply", "no-reply"].contains(&local) || domain.starts_with("users.noreply.");
        if !(documented || not_mail || no_reply) {
            kinds.push(Kind::Email);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Twenty different characters: it passes for a real secret.
    const SECRET: &str = "a1B2c3D4e5F6g7H8i9J0";

    fn kinds(text: &str) -> Vec<Kind> {
        scan_kinds(text).into_iter().map(|f| f.1).collect()
    }

    fn scan_kinds(text: &str) -> Vec<(usize, Kind)> {
        scan(text, &PREFIXES.map(str::to_string))
    }

    #[test]
    fn each_shape_is_found_and_its_made_up_form_is_not() {
        let jwt = format!("{}J{SECRET}.{SECRET}.{SECRET}", "ey");
        for (text, kind) in [
            (format!("k={}{SECRET}", "sk-"), Kind::Token),
            (format!("\\n{}{SECRET}", "ghs_"), Kind::Token),
            (format!("{}IAQ1W2E3R4T5Y6U7I8", "AK"), Kind::CloudKey),
            (
                format!("Authorization: {} {SECRET}", "Bearer"),
                Kind::Bearer,
            ),
            (jwt, Kind::Jwt),
        ] {
            assert_eq!(kinds(&text), [kind], "{}", kind.said());
        }
        for text in [
            format!("{}canary-{SECRET}", "sk-"),
            format!("{}{}", "sk-", "a".repeat(40)),
            format!("{}IAIOSFODNN7EXAMPLE", "AK"),
            format!("ta{}{SECRET}", "sk-"),
            format!("{} authentication", "Bearer"),
        ] {
            assert_eq!(kinds(&text), [], "{text}");
        }
    }

    #[test]
    fn a_private_key_needs_a_body() {
        let header = format!("-----BEGIN {}-----", "RSA PRIVATE KEY");
        let body = format!("{SECRET}{SECRET}{SECRET}");
        assert_eq!(kinds(&format!("{header}\n{body}\n")), [Kind::PrivateKey]);
        assert_eq!(
            kinds(&format!("\"{header}\\n{body}\\n\"")),
            [Kind::PrivateKey]
        );
        assert_eq!(kinds(&format!("find(\"{header}\")")), []);
        assert_eq!(kinds(&format!("{header}\ncanary{body}\n")), []);
    }

    #[test]
    fn home_folders_are_found_in_every_spelling() {
        // A `~` keeps each path out of this file's own findings.
        for path in [
            r"C:\U~sers\mara\code",
            r"c:\\u~sers\\mara",
            "D:/U~sers/mara",
            "\"/U~sers/mara/x\"",
            "at /ho~me/mara.",
            "/c/U~sers/mara",
            "/mnt/c/U~sers/mara",
            "file:///ho~me/mara",
        ] {
            let path = path.replace('~', "");
            assert_eq!(kinds(&path), [Kind::HomePath], "{path}");
        }
        for path in [
            r"C:\U~sers\you\code",
            "/ho~me/someone",
            "/ho~me/example-person",
            "/U~sers/x/a",
            "web/ho~me/mara",
            "https://site.test/ho~me/mara",
            "GET /u~sers/mara",
            "/ho~me/{name}",
        ] {
            let path = path.replace('~', "");
            assert_eq!(kinds(&path), [], "{path}");
        }
    }

    #[test]
    fn only_documented_addresses_pass() {
        let real = format!("write to mara@{}", "corp.com.");
        assert_eq!(kinds(&real), [Kind::Email]);
        let lookalike = format!("mara@{}", "notexample.com");
        assert_eq!(kinds(&lookalike), [Kind::Email]);
        for text in [
            "a@example.com b@mail.example.org c@host.test d@x.invalid",
            "noreply@corp.com 1+x@users.noreply.corp.com git@corp.com:me/a.git",
            "icon@2x.png actions/checkout@v4.1 @types/node",
        ] {
            assert_eq!(kinds(text), [], "{text}");
        }
    }

    #[test]
    fn only_a_marker_with_a_reason_excuses_a_line() {
        let line = format!("mara@{}", "corp.com");
        assert_eq!(kinds(&format!("{line} // {MARKER} the public contact")), []);
        assert_eq!(kinds(&format!("{line} // {MARKER}")), [Kind::Email]);
    }

    #[test]
    fn a_secret_split_by_a_line_continuation_is_still_found() {
        for (text, kind) in [
            (
                format!("{}a1B2c3\\\n    D4e5F6g7H8i9J0", "sk-"),
                Kind::Token,
            ),
            (
                format!("-H \"Authorization: {} \\\n  {SECRET}\"", "Bearer"),
                Kind::Bearer,
            ),
        ] {
            assert_eq!(scan_kinds(&text), [(1, kind)], "{text}");
        }
        // Found once, on its own line, and excused by a marker on either line.
        let whole = format!("run \\\n{}{SECRET}", "sk-");
        assert_eq!(scan_kinds(&whole), [(2, Kind::Token)]);
        let marked = format!("{}a1B2c3\\\nD4e5F6g7H8i9J0 {MARKER} a public sample", "sk-");
        assert_eq!(scan_kinds(&marked), []);
    }

    #[test]
    fn shapes_are_found_at_their_edges() {
        let token = format!("authorization: {} {SECRET}", "bearer");
        assert_eq!(kinds(&token), [Kind::Bearer]);
        let cloud = format!("{}IAQ1W2E3R4T5Y6U7I8_prod", "AS");
        assert_eq!(kinds(&cloud), [Kind::CloudKey]);
        let google = format!("{}za{SECRET}b1C2d3E4f5G6h_-", "AI");
        assert_eq!(kinds(&google), [Kind::CloudKey]);
        // A certificate before the key on the same line.
        let both = format!(
            "-----BEGIN CERTIFICATE-----\\nAA\\n-----BEGIN {}-----\\n{SECRET}{SECRET}{SECRET}\\n",
            "PRIVATE KEY"
        );
        assert_eq!(kinds(&both), [Kind::PrivateKey]);
    }

    #[test]
    fn names_beyond_plain_letters_and_other_spellings_of_a_path_are_found() {
        for path in [
            r"C:\U~sers\Jürgen\code",
            "/ho~me/Élodie",
            "/d/U~sers/mara",
            "/c/u~sers/mara",
            "file:///c%3A/U~sers/mara",
            r"\/ho~me\/mara\/x",
            r"\\wsl.localhost\Ubuntu\ho~me\mara",
            r"\\\\wsl$\\Ubuntu\\ho~me\\mara",
        ] {
            let path = path.replace('~', "");
            assert_eq!(kinds(&path), [Kind::HomePath], "{path}");
        }
        for text in [
            format!("andré@{}", "corp.com"),
            format!("mara@{}", "müller.de"),
        ] {
            assert_eq!(kinds(&text), [Kind::Email], "{text}");
        }
    }

    #[test]
    fn a_font_notice_excuses_only_its_own_author() {
        let notice = format!(
            "Copyright (c) 2011, A (a@{}), with Reserved Font Name 'B'.",
            "corp.com"
        );
        assert_eq!(kinds(&notice), []);
        let beside = format!("{notice} mara@{}", "corp.com");
        assert_eq!(kinds(&beside), [Kind::Email]);
    }

    #[test]
    fn text_with_zero_bytes_is_still_read() {
        let line = format!("\nmara@{}", "corp.com");
        let wide = |big: bool, mark: bool| {
            let units = mark.then_some(0xfeff).into_iter();
            let units = units.chain(line.encode_utf16());
            units
                .flat_map(|u| {
                    if big {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    }
                })
                .collect::<Vec<u8>>()
        };
        let stray = [b"\0".as_slice(), line.as_bytes()].concat();
        for bytes in [
            wide(false, true),
            wide(true, true),
            wide(false, false),
            stray,
        ] {
            let read = text_of(&bytes).unwrap();
            assert_eq!(scan_kinds(&read), [(2, Kind::Email)], "{bytes:?}");
        }
        assert_eq!(text_of(b"\x89PNG\r\n\x1a\n\0\0\0\r"), None);
    }

    #[test]
    fn git_that_cannot_be_started_is_a_failure() {
        let nowhere = std::env::temp_dir().join("leaks-no-such-folder/below");
        let said = tracked(&nowhere).unwrap_err();
        assert!(said[0].starts_with("git ls-files: "), "{said:?}");
    }

    /// A scratch repository that is removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("leaks-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("crates/providers/data")).unwrap();
            let shape = "[[option]]\ntoken_shapes = [\"zz_\"]\n";
            std::fs::write(dir.join("crates/providers/data/a.toml"), shape).unwrap();
            Scratch(dir)
        }

        fn git(&self, args: &[&str]) {
            let done = Command::new("git").args(args).current_dir(&self.0).output();
            assert!(done.unwrap().status.success());
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn tracked_files_are_read_and_the_found_text_is_never_said() {
        let scratch = Scratch::new("found");
        assert!(run(&scratch.0).unwrap_err()[0].contains("git ls-files failed"));
        scratch.git(&["init", "-q"]);
        assert!(run(&scratch.0).unwrap_err()[0].contains("nothing was checked"));
        std::fs::write(scratch.0.join("a.txt"), format!("\nzz_{SECRET}\n")).unwrap();
        std::fs::write(scratch.0.join("loose.txt"), format!("zz_{SECRET}")).unwrap();
        scratch.git(&["add", "a.txt", "crates"]);
        let said = run(&scratch.0).unwrap_err();
        assert_eq!(said, ["a.txt:2: a provider or forge token"]);
        std::fs::remove_file(scratch.0.join("a.txt")).unwrap();
        assert!(run(&scratch.0).unwrap_err()[0].contains("a.txt: cannot be read"));
    }
}
