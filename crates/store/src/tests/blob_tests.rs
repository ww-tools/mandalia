//! The blob store: content-addressed, written whole, checked on every read.

use super::world::{fast, temp_root};
use crate::error::StoreError;
use crate::store::Store;
use domain::types::BlobHash;

fn open(name: &str) -> (std::path::PathBuf, Store) {
    let root = temp_root(name);
    let store = Store::open(&root, fast()).unwrap();
    (root, store)
}

fn path_of(root: &std::path::Path, hash: &BlobHash) -> std::path::PathBuf {
    root.join("blobs")
        .join(&hash.as_str()[..2])
        .join(hash.as_str())
}

#[test]
fn a_blob_is_stored_under_its_hash_and_read_back() {
    let (root, store) = open("blob");
    let hash = store.blobs().put(b"the log of an attempt").unwrap();
    assert_eq!(hash, BlobHash::of(b"the log of an attempt"));
    assert!(path_of(&root, &hash).is_file(), "blobs/<aa>/<hash>");
    assert_eq!(store.blobs().get(&hash).unwrap(), b"the log of an attempt");
    assert!(store.blobs().has(&hash));
    assert_eq!(
        store.blobs().put(b"the log of an attempt").unwrap(),
        hash,
        "the same bytes twice is free"
    );
    assert_eq!(store.blobs().list().unwrap(), vec![hash.clone()]);
    let empty = store.blobs().put(b"").unwrap();
    assert_eq!(store.blobs().get(&empty).unwrap(), b"");
    assert!(store.blobs().remove(&hash).unwrap());
    assert!(!store.blobs().remove(&hash).unwrap());
    assert!(matches!(
        store.blobs().get(&hash),
        Err(StoreError::BlobMissing(_))
    ));
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_damaged_blob_is_detected_and_never_returned() {
    let (root, store) = open("blob-bad");
    let hash = store.blobs().put(b"a result that matters").unwrap();
    std::fs::write(path_of(&root, &hash), b"a result that matterz").unwrap();
    let err = store.blobs().get(&hash).err().unwrap();
    assert!(matches!(err, StoreError::BlobCorrupt(_)));
    assert!(err.plain().contains("damaged"));
    let other = store.blobs().put(b"another one").unwrap();
    let report = store.blobs().check_all().unwrap();
    assert_eq!(report.checked, 2);
    assert_eq!(report.damaged, vec![hash.clone()]);
    assert!(store.blobs().has(&other));
    // Putting the same content again repairs it.
    assert_eq!(store.blobs().put(b"a result that matters").unwrap(), hash);
    assert_eq!(store.blobs().get(&hash).unwrap(), b"a result that matters");
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_write_that_never_finished_is_not_a_blob_and_is_cleaned_up() {
    let (root, store) = open("blob-temp");
    let hash = BlobHash::of(b"never finished");
    let temp = root.join("blobs").join(".tmp");
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join(format!("{}.1.0", hash.as_str())), b"never fin").unwrap();
    assert!(!store.blobs().has(&hash));
    assert!(store.blobs().list().unwrap().is_empty());
    assert!(matches!(
        store.blobs().get(&hash),
        Err(StoreError::BlobMissing(_))
    ));
    let report = store.blobs().check_all().unwrap();
    assert_eq!(report.leftovers_removed, 1);
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0);
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn many_threads_putting_the_same_blob_never_show_half_of_it() {
    let (root, store) = open("blob-threads");
    let big = vec![7u8; 300_000];
    let blobs = store.blobs().clone();
    let handles: Vec<_> = (0..6)
        .map(|_| {
            let blobs = blobs.clone();
            let big = big.clone();
            std::thread::spawn(move || {
                let hash = blobs.put(&big).unwrap();
                assert_eq!(blobs.get(&hash).unwrap().len(), big.len());
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(store.blobs().list().unwrap().len(), 1);
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}
