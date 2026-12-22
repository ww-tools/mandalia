//! The single constants module: the product's name and the names derived from it.

/// The product's name.
pub const PRODUCT: &str = "mandalia";
/// The prefix of every environment variable the product reads.
pub const ENV_PREFIX: &str = "MANDALIA_";
/// The folder that holds a project's manifest.
pub const MANIFEST_DIR: &str = ".mandalia";
/// The project manifest's file name.
pub const PROJECT_MANIFEST: &str = "project.toml";
/// The database file's name.
pub const DATABASE_FILE: &str = "mandalia.sqlite";
/// The version of this build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_names_follow_the_product_name() {
        assert_eq!(ENV_PREFIX, format!("{}_", PRODUCT.to_uppercase()));
        assert_eq!(MANIFEST_DIR, format!(".{PRODUCT}"));
        assert_eq!(DATABASE_FILE, format!("{PRODUCT}.sqlite"));
        assert!(!VERSION.is_empty());
    }
}
