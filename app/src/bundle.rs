//! The installed app owns its loopback sidecar. Dev runs and explicit engine
//! URLs use an externally launched engine.
use crate::{State, Tx, el, ink, row, storage, text};
use std::{
    env, fs,
    io::{self, BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(100);

pub struct Bundle {
    resources: PathBuf,
    status: Status,
    port: Option<u16>,
}

enum Status {
    Pending,
    Starting {
        engine: Child,
        ready: mpsc::Receiver<Option<u16>>,
        deadline: Instant,
    },
    Ready(Child),
    Failed(&'static str),
}

impl Bundle {
    pub fn detect() -> Option<Self> {
        if env::var_os("TOT_ENGINE_URL").is_some() {
            return None;
        }
        let exe = env::current_exe().ok()?;
        let macos = exe.parent()?;
        let contents = macos.parent()?;
        if macos.file_name()? != "MacOS"
            || contents.file_name()? != "Contents"
            || contents.parent()?.extension()? != "app"
        {
            return None;
        }
        Some(Self {
            resources: contents.join("Resources"),
            status: Status::Pending,
            port: None,
        })
    }

    fn support() -> io::Result<PathBuf> {
        let path = match env::var_os("TOT_APP_SUPPORT_DIR") {
            Some(path) => PathBuf::from(path),
            None => env::home_dir()
                .ok_or_else(|| io::Error::other("no home directory"))?
                .join("Library/Application Support/Train of Thought"),
        };
        std::path::absolute(path)
    }

    fn start_engine(&self) -> io::Result<Status> {
        let support = Self::support()?;
        let models =
            env::var_os("TOT_MODELS_DIR").map_or_else(|| support.join("models"), PathBuf::from);
        let models = std::path::absolute(models)?;
        fs::create_dir_all(&models)?;
        let mut engine = Command::new(self.resources.join("tot-engine"))
            .arg("--app-sidecar")
            .env(
                "TOT_ENGINE_PORT",
                env::var_os("TOT_ENGINE_PORT").unwrap_or_else(|| "0".into()),
            )
            .env("TOT_HOME", storage::home())
            .env("TOT_MODELS_DIR", models)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut out = BufReader::new(engine.stdout.take().unwrap());
        let (send, ready) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let port = out.read_line(&mut line).ok().and_then(|_| {
                line.trim_end()
                    .strip_prefix("ready ")?
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
            });
            let _ = send.send(port);
            // The engine's model workers can inherit stdout after the handshake.
            let _ = io::copy(&mut out, &mut io::sink());
        });
        Ok(Status::Starting {
            engine,
            ready,
            deadline: Instant::now() + Duration::from_secs(5),
        })
    }

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let status = std::mem::replace(&mut self.status, Status::Pending);
        let result = match status {
            Status::Pending => self.start_engine().map_err(engine_error),
            Status::Starting {
                mut engine,
                ready,
                deadline,
            } => match ready.try_recv() {
                Ok(Some(port)) => {
                    self.port = Some(port);
                    Ok(Status::Ready(engine))
                }
                Err(mpsc::TryRecvError::Empty) if Instant::now() < deadline => {
                    self.status = Status::Starting {
                        engine,
                        ready,
                        deadline,
                    };
                    tx.wake_after(POLL);
                    return false;
                }
                _ => {
                    stop_engine(&mut engine);
                    Err(engine_error(io::Error::other(
                        "sidecar did not become ready",
                    )))
                }
            },
            other => {
                self.status = other;
                return false;
            }
        };
        self.status = result.unwrap_or_else(|(err, message)| {
            eprintln!("Train of Thought: {message} {err}");
            Status::Failed(message)
        });
        tx.wake_after(POLL);
        true
    }

    pub fn ready(&self) -> bool {
        self.port.is_some()
    }

    pub fn port(&self) -> Option<u16> {
        self.port
    }

    pub fn line(&self, left: f32) -> Option<rune::El> {
        let (message, failed) = match self.status {
            Status::Pending | Status::Starting { .. } => ("Starting the local engine…", false),
            Status::Failed(message) => (message, true),
            Status::Ready(_) => return None,
        };
        let font = rune::TextStyle::new(12., 400.).mono().lh(20.);
        let line = row()
            .key("bundle-status")
            .absolute(left, 69.)
            .gap(8.)
            .child(
                el().size(8., 20.)
                    .center()
                    .child(el().size(5., 5.).radius(3.).fill(ink("#707070"))),
            )
            .child(text(message).font(font).color(ink("#949494")));
        Some(if failed {
            line.child(
                el().key("bundle-retry")
                    .role("button")
                    .label_static("Retry")
                    .child(text("Retry").font(font).color(ink("#C0C0C0")))
                    .on_press_tx(|s: &mut State, tx| {
                        s.bundle.as_mut().unwrap().status = Status::Pending;
                        tx.wake_after(Duration::from_millis(1));
                        tx.instant();
                    }),
            )
        } else {
            line
        })
    }
}

fn engine_error(err: io::Error) -> (io::Error, &'static str) {
    (err, "Could not start the local engine.")
}

fn stop_engine(engine: &mut Child) {
    // EOF also reaches the owned sidecar if the app crashes or is force-quit.
    drop(engine.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(engine.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        match &mut self.status {
            Status::Starting { engine, .. } | Status::Ready(engine) => stop_engine(engine),
            _ => {}
        }
    }
}
