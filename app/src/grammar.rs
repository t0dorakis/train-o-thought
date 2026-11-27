use harper_core::{
    Dialect, Document,
    linting::{LintGroup, Linter, Suggestion},
    spell::{FstDictionary, MergedDictionary, MutableDictionary},
};
use rune::Latest;
use std::{
    collections::{HashSet, VecDeque},
    fs,
    ops::Range,
    path::{Component, Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub struct Mark {
    pub range: Range<usize>,
    pub message: String,
    pub fixes: Vec<String>,
}

pub fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    !a.is_empty() && !b.is_empty() && a.start < b.end && b.start < a.end
}

fn samples_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TOT_SAMPLES") {
        return Some(dir.into());
    }
    let home = std::env::var_os("TOT_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents/Train of Thought"))
        })?;
    Some(home.join("samples"))
}

fn collect(dir: &Path, recursive: bool, words: &mut HashSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && recursive {
            collect(&path, true, words);
        } else if kind.is_file()
            && matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("md" | "txt")
            )
            && let Ok(sample) = fs::read_to_string(path)
        {
            words.extend(
                sample
                    .split(|c: char| !c.is_alphabetic() && c != '\'' && c != '’')
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned),
            );
        }
    }
}

fn dictionary(voice: &str) -> Arc<MergedDictionary> {
    let mut words = HashSet::new();
    if let Some(dir) = samples_dir() {
        let mut components = Path::new(voice).components();
        match voice {
            "none" => {}
            "default" => collect(&dir, false, &mut words),
            _ if matches!(components.next(), Some(Component::Normal(_)))
                && components.next().is_none()
                && !voice.starts_with('.') =>
            {
                let folder = dir.join(voice);
                if folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                    collect(&folder, true, &mut words);
                }
            }
            _ => {}
        }
    }
    let mut samples = MutableDictionary::new();
    samples.extend_words(
        words
            .into_iter()
            .map(|w| (w.chars().collect::<Vec<_>>(), Default::default())),
    );
    let mut dict = MergedDictionary::new();
    dict.add_dictionary(FstDictionary::curated());
    dict.add_dictionary(Arc::new(samples));
    Arc::new(dict)
}

fn german(s: &str) -> bool {
    let (mut words, mut hits) = (0, 0);
    for w in s
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
    {
        words += 1;
        let word = w.to_lowercase();
        if word.contains(['ä', 'ö', 'ü', 'ß'])
            || matches!(
                word.as_str(),
                "der"
                    | "die"
                    | "das"
                    | "dem"
                    | "den"
                    | "des"
                    | "ich"
                    | "du"
                    | "wir"
                    | "sie"
                    | "er"
                    | "es"
                    | "ist"
                    | "sind"
                    | "ein"
                    | "eine"
                    | "einen"
                    | "einem"
                    | "einer"
                    | "mit"
                    | "von"
                    | "zu"
                    | "auf"
                    | "im"
                    | "und"
                    | "oder"
                    | "nicht"
                    | "auch"
                    | "sich"
                    | "für"
                    | "wie"
                    | "war"
                    | "hat"
            )
        {
            hits += 1;
        }
    }
    // A single umlaut (e.g. a name or loanword) doesn't make a paragraph German.
    hits >= 2 && hits * 4 >= words
}

fn message(message: String) -> String {
    // Keep the casing of examples and names; lowercase only the opening prose.
    let first = message.split_whitespace().next().unwrap_or_default();
    if first.chars().next().is_some_and(char::is_uppercase)
        && first.chars().skip(1).any(char::is_lowercase)
        && let Some(c) = message.chars().next()
    {
        return c
            .to_lowercase()
            .chain(message[c.len_utf8()..].chars())
            .collect();
    }
    message
}

