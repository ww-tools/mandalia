//! `sqlx::migrate!` reads the folder when it compiles, and alone does not notice a file added to it.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
