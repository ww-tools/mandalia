//! `relay`: the model relay of ADR 0012, run from its arguments until it is told to stop.

use crate::failure::Failure;
use crate::make::Parsed;
use crate::output::out;
use crate::serve::stop_flag;
use std::sync::atomic::Ordering;
use std::time::Duration;
use wire::{RelayConfig, RelayLimits};

/// The port of a name given without one.
const SECURE_PORT: u16 = 443;

fn config(parsed: &Parsed) -> Result<RelayConfig, Failure> {
    let listen = parsed
        .get("--listen")
        .and_then(|a| a.parse().ok())
        .ok_or("--listen needs an address and a port. See: mandalia help relay")?;
    let allow = parsed
        .all("--allow")
        .iter()
        .map(|entry| match entry.split_once(':') {
            None => Some((entry.clone(), SECURE_PORT)),
            Some((name, port)) => port.parse().ok().map(|p| (name.to_string(), p)),
        })
        .collect::<Option<Vec<_>>>()
        .filter(|list| !list.is_empty())
        .ok_or("--allow needs a name, or name:port. See: mandalia help relay")?;
    let from = parsed
        .get("--from")
        .and_then(|a| a.parse().ok())
        .ok_or("--from needs a network, such as 172.20.0.0/16. See: mandalia help relay")?;
    Ok(RelayConfig {
        listen,
        from,
        allow,
        allow_private: parsed.options.iter().any(|(n, _)| *n == "--allow-private"),
        limits: RelayLimits::default(),
    })
}

pub(crate) fn run(parsed: &Parsed) -> Result<u8, Failure> {
    if !parsed.words.is_empty() {
        return Err("there is a word here that is not understood. Try: mandalia help".into());
    }
    let told = stop_flag()?;
    let relay = wire::relay(config(parsed)?, |line| out(line))
        .map_err(|e| Failure::from(format!("the relay could not start: {e}")))?;
    out(format!("relay: listening on {}", relay.address()));
    while !told.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
    out(format!("relay: {}", relay.stop()));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(options: &[(&'static str, &str)]) -> Parsed {
        Parsed {
            options: options.iter().map(|(n, v)| (*n, v.to_string())).collect(),
            ..Parsed::default()
        }
    }

    #[test]
    fn a_name_without_a_port_means_the_secure_one() {
        let made = config(&parsed(&[
            ("--listen", "0.0.0.0:3128"),
            ("--from", "172.20.0.0/16"),
            ("--allow", "a.test"),
            ("--allow", "b.test:8443"),
        ]))
        .unwrap();
        let expected = vec![("a.test".to_string(), 443), ("b.test".to_string(), 8443)];
        assert_eq!(made.allow, expected);
        assert!(!made.allow_private);
    }

    #[test]
    fn an_address_and_at_least_one_name_are_needed() {
        for options in [
            &[("--listen", "0.0.0.0:1"), ("--from", "10.0.0.0/8")][..],
            &[("--from", "10.0.0.0/8"), ("--allow", "a.test")][..],
            &[("--listen", "0.0.0.0:1"), ("--allow", "a.test")][..],
            &[
                ("--listen", "0.0.0.0:1"),
                ("--from", "10.0.0.0/8"),
                ("--allow", "a.test:x"),
            ][..],
        ] {
            assert!(config(&parsed(options)).is_err());
        }
    }
}
