use std::{
    env, io,
    net::SocketAddrV4,
    path::{Path, PathBuf},
};
use url::{Host, Url};

/// Startup settings only. Requests never supply a worker URL or model path.
pub struct Config {
    pub listen: SocketAddrV4,
    pub fast_url: Url,
    pub managed_fast: Option<crate::supervisor::ManagedFast>,
    pub fast_model: String,
    pub fast_model_dir: Option<String>,
    pub words: Option<crate::words::WordsConfig>,
    pub event_log: PathBuf,
    pub slow_model_dir: Option<PathBuf>,
    pub inkling_python: PathBuf,
    pub models_dir: PathBuf,
    pub samples_dir: PathBuf,
    pub sample_chars: usize,
    pub voice: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let port = var("TOT_ENGINE_PORT", "8765")?.parse()?;
        let fast_model = var("TOT_FAST_MODEL", "gemma-4-E2B-4bit")?;
        let dir = var("TOT_FAST_MODEL_DIR", "")?;
        let fast_model_dir = if dir.is_empty() {
            None
        } else {
            let local = Path::new(&dir).canonicalize()?;
            if !local.join("config.json").is_file() {
                return Err(io::Error::other("TOT_FAST_MODEL_DIR must contain config.json").into());
            }
            Some(
                local
                    .into_os_string()
                    .into_string()
                    .map_err(|_| io::Error::other("TOT_FAST_MODEL_DIR must be valid UTF-8"))?,
            )
        };
        let dir = var("TOT_SLOW_MODEL", "")?;
        let slow_model_dir = if dir.is_empty() {
            None
        } else {
            let local = Path::new(&dir).canonicalize()?;
            if !local.join("config.json").is_file() {
                return Err(io::Error::other("TOT_SLOW_MODEL must contain config.json").into());
            }
            Some(local)
        };
        let inkling_python = env::var_os("TOT_INKLING_PYTHON").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/.venv/bin/python"),
            PathBuf::from,
        );
        let home = engine_home()?;
        let samples_dir = samples_dir(&home);
        let models_dir = env::var_os("TOT_MODELS_DIR").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../models"),
            PathBuf::from,
        );
        let sample_chars = var("TOT_SAMPLE_CHARS", "12000")?.parse()?;
        let voice = var("TOT_VOICE", "")?;
        let (fast_url, managed_fast) = fast_endpoint(fast_model_dir.as_deref())?;
        Ok(Self {
            listen: SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port),
            fast_url,
            managed_fast,
            fast_model,
            fast_model_dir,
            words: crate::words::WordsConfig::from_env()?,
            slow_model_dir,
            inkling_python,
            event_log: home.join(".train-o-thought/events.jsonl"),
            models_dir,
            samples_dir,
            sample_chars,
            voice: (!voice.is_empty()).then_some(voice),
        })
    }
}

pub(crate) fn event_log_path() -> io::Result<PathBuf> {
    Ok(engine_home()?.join(".train-o-thought/events.jsonl"))
}

pub(crate) fn samples_dir(home: &Path) -> PathBuf {
    env::var_os("TOT_SAMPLES").map_or_else(|| home.join("samples"), PathBuf::from)
}

pub(crate) fn engine_home() -> io::Result<PathBuf> {
    match env::var_os("TOT_HOME") {
        Some(path) => Ok(PathBuf::from(path)),
        None => Ok(env::home_dir()
            .ok_or_else(|| io::Error::other("cannot determine home directory; set TOT_HOME"))?
            .join("Documents/Train of Thought")),
    }
}

fn var(name: &str, default: &str) -> Result<String, env::VarError> {
    match env::var(name) {
        Err(env::VarError::NotPresent) => Ok(default.into()),
        value => value,
    }
}

fn fast_endpoint(
    model_dir: Option<&str>,
) -> Result<(Url, Option<crate::supervisor::ManagedFast>), Box<dyn std::error::Error>> {
    use crate::supervisor::ManagedFast;

    let borrowed = env::var("TOT_FAST_URL")
        .map(Some)
        .or_else(|err| match err {
            env::VarError::NotPresent => Ok(None),
            _ => Err(err),
        })?;
    let Some(port) = env::var_os("TOT_FAST_MANAGED_PORT") else {
        let url = borrowed
            .as_deref()
            .unwrap_or("http://127.0.0.1:8081/v1/completions");
        return Ok((loopback_url(url)?, None));
    };
    if borrowed.is_some() {
        return Err(io::Error::other("set TOT_FAST_URL or TOT_FAST_MANAGED_PORT, not both").into());
    }
    let port = port.to_str().unwrap_or_default().parse()?;
    let model_dir = model_dir.ok_or_else(|| {
        io::Error::other("TOT_FAST_MODEL_DIR is required with TOT_FAST_MANAGED_PORT")
    })?;
    let executable = env::var_os("TOT_FAST_EXECUTABLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/.venv/bin/mlx_lm.server")
        });
    let managed = ManagedFast::new(executable, model_dir, port)?;
    Ok((managed.url(), Some(managed)))
}

pub(crate) fn loopback_url(value: &str) -> Result<Url, io::Error> {
    let invalid = || io::Error::other("TOT_FAST_URL must be a loopback HTTP /v1/completions URL");
    let url = Url::parse(value).map_err(|_| invalid())?;
    let loopback = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if url.scheme() == "http"
        && loopback
        && url.path() == "/v1/completions"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
    {
        Ok(url)
    } else {
        Err(invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_literal_loopback_completions_urls() {
        for host in ["127.0.0.1", "[::1]"] {
            assert!(loopback_url(&format!("http://{host}:8798/v1/completions")).is_ok());
        }
        for url in [
            "http://localhost/v1/completions",
            "http://192.168.1.1/v1/completions",
            "http://127.0.0.1@192.168.1.1/v1/completions",
            "https://127.0.0.1/v1/completions",
            "http://127.0.0.1/health",
            "http://127.0.0.1/v1/completions?debug=1",
        ] {
            assert!(loopback_url(url).is_err());
        }
    }
}
