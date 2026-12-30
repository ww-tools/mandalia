//! What a review saw. The step wrote the files, so nothing about them is taken on trust.
use crate::Engine;
use anyhow::{Context, Result};
use domain::CriterionKind;
use domain::results::{Criterion, Finding, PICTURE_BYTES, PICTURES, Picture};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use store::Attempt;
use store::tickets::Shown;

/// One good picture, read while its step's folder was there.
#[derive(Debug)]
pub(crate) struct Shot {
    /// Counted from 1, as in the brief.
    pub criterion: usize,
    /// The criterion's words then.
    pub words: String,
    pub name: String,
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

/// The good pictures, and why the others are not.
pub(crate) type Looked = (Vec<Shot>, Vec<String>);

fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

fn take(screens: &Path, p: &Picture, criteria: &[Criterion]) -> Result<Shot, String> {
    let name = &p.picture;
    let said: String = name.chars().take(80).collect();
    let Some(c) = p.criterion.checked_sub(1).and_then(|i| criteria.get(i)) else {
        return Err(format!("\"{said}\" names criterion {}, which does not exist (they count from 1).", p.criterion));
    };
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(format!("\"{said}\" is not the name alone of a file in /out/screens."));
    }
    let file = screens.join(name);
    let Ok(about) = fs::symlink_metadata(&file) else { return Err(format!("\"{said}\" is not in /out/screens.")) };
    if !about.is_file() || about.nlink() > 1 {
        return Err(format!("\"{said}\" is a link or not a plain file."));
    }
    if about.len() > PICTURE_BYTES {
        return Err(format!("\"{said}\" is larger than {} MB.", PICTURE_BYTES / 1_000_000));
    }
    let Ok(bytes) = fs::read(&file) else { return Err(format!("\"{said}\" could not be read.")) };
    let Some(media_type) = kind_of(&bytes) else { return Err(format!("\"{said}\" is not a PNG or JPEG picture.")) };
    Ok(Shot { criterion: p.criterion, words: c.text.clone(), name: name.clone(), media_type, bytes })
}

/// Reads what `seen` names out of `screens`.
pub(crate) fn look(screens: &Path, seen: &[Picture], criteria: &[Criterion]) -> Looked {
    let (mut shots, mut bad): Looked = (vec![], vec![]);
    // Every screen criterion owes a picture, so there is always room for one each.
    let most = PICTURES.max(criteria.iter().filter(|c| c.kind == CriterionKind::Screen).count());
    if seen.len() > most {
        bad.push(format!("{} pictures; give at most {most}.", seen.len()));
    }
    // A link in its place would lead anywhere.
    if !seen.is_empty() && !fs::symlink_metadata(screens).is_ok_and(|m| m.is_dir()) {
        bad.push("/out/screens is not a real folder.".into());
        return (shots, bad);
    }
    for p in seen.iter().take(most) {
        match take(screens, p, criteria) {
            Ok(s) if shots.iter().any(|x| x.criterion == s.criterion && x.name == s.name) => {}
            Ok(s) => shots.push(s),
            Err(why) => bad.push(why),
        }
    }
    (shots, bad)
}

/// The pictures to keep, or why the review is not accepted. One with a blocking finding stands
/// whatever its pictures are; one without must show every criterion that is to be seen.
pub(crate) fn judge(findings: &[Finding], criteria: &[Criterion], (shots, mut bad): Looked) -> Result<Vec<Shot>, Vec<String>> {
    if findings.iter().any(|f| f.blocking) {
        return Ok(shots);
    }
    for (i, c) in criteria.iter().enumerate().filter(|(_, c)| c.kind == CriterionKind::Screen) {
        if !shots.iter().any(|s| s.criterion == i + 1) {
            bad.push(format!("Criterion {} (\"{}\") has no picture.", i + 1, c.text));
        }
    }
    if bad.is_empty() { Ok(shots) } else { Err(bad) }
}

impl Engine {
    /// Keeps an accepted review's pictures in place of the older ones.
    pub(crate) async fn keep_pictures(&self, a: &Attempt, shots: &[Shot]) -> Result<()> {
        let ticket = a.ticket_id.context("no ticket")?;
        let folder = self.config.data.join("attachments");
        let _files = self.files.lock().await;
        let mut shown = vec![];
        for s in shots {
            let hash: String = Sha256::digest(&s.bytes).iter().map(|b| format!("{b:02x}")).collect();
            // Named by content: one that is there is left alone, and a new one appears whole.
            let to = folder.join(&hash);
            if !tokio::fs::metadata(&to).await.is_ok_and(|m| m.len() == s.bytes.len() as u64) {
                let part = folder.join(format!("{hash}.part"));
                tokio::fs::write(&part, &s.bytes).await?;
                tokio::fs::rename(&part, &to).await?;
            }
            shown.push(Shown { name: s.name.clone(), media_type: s.media_type, size: s.bytes.len() as i64, hash, criterion: s.words.clone() });
        }
        for unused in self.store.replace_pictures(ticket, a.id, &shown).await? {
            let _ = tokio::fs::remove_file(folder.join(unused)).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mandalia-pictures-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("screens")).unwrap();
        d
    }