fn check(text: &str, dict: Arc<MergedDictionary>) -> Vec<Mark> {
    // Parse the complete source so fences, links and paragraph context stay intact.
    let doc = Document::new_markdown_default(text, dict.as_ref());
    let mut lints = LintGroup::new_curated(dict, Dialect::American).lint(&doc);
    let mut skip = Vec::new();
    let (mut start, mut end) = (0, 0);
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() {
            if german(&text[start..end]) {
                skip.push(start..end);
            }
            start = end + line.len();
        }
        end += line.len();
    }
    if german(&text[start..]) {
        skip.push(start..end);
    }
    let bytes: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    lints.retain(|l| {
        let r = bytes[l.span.start]..bytes[l.span.end];
        !r.is_empty() && !skip.iter().any(|s| overlaps(&r, s))
    });
    harper_core::remove_overlaps(&mut lints);
    lints
        .into_iter()
        .map(|l| {
            let range = bytes[l.span.start]..bytes[l.span.end];
            let original = &text[range.clone()];
            let fixes = l
                .suggestions
                .into_iter()
                .map(|s| match s {
                    Suggestion::Remove => String::new(),
                    Suggestion::ReplaceWith(c) => c.into_iter().collect(),
                    Suggestion::InsertAfter(c) => original.chars().chain(c).collect(),
                })
                .collect();
            Mark {
                range,
                message: message(l.message),
                fixes,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_requires_more_than_an_english_loanword() {
        assert!(german("Das ist für uns."));
        assert!(!german("Über the hill."));
    }

    #[test]
    fn harper_ranges_are_byte_offsets_and_fix_only_the_lint() {
        let text = "“This is an test.”";
        let marks = check(text, dictionary("none"));
        let mark = marks
            .iter()
            .find(|m| &text[m.range.clone()] == "an")
            .unwrap();
        assert_eq!(mark.range, 11..13);
        assert_eq!(mark.fixes, ["a"]);
    }

    #[test]
    fn empty_caret_line_does_not_overlap_marks() {
        assert!(!overlaps(&(2..2), &(0..4)));
        assert!(!overlaps(&(0..2), &(2..4)));
        assert!(overlaps(&(0..3), &(2..4)));
    }
}

// Rune scripts have a fixed virtual timeline. An explicit headless mark pauses that
// timeline until the real workers finish the current check, without replaying any input.
// Put the mark after the virtual debounce and before input that needs the marks.
struct Proof {
    barriers: VecDeque<(f64, String)>,
    wake: mpsc::Receiver<()>,
    ready: bool,
}

#[derive(Default)]
pub struct Grammar {
    pub enabled: bool,
    pub marks: Vec<Mark>,
    due: Option<f64>,
    voice: String,
    dict: Option<Arc<MergedDictionary>>,
    load: Latest<Arc<MergedDictionary>>,
    reply: Latest<Vec<Mark>>,
    proof: Option<Proof>,
}

impl Grammar {
    pub fn setup(&mut self, mut w: rune::Waker, voice: Option<&str>) {
        let barriers: VecDeque<_> = rune::tooling::headless_run()
            .into_iter()
            .flat_map(|run| run.marks())
            .filter_map(|(name, t)| Some((t, name.strip_prefix("grammar-ready:")?.to_owned())))
            .collect();
        if !barriers.is_empty() {
            let (send, wake) = mpsc::sync_channel(1);
            self.proof = Some(Proof {
                barriers,
                wake,
                ready: false,
            });
            w = Arc::new(move || {
                let _ = send.try_send(());
                w();
            });
            if let Ok(delay) = std::env::var("TOT_PROOF_GRAMMAR_DELAY_MS") {
                let ms = delay.parse().expect("invalid TOT_PROOF_GRAMMAR_DELAY_MS");
                self.reply = Latest::default().debounce(Duration::from_millis(ms));
            }
        }
        self.load.set_waker(w.clone());
        self.reply.set_waker(w);
        self.voice = voice.unwrap_or("none").to_owned();
        self.reload();
    }

    fn reload(&mut self) {
        self.dict = None;
        self.load
            .request(self.voice.clone(), |voice| dictionary(&voice));
    }

    pub fn set_voice(&mut self, voice: &str, now: f64) -> bool {
        if self.voice == voice {
            return false;
        }
        self.voice = voice.to_owned();
        self.reload();
        self.invalidate(now);
        true
    }

    pub fn toggle(&mut self, now: f64) {
        self.enabled = !self.enabled;
        if self.enabled {
            self.reload();
        }
        self.invalidate(now);
    }

    pub fn invalidate(&mut self, now: f64) {
        self.reply.cancel();
        self.marks.clear();
        self.due = self.enabled.then_some(now + 0.5);
        if let Some(proof) = &mut self.proof {
            proof.ready = false;
        }
    }

    pub fn poll(&mut self, now: f64, edit: &rune::TextEdit, tx: &mut rune::Tx) -> bool {
        let mut changed = self.poll_workers(now, edit, tx);
        while let Some((at, voice)) = self
            .proof
            .as_mut()
            .and_then(|p| p.barriers.pop_front_if(|(at, _)| now + 0.0001 >= *at))
        {
            assert!(
                self.enabled && self.voice == voice,
                "grammar-ready:{voice} at {at:.3}: enabled={}, current voice={:?}",
                self.enabled,
                self.voice
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let proof = self.proof.as_mut().unwrap();
                if proof.ready {
                    eprintln!("tot-grammar-ready voice={voice:?} at={at:.3}");
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() || proof.wake.recv_timeout(remaining).is_err() {
                    panic!(
                        "grammar-ready:{voice} at {at:.3} timed out: dictionary={}, \
                        load_pending={}, due={:?}, reply_pending={}, marks={:?}",
                        self.dict.is_some(),
                        self.load.is_pending(),
                        self.due,
                        self.reply.is_pending(),
                        self.marks
                            .iter()
                            .map(|mark| &mark.range)
                            .collect::<Vec<_>>()
                    );
                }
                changed |= self.poll_workers(now, edit, tx);
            }
        }
        changed
    }

    fn poll_workers(&mut self, now: f64, edit: &rune::TextEdit, tx: &mut rune::Tx) -> bool {
        if let Some(d) = self.load.take() {
            self.dict = Some(d);
        }
        if let (Some(at), Some(dict)) = (self.due, &self.dict) {
            if now + 0.0001 >= at {
                self.due = None;
                let dict = dict.clone();
                self.reply
                    .request(edit.text.clone(), move |t| check(&t, dict));
            } else {
                tx.wake_after(Duration::from_secs_f64(at - now));
            }
        }
        if let Some(marks) = self.reply.take() {
            self.marks = marks;
            if let Some(proof) = &mut self.proof {
                proof.ready = true;
            }
            true
        } else {
            false
        }
    }
}
