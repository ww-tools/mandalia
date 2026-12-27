//! A library is source that one product shares and others build in, as a copy in `vendor/<slug>`.
//! It is not another product being asked for answers while it runs.
use serde::Serialize;
use ts_rs::TS;

/// How a product's copy of a library compares with what the library has released.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum CopyState {
    Newest,
    Older,
    /// Missing, or not the same as any released version.
    Changed,
    /// The library is not on this computer, so there is nothing to compare with.
    Gone,
}

/// A library a product uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct UsedLibrary {
    pub slug: String,
    pub name: String,
    /// None when the library is not a product here.
    pub key: Option<String>,
    pub copy: CopyState,
}

/// A product that uses a library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LibraryUser {
    pub key: String,
    pub name: String,
    pub copy: CopyState,
}

/// What a product's page says about libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Libraries {
    /// Others can use this product as a library.
    pub shares: bool,
    pub uses: Vec<UsedLibrary>,
    pub used_by: Vec<LibraryUser>,
}

/// A library is named by its product's short name, which also names the folder of the copy.
pub fn is_slug(name: &str) -> bool {
    (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A folder inside a product, written plainly: it cannot lead out of it.
pub fn is_folder(path: &str) -> bool {
    path.len() <= 200 && path.split('/').all(|p| !matches!(p, "" | "." | ".." | ".git") && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_folders_of_libraries_cannot_lead_elsewhere() {
        assert!(is_slug("petal") && is_slug("my-kit-2"));
        for bad in ["", "Petal", "..", "a/b", "petal ", "a.b"] {
            assert!(!is_slug(bad), "{bad:?}");
        }
        assert!(is_folder("petal") && is_folder("src/ui"));
        for bad in ["", ".", "..", "/petal", "petal/", "a//b", "a/../b", ".git", "a b", "a:b", "*"] {
            assert!(!is_folder(bad), "{bad:?}");
        }
    }
}
