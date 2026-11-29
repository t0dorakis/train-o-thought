//! The installed app owns its Python setup and its loopback sidecar. Dev runs
//! and explicit engine URLs keep using the externally launched engine.
use crate::{State, Tx, el, ink, row, storage, text};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const PYTHON: &str = "3.12";
const POLL: Duration = Duration::from_millis(100);
const PORT: u16 = 8766;

pub struct Bundle {
    resources: PathBuf,
    status: Status,
}

enum Status {
    Pending,
    Syncing {
        uv: Child,
        stamp: PathBuf,
        hash: String,
        _lock: fs::File,
    },
    Starting {
        engine: Child,
        ready: mpsc::Receiver<bool>,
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

    fn python(support: &Path) -> PathBuf {
        support.join("python/bin/python")
    }

    fn setup(&self) -> Result<Status, (io::Error, &'static str)> {
        let support = Self::support().map_err(python_error)?;
        match self.sync_python(&support).map_err(python_error)? {
            Some(sync) => Ok(sync),
            None => self.start_engine(&support).map_err(engine_error),
        }
    }

    fn sync_python(&self, support: &Path) -> io::Result<Option<Status>> {
        fs::create_dir_all(support)?;
        let project = self.resources.join("engine");
        let lock_bytes = fs::read(project.join("uv.lock"))?;
        let hash = format!("{PYTHON}:{:x}\n", Sha256::digest(lock_bytes));
        let stamp = support.join("python/.tot-lock");
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(support.join("python.lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        if Self::python(support).is_file()
            && fs::read_to_string(&stamp).ok().as_ref() == Some(&hash)
        {
            return Ok(None);
        }
        if let Err(error) = fs::remove_file(&stamp)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let uv = Command::new(self.resources.join("uv"))
            .current_dir(&project)
            .args([
                "sync",
                "--frozen",
                "--no-config",
                "--no-install-project",
                "--managed-python",
                "--python",
                PYTHON,
                "--no-progress",
            ])
            .env("UV_PROJECT_ENVIRONMENT", support.join("python"))
            .env("UV_PYTHON_INSTALL_DIR", support.join("interpreters"))
            .env("UV_CACHE_DIR", support.join("uv-cache"))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdin(Stdio::null())
            .spawn()?;
        Ok(Some(Status::Syncing {
            uv,
            stamp,
            hash,
            _lock: lock,
        }))
    }

    fn start_engine(&self, support: &Path) -> io::Result<Status> {
        let scripts = self.resources.join("engine");
        let python = Self::python(support);
        let models =
            env::var_os("TOT_MODELS_DIR").map_or_else(|| support.join("models"), PathBuf::from);
        let models = std::path::absolute(models)?;
        fs::create_dir_all(&models)?;
        let word_model =
            env::var_os("TOT_WORDS_MODEL").unwrap_or_else(|| "gemma-4-E2B-4bit".into());
        let words_python = if env::var_os("TOT_WORDS_PYTHON").is_some_and(|v| v.is_empty())
            || !models.join(word_model).join("config.json").is_file()
        {
            Path::new("")
        } else {
            &python
        };
        let port = port().to_string();
        let mut command = Command::new(self.resources.join("tot-engine"));
        command
            .arg("--app-sidecar")
            .env("TOT_ENGINE_PORT", &port)
            .env("TOT_HOME", storage::home())
            .env("TOT_MODELS_DIR", models)
            .env("TOT_FAST_EXECUTABLE", scripts.join("fast_worker"))
            .env("TOT_FAST_PYTHON", &python)
            .env("TOT_DIFFUSE_PYTHON", &python)
            .env("TOT_DIFFUSE_SCRIPT", scripts.join("diffuse_worker.py"))
            .env("TOT_WORDS_PYTHON", words_python)
            .env("TOT_WORDS_SCRIPT", scripts.join("words_worker.py"))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if env::var_os("TOT_FAST_URL").is_none() {
            command.env("TOT_FAST_MANAGED_PORT", &port);
        } else {
            command.env_remove("TOT_FAST_MANAGED_PORT");
        }
        let mut engine = command.spawn()?;
        let mut out = BufReader::new(engine.stdout.take().unwrap());
        let (send, ready) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let ok = out.read_line(&mut line).is_ok() && line.trim_end() == "ready";
            let _ = send.send(ok);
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
            Status::Pending => self.setup(),
            Status::Syncing {
                mut uv,
                stamp,
                hash,
                _lock,
            } => match uv.try_wait() {
                Ok(None) => {
                    self.status = Status::Syncing {
                        uv,
                        stamp,
                        hash,
                        _lock,
                    };
                    tx.wake_after(POLL);
                    return false;
                }
                Ok(Some(status)) if status.success() => storage::save(&stamp, hash.as_bytes())
                    .map_err(python_error)
                    .and_then(|()| {
                        Self::support()
                            .and_then(|support| self.start_engine(&support))
                            .map_err(engine_error)
                    }),
                Ok(Some(status)) => Err(python_error(io::Error::other(format!(
                    "uv sync exited with {status}"
                )))),
                Err(err) => {
                    let _ = uv.kill();
                    let _ = uv.wait();
                    Err(python_error(err))
                }
            },
            Status::Starting {
                mut engine,
                ready,
                deadline,
            } => match ready.try_recv() {
                Ok(true) => Ok(Status::Ready(engine)),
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
        matches!(self.status, Status::Ready(_))
    }

    pub fn line(&self, left: f32) -> Option<rune::El> {
        let (message, failed) = match self.status {
            Status::Pending | Status::Syncing { .. } => ("Preparing local Python…", false),
            Status::Starting { .. } => ("Starting the local engine…", false),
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

fn python_error(err: io::Error) -> (io::Error, &'static str) {
    (err, "Could not prepare local Python.")
}

fn engine_error(err: io::Error) -> (io::Error, &'static str) {
    (err, "Could not start the local engine.")
}

pub fn port() -> u16 {
    env::var("TOT_ENGINE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .filter(|p| *p != 0)
        .unwrap_or(PORT)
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
            Status::Syncing { uv, .. } => {
                let _ = uv.kill();
                let _ = uv.wait();
            }
            Status::Starting { engine, .. } | Status::Ready(engine) => stop_engine(engine),
            _ => {}
        }
    }
}
