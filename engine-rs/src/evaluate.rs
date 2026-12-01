//! Paired held-out measurements. No prompt, candidate, cut, or source path leaves the run.
use crate::{
    State,
    agent::{Error, Generation, Result, Source, validate_template},
    bench,
    fast::GenerationRequest,
    prompt::shape,
    suggest::STOP,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::LazyLock};
use uuid::Uuid;

const MAX_TEXTS: usize = 12;
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w’'-]+").unwrap());

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    pub(crate) variants: Vec<PathBuf>,
    pub(crate) held_out: Vec<PathBuf>,
    pub(crate) generation: Generation,
}

struct Cut {
    source: usize,
    long: bool,
    calls: Vec<(usize, String)>,
    draft: String,
    target: String,
}

pub(crate) async fn run(state: &State, input: Input) -> Result<Value> {
    let _job = state
        .0
        .agent_evaluation
        .try_lock()
        .map_err(|_| Error("evaluation already running".into()))?;
    if !(2..=4).contains(&input.variants.len()) {
        return Err("pass 2–4 --variant files".into());
    }
    if input.held_out.len() > MAX_TEXTS {
        return Err("at most 12 held-out files per run".into());
    }
    if !state.0.fast.supports_scoring() {
        return Err(
            "held-out scoring requires a native GGUF completion model, not an external server"
                .into(),
        );
    }
    let _lease = state.0.models.registry().workers.read().await;
    let selection = state.0.models.variant(input.generation.into())?;
    let files = state.0.agent_files.clone();
    let (selection, cuts, variants) = tokio::task::spawn_blocking(move || {
        let templates = input
            .variants
            .into_iter()
            .map(|path| {
                let template = files.source(&Source::File(path))?;
                validate_template(&template)?;
                Ok(template)
            })
            .collect::<Result<Vec<_>>>()?;
        let variants = templates.len();
        let mut cuts = Vec::new();
        if input.held_out.is_empty() {
            for (i, (path, body)) in selection.active_texts().take(MAX_TEXTS + 1).enumerate() {
                if i == MAX_TEXTS {
                    return Err(
                        "at most 12 enabled texts; supply a smaller held-out set explicitly".into(),
                    );
                }
                cuts.extend(prepare(i, body, Some(path), &templates, &selection));
            }
        } else {
            for (i, path) in input.held_out.into_iter().enumerate() {
                let excluded = files.relative_sample(&path);
                let body = files.source(&Source::File(path))?;
                cuts.extend(prepare(
                    i,
                    &body,
                    excluded.as_deref(),
                    &templates,
                    &selection,
                ));
            }
        }
        Ok::<_, Error>((selection, cuts, variants))
    })
    .await
    .map_err(|_| Error("could not prepare evaluation".into()))??;
    if cuts.is_empty() {
        return Err("no held-out cuts; enable a voice text or supply a --held-out file with at least twelve words".into());
    }
    let mut scores = Vec::with_capacity(cuts.len());
    let choices = &selection.choices;
    for cut in cuts {
        let mut rows = vec![Row::default(); variants];
        // Play all candidates for the same cut in randomized order. The
        // reference matcher sees only the continuation and the true next words.
        for (index, prompt) in cut.calls {
            let generated = state
                .0
                .fast
                .generate_for_selection(
                    GenerationRequest {
                        prompt: &prompt,
                        model: selection.path.as_deref(),
                        max_tokens: choices.tokens,
                        temperature: choices.temperature,
                        stop: STOP,
                    },
                    selection.revision,
                )
                .await
                .map_err(|_| Error("evaluation generation failed or the model is busy".into()))?;
            let suggestion = shape(
                &generated.text,
                &cut.draft,
                generated.finish_reason == "length"
                    && generated.completion_tokens >= choices.tokens,
            );
            let (one, three) = bench::matches(&WORD, &suggestion, &cut.target);
            let lp = state.0.fast.score(selection.path.as_deref(), prompt, cut.target.clone()).await
                .map_err(|e| Error(format!("held-out scoring failed ({e:?}); check tokenizer, context length, or concurrent generation")))?;
            rows[index] = Row { lp, one, three };
        }
        scores.push((cut.source, cut.long, rows));
    }
    Ok(
        json!({"model":choices.model,"settings":{"temperature":choices.temperature,"tokens":choices.tokens},
        "method":"blind reference match (not human preference); held-out mean log-probability per target token",
        "all":aggregate(scores.iter(), variants),
        "short":aggregate(scores.iter().filter(|row| !row.1), variants),
        "long":aggregate(scores.iter().filter(|row| row.1), variants)}),
    )
}

fn prepare(
    i: usize,
    body: &str,
    excluded: Option<&str>,
    templates: &[String],
    selection: &crate::models::Selection,
) -> Vec<Cut> {
    // Exclude the canonical voice path (and identical-content copies), even
    // when an explicitly supplied held-out file was copied outside samples/.
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    let body = normalized.trim();
    let mut used = Vec::new();
    cuts(body)
        .into_iter()
        .map(|(start, end, long)| {
            let draft = crate::prompt::doc_tail(&body[..start]).to_owned();
            let target = format!(" {}", body[start..end].trim_start());
            used.clear();
            used.extend(templates.iter().enumerate().map(|(v, template)| {
                (
                    Uuid::new_v4(),
                    v,
                    selection
                        .render_held_out(template, &draft, excluded, body)
                        .prompt,
                )
            }));
            used.sort_unstable_by_key(|row| row.0);
            Cut {
                source: i,
                long,
                calls: used.drain(..).map(|(_, v, p)| (v, p)).collect(),
                draft,
                target,
            }
        })
        .collect()
}

