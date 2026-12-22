# 0005. The settings schema is its own crate

## Context

The settings file (`config.toml`) has one definition per key: its label, help text, type, range, default, level and whether it is a setting or a place. Three programs need it. The kernel reads and validates the file. The setup program on the host renders it from the person's answers, patches single keys while keeping the person's comments, line endings and byte-order mark, and computes the fingerprint that tells whether two installs have the same settings. The app and the reference documents are generated from the same table. On Windows the host binary must do the rendering and the fingerprint without carrying the engine. The pure domain crate must stay free of I/O and of format-preserving file editing, and `toml_edit` is a parser with a mutable document model that does not belong there.

## Decision

The settings schema, the typed model, the parser, the writer (`patch`), the environment overrides, the fingerprint and the generated text (reference, schema, per-key explanations) live in the `config` crate. `config` depends only on serde, serde_json, toml, toml_edit and sha2. `domain` does not depend on it; setup, agents, the engine and the API depend on it. Adding a key is one row in `keys.rs` and one field in `model.rs`, and tests fail if either is missing.

## Consequence

- The Windows host binary links the renderer and the fingerprint without the engine, store or network crates, and the rendering stays a pure function of the answers (rule `setup-render-is-pure`).
- `toml_edit` is reachable from one crate. Replacing it, or moving it to the line named in ADR 0006, touches `config` only.
- The key table, the file reader and the generated documents cannot drift apart: every text is generated from the one definition, and a key path is written once.
- Both `domain` and `config` read TOML; a change of the `toml` line is made in two places through the workspace manifest.
- Cross-key rules run only after every per-key problem is gone, so a person may see problems in two rounds.
- The environment cannot yet override fields of repeated blocks (accounts, forges, projects).
