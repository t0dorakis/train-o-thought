use super::{
    Command, Completion, Diffusion, Error, Files, Generation, Request, Result, Source, agent_name,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

const USAGE: &str = "Usage: tot [--json] COMMAND (all results are JSON)
  status                                 App readiness, selected and installed models
  settings get|update [GENERATION]       View or persist generation settings
  prompt read                            Show prompt.md
  prompt replace --file FILE --yes        Save template with a backup (also accepts --text)
  texts list                             List voice texts and their choices
  texts read PATH                        Read a voice text
  texts add PATH INPUT                   Add a Markdown voice text, initially off
  texts update PATH INPUT --yes           Replace a voice text's body
  texts switch PATH on|off                Include or exclude a voice text
  texts share PATH NUMBER                 Set the share (0.05–1)
  texts delete PATH --yes                 Move a voice text to macOS Trash
  suggest INPUT [GENERATION]              Run a completion
  context INPUT [GENERATION]              Render the exact completion prompt
  words alternatives INPUT --word WORD [--model ID]
  words surprise INPUT [--model ID]       Score how expected each word was
  diffuse INPUT --span START:END [--model ID] [--states] [--apply ALT --yes]
  evaluate --variant FILE --variant FILE [--held-out FILE ...] [GENERATION]
  draft                                  Read the saved draft, only with owner opt-in

INPUT: --text TEXT or --file FILE. PATH is relative to samples/.
Writes accept --as NAME (default: TOT_AGENT, then agent) for the local event log.
GENERATION: --model ID, --temperature N, --tokens 4|8|12|24.
Spans are zero-based Unicode scalar offsets, end exclusive; --apply requires --file.
Evaluate accepts 2–4 templates, reports aggregate scores, and defaults to leave-one-out
on enabled voice texts when no --held-out file is supplied.";

pub async fn cli(args: Vec<String>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    if args.is_empty() || args.len() == 1 && matches!(args[0].as_str(), "-h" | "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let result = match parse(args) {
        Ok(request) => call(request).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value)?);
            Ok(())
        }
        Err(error) => {
            eprintln!("{}", json!({"error":error.0}));
            // Return a failed exit code without printing a second, non-JSON error.
            std::process::exit(1);
        }
    }
}

#[derive(Deserialize)]
struct Discovery {
    port: u16,
    token: String,
}

async fn call(request: Request) -> Result<Value> {
    use std::os::unix::fs::PermissionsExt;
    let path = crate::config::app_support()?.join("agent-session.json");
    let session = match std::fs::symlink_metadata(&path) {
        Ok(metadata)
            if metadata.is_file()
                && metadata.permissions().mode() & 0o077 == 0
                && metadata.len() < 1024 =>
        {
            Some(
                serde_json::from_slice::<Discovery>(&std::fs::read(path)?).map_err(|_| {
                    Error("invalid app discovery file; reopen Train of Thought".into())
                })?,
            )
        }
        Ok(_) => {
            return Err(
                "invalid permissions or type on app discovery file; reopen Train of Thought".into(),
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(session) = session {
        if session.port == 0
            || session.token.len() != 32
            || !session.token.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid app discovery file; reopen Train of Thought".into());
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|_| Error("could not create loopback client".into()))?;
        let response = client
            .post(format!("http://127.0.0.1:{}/agent", session.port))
            .bearer_auth(session.token)
            .json(&request)
            .send()
            .await;
        match response {
            Ok(response) => {
                let status = response.status();
                if status == reqwest::StatusCode::UNAUTHORIZED {
                    return Err("app session changed; reopen Train of Thought or retry".into());
                }
                let result = response.json::<Value>().await.map_err(|_| {
                    Error(format!(
                        "invalid app response ({status}); reopen Train of Thought"
                    ))
                })?;
                return if status.is_success() {
                    Ok(result)
                } else {
                    Err(Error(
                        result["error"]
                            .as_str()
                            .unwrap_or("app request failed")
                            .into(),
                    ))
                };
            }
            // No HTTP request was sent. The record may have survived a crash.
            Err(e) if e.is_connect() => {}
            Err(_) => {
                return Err(
                    "lost connection to Train of Thought; check status before retrying".into(),
                );
            }
        }
    }
    Files::from_env()?.offline(request.command, &request.agent)
}

#[derive(Default)]
struct Args {
    positionals: std::collections::VecDeque<String>,
    options: BTreeMap<String, Vec<String>>,
    yes: bool,
    states: bool,
}

impl Args {
    fn parse(args: Vec<String>) -> Result<Self> {
        let mut out = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--json" => {}
                "--yes" if !out.yes => out.yes = true,
                "--states" if !out.states => out.states = true,
                "--as" | "--text" | "--file" | "--model" | "--temperature" | "--tokens"
                | "--word" | "--span" | "--apply" | "--variant" | "--held-out" => {
                    let value = args
                        .next()
                        .ok_or_else(|| Error(format!("{arg} requires a value")))?;
                    let repeat = matches!(arg.as_str(), "--variant" | "--held-out");
                    let key = out.options.entry(arg).or_default();
                    if !repeat && !key.is_empty() {
                        return Err("duplicate option".into());
                    }
                    key.push(value);
                }
                _ if arg.starts_with('-') => return Err(Error(format!("unknown option: {arg}"))),
                _ => out.positionals.push_back(arg),
            }
        }
        Ok(out)
    }

    fn take(&mut self, key: &str) -> Option<String> {
        self.options.remove(key)?.pop()
    }
    fn next(&mut self) -> Result<String> {
        self.positionals
            .pop_front()
            .ok_or_else(|| "missing command or argument; see tot --help".into())
    }
    fn required(&mut self, key: &str) -> Result<String> {
        self.take(key)
            .ok_or_else(|| Error(format!("missing {key}")))
    }
    fn number<T: std::str::FromStr>(&mut self, key: &str) -> Result<Option<T>> {
        self.take(key)
            .map(|s| s.parse().map_err(|_| Error(format!("invalid {key}"))))
            .transpose()
    }
    fn source(&mut self) -> Result<Source> {
        match (self.take("--text"), self.take("--file")) {
            (Some(text), None) => Ok(Source::Text(text)),
            (None, Some(file)) => Ok(Source::File(std::path::absolute(file)?)),
            _ => Err("pass exactly one of --text and --file".into()),
        }
    }
    fn generation(&mut self) -> Result<Generation> {
        let temperature = self.number("--temperature")?;
        if temperature.is_some_and(|t| !(0. ..=1.2).contains(&t)) {
            return Err("temperature must be between 0 and 1.2".into());
        }
        Ok(Generation {
            model: self.take("--model"),
            temperature,
            tokens: self.number("--tokens")?,
        })
    }
    fn paths(&mut self, key: &str) -> Result<Vec<PathBuf>> {
        Ok(self
            .options
            .remove(key)
            .unwrap_or_default()
            .into_iter()
            .map(std::path::absolute)
            .collect::<std::io::Result<_>>()?)
    }
}

