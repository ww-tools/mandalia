//! The keys a product's sources ask for. One file each under `data/secrets/products`: never in the database,
//! a backup, an answer or a step that runs Claude or the checks.
use crate::Engine;
use anyhow::{Context, Result};
use base64::Engine as _;
use base64::engine::general_purpose as b64;
use domain::sources::{KeyState, SourceKey};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use store::Product;
use tokio::fs;

/// The most bytes a key has. Every one of the known kinds is far shorter.
const LONGEST: usize = 4000;

/// The keys a product's sources ask for, each name once.
fn asked(p: &Product) -> Vec<&SourceKey> {
    let mut seen = BTreeSet::new();
    p.sources.iter().filter_map(|s| s.key.as_ref()).filter(|k| seen.insert(&k.name)).collect()
}

/// `text` without these keys, also as they stand in an address, in JSON and in Base64. Taken out
/// before the text is cut, or a cut could leave half a key.
fn hide(text: &str, keys: &[(String, String)]) -> String {
    let mut forms = BTreeSet::new();
    for (_, key) in keys.iter().filter(|(_, key)| !key.is_empty()) {
        forms.insert(key.clone());
        // What `encodeURIComponent`, `encodeURI`, a form and the strict reading of RFC 3986 leave.
        for kept in ["-_.~", "-_.!~*'()", "-_.!~*'();,/?:@&=+$#", "*-._"] {
            let (mut upper, mut lower) = (String::new(), String::new());
            for b in key.bytes() {
                if b.is_ascii_alphanumeric() || kept.as_bytes().contains(&b) {
                    upper.push(char::from(b));
                    lower.push(char::from(b));
                } else if b == b' ' && kept == "*-._" {
                    upper.push('+');
                    lower.push('+');
                } else {
                    upper.push_str(&format!("%{b:02X}"));
                    lower.push_str(&format!("%{b:02x}"));
                }
            }
            forms.extend([upper, lower]);
        }
        let json = serde_json::Value::from(key.as_str()).to_string();
        let json = &json[1..json.len() - 1];
        forms.extend([json.to_owned(), json.replace('/', "\\/")]);
        for code in [b64::STANDARD, b64::URL_SAFE] {
            let whole = code.encode(key);
            forms.extend([whole.trim_end_matches('=').to_owned(), whole]);
        }
        // Inside a longer text, such as `user:key`, it begins at any of three places. These are the
        // letters that only the key decides. Of a very short key they would be everyday words.
        for before in 0..3 {
            let mut bytes = vec![0; before];
            bytes.extend_from_slice(key.as_bytes());
            for code in [b64::STANDARD_NO_PAD, b64::URL_SAFE_NO_PAD] {
                let all = code.encode(&bytes);
                let part = all.get((before * 8).div_ceil(6)..bytes.len() * 8 / 6);
                forms.extend(part.filter(|_| key.len() >= 8).map(str::to_owned));
            }
        }
    }
    let mut forms: Vec<String> = forms.into_iter().collect();
    // The longest first, so that a whole form goes before a part of it.
    forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    forms.iter().fold(text.to_owned(), |t, f| t.replace(f.as_str(), "[key]"))
}

