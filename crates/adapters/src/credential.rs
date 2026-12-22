//! Which variable an agent program reads its credential from, as the adapter declares it.

use providers::Catalogue;

/// The variable for a runtime and a way of signing in, or `None` when a step cannot be handed
/// that kind of credential. Only a value the person pastes is handed over: a subscription is
/// never handed over as a token, the person signs in with the program itself (spec 02 A30).
pub fn variable_of(runtime: &str, mode: &str) -> Option<String> {
    let catalogue = Catalogue::load().ok()?;
    let found = catalogue
        .options()
        .find(|o| o.adapter == runtime && o.mode.as_str() == mode && o.secret_field().is_some())?;
    Some(found.env.clone()).filter(|env| !env.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_key_is_handed_to_a_step_and_never_a_subscription_token() {
        assert_eq!(
            variable_of("claude-code", "api_key").as_deref(),
            Some("ANTHROPIC_API_KEY")
        );
        assert_eq!(variable_of("claude-code", "subscription"), None);
        assert_eq!(variable_of("scripted", "api_key"), None);
    }
}
