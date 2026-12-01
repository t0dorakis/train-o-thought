use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

pub fn open(path: &Path) -> io::Result<String> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    OpenOptions::new().create(true).append(true).open(path)?;
    fs::read_to_string(path)
}

pub fn home() -> PathBuf {
    let path = std::env::var_os("TOT_HOME").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").expect("no home directory"))
                .join("Documents/Train of Thought")
        },
        PathBuf::from,
    );
    std::path::absolute(&path).unwrap_or(path)
}

pub fn samples_dir() -> PathBuf {
    std::env::var_os("TOT_SAMPLES").map_or_else(|| home().join("samples"), PathBuf::from)
}

pub fn sample_path(relative: &str) -> io::Result<PathBuf> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "not a sample file");
    let relative = Path::new(relative);
    let dir = samples_dir().canonicalize()?;
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        || !matches!(
            relative.extension().and_then(|e| e.to_str()),
            Some("md" | "txt")
        )
    {
        return Err(invalid());
    }
    let path = dir.join(relative).canonicalize()?;
    if !path.starts_with(dir) || !path.is_file() {
        return Err(invalid());
    }
    Ok(path)
}

pub fn new_sample() -> io::Result<PathBuf> {
    let dir = samples_dir();
    fs::create_dir_all(&dir)?;
    let dir = dir.canonicalize()?;
    for n in 1.. {
        let path = dir.join(format!("text-{n}.md"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

// One writer per document. Coalesce queued snapshots, flush on disconnect and
// rename a sibling file so an interrupted write never truncates the draft.
pub struct Saver {
    sender: Option<mpsc::Sender<(String, Vec<crate::provenance::Seal>)>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Saver {
    pub fn new(path: PathBuf, saved: impl Fn() + Send + 'static) -> Self {
        let sidecar = crate::provenance::path(
            &home(),
            &path.canonicalize().unwrap_or_else(|_| path.clone()),
        );
        let (sender, rx) = mpsc::channel::<(String, Vec<crate::provenance::Seal>)>();
        let worker = thread::spawn(move || {
            while let Ok(mut snapshot) = rx.recv() {
                while let Ok(new) = rx.recv_timeout(Duration::from_millis(350)) {
                    snapshot = new;
                }
                let (text, seals) = snapshot;
                match save(&path, text.as_bytes())
                    .and_then(|()| crate::provenance::save(&sidecar, &text, seals))
                {
                    Ok(()) => saved(),
                    Err(e) => eprintln!("Saving {}: {e}", path.display()),
                }
            }
        });
        Self {
            sender: Some(sender),
            worker: Some(worker),
        }
    }
    pub fn update(&self, text: String, seals: Vec<crate::provenance::Seal>) {
        self.sender
            .as_ref()
            .unwrap()
            .send((text, seals))
            .expect("save worker exited");
    }
}
impl Drop for Saver {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = fs::metadata(path) {
        file.as_file().set_permissions(metadata.permissions())?;
    }
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
