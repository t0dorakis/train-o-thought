//! Lifecycle for the explicitly owned stock fast server. Borrowed workers never
//! enter this module. The fast admission permit spans inference and recovery.

use crate::{
    child_io,
    fast::{FastWorker, GenerationError, GenerationRequest},
};
use std::{
    io,
    net::{Ipv6Addr, SocketAddrV6},
    path::PathBuf,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    sync::{Mutex, watch},
    time::{Instant, sleep, timeout},
};
use url::Url;

#[cfg(test)]
mod tests;

const STARTUP: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(100);
const BACKOFF: Duration = Duration::from_secs(1);

pub struct ManagedFast {
    executable: PathBuf,
    model: Option<String>,
    addr: SocketAddrV6,
}

impl ManagedFast {
    pub fn new(executable: PathBuf, model: Option<&str>, port: u16) -> io::Result<Self> {
        if port == 0
            || model.is_some_and(|m| !std::path::Path::new(m).join("config.json").is_file())
        {
            return Err(io::Error::other(
                "managed fast needs a nonzero port and a local model if specified",
            ));
        }
        // Do not canonicalize the interpreter/entry point out of its venv.
        if !executable.is_absolute() || !executable.is_file() {
            return Err(io::Error::other(
                "TOT_FAST_EXECUTABLE must be an absolute file path",
            ));
        }
        Ok(Self {
            executable,
            model: model.map(str::to_owned),
            addr: SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0),
        })
    }

    pub fn url(&self) -> Url {
        Url::parse(&format!("http://{}/v1/completions", self.addr)).unwrap()
    }

    fn spawn(&self, model: &str) -> io::Result<Child> {
        // Match MLX's SO_REUSEADDR so a previous incarnation's closed TCP
        // connections don't prevent a restart. A live listener still conflicts.
        let socket = tokio::net::TcpSocket::new_v6()?;
        socket.set_reuseaddr(true)?;
        socket.bind(self.addr.into())?;
        drop(socket);
        child_io::spawn(Command::new(&self.executable).args([
            "--host",
            "::1",
            "--port",
            &self.addr.port().to_string(),
            "--model",
            model,
            "--prompt-cache-size",
            "4",
        ]))
    }
}

pub(crate) struct Supervisor {
    config: ManagedFast,
    slot: Mutex<Slot>,
    stopped: watch::Sender<bool>,
    pub(crate) startup: Duration,
}

struct Slot {
    child: Option<Child>,
    ready: bool,
    next_start: Instant,
    model: Option<String>,
    #[cfg(test)]
    startup_test: Option<tests::StartupTest>,
}

impl Slot {
    fn alive(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    async fn retire(&mut self) -> io::Result<()> {
        self.ready = false;
        #[cfg(test)]
        if let Some(test) = &mut self.startup_test {
            test.retired();
        }
        child_io::reap(&mut self.child).await
    }
}

impl Supervisor {
    pub(crate) fn new(config: ManagedFast) -> Self {
        let model = config.model.clone();
        Self {
            config,
            slot: Mutex::new(Slot {
                model,
                child: None,
                ready: false,
                next_start: Instant::now(),
                #[cfg(test)]
                startup_test: None,
            }),
            stopped: watch::channel(false).0,
            startup: STARTUP,
        }
    }

    pub(crate) async fn stopped(&self) {
        let _ = self.stopped.subscribe().wait_for(|stopped| *stopped).await;
    }

    pub(crate) async fn shutdown(&self) {
        self.stopped.send_replace(true);
        if let Err(error) = self.slot.lock().await.retire().await {
            eprintln!("fast worker shutdown failed: {error}");
        }
    }

    pub(crate) async fn retire(&self) -> io::Result<()> {
        let mut slot = self.slot.lock().await;
        slot.model = None;
        slot.next_start = Instant::now();
        slot.retire().await
    }

    pub(crate) async fn unload(&self, path: &std::path::Path) -> io::Result<()> {
        let mut slot = self.slot.lock().await;
        if slot.model.as_deref().map(std::path::Path::new) == Some(path) {
            slot.retire().await?;
        }
        Ok(())
    }

    pub(crate) async fn healthy(&self, worker: &FastWorker) -> bool {
        let Ok(mut slot) = self.slot.try_lock() else {
            return false;
        };
        if !slot.ready || !slot.alive() || *self.stopped.borrow() {
            return false;
        }
        // Do not hold the lifecycle lock during the read-only HTTP probe.
        drop(slot);
        worker.probe().await
    }

    pub(crate) async fn ensure(&self, worker: &FastWorker, model: Option<&str>) -> bool {
        let mut slot = self.slot.lock().await;
        let model = model.or(self.config.model.as_deref());
        if slot.model.as_deref() != model {
            slot.ready = false;
            slot.model = model.map(str::to_owned);
            slot.next_start = Instant::now();
        }
        if model.is_none() {
            let _ = slot.retire().await;
            return false;
        }
        if slot.ready && slot.alive() && !*self.stopped.borrow() {
            return true;
        }
        self.start(worker, &mut slot).await
    }

    /// Called only with the fast permit held. A 404 on a healthy worker is not
    /// evidence of a dead generation loop. A timed-out generation is, even if
    /// the listener's health thread can still answer.
    pub(crate) async fn recover(
        &self,
        worker: &FastWorker,
        error: &GenerationError,
        retry: bool,
    ) -> bool {
        let mut slot = self.slot.lock().await;
        let timed_out = matches!(error, GenerationError::Transport(err) if err.is_timeout());
        if slot.alive() && !timed_out && worker.probe().await {
            return false;
        }
        if retry {
            self.start(worker, &mut slot).await
        } else {
            if let Err(error) = slot.retire().await {
                eprintln!("fast worker retirement failed: {error}");
            }
            slot.next_start = Instant::now() + BACKOFF;
            false
        }
    }

    async fn start(&self, worker: &FastWorker, slot: &mut Slot) -> bool {
        if *self.stopped.borrow() || Instant::now() < slot.next_start {
            return false;
        }
        let result = tokio::select! {
            biased;
            () = self.stopped() => Err(io::Error::other("shutting down")),
            result = timeout(self.startup, self.launch(worker, slot)) => {
                result.unwrap_or_else(|_| Err(io::Error::other("startup timed out")))
            }
        };
        if let Err(error) = result {
            if !*self.stopped.borrow() {
                eprintln!("fast worker startup failed: {error}");
            }
            if let Err(error) = slot.retire().await {
                eprintln!("fast worker retirement failed: {error}");
            }
            slot.next_start = Instant::now() + BACKOFF;
            return false;
        }
        slot.ready = true;
        true
    }

    async fn launch(&self, worker: &FastWorker, slot: &mut Slot) -> io::Result<()> {
        #[cfg(test)]
        if let Some(test) = &mut slot.startup_test {
            return test.launch().await;
        }
        slot.retire().await?;
        let model = slot
            .model
            .as_deref()
            .ok_or_else(|| io::Error::other("no model selected"))?;
        slot.child = Some(self.config.spawn(model)?);
        while slot.alive() {
            if worker.probe().await {
                // Stock MLX may report healthy while its generation thread is
                // still loading. One synthetic token proves the lane is usable.
                worker
                    .infer(GenerationRequest {
                        prompt: "Hello",
                        model: None,
                        max_tokens: 1,
                        temperature: 0.,
                        stop: &[],
                    })
                    .await
                    .map_err(|_| io::Error::other("readiness generation failed"))?;
                if slot.alive() {
                    return Ok(());
                }
                break;
            }
            sleep(POLL).await;
        }
        Err(io::Error::other("child exited before readiness"))
    }
}
