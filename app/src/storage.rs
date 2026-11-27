use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

pub fn open(path: &Path) -> io::Result<String> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    OpenOptions::new().create(true).append(true).open(path)?;
    fs::read_to_string(path)
}

// One writer per document. Coalesce queued snapshots, flush on disconnect and
// rename a sibling file so an interrupted write never truncates the draft.
pub struct Saver {
    sender: Option<mpsc::Sender<String>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Saver {
    pub fn new(path: PathBuf) -> Self {
        let (sender, rx) = mpsc::channel::<String>();
        let worker = thread::spawn(move || {
            while let Ok(mut text) = rx.recv() {
                while let Ok(new) = rx.recv_timeout(Duration::from_millis(350)) {
                    text = new;
                }
                if let Err(e) = save(&path, &text) {
                    eprintln!("Saving {}: {e}", path.display());
                }
            }
        });
        Self {
            sender: Some(sender),
            worker: Some(worker),
        }
    }
    pub fn update(&self, text: String) {
        self.sender
            .as_ref()
            .unwrap()
            .send(text)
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
fn save(path: &Path, text: &str) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.as_file()
        .set_permissions(fs::metadata(path)?.permissions())?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
