//! Fetch the exact crates.io release and stage a private, patched source tree.
use sha2::{Digest, Sha256};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const SHA256: &str = "e9bea77fde41bbc15a278891cd5edd2ba07c5260d162614b41080ba1f100b39b";

fn run(command: &mut Command) {
    let status = command
        .status()
        .unwrap_or_else(|error| panic!("could not run {command:?}: {error}"));
    assert!(status.success(), "{command:?} failed: {status}");
}

fn verify(archive: &Path) {
    let bytes = fs::read(archive)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", archive.display()));
    let mut digest = String::with_capacity(SHA256.len());
    for byte in Sha256::digest(bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    assert_eq!(
        digest,
        SHA256,
        "wrong checksum for {}; remove the file and rebuild to fetch it again",
        archive.display()
    );
}

fn archive() -> PathBuf {
    let cargo_home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
        .expect("set CARGO_HOME or HOME to cache the pinned llama source");
    let cache = cargo_home.join("tot-native");
    let name = concat!("llama-cpp-sys-2-", env!("CARGO_PKG_VERSION"), ".crate");
    let archive = cache.join(name);
    if !archive.exists() {
        fs::create_dir_all(&cache).expect("create llama source cache");
        let download = tempfile::NamedTempFile::new_in(&cache).expect("create llama download file");
        run(Command::new("curl")
            .args(["--fail", "--silent", "--show-error", "--output"])
            .arg(download.path())
            .arg(format!(
                "https://static.crates.io/crates/llama-cpp-sys-2/{name}"
            )));
        verify(download.path());
        // A concurrent build may have published the same archive first.
        if let Err(error) = download.persist_noclobber(&archive) {
            assert_eq!(
                error.error.kind(),
                io::ErrorKind::AlreadyExists,
                "publish llama archive: {error}"
            );
        }
    }
    verify(&archive);
    archive
}

pub fn prepare(out_dir: &Path, patch: &Path) -> PathBuf {
    for var in ["HOME", "CARGO_HOME"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    for input in ["source.rs", "dream.patch"] {
        println!("cargo:rerun-if-changed={input}");
    }
    let archive = archive();
    let source = out_dir.join("source");
    // Start from pristine sources even if a preceding build failed mid-patch.
    match fs::remove_dir_all(&source) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => panic!("remove {}: {error}", source.display()),
    }
    fs::create_dir(&source).expect("create llama staging directory");
    run(Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .args(["--strip-components=1", "-C"])
        .arg(&source));
    run(Command::new("patch")
        .current_dir(source.join("llama.cpp"))
        .args(["-s", "-f", "-F", "0", "-p1", "-i"])
        .arg(patch));
    source
}
