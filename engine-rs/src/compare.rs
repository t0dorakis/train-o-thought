//! Blind, local comparison. Each nonblank compare.md line is a JSON settings patch.
use crate::{
    Config,
    fast::{FastWorker, GenerationRequest},
    models::Models,
    prompt::shape,
    suggest::{MAX_SENTENCES, STOP},
};
use serde_json::{Value, json};
use std::{
    error::Error,
    fs,
    io::{self, Write},
};
use uuid::Uuid;

pub async fn run(text: String) -> Result<(), Box<dyn Error>> {
    let mut config = Config::from_env()?;
    let path = config.home.join("compare.md");
    let source = fs::read_to_string(&path).map_err(|e| {
        format!(
            "{}: {e}; add 2–4 settings patches, one per line, e.g. {{\"temperature\":0.4}}",
            path.display()
        )
    })?;
    let variants = source
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str::<Value>)
        .collect::<Result<Vec<_>, _>>()?;
    if !(2..=4).contains(&variants.len()) {
        return Err("expected 2–4 variants".into());
    }
    let models = Models::new(&config)?;
    let worker = FastWorker::with_management(config.fast_url.as_ref(), config.managed_fast.take())?;
    let mut rows = Vec::new();
    for (revision, variant) in variants.into_iter().enumerate() {
        let selection = models.variant(serde_json::from_value(variant.clone())?)?;
        let result = worker
            .generate_for_selection(
                GenerationRequest {
                    prompt: &selection.render(&text).prompt,
                    model: selection.path.as_deref(),
                    max_tokens: selection.choices.tokens,
                    temperature: selection.choices.temperature,
                    stop: STOP,
                },
                revision as u64,
            )
            .await
            .map_err(|e| format!("worker: {e:?}"))?;
        let suggestion = shape(
            &result.text,
            &text,
            MAX_SENTENCES,
            result.finish_reason == "length"
                && result.completion_tokens >= selection.choices.tokens,
        );
        rows.push((Uuid::new_v4(), variant, suggestion));
    }
    worker.shutdown().await;
    rows.sort_by_key(|row| row.0);
    let columns: Vec<Vec<char>> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{}: {}", i + 1, r.2).chars().collect())
        .collect();
    for start in (0..columns.iter().map(Vec::len).max().unwrap()).step_by(20) {
        for column in &columns {
            print!(
                "{:<20}  ",
                column.iter().skip(start).take(20).collect::<String>()
            );
        }
        println!();
    }
    print!("Pick 1–{}: ", rows.len());
    io::stdout().flush()?;
    let mut pick = String::new();
    io::stdin().read_line(&mut pick)?;
    let index = pick.trim().parse::<usize>()?;
    if !(1..=rows.len()).contains(&index) {
        return Err("invalid pick".into());
    }
    let dir = config.home.join(".train-o-thought");
    fs::create_dir_all(&dir)?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("compare.jsonl"))?;
    let options: Vec<_> = rows
        .iter()
        .map(|(_, variant, suggestion)| json!({"variant":variant,"suggestion":suggestion}))
        .collect();
    writeln!(
        log,
        "{}",
        json!({"text":text,"options":options,"pick":index})
    )?;
    Ok(())
}