/// Up to two non-overlapping short cuts (first sentence and near 200 chars)
/// and four separated long cuts (after 800 chars).
fn cuts(text: &str) -> Vec<(usize, usize, bool)> {
    let words: Vec<_> = WORD.find_iter(text).collect();
    if words.len() < 12 {
        return Vec::new();
    }
    let eligible = (7..=words.len() - 5)
        .filter(|&i| &text[words[i - 1].end()..words[i].start()] == " ")
        .collect::<Vec<_>>();
    // Include sentence-final punctuation in the draft, not the target.
    let first_sentence = (7..=words.len() - 5).find(|&i| {
        matches!(
            &text[words[i - 1].end()..words[i].start()],
            ". " | "! " | "? "
        )
    });
    // Only the short window needs character distances (not every word in a long file).
    let long_start = text.char_indices().nth(800).map_or(text.len(), |(i, _)| i);
    let short = eligible
        .iter()
        .copied()
        .take_while(|&i| words[i].start() <= long_start)
        .min_by_key(|&i| text[..words[i].start()].chars().count().abs_diff(200));
    let long = eligible
        .iter()
        .copied()
        .filter(|&i| words[i].start() > long_start)
        .collect::<Vec<_>>();
    let mut picks: Vec<_> = first_sentence
        .into_iter()
        .chain(short)
        .filter(|&i| words[i].start() <= long_start)
        .map(|i| (i, false))
        .collect();
    let n = long.len().min(4);
    picks.extend((0..n).map(|i| (long[(2 * i + 1) * long.len() / (2 * n)], true)));
    picks.sort_unstable();
    let mut prev = None::<usize>;
    picks
        .into_iter()
        .filter_map(|(i, long)| {
            if prev.is_some_and(|p| i < p + 5) {
                return None;
            }
            prev = Some(i);
            Some((words[i].start() - 1, words[i + 4].end(), long))
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct Row {
    lp: f64,
    one: bool,
    three: bool,
}

fn aggregate<'a>(
    rows: impl Iterator<Item = &'a (usize, bool, Vec<Row>)>,
    variants: usize,
) -> Value {
    let rows = rows.collect::<Vec<_>>();
    let texts = rows
        .iter()
        .map(|row| row.0)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if rows.is_empty() {
        return json!({"texts":0,"cuts":0,"variants":[]});
    }
    let n = rows.len() as f64;
    let metrics = (0..variants).map(|v| {
        let lp = rows.iter().map(|row| row.2[v].lp).sum::<f64>() / n;
        let first = rows.iter().filter(|row| row.2[v].one).count() as f64 / n;
        let three = rows.iter().filter(|row| row.2[v].three).count() as f64 / n;
        let deltas = rows.iter().map(|row| (row.0, row.2[v].lp - row.2[0].lp)).collect::<Vec<_>>();
        let (wins, ties) = rows.iter().fold((0,0), |(wins,ties), row| {
            let get = |i: usize| (row.2[i].one, row.2[i].three);
            (wins + usize::from(get(v) > get(0)), ties + usize::from(get(v) == get(0)))
        });
        json!({"variant":v, "mean_logprob":lp,"delta_vs_first":deltas.iter().map(|row|row.1).sum::<f64>()/n,
            "delta_ci95":interval(&deltas, texts >= 8), "first_word_match":first,"first_three_word_match":three,
            "blind_wins_vs_first":wins,"blind_ties_vs_first":ties,"blind_losses_vs_first":rows.len()-wins-ties})
    }).collect::<Vec<_>>();
    json!({"texts":texts,"cuts":rows.len(),"resampled":if texts >= 8 { "texts" } else { "cuts" },"variants":metrics})
}

fn interval(deltas: &[(usize, f64)], by_text: bool) -> [f64; 2] {
    let mut units = std::collections::BTreeMap::<usize, (f64, usize)>::new();
    for (i, &(source, delta)) in deltas.iter().enumerate() {
        let (sum, n) = units.entry(if by_text { source } else { i }).or_default();
        *sum += delta;
        *n += 1;
    }
    let units = units.into_values().collect::<Vec<_>>();
    let mut rng = 0x7d09_97d9_a162_278d_u64;
    let mut draws = (0..10_000)
        .map(|_| {
            let (sum, n) = (0..units.len()).fold((0., 0), |(sum, n), _| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                let (sample, count) = units[(rng as usize) % units.len()];
                (sum + sample, n + count)
            });
            sum / n as f64
        })
        .collect::<Vec<_>>();
    draws.sort_unstable_by(f64::total_cmp);
    [draws[249], draws[9749]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_results_only_expose_aggregates() {
        let rows = [(
            0,
            false,
            vec![
                Row {
                    lp: -3.,
                    one: false,
                    three: false,
                },
                Row {
                    lp: -2.,
                    one: true,
                    three: false,
                },
            ],
        )];
        let report = aggregate(rows.iter(), 2);
        assert_eq!(report["variants"][1]["delta_ci95"], json!([1.0, 1.0]));
        assert_eq!(report["variants"][1]["blind_wins_vs_first"], 1);
        assert_eq!(report["resampled"], "cuts");
    }

    #[test]
    fn cuts_are_non_overlapping_and_score_the_next_five_words() {
        let text = "Rain über the river estuary. ".repeat(90);
        let cuts = cuts(&text);
        assert!(cuts.iter().any(|row| row.2));
        assert!(cuts.iter().any(|row| !row.2));
        assert!(cuts.windows(2).all(|rows| rows[0].1 <= rows[1].0));
        for (start, end, _) in cuts {
            assert_eq!(WORD.find_iter(&text[start..end]).count(), 5);
        }
    }
}
