//! Reading back a large state takes time proportional to its size, not its square.

use super::world::{World, temp_root};
use std::time::Instant;

#[test]
fn ten_thousand_tickets_load_back_equal_and_quickly() {
    let root = temp_root("scale");
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let t0 = Instant::now();
    for i in 0..10_000 {
        w.ticket(&project, &format!("ticket number {i}")).unwrap();
    }
    let wrote = t0.elapsed();
    let t1 = Instant::now();
    let loaded = w.reloaded();
    let read = t1.elapsed();
    // Measured at about 50 ms to read and 1.7 s to write in a debug build; the bounds are loose
    // so that a slow machine passes and a quadratic reader does not.
    assert!(
        read < std::time::Duration::from_secs(5),
        "load took {read:?}"
    );
    assert!(
        wrote < std::time::Duration::from_secs(60),
        "writes took {wrote:?}"
    );
    assert!(super::world::same_bytes(&loaded, &w.state));
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