    fn criteria(kinds: &[CriterionKind]) -> Vec<Criterion> {
        kinds.iter().map(|&kind| Criterion { kind, text: format!("a {kind}"), run: None }).collect()
    }

    fn of(criterion: usize, picture: &str) -> Picture {
        Picture { criterion, picture: picture.into() }
    }

    #[test]
    fn a_pass_needs_a_picture_for_each_screen_criterion() {
        let d = folder("pass");
        let screens = d.join("screens");
        fs::write(screens.join("a.png"), PNG).unwrap();
        let all = criteria(&[CriterionKind::Screen, CriterionKind::Test, CriterionKind::Screen]);
        let finding = |blocking| Finding { blocking, claim: "c".into(), proof: "p".into(), same_as: None, name: None };
        let judged = |findings: &[Finding], criteria: &[Criterion], seen: &[Picture]| judge(findings, criteria, look(&screens, seen, criteria));

        let why = judged(&[], &all, &[]).unwrap_err();
        assert_eq!(why.len(), 2, "{why:?}");
        // A note, which is what a finding without proof became, leaves it a pass.
        let why = judged(&[finding(false)], &all, &[of(1, "a.png")]).unwrap_err();
        assert!(why.len() == 1 && why[0].starts_with("Criterion 3"), "{why:?}");
        assert_eq!(judged(&[], &all, &[of(1, "a.png"), of(3, "a.png")]).unwrap().len(), 2);
        // Enough good ones do not excuse a bad one.
        assert!(judged(&[], &all, &[of(1, "a.png"), of(3, "a.png"), of(2, "gone.png")]).is_err());
        // With a blocking finding none is needed, and a bad one is left out.
        assert!(judged(&[finding(true)], &all, &[]).unwrap().is_empty());
        assert_eq!(judged(&[finding(true)], &all, &[of(1, "a.png"), of(9, "a.png")]).unwrap().len(), 1);
        assert!(judged(&[], &criteria(&[CriterionKind::Test, CriterionKind::Judgement]), &[]).unwrap().is_empty());
        // More screen criteria than the usual limit: there is room for one picture each.
        let eleven = criteria(&[CriterionKind::Screen; 11]);
        let each: Vec<Picture> = (1..=11).map(|i| of(i, "a.png")).collect();
        assert_eq!(judged(&[], &eleven, &each).unwrap().len(), 11);
        let more = [each, vec![of(1, "a.png")]].concat();
        assert_eq!(judged(&[], &eleven, &more).unwrap_err(), ["12 pictures; give at most 11."]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_real_pictures_in_the_folder_are_taken() {
        let d = folder("real");
        let screens = d.join("screens");
        let all = criteria(&[CriterionKind::Screen]);
        fs::write(d.join("outside.png"), PNG).unwrap();
        fs::write(screens.join("a.png"), PNG).unwrap();
        fs::write(screens.join("b.jpg"), b"\xff\xd8\xff\xe0rest").unwrap();
        fs::write(screens.join("text.png"), "not a picture").unwrap();
        fs::write(screens.join("large.png"), [PNG, &vec![0; 2_000_000]].concat()).unwrap();
        fs::create_dir(screens.join("inner")).unwrap();
        fs::write(screens.join("inner/c.png"), PNG).unwrap();
        symlink(d.join("outside.png"), screens.join("link.png")).unwrap();
        fs::hard_link(d.join("outside.png"), screens.join("hard.png")).unwrap();

        // The first bytes decide the type, whatever the name says.
        let (shots, bad) = look(&screens, &[of(1, "a.png"), of(1, "b.jpg")], &all);
        assert_eq!((shots.iter().map(|s| s.media_type).collect::<Vec<_>>(), bad.len()), (vec!["image/png", "image/jpeg"], 0));
        let whole = screens.join("a.png");
        for (name, reason) in [
            ("link.png", "link"),
            ("hard.png", "link"),
            ("inner", "plain file"),
            ("inner/c.png", "name alone"),
            ("../outside.png", "name alone"),
            (whole.to_str().unwrap(), "name alone"),
            ("..", "name alone"),
            ("text.png", "not a PNG or JPEG"),
            ("large.png", "larger than 2 MB"),
            ("none.png", "not in /out/screens"),
        ] {
            let (shots, bad) = look(&screens, &[of(1, name)], &all);
            assert!(shots.is_empty() && bad.len() == 1 && bad[0].contains(reason), "{name}: {bad:?}");
        }
        for wrong in [0, 2] {
            assert!(look(&screens, &[of(wrong, "a.png")], &all).1[0].contains("does not exist"));
        }
        let many: Vec<Picture> = (0..11).map(|i| of(1, &format!("{i}.png"))).inspect(|p| fs::write(screens.join(&p.picture), PNG).unwrap()).collect();
        let (shots, bad) = look(&screens, &many, &all);
        assert!(shots.len() == 10 && bad == ["11 pictures; give at most 10."], "{bad:?}");

        // The folder itself replaced by a link to one with good files.
        symlink(&screens, d.join("turned")).unwrap();
        let (shots, bad) = look(&d.join("turned"), &[of(1, "a.png")], &all);
        assert!(shots.is_empty() && bad[0].contains("not a real folder"), "{bad:?}");
        fs::remove_dir_all(d).unwrap();
    }
}
