use super::{
    Command, Completion, Diffusion, Error, Files, Generation, Request, Result, Source, agent_name,
};
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum, error::ErrorKind};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

pub async fn cli(args: Vec<String>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    if args.is_empty() {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    }
    let result = match Cli::try_parse_from(std::iter::once("tot".to_owned()).chain(args)) {
        Ok(cli) => match cli.request() {
            Ok(request) => call(request).await,
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == ErrorKind::DisplayHelp => {
            error.print()?;
            return Ok(());
        }
        Err(error) => Err(Error(error.to_string().trim_end().into())),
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

#[derive(Parser)]
#[command(
    name = "tot",
    about = "Use Train of Thought's local writing tools",
    disable_help_subcommand = true
)]
struct Cli {
    /// All results are JSON; this flag documents intent in scripts.
    #[arg(long, global = true, action = clap::ArgAction::Count)]
    json: u8,
    /// Agent name for the local event log (default: `TOT_AGENT`, then agent).
    #[arg(
        long = "as",
        value_name = "NAME",
        global = true,
        allow_hyphen_values = true
    )]
    agent: Option<String>,
    #[command(subcommand)]
    command: Tool,
}

#[derive(Subcommand)]
enum Tool {
    /// Show app readiness and model selection.
    Status,
    /// Read the saved draft, only with owner opt-in.
    Draft,
    /// View or persist generation settings.
    #[command(subcommand)]
    Settings(Settings),
    /// Inspect or replace the active template.
    #[command(subcommand)]
    Prompt(Prompt),
    /// Manage voice texts in samples/.
    #[command(subcommand)]
    Texts(Texts),
    /// Run a completion.
    Suggest(CompletionArgs),
    /// Render the exact completion prompt.
    Context(CompletionArgs),
    /// Inspect word alternatives or surprise.
    #[command(subcommand)]
    Words(Words),
    /// Preview or apply a diffusion rewrite.
    Diffuse(DiffusionArgs),
    /// Compare 2–4 templates, leaving out enabled voice texts by default.
    Evaluate {
        #[arg(long = "variant", value_name = "FILE", allow_hyphen_values = true)]
        variants: Vec<PathBuf>,
        #[arg(long, value_name = "FILE", allow_hyphen_values = true)]
        held_out: Vec<PathBuf>,
        #[command(flatten)]
        generation: Generation,
    },
}

#[derive(Subcommand)]
enum Settings {
    /// Show persisted settings.
    Get,
    /// Persist completion settings.
    Update(Generation),
}

