//! The engine's tests. They run on a temporary folder with small fakes of the clock and the
//! adapters, and no network. The full simulation (a scripted world, fault injection from a
//! seed) is the simulation kit's work.

mod closing;
mod credentials;
mod fakes;
mod outbox;
mod replay_tests;
mod submit;
mod threads;
mod tick;

/// Every incident the engine writes is read by a beginner (spec 11 U2, U3): no word from inside
/// the program.
pub(crate) fn assert_plain_summaries(engine: &crate::Engine) {
    let summaries: Vec<String> = engine.read(|s| {
        s.incidents()
            .values()
            .map(|i| i.summary.to_lowercase())
            .collect()
    });
    assert!(!summaries.is_empty());
    for text in summaries {
        for banned in [
            "invariant",
            "phase",
            "outbox",
            "effect",
            "fingerprint",
            "tick ",
            "mutex",
            "panic",
            "sql",
            "adapter",
            "forge",
        ] {
            assert!(!text.contains(banned), "{banned}: {text}");
        }
    }
}

/// The fingerprint of every incident the engine holds.
pub(crate) fn incident_fingerprints(engine: &crate::Engine) -> Vec<String> {
    engine.read(|s| {
        let all = s.incidents().values();
        all.map(|i| i.fingerprint.clone()).collect()
    })
}
