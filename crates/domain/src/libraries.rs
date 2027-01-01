//! A library is source that one product shares and others build in, as a package.
//! It is not another product being asked for answers while it runs.
use serde::Serialize;
use ts_rs::TS;

/// How a product has a library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum CopyState {
    /// The package, at the newest published number.
    Newest,
    Older,
    /// A copy in `vendor/` from before libraries were packages.
    Copy,
    /// The library is not on this computer.
    Gone,
}

/// How far a product's package is behind the library's published numbers, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Numbered {
    pub behind: u32,
    pub why: Option<String>,
    /// The key of the ticket that `why` speaks of.
    pub ticket: Option<String>,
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
    /// The number of its package.
    pub version: Option<String>,
    /// Set when the product has it as a package.
    pub numbered: Option<Numbered>,
}

/// A product that uses a library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct LibraryUser {
    pub key: String,
    pub name: String,
    pub copy: CopyState,
    pub version: Option<String>,
    pub numbered: Option<Numbered>,
}

/// What one product keeps of its own although a library has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Leftovers {
    /// How many. None until it has been looked through, and when it could not be.
    pub count: Option<u32>,
    pub failed: bool,
    /// The key of the open ticket that removes them.
    pub ticket: Option<String>,
}

/// One product, on the page of a library that looks for leftovers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct WatchedProduct {
    pub key: String,
    pub name: String,
    /// None when it does not use the library.
    pub copy: Option<CopyState>,
    /// The number of its package.
    pub version: Option<String>,
    pub numbered: Option<Numbered>,
    pub leftovers: Leftovers,
    /// What it keeps on purpose, each with its reason.
    pub exceptions: Vec<String>,
}

/// What a product keeps of its own that one library has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct OwnParts {
    /// The library's name.
    pub library: String,
    pub leftovers: Leftovers,
}

/// Something found that holds the publishing up. The value is nowhere: fingerprints stand for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PackageFind {
    pub kind: String,
    /// None for the words that go with a change.
    pub file: Option<String>,
    /// One for each place it is in.
    pub ids: Vec<String>,
}

/// A library given out as a package, on its own page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Package {
    /// The person's yes to publishing it.
    pub publish: bool,
    /// Only the package is published, in a repository of its own, and not the whole product.
    pub only: bool,
    /// The product's own repository was made public.
    pub open: bool,
    /// Where its releases are, once one is out.
    pub url: Option<String>,
    /// The number of its newest version, and of the newest one that is published.
    pub newest: Option<String>,
    pub published: Option<String>,
    /// What stopped the publishing.
    pub note: Option<String>,
    /// What the search found, until the person says that it is fine.
    pub found: Vec<PackageFind>,
}

/// A published package a product has in a package.json.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct UsedPackage {
    pub name: String,
    pub version: String,
    /// The library's newest, when that is known.
    pub newest: Option<String>,
    /// Why it is behind, and the ticket that says more.
    pub why: Option<String>,
    pub ticket: Option<String>,
    pub url: String,
}

/// What a product's page says about libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Libraries {
    /// Others can use this product as a library.
    pub shares: bool,
    pub uses: Vec<UsedLibrary>,
    pub used_by: Vec<LibraryUser>,
    pub own: Vec<OwnParts>,
    /// Every product, when this is a library that looks for leftovers.
    pub products: Vec<WatchedProduct>,
    /// Set for a library that is given out as a package.
    pub package: Option<Package>,
    pub packages: Vec<UsedPackage>,
}

/// A library is named by its product's short name.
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