fn parse(values: Vec<String>) -> Result<Request> {
    let mut args = Args::parse(values)?;
    let agent = args
        .take("--as")
        .or_else(|| std::env::var("TOT_AGENT").ok())
        .unwrap_or_else(|| "agent".into());
    agent_name(&agent)?;
    let name = args.next()?;
    let command = match name.as_str() {
        "status" => Command::Status,
        "draft" => Command::Draft,
        "settings" => match args.next()?.as_str() {
            "get" => Command::SettingsGet,
            "update" => Command::SettingsUpdate(args.generation()?),
            _ => return Err("expected settings get or update".into()),
        },
        "prompt" => match args.next()?.as_str() {
            "read" => Command::PromptRead,
            "replace" => Command::PromptReplace {
                source: args.source()?,
                confirm: std::mem::take(&mut args.yes),
            },
            _ => return Err("expected prompt read or replace".into()),
        },
        "texts" => match args.next()?.as_str() {
            "list" => Command::TextsList,
            "read" => Command::TextsRead { path: args.next()? },
            "add" => Command::TextsAdd {
                path: args.next()?,
                source: args.source()?,
            },
            "update" => Command::TextsUpdate {
                path: args.next()?,
                source: args.source()?,
                confirm: std::mem::take(&mut args.yes),
            },
            "switch" => Command::TextsSwitch {
                path: args.next()?,
                on: match args.next()?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("expected on or off".into()),
                },
            },
            "share" => Command::TextsShare {
                path: args.next()?,
                share: args
                    .next()?
                    .parse::<f64>()
                    .ok()
                    .filter(|n| (0.05..=1.).contains(n))
                    .ok_or("share must be between 0.05 and 1")?,
            },
            "delete" => Command::TextsDelete {
                path: args.next()?,
                confirm: std::mem::take(&mut args.yes),
            },
            _ => return Err("unknown texts command; see tot --help".into()),
        },
        "suggest" | "context" => {
            let input = Completion {
                source: args.source()?,
                generation: args.generation()?,
            };
            if name == "suggest" {
                Command::Suggest(input)
            } else {
                Command::Context(input)
            }
        }
        "words" => match args.next()?.as_str() {
            "alternatives" => Command::WordsAlternatives {
                source: args.source()?,
                word: args.required("--word")?,
                model: args.take("--model"),
            },
            "surprise" => Command::WordsSurprise {
                source: args.source()?,
                model: args.take("--model"),
            },
            _ => return Err("expected words alternatives or surprise".into()),
        },
        "diffuse" => {
            let range = args.required("--span")?;
            let (start, end) = range
                .split_once(':')
                .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                .ok_or("expected --span START:END")?;
            let apply = args.number("--apply")?;
            let confirm = apply.is_some() && std::mem::take(&mut args.yes);
            Command::Diffuse(Diffusion {
                source: args.source()?,
                start,
                end,
                model: args.take("--model"),
                states: std::mem::take(&mut args.states),
                apply,
                confirm,
            })
        }
        "evaluate" => Command::Evaluate(crate::evaluate::Input {
            variants: args.paths("--variant")?,
            held_out: args.paths("--held-out")?,
            generation: args.generation()?,
        }),
        _ => return Err(Error(format!("unknown command: {name}; see tot --help"))),
    };
    if args.positionals.is_empty() && args.options.is_empty() && !args.yes && !args.states {
        Ok(Request { agent, command })
    } else {
        Err("unexpected argument or option; see tot --help".into())
    }
}