#[derive(Subcommand)]
enum Prompt {
    /// Show prompt.md.
    Read,
    /// Save a template with a backup.
    Replace {
        #[command(flatten)]
        input: Input,
        /// Confirm replacement.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum Texts {
    /// List voice texts and their choices.
    List,
    /// Read a voice text.
    Read { path: String },
    /// Add a Markdown voice text, initially off.
    Add {
        path: String,
        #[command(flatten)]
        input: Input,
    },
    /// Replace a voice text's body.
    Update {
        path: String,
        #[command(flatten)]
        input: Input,
        /// Confirm replacement.
        #[arg(long)]
        yes: bool,
    },
    /// Include or exclude a voice text.
    Switch { path: String, choice: Switch },
    /// Set the share (0.05–1).
    Share {
        path: String,
        #[arg(value_parser = crate::settings::parse_share, allow_negative_numbers = true)]
        share: f64,
    },
    /// Move a voice text to macOS Trash.
    Delete {
        path: String,
        /// Confirm deletion.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, ValueEnum)]
enum Switch {
    On,
    Off,
}

#[derive(Subcommand)]
enum Words {
    /// List alternatives for a word in the input.
    Alternatives {
        #[command(flatten)]
        input: Input,
        #[arg(long, allow_hyphen_values = true)]
        word: String,
        #[arg(long, value_name = "ID", allow_hyphen_values = true)]
        model: Option<String>,
    },
    /// Score how expected each word was.
    Surprise {
        #[command(flatten)]
        input: Input,
        #[arg(long, value_name = "ID", allow_hyphen_values = true)]
        model: Option<String>,
    },
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct Input {
    /// Read input as literal text.
    #[arg(long, allow_hyphen_values = true)]
    text: Option<String>,
    /// Read input from a file.
    #[arg(long, allow_hyphen_values = true)]
    file: Option<PathBuf>,
}

impl Input {
    fn source(self) -> Result<Source> {
        match (self.text, self.file) {
            (Some(text), None) => Ok(Source::Text(text)),
            (None, Some(file)) => Ok(Source::File(std::path::absolute(file)?)),
            _ => Err("pass exactly one of --text and --file".into()),
        }
    }
}

#[derive(Args)]
struct CompletionArgs {
    #[command(flatten)]
    input: Input,
    #[command(flatten)]
    generation: Generation,
}

impl CompletionArgs {
    fn completion(self) -> Result<Completion> {
        Ok(Completion {
            source: self.input.source()?,
            generation: self.generation,
        })
    }
}

#[derive(Args)]
struct DiffusionArgs {
    #[command(flatten)]
    input: Input,
    /// Zero-based Unicode scalar offsets, end exclusive.
    #[arg(long, value_name = "START:END", value_parser = parse_span)]
    span: (usize, usize),
    #[arg(long, value_name = "ID", allow_hyphen_values = true)]
    model: Option<String>,
    /// Include intermediate states.
    #[arg(long)]
    states: bool,
    /// Apply a kept alternative to --file (requires --yes).
    #[arg(long, value_name = "ALT")]
    apply: Option<usize>,
    /// Confirm applying the alternative.
    #[arg(long, requires = "apply")]
    yes: bool,
}

fn parse_span(value: &str) -> std::result::Result<(usize, usize), &'static str> {
    value
        .split_once(':')
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .ok_or("expected --span START:END")
}

fn absolute_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    Ok(paths
        .into_iter()
        .map(std::path::absolute)
        .collect::<std::io::Result<_>>()?)
}

impl Cli {
    fn request(self) -> Result<Request> {
        let agent = self
            .agent
            .or_else(|| std::env::var("TOT_AGENT").ok())
            .unwrap_or_else(|| "agent".into());
        agent_name(&agent)?;
        let command = match self.command {
            Tool::Status => Command::Status,
            Tool::Draft => Command::Draft,
            Tool::Settings(Settings::Get) => Command::SettingsGet,
            Tool::Settings(Settings::Update(generation)) => Command::SettingsUpdate(generation),
            Tool::Prompt(Prompt::Read) => Command::PromptRead,
            Tool::Prompt(Prompt::Replace { input, yes }) => Command::PromptReplace {
                source: input.source()?,
                confirm: yes,
            },
            Tool::Texts(Texts::List) => Command::TextsList,
            Tool::Texts(Texts::Read { path }) => Command::TextsRead { path },
            Tool::Texts(Texts::Add { path, input }) => Command::TextsAdd {
                path,
                source: input.source()?,
            },
            Tool::Texts(Texts::Update { path, input, yes }) => Command::TextsUpdate {
                path,
                source: input.source()?,
                confirm: yes,
            },
            Tool::Texts(Texts::Switch { path, choice }) => Command::TextsSwitch {
                path,
                on: matches!(choice, Switch::On),
            },
            Tool::Texts(Texts::Share { path, share }) => Command::TextsShare { path, share },
            Tool::Texts(Texts::Delete { path, yes }) => Command::TextsDelete { path, confirm: yes },
            Tool::Suggest(args) => Command::Suggest(args.completion()?),
            Tool::Context(args) => Command::Context(args.completion()?),
            Tool::Words(Words::Alternatives { input, word, model }) => Command::WordsAlternatives {
                source: input.source()?,
                word,
                model,
            },
            Tool::Words(Words::Surprise { input, model }) => Command::WordsSurprise {
                source: input.source()?,
                model,
            },
            Tool::Diffuse(args) => Command::Diffuse(Diffusion {
                source: args.input.source()?,
                start: args.span.0,
                end: args.span.1,
                model: args.model,
                states: args.states,
                apply: args.apply,
                confirm: args.yes,
            }),
            Tool::Evaluate {
                variants,
                held_out,
                generation,
            } => Command::Evaluate(crate::evaluate::Input {
                variants: absolute_paths(variants)?,
                held_out: absolute_paths(held_out)?,
                generation,
            }),
        };
        Ok(Request { agent, command })
    }
}
