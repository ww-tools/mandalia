//! Keys: stored, tested and removed. No answer holds a value.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::page;
use crate::types::*;
use crate::vault::Credential;
use crate::views::time;

pub fn shown(c: Credential) -> SecretInfo {
    SecretInfo {
        set: c.fingerprint.is_some(),
        name: c.name,
        label: c.label,
        kind: c.kind.to_string(),
        fingerprint: c.fingerprint,
        last_tested: c.last_tested.map(|t| LastTest {
            at: time(t.at),
            ok: t.ok,
            message: t.message,
        }),
        expires_at: None,
        revoke_hint: c.revoke_hint.map(|page| RevokeHint {
            page,
            menu_path: String::new(),
        }),
    }
}

fn name(call: &mut Call) -> String {
    let name = call.param("name").to_string();
    // Only a key's name is logged: what stands there may be the key itself, typed wrong.
    if crate::vault::is_key_name(&name) {
        call.concerns("secret", &name);
    }
    name
}

pub fn list(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let (_, effective) = app.settings.look(&app.engine, app.now())?;
    let items = app
        .vault
        .list(&effective.config)?
        .into_iter()
        .map(|c| (c.name.clone(), shown(c)))
        .collect();
    page(call, items)
}

/// The body is the value itself, so it never passes through a reader of JSON.
pub fn put(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let name = name(call);
    let (_, effective) = app.settings.look(&app.engine, app.now())?;
    // Read before and after, so that the old value and the new one are both kept out of logs.
    app.logs.secrets();
    app.vault.put(&effective.config, &name, &call.body)?;
    app.logs.secrets();
    Answer::json(&shown(app.vault.one(&effective.config, &name)?))
}

pub fn test(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let name = name(call);
    let (_, effective) = app.settings.look(&app.engine, app.now())?;
    let secrets = app.logs.secrets();
    let found = app
        .vault
        .test(&effective.config, &name, &secrets, app.now())?;
    Answer::json(&SecretTestResult {
        name,
        ok: found.ok,
        message: found.message,
        at: time(found.at),
    })
}

pub fn remove(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let name = name(call);
    app.logs.secrets();
    app.vault.remove(&name)?;
    Answer::json(&Removed { removed: name })
}
