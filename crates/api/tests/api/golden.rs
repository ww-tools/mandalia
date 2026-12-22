//! The description of the interface, kept as a file, and the table it is made from.

use crate::support::Kit;
use api::routes::{Control, ROUTES};
use domain::names;
use std::collections::BTreeSet;
use std::path::Path;

fn text() -> String {
    let mut text = serde_json::to_string_pretty(&api::openapi_document()).unwrap();
    text.push('\n');
    text
}

#[test]
fn the_openapi_document_matches_the_kept_file() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("golden/openapi.json");
    let update = format!("{}UPDATE_GOLDEN", names::ENV_PREFIX);
    if std::env::var_os(&update).is_some() {
        std::fs::write(&path, text()).unwrap();
    }
    let kept = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n");
    assert!(
        kept == text(),
        "the interface changed; if it should, run this test once with {update}=1"
    );
}

#[test]
fn the_document_is_served_and_names_every_route_once() {
    let kit = Kit::new();
    let served = kit.get("/api/v1/openapi.json").ok();
    assert_eq!(served, api::openapi_document());
    let mut seen = BTreeSet::new();
    for route in ROUTES {
        assert!(
            seen.insert((route.method, route.path)),
            "{} twice",
            route.path
        );
        assert!(served["paths"][route.path][route.method.to_lowercase()].is_object());
    }
    let text = served.to_string();
    for part in text.split("\"#/components/schemas/").skip(1) {
        let name = part.split('"').next().unwrap();
        assert!(served["components"]["schemas"][name].is_object(), "{name}");
    }
}

/// Every command names a control of the app that exists for it, or says why there is none.
#[test]
fn every_action_has_a_control_in_the_app_or_a_reason() {
    let controls = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/app/controls.ts");
    let controls = std::fs::read_to_string(controls).unwrap();
    for route in ROUTES.iter().filter(|r| r.method != "GET") {
        match route.control {
            Control::App(id) => {
                let at = controls
                    .find(&format!("'{id}'"))
                    .unwrap_or_else(|| panic!("no control {id}"));
                let entry = &controls[at..(at + 300).min(controls.len())];
                let short = route.path.strip_prefix("/api/v1").unwrap();
                let call = format!("{} {short}", route.method);
                assert!(entry.contains(&call), "{id} does not call {call}");
            }
            Control::Automation(why) => assert!(!why.is_empty()),
            Control::Shows(view) => panic!(
                "{} changes something but is only shown by {view}",
                route.path
            ),
        }
    }
    let rows = api::parity_rows();
    assert_eq!(
        rows.len(),
        ROUTES.iter().filter(|r| r.method != "GET").count()
    );
}
