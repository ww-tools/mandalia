<!-- budget: 2048 bytes -->
# mandalia

A Rust kernel for a one-person software factory, a TypeScript interface (`web/`) and a native
shell. Read `PROGRESS.md` first. Run `./check` (`--fast` while working); it runs in containers.

No check catches these:

- The spec is the contract. Where code and spec differ, follow the spec and say so.
- Clean-room: never read the retired predecessor's source.
- Never read `.env` files or a real credential. Tests use canary values.
- Never download or run the vendor's AI program, or accept its terms, for the person.
- When you replace something, delete what it replaces. Nothing is released: no compatibility layer.
- No new dependency without a row in `stack.toml`. No trait with one implementation, no setting
  without a test that sets it, no "manager" layer.
- Words a person sees are words a beginner knows (spec 11, U2 and U3).
- A test that enforces a spec id is named for it (`r07_`, `l05_`, `inv3_`).
- A flaky test is a defect. Never weaken a check to pass it.
- A choice the spec leaves open gets a short ADR in `docs/adr/`.
- Report as working only what a run showed; list the rest under "Not verified".