/// Written whole beside its place first, so that there is never half a key. No key's name starts so.
fn write_key(dir: &Path, name: &str, value: &str) -> Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let new = dir.join(format!(".{name}-{}", std::time::UNIX_EPOCH.elapsed()?.as_nanos()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(value.as_bytes())?;
    file.sync_all()?;
    Ok(std::fs::rename(&new, dir.join(name))?)
}

impl Engine {
    fn keys_dir(&self, p: &Product) -> PathBuf {
        self.config.data.join("secrets/products").join(p.home())
    }

    async fn read_key(&self, p: &Product, name: &str) -> Result<Option<String>> {
        match fs::read_to_string(self.keys_dir(p).join(name)).await {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("the key {name} could not be read")),
        }
    }

    /// Each key the product asks for that is saved, by name.
    pub(crate) async fn saved_keys(&self, p: &Product) -> Result<Vec<(String, String)>> {
        let mut all = vec![];
        for k in asked(p) {
            all.extend(self.read_key(p, &k.name).await?.map(|value| (k.name.clone(), value)));
        }
        Ok(all)
    }

    /// What a product's container printed last, without the keys it was given. Whole: whoever shows
    /// or keeps it cuts it afterwards. The logs are asked for by id, so that they are of the same
    /// container as the keys, also when another has taken its name since.
    pub(crate) async fn last_words(&self, container: &str, lines: u32) -> Result<String> {
        let (id, given) = self.docker.given(container).await?;
        Ok(hide(&self.docker.logs(&id, lines).await, &given))
    }

    /// Starts a running app anew when it was not given the keys that are saved now. They can also
    /// change while it starts, so `watch_products` asks this at every turn.
    pub(crate) async fn renew_keys(self: &Arc<Self>, p: &Product) -> Result<()> {
        let given: BTreeMap<_, _> = self.docker.given(&self.app_name(p)).await?.1.into_iter().collect();
        if given != self.saved_keys(p).await?.into_iter().collect() {
            self.start_anew(p, p).await?;
        }
        Ok(())
    }

    /// What the product's page shows of its keys.
    pub async fn keys(&self, p: &Product) -> Result<Vec<KeyState>> {
        let mut all = vec![];
        for k in asked(p) {
            let saved = self.read_key(p, &k.name).await?.is_some();
            all.push(KeyState { name: k.name.clone(), from: k.from.clone(), saved });
        }
        Ok(all)
    }

    /// Saves or replaces a key, and starts a running product anew so that it has it.
    pub async fn save_key(self: &Arc<Self>, p: &Product, name: &str, value: &str) -> Result<()> {
        if !asked(p).iter().any(|k| k.name == name) {
            return store::refuse("not_found", "This product asks for no key of that name.");
        }
        if value.contains(['\n', '\r', '\0']) {
            return store::refuse("bad_secret", "A key is one line. Copy only the key itself.");
        }
        let value = value.trim();
        if value.is_empty() || value.len() > LONGEST {
            return store::refuse("bad_secret", if value.is_empty() { "Paste the key first." } else { "That is too long to be a key." });
        }
        let (dir, name, value) = (self.keys_dir(p), name.to_owned(), value.to_owned());
        // On a thread of its own, which ends its work also when the page that asked is closed.
        tokio::task::spawn_blocking(move || write_key(&dir, &name, &value)).await??;
        self.keys_changed(p);
        Ok(())
    }

    pub async fn remove_key(self: &Arc<Self>, p: &Product, name: &str) -> Result<()> {
        // Only a name the product asks for is ever made into a path.
        if !asked(p).iter().any(|k| k.name == name) || self.read_key(p, name).await?.is_none() {
            return Ok(());
        }
        fs::remove_file(self.keys_dir(p).join(name)).await?;
        self.keys_changed(p);
        Ok(())
    }

    /// After a source went: a key that no source asks for any more is not kept. `before` is the
    /// product as it was.
    pub async fn drop_unused_keys(self: &Arc<Self>, before: &Product) -> Result<()> {
        let now = self.store.product_by_id(before.id).await?;
        let still: Vec<&str> = asked(&now).iter().map(|k| k.name.as_str()).collect();
        for k in asked(before).iter().filter(|k| !still.contains(&k.name.as_str())) {
            self.remove_key(before, &k.name).await?;
        }
        Ok(())
    }

    /// Everything saved for a product that is removed.
    pub(crate) async fn remove_keys(&self, p: &Product) -> Result<()> {
        match fs::remove_dir_all(self.keys_dir(p)).await {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e).context("the product's keys could not be removed"),
            _ => Ok(()),
        }
    }

    /// Has a running product started anew by the one that watches them, now and not at its next turn.
    /// Never within the request: a page that is closed ends that wherever it is, with the product down.
    fn keys_changed(self: &Arc<Self>, p: &Product) {
        self.tell("state", Some(p.id), None);
        let e = self.clone();
        tokio::spawn(async move { e.phase("products", e.watch_products()).await });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_taken_out_of_what_a_product_says() {
        // Put together here, so that no search for secrets reads it as one.
        let key = ["made up", "value/+?", "\"42\""].join("&");
        let keys = vec![("SERVICE_KEY".to_owned(), key.clone())];
        let std = b64::STANDARD;
        let forms = [
            key.clone(),
            "made%20up%26value%2F%2B%3F%26%2242%22".into(),
            "made%20up%26value%2f%2b%3f%26%2242%22".into(),
            "made+up%26value%2F%2B%3F%26%2242%22".into(),
            "made%20up&value/+?&%2242%22".into(),
            "made up&value/+?&\\\"42\\\"".into(),
            "made up&value\\/+?&\\\"42\\\"".into(),
            std.encode(&key),
            b64::URL_SAFE_NO_PAD.encode(&key),
        ];
        for form in &forms {
            let said = hide(&format!("failed: {form} was refused"), &keys);
            assert_eq!(said, "failed: [key] was refused", "{form}");
        }
        for before in ["u:", "us:", "use:"] {
            let said = hide(&std.encode(format!("{before}{key}")), &keys);
            assert!(said.contains("[key]") && said.len() < 16, "{before}: {said}");
        }
        // Whole, before whoever keeps only the end cuts it.
        let long = format!("{key}{}", "x".repeat(20));
        assert_eq!(crate::run::tail(&hide(&long, &keys), 25), format!("[key]{}", "x".repeat(20)));
        assert_eq!(hide("nothing here", &keys), "nothing here");
        assert_eq!(hide("ab", &[("K".into(), String::new())]), "ab");
    }
}
