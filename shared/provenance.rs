//! On-disk format shared by the editor and `tot`. All offsets are UTF-8 bytes.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Seal {
    pub from: usize,
    pub to: usize,
    pub via: String,
    pub at: f64,
    pub was: String,
    // After an owner edit, only these runs still belong to the agent. The
    // envelope stays intact so Restore still knows what the original replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<Vec<Range<usize>>>,
}

impl Seal {
    pub fn range(&self) -> Range<usize> {
        self.from..self.to
    }

    pub fn runs(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.remaining
            .iter()
            .flatten()
            .cloned()
            .chain(self.remaining.is_none().then(|| self.range()))
    }

    fn valid(&self, text: &str) -> bool {
        if !(0. ..=253_402_300_799.).contains(&self.at) || text.get(self.range()).is_none() {
            return false;
        }
        let mut end = self.from;
        self.remaining.as_ref().is_none_or(|runs| {
            !runs.is_empty()
                && runs.iter().all(|r| {
                    let valid = end <= r.start
                        && r.end <= self.to
                        && !r.is_empty()
                        && text.get(r.clone()).is_some();
                    end = r.end;
                    valid
                })
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Sidecar {
    sha256: [u8; 32],
    spans: Vec<Seal>,
}

fn fingerprint(text: &str) -> [u8; 32] {
    Sha256::digest(text).into()
}

pub fn path(home: &Path, canonical_file: &Path) -> PathBuf {
    // Mirror absolute paths so same-named and nested files don't share seals.
    let relative = canonical_file
        .strip_prefix("/")
        .expect("absolute file path");
    let mut name = relative.file_name().unwrap().to_os_string();
    name.push(".json");
    home.join(".train-o-thought/provenance")
        .join(relative.with_file_name(name))
}

pub fn load(sidecar: &Path, text: &str) -> Vec<Seal> {
    fs::read(sidecar)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Sidecar>(&bytes).ok())
        .filter(|data| data.sha256 == fingerprint(text))
        .map_or_else(Vec::new, |data| {
            data.spans.into_iter().filter(|s| s.valid(text)).collect()
        })
}

pub fn save(sidecar: &Path, text: &str, spans: Vec<Seal>) -> io::Result<()> {
    if spans.is_empty() {
        return match fs::remove_file(sidecar) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let parent = sidecar.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(
        &mut file,
        &Sidecar {
            sha256: fingerprint(text),
            spans,
        },
    )?;
    writeln!(file)?;
    file.as_file().sync_all()?;
    file.persist(sidecar)?;
    Ok(())
}

/// Move untouched runs; an edit inside a word absorbs that whole word. Runs are
/// separated at whitespace so punctuation alongside a word belongs to it too.
/// `old` is the pre-edit range, `len` is the number of inserted bytes.
pub fn rebase(spans: &mut Vec<Seal>, text: &str, old: Range<usize>, inserted: &str, owner: bool) {
    // Typing at the end of a sealed word edits it, unless a new word starts.
    let extend_word = owner && !inserted.is_empty() && !inserted.starts_with(char::is_whitespace);
    spans.retain_mut(|seal| {
        let mut old = old.clone();
        let mut len = inserted.len();
        if extend_word
            && old.is_empty()
            && seal.runs().any(|r| r.end == old.start && !r.is_empty())
            && let Some(c) = text[..old.start]
                .chars()
                .next_back()
                .filter(|c| !c.is_whitespace())
        {
            old.start -= c.len_utf8();
            len += c.len_utf8();
        }
        let move_after = |p: usize| p - old.len() + len;
        if seal.to <= old.start {
            return true;
        }
        if seal.from >= old.end {
            seal.from = move_after(seal.from);
            seal.to = move_after(seal.to);
            for run in seal.remaining.iter_mut().flatten() {
                *run = move_after(run.start)..move_after(run.end);
            }
            return true;
        }
        let mut remaining = Vec::new();
        for run in seal.runs() {
            if run.end <= old.start {
                if !text[run.clone()].trim().is_empty() {
                    remaining.push(run);
                }
            } else if run.start >= old.end {
                if !text[run.clone()].trim().is_empty() {
                    remaining.push(move_after(run.start)..move_after(run.end));
                }
            } else {
                if run.start < old.start {
                    let left = &text[run.start..old.start];
                    let whole = text[old.start..].starts_with(char::is_whitespace);
                    let end = if whole {
                        left.len()
                    } else {
                        left.rfind(char::is_whitespace).unwrap_or(0)
                    };
                    let kept = left[..end].trim_end();
                    if !kept.is_empty() {
                        remaining.push(run.start..run.start + kept.len());
                    }
                }
                if old.end < run.end {
                    let right = &text[old.end..run.end];
                    let whole = text[..old.end].ends_with(char::is_whitespace);
                    let start = if whole {
                        0
                    } else {
                        right.find(char::is_whitespace).unwrap_or(right.len())
                    };
                    let kept = right[start..].trim_start();
                    if !kept.is_empty() {
                        remaining.push(move_after(run.end - kept.len())..move_after(run.end));
                    }
                }
            }
        }
        if remaining.is_empty() {
            return false;
        }
        if old.start < seal.from {
            seal.from = old.start + len;
        }
        seal.to = if seal.to >= old.end {
            move_after(seal.to)
        } else {
            old.start
        };
        seal.remaining = Some(remaining);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(range: Range<usize>) -> Seal {
        Seal {
            from: range.start,
            to: range.end,
            via: "diffuse_apply".into(),
            at: 1.,
            was: "old".into(),
            remaining: None,
        }
    }

    #[test]
    fn edits_at_word_boundaries_preserve_the_other_words() {
        let old = "red green blüe";
        let mut spans = vec![seal(0..old.len())];
        rebase(&mut spans, old, 4..9, "X", true);
        assert_eq!(spans[0].runs().collect::<Vec<_>>(), [0..3, 6..11]);
        assert_eq!(spans[0].range(), 0..11);
        rebase(&mut spans, "red X blüe", 2..3, "x", true);
        assert!(spans[0].runs().eq(std::iter::once(6..11)));
        rebase(&mut spans, "rex X blüe", 8..10, "u", true);
        assert!(spans.is_empty());
    }

    #[test]
    fn a_replacement_crossing_a_seal_edge_does_not_claim_outside_text() {
        let mut spans = vec![seal(7..14)]; // "red fox" in "before red fox after"
        rebase(&mut spans, "before red fox after", 2..10, "fore!", true);
        assert_eq!(spans[0].range(), 7..11);
        assert_eq!(spans[0].runs().last(), Some(8..11));
    }

    #[test]
    fn rejects_stale_text_and_out_of_bounds_or_mid_scalar_ranges() {
        let home = tempfile::tempdir().unwrap();
        let path = path(home.path(), Path::new("/one/two/note.md"));
        let text = "café noir";
        let good = seal(0..5);
        save(&path, text, vec![good.clone(), seal(0..4), seal(0..100)]).unwrap();
        assert_eq!(load(&path, text), [good]);
        assert!(load(&path, "café noir!").is_empty());
    }
}
