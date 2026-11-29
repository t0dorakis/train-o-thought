use super::*;
use crate::fast::GenerationError;
use std::{
    fs,
    future::{Future, pending},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    pin::pin,
    task::{Context, Poll, Waker},
};
use tokio::{sync::MutexGuard, time::advance};

// Avoid concurrent fixture allocations reusing a just-released ephemeral port.
static CHILD_TEST: Mutex<()> = Mutex::const_new(());

const REQUEST: GenerationRequest<'static> = GenerationRequest {
    prompt: "a draft",
    model: None,
    max_tokens: 12,
    temperature: 0.,
    stop: &["\n"],
};

struct Fixture {
    dir: tempfile::TempDir,
    executable: PathBuf,
    port: u16,
    _serial: MutexGuard<'static, ()>,
}

impl Fixture {
    async fn new() -> Self {
        let serial = CHILD_TEST.lock().await;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.json"), "{}").unwrap();
        let executable = dir.path().join("fixture");
        fs::write(
            &executable,
            include_str!("../../tests/fixtures/managed-fast.py"),
        )
        .unwrap();
        fs::write(
            dir.path().join("mlx-success.json"),
            include_str!("../../tests/fixtures/mlx-success.json"),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let port = TcpListener::bind((Ipv6Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Self {
            dir,
            executable,
            port,
            _serial: serial,
        }
    }

    fn config(&self) -> ManagedFast {
        ManagedFast::new(
            self.executable.clone(),
            Some(self.dir.path().to_str().unwrap()),
            self.port,
        )
        .unwrap()
    }

    fn worker(&self, startup: Duration, inference: Duration) -> FastWorker {
        FastWorker::for_test(self.config(), startup, inference)
    }

    fn mark(&self, name: &str) {
        fs::write(self.dir.path().join(name), "").unwrap();
    }

    fn lines(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.dir.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    async fn wait_for_call(&self, name: &str) {
        timeout(Duration::from_secs(5), async {
            while !self.lines("calls").iter().any(|line| line == name) {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
}

const FIVE: Duration = Duration::from_secs(5);

#[tokio::test]
async fn invalid_native_checkpoint_retires_mlx_without_launching_it_again() {
    let fixture = Fixture::new().await;
    let worker = fixture.worker(FIVE, FIVE);
    worker.start(None).await;
    assert!(worker.healthy().await);
    let calls = fixture.lines("calls");
    let path = fixture.dir.path().join("bad.gguf");
    fs::write(&path, b"not a checkpoint").unwrap();
    assert!(matches!(
        worker
            .generate(GenerationRequest {
                model: path.to_str(),
                ..REQUEST
            })
            .await,
        Err(GenerationError::Native(_))
    ));
    assert!(!worker.healthy().await);
    assert_eq!(fixture.lines("calls"), calls);
    assert!(worker.generate(REQUEST).await.is_ok());
    worker.shutdown().await;
}

#[tokio::test]
async fn cold_listener_proves_readiness_and_is_reaped_at_shutdown() {
    let fixture = Fixture::new().await;
    fixture.mark("cold");
    let worker = fixture.worker(FIVE, FIVE);
    timeout(FIVE, async {
        tokio::join!(worker.start(None), async {
            fixture.wait_for_call("Hello").await;
            assert!(worker.probe().await);
            assert!(!worker.healthy().await);
            assert!(matches!(
                worker.generate(REQUEST).await,
                Err(GenerationError::Busy)
            ));
            fs::remove_file(fixture.dir.path().join("cold")).unwrap();
        });
    })
    .await
    .expect("fixture did not become ready");
    assert!(worker.healthy().await);
    assert!(worker.generate(REQUEST).await.is_ok());
    timeout(FIVE, worker.shutdown()).await.unwrap();
    assert!(!worker.probe().await);
    let children = fixture.lines("children");
    assert_eq!(children.len(), 1);
    // A dead but unreaped child still has a process-table entry.
    let status = std::process::Command::new("/bin/ps")
        .args(["-p", &children[0], "-o", "pid="])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1), "fixture child was not reaped");
}

#[tokio::test]
async fn killed_worker_is_replaced_on_the_next_request() {
    let fixture = Fixture::new().await;
    let worker = fixture.worker(FIVE, FIVE);
    worker.start(None).await;
    let pid = fixture.lines("children").remove(0);
    assert!(
        std::process::Command::new("kill")
            .args(["-KILL", &pid])
            .status()
            .unwrap()
            .success()
    );
    timeout(FIVE, async {
        while worker.healthy().await {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(worker.generate(REQUEST).await.is_ok());
    assert_eq!(fixture.lines("children").len(), 2);
    worker.shutdown().await;
}

#[tokio::test]
async fn live_unhealthy_listener_recovers_once_under_contention() {
    let fixture = Fixture::new().await;
    let worker = fixture.worker(FIVE, FIVE);
    worker.start(None).await;
    assert!(matches!(
        worker
            .generate(GenerationRequest {
                prompt: "wrong model",
                ..REQUEST
            })
            .await,
        Err(GenerationError::Status(reqwest::StatusCode::NOT_FOUND))
    ));
    assert_eq!(fixture.lines("children").len(), 1);
    fixture.mark("unhealthy-1");
    fixture.mark("hold-repair");
    assert!(!worker.healthy().await);
    assert!(
        tokio::net::TcpStream::connect(fixture.config().addr)
            .await
            .is_ok()
    );
    let repair = GenerationRequest {
        prompt: "repair",
        ..REQUEST
    };
    let (result, ()) = tokio::join!(worker.generate(repair), async {
        fixture.wait_for_call("repair").await;
        for _ in 0..8 {
            assert!(matches!(
                worker.generate(repair).await,
                Err(GenerationError::Busy)
            ));
        }
        fs::remove_file(fixture.dir.path().join("hold-repair")).unwrap();
    });
    assert!(result.is_ok());
    assert_eq!(fixture.lines("children").len(), 2);
    assert_eq!(
        fixture.lines("calls"),
        ["Hello", "wrong model", "repair", "Hello", "repair"]
    );
    worker.shutdown().await;
}

#[tokio::test]
async fn failed_retry_stops_at_two_attempts_and_applies_backoff() {
    let fixture = Fixture::new().await;
    let worker = fixture.worker(FIVE, FIVE);
    worker.start(None).await;
    assert!(
        worker
            .generate(GenerationRequest {
                prompt: "fail twice",
                ..REQUEST
            })
            .await
            .is_err()
    );
    assert!(matches!(
        worker.generate(REQUEST).await,
        Err(GenerationError::Unavailable)
    ));
    assert_eq!(fixture.lines("children").len(), 2);
    assert_eq!(
        fixture.lines("calls"),
        ["Hello", "fail twice", "Hello", "fail twice"]
    );
    assert!(!worker.probe().await);
}

#[tokio::test]
async fn hung_inference_restarts_even_if_health_can_answer() {
    let fixture = Fixture::new().await;
    let worker = fixture.worker(FIVE, Duration::from_secs(1));
    worker.start(None).await;
    let (result, ()) = tokio::join!(
        worker.generate(GenerationRequest {
            prompt: "hang",
            ..REQUEST
        }),
        async {
            fixture.wait_for_call("hang").await;
            assert!(worker.healthy().await);
        }
    );
    assert!(result.is_ok());
    assert_eq!(fixture.lines("calls"), ["Hello", "hang", "Hello", "hang"]);
    assert_eq!(fixture.lines("children").len(), 2);
    worker.shutdown().await;
}

#[tokio::test]
async fn selecting_a_model_reaps_the_previous_child_before_launching() {
    let fixture = Fixture::new().await;
    let next = fixture.dir.path().join("other");
    fs::create_dir(&next).unwrap();
    fs::write(next.join("config.json"), "{}").unwrap();
    let worker = fixture.worker(FIVE, FIVE);
    worker.start(None).await;
    let first = fixture.lines("children").remove(0);
    let request = GenerationRequest {
        model: next.to_str(),
        ..REQUEST
    };
    assert!(worker.generate(request).await.is_ok());
    assert!(worker.generate(request).await.is_ok());
    let children = fs::read_to_string(next.join("children")).unwrap();
    assert_eq!(children.lines().count(), 1);
    let result = Command::new("/bin/kill")
        .args(["-0", &first])
        .output()
        .await
        .unwrap();
    assert!(!result.status.success(), "previous worker still running");
    worker.shutdown().await;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct StartupTest {
    launches: usize,
    retirements: usize,
}

impl StartupTest {
    pub(super) async fn launch(&mut self) -> io::Result<()> {
        self.launches += 1;
        pending().await
    }

    pub(super) fn retired(&mut self) {
        self.retirements += 1;
    }
}

#[tokio::test(start_paused = true)]
async fn startup_timeout_retires_child_and_does_not_loop() {
    // Neither a socket nor a process is needed: the synthetic launch never gets ready.
    let config = ManagedFast {
        executable: PathBuf::new(),
        model: Some(String::new()),
        addr: SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0),
    };
    let worker = FastWorker::new(&config.url()).unwrap();
    let supervisor = Supervisor::new(config);
    supervisor.slot.lock().await.startup_test = Some(StartupTest::default());

    let poll = &mut Context::from_waker(Waker::noop());
    let started = Instant::now();
    let tick = Duration::from_millis(1);
    {
        let mut startup = pin!(supervisor.ensure(&worker, None));
        assert_eq!(startup.as_mut().poll(poll), Poll::Pending);
        advance(supervisor.startup - tick).await;
        assert_eq!(startup.as_mut().poll(poll), Poll::Pending);
        advance(tick).await;
        assert!(
            !timeout(FIVE, startup)
                .await
                .expect("startup did not time out")
        );
    }

    assert_eq!(Instant::now() - started, supervisor.startup);
    let slot = supervisor.slot.lock().await;
    assert!(!slot.ready);
    assert_eq!(slot.next_start, Instant::now() + BACKOFF);
    drop(slot);

    // Repeated requests during backoff cannot start another launch or retire again.
    for elapsed in [Duration::ZERO, Duration::ZERO, BACKOFF - tick] {
        advance(elapsed).await;
        assert_eq!(
            pin!(supervisor.ensure(&worker, None)).poll(poll),
            Poll::Ready(false)
        );
    }
    assert_eq!(
        supervisor.slot.lock().await.startup_test,
        Some(StartupTest {
            launches: 1,
            retirements: 1,
        })
    );
}

#[tokio::test]
async fn port_collision_and_borrowed_shutdown_leave_external_child_alone() {
    let fixture = Fixture::new().await;
    let config = fixture.config();
    // Keep ownership in the test, not in the engine.
    let mut external = config.spawn(config.model.as_deref().unwrap()).unwrap();
    let borrowed = FastWorker::new(&config.url()).unwrap();
    timeout(FIVE, async {
        while !borrowed.healthy().await {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let managed = fixture.worker(FIVE, FIVE);
    managed.start(None).await;
    assert!(!managed.healthy().await);
    assert!(matches!(
        managed.generate(REQUEST).await,
        Err(GenerationError::Unavailable)
    ));
    managed.shutdown().await;
    fixture.mark("unhealthy-1");
    assert!(!borrowed.healthy().await);
    assert!(
        borrowed
            .generate(GenerationRequest {
                prompt: "repair",
                ..REQUEST
            })
            .await
            .is_err()
    );
    borrowed.shutdown().await;
    assert!(external.try_wait().unwrap().is_none());
    assert_eq!(fixture.lines("children").len(), 1);
    assert_eq!(fixture.lines("calls"), ["repair"]);
    external.kill().await.unwrap();
}
