use super::{Command, Error, Result, confirmed, validate_template};
use crate::{
    config, events, provenance,
    settings::{Choices, DEFAULT_PROMPT, Files as VoiceFiles},
    voice,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_TEXT: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Files {
    home: PathBuf,
    samples: PathBuf,
    draft: Option<PathBuf>,
    trash: fn(&Path) -> Result<()>,
}

impl Files {
    pub(crate) fn new(home: PathBuf, samples: PathBuf, draft: Option<PathBuf>) -> Self {
        Self {
            home,
            samples,
            draft,
            trash: |path| {
                trash::delete(path).map_err(|e| Error(format!("could not move text to Trash: {e}")))
            },
        }
    }

    pub(super) fn from_env() -> Result<Self> {
        let home = std::path::absolute(config::engine_home()?)?;
        let samples = std::path::absolute(config::samples_dir(&home))?;
        Ok(Self::new(home, samples, None))
    }

    fn data(&self, name: &str) -> PathBuf {
        self.home.join(".train-o-thought").join(name)
    }

    fn prompt(&self) -> PathBuf {
        self.home.join("prompt.md")
    }

    fn check_draft_alias(&self, path: &Path) -> Result<()> {
        if [self.draft.clone(), Some(self.home.join("draft.md"))]
            .into_iter()
            .flatten()
            .any(|draft| voice::same_file(&draft, path))
        {
            return Err("the active draft is not an agent-editable file".into());
        }
        Ok(())
    }

    fn choices(&self) -> Result<Choices> {
        let default =
            std::env::var("TOT_FAST_MODEL").unwrap_or_else(|_| config::DEFAULT_MODEL.into());
        Ok(Choices::load(
            &self.data("settings.json"),
            Choices::defaults(default),
        )?)
    }

    fn app_prefs(&self) -> Result<Value> {
        match read(&self.data("app.json")) {
            Ok(text) => serde_json::from_str(&text).map_err(|_| "invalid app.json".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({})),
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn switches(&self) -> Result<Value> {
        let prefs = self.app_prefs()?;
        let get = |key: &str, default| prefs[key].as_bool().unwrap_or(default);
        Ok(
            json!({"grammar":get("grammar",false),"surprise":get("surprise",false),
            "sound":get("sound",true),"agent_draft_read":prefs["agent_draft_read"] == true}),
        )
    }

    pub(super) fn draft(&self) -> Result<Value> {
        let path = self
            .draft
            .as_ref()
            .ok_or("open the app to read the current draft")?;
        if self.app_prefs()?["agent_draft_read"] != true {
            return Err("draft access is off; the writer can turn on ‘Let agents read my draft’ in Fine-tune".into());
        }
        Ok(json!({"text":read(path)?}))
    }

    fn sample(&self, path: &str, new: bool) -> Result<PathBuf> {
        let invalid = || {
            Error(
                "expected a relative Markdown or plain-text sample path (new notes must be .md)"
                    .into(),
            )
        };
        let relative = Path::new(path);
        let ext = relative.extension().and_then(|p| p.to_str());
        if path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
            || !relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            || !(ext == Some("md") || !new && ext == Some("txt"))
        {
            return Err(invalid());
        }
        let mut file = self.samples.clone();
        match fs::symlink_metadata(&file) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if new && e.kind() == io::ErrorKind::NotFound => fs::create_dir_all(&file)?,
            _ => return Err(invalid()),
        }
        // Never follow a symlink below the configured root, not even one pointing inside it.
        for component in relative.components() {
            file.push(component);
            let last = file == self.samples.join(relative);
            match fs::symlink_metadata(&file) {
                Ok(meta) if !last && meta.is_dir() => {}
                Ok(meta) if last && !new && meta.is_file() => {}
                Err(e) if last && new && e.kind() == io::ErrorKind::NotFound => {}
                Ok(_) if last && new => return Err("that text already exists".into()),
                Ok(_) => return Err(invalid()),
                Err(e) => return Err(e.into()),
            }
        }
        self.check_draft_alias(&file)?;
        if voice::same_file(&file, &self.prompt()) {
            return Err("prompt.md must be managed through the prompt commands".into());
        }
        Ok(file)
    }

    /// Record the intent before the first write. Do not write if auditing fails.
    /// A failed operation may have an intent row but never a misleading success row.
    pub(super) fn audit_setting(&self, agent: &str, tool: &str) -> Result<()> {
        self.audit(agent, tool, Value::Null).map(|_| ())
    }

    fn audit_text(
        &self,
        agent: &str,
        tool: &str,
        path: &Path,
        range: [usize; 2],
        replaced: &str,
        inserted_chars: usize,
    ) -> Result<f64> {
        self.audit(
            agent,
            tool,
            json!({"path":path,"range":range,"inserted_range":[range[0],range[0]+inserted_chars],"replaced":replaced}),
        )
    }

    fn audit(&self, agent: &str, tool: &str, change: Value) -> Result<f64> {
        let path = self.data("events.jsonl");
        self.check_draft_alias(&path)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let at = events::unix_now();
        let row =
            json!({"kind":"agent_write", "tool":tool, "agent":agent, "ts":at, "change":change});
        if let Ok(meta) = fs::symlink_metadata(&path)
            && !meta.is_file()
        {
            return Err("event log is not a regular file".into());
        }
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        if log.metadata()?.permissions().mode() & 0o077 != 0 {
            log.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        log.write_all(format!("{row}\n").as_bytes())?;
        Ok(at)
    }

    fn save_sealed(
        &self,
        path: &Path,
        original: &str,
        text: &str,
        seal: provenance::Seal,
        replace: bool,
    ) -> Result<()> {
        let sidecar = provenance::path(
            &self.home,
            &path.canonicalize().or_else(|e| {
                if replace || e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
                Ok(path
                    .parent()
                    .unwrap()
                    .canonicalize()?
                    .join(path.file_name().unwrap()))
            })?,
        );
        let mut spans = if replace {
            provenance::load(&sidecar, original)
        } else {
            Vec::new()
        };
        let replaced = seal.from..seal.from + seal.was.len();
        // A newer agent replacement supersedes any intersecting restore region.
        spans.retain(|s| s.to <= replaced.start || s.from >= replaced.end);
        provenance::rebase(&mut spans, original, replaced, &text[seal.range()], false);
        spans.push(seal);
        self.check_draft_alias(&sidecar)?;
        save(path, text.as_bytes(), replace)?;
        provenance::save(&sidecar, text, spans)?;
        Ok(())
    }

    pub(crate) fn relative_sample(&self, path: &Path) -> Option<String> {
        let path = path.canonicalize().ok()?;
        let samples = self.samples.canonicalize().ok()?;
        Some(path.strip_prefix(samples).ok()?.to_str()?.into())
    }

    pub(crate) fn source(&self, source: &super::Source) -> Result<String> {
        match source {
            super::Source::Text(text) => {
                check_size(text)?;
                Ok(text.clone())
            }
            super::Source::File(path) if path.is_absolute() => {
                self.check_draft_alias(path)?;
                Ok(read(path)?)
            }
            _ => Err("input file must have an absolute path".into()),
        }
    }

    pub(super) fn apply_diffusion(
        &self,
        source: &super::Source,
        original: &str,
        edit: (&str, &str, usize),
        agent: &str,
        range: [usize; 2],
    ) -> Result<()> {
        let super::Source::File(path) = source else {
            return Err("--apply requires --file".into());
        };
        let ext = path.extension().and_then(|e| e.to_str());
        if !matches!(ext, Some("md" | "txt")) || voice::same_file(path, &self.prompt()) {
            return Err(
                "--apply requires a Markdown or plain-text file other than prompt.md".into(),
            );
        }
        // Recheck the draft guard and original bytes after model inference.
        if self.source(source)? != original {
            return Err("file changed during diffusion; no rewrite applied".into());
        }
        let (rewritten, replaced, inserted_chars) = edit;
        let via = "diffuse_apply";
        let at = self.audit_text(agent, via, path, range, replaced, inserted_chars)?;
        let from = original
            .char_indices()
            .nth(range[0])
            .map_or(original.len(), |(i, _)| i);
        let len = rewritten.len() - (original.len() - replaced.len());
        self.save_sealed(
            path,
            original,
            rewritten,
            provenance::Seal {
                from,
                to: from + len,
                via: via.into(),
                at,
                was: replaced.into(),
                remaining: None,
            },
            true,
        )
    }

    pub(super) fn command(&self, command: Command, agent: &str) -> Result<Value> {
        match command {
            Command::PromptRead => {
                let path = self.prompt();
                Ok(json!({"text":self.read_prompt(&path)?}))
            }
            Command::PromptReplace { source, confirm } => {
                confirmed(confirm)?;
                let text = self.source(&source)?;
                validate_template(&text)?;
                let path = self.prompt();
                let old = self.read_prompt(&path)?;
                let replaced = if path.exists() { old.as_str() } else { "" };
                let via = "prompt_replace";
                let at = self.audit_text(
                    agent,
                    via,
                    &path,
                    [0, replaced.chars().count()],
                    replaced,
                    text.chars().count(),
                )?;
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let backup = self.data("prompt-backups").join(format!(
                    "prompt-{stamp}-{}.md",
                    uuid::Uuid::new_v4().simple()
                ));
                save(&backup, old.as_bytes(), false)?;
                self.save_sealed(
                    &path,
                    replaced,
                    &text,
                    whole_seal(via, at, replaced, &text),
                    path.exists(),
                )?;
                Ok(json!({"backup":backup}))
            }
            Command::TextsList => {
                let samples = VoiceFiles::samples(&self.samples, self.draft.as_deref());
                Ok(json!({"texts":VoiceFiles::view_samples(&samples, &self.choices()?, None)}))
            }
            Command::TextsRead { path } => {
                Ok(json!({"path": path, "text": read(&self.sample(&path, false)?)?}))
            }
            Command::TextsAdd { path, source } => {
                let text = self.source(&source)?;
                let file = self.sample(&path, true)?;
                let via = "texts_add";
                let at = self.audit_text(agent, via, &file, [0, 0], "", text.chars().count())?;
                self.save_sealed(&file, "", &text, whole_seal(via, at, "", &text), false)?;
                Ok(json!({"path":path}))
            }
            Command::TextsUpdate {
                path,
                source,
                confirm,
            } => {
                confirmed(confirm)?;
                let text = self.source(&source)?;
                let file = self.sample(&path, false)?;
                let old = read(&file)?;
                let via = "texts_update";
                let at = self.audit_text(
                    agent,
                    via,
                    &file,
                    [0, old.chars().count()],
                    &old,
                    text.chars().count(),
                )?;
                self.save_sealed(&file, &old, &text, whole_seal(via, at, &old, &text), true)?;
                Ok(json!({"path":path}))
            }
            Command::TextsDelete { path, confirm } => {
                confirmed(confirm)?;
                let file = self.sample(&path, false)?;
                let old = read(&file)?;
                self.audit_text(
                    agent,
                    "texts_delete",
                    &file,
                    [0, old.chars().count()],
                    &old,
                    0,
                )?;
                let sidecar = provenance::path(&self.home, &file.canonicalize()?);
                (self.trash)(&file)?;
                let _ = fs::remove_file(sidecar);
                Ok(json!({"path":path,"trashed":true}))
            }
            _ => Err("open Train of Thought to use this command".into()),
        }
    }

    pub(super) fn offline(&self, command: Command, agent: &str) -> Result<Value> {
        if matches!(command, Command::Status | Command::SettingsGet) {
            let config = crate::Config::from_env().map_err(|e| Error(e.to_string()))?;
            let installed = crate::registry::Registry::new(&config)?
                .entries()
                .into_iter()
                .filter(|entry| entry.installed)
                .collect::<Vec<_>>();
            let choices = self.choices()?;
            let samples = VoiceFiles::samples(&self.samples, self.draft.as_deref());
            let settings = json!({"model":choices.model,"temperature":choices.temperature,"tokens":choices.tokens,
                "switches":self.switches()?, "texts":VoiceFiles::view_samples(&samples, &choices, None)});
            return Ok(if matches!(command, Command::Status) {
                json!({"app_running":false,"engine_ready":false,"selected_model":choices.model,"installed_models":installed,"settings":settings})
            } else {
                settings
            });
        }
        let choice = match &command {
            Command::TextsAdd { path, .. } | Command::TextsUpdate { path, .. } => {
                Some((path.clone(), false))
            }
            Command::TextsDelete { path, .. } => Some((path.clone(), true)),
            _ => None,
        };
        let mut pending = choice
            .map(|(path, deleted)| Ok::<_, Error>((path, deleted, self.choices()?)))
            .transpose()?;
        let result = self.command(command, agent)?;
        if let Some((path, deleted, choices)) = &mut pending {
            let changed = if *deleted {
                choices.forget(path)
            } else {
                choices.disable(path)
            };
            if changed {
                choices.save(&self.data("settings.json"))?;
            }
        }
        Ok(result)
    }

    fn read_prompt(&self, path: &Path) -> Result<String> {
        self.check_draft_alias(path)?;
        match read(path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(DEFAULT_PROMPT.into()),
            Err(e) => Err(e.into()),
        }
    }
}

fn whole_seal(via: &str, at: f64, old: &str, text: &str) -> provenance::Seal {
    provenance::Seal {
        from: 0,
        to: text.len(),
        via: via.into(),
        at,
        was: old.into(),
        remaining: None,
    }
}

fn check_size(text: &str) -> Result<()> {
    if text.len() as u64 > MAX_TEXT {
        return Err("text exceeds 2 MiB".into());
    }
    Ok(())
}

fn read(path: &Path) -> io::Result<String> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut buffer = String::new();
    fs::File::open(path)?
        .take(MAX_TEXT + 1)
        .read_to_string(&mut buffer)?;
    check_size(&buffer).map_err(|e| io::Error::other(e.0))?;
    Ok(buffer)
}

fn save(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

pub(super) fn value(result: impl Serialize) -> Result<Value> {
    serde_json::to_value(result).map_err(|e| Error(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmed_delete_uses_trash_and_forgets_the_text() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let samples = home.join("samples");
        fs::create_dir(&samples).unwrap();
        let original = samples.join("safe.md");
        fs::write(&original, "Text to recover").unwrap();
        let mut files = Files::new(home.into(), samples, None);
        files.trash = |path| {
            fs::rename(
                path,
                path.parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join("fake-trash.md"),
            )?;
            Ok(())
        };
        let path = "safe.md";
        let settings = files.data("settings.json");
        fs::create_dir(settings.parent().unwrap()).unwrap();
        fs::write(&settings, r#"{"model":"fixture","temperature":0,"tokens":4,"texts":{"safe.md":{"on":true,"share":1}}}"#).unwrap();
        let cmd = |confirm| Command::TextsDelete {
            path: path.into(),
            confirm,
        };
        assert!(files.offline(cmd(false), "agent").is_err());
        assert!(original.is_file());
        assert_eq!(files.offline(cmd(true), "agent").unwrap()["trashed"], true);
        assert!(!original.exists());
        assert_eq!(
            fs::read_to_string(home.join("fake-trash.md")).unwrap(),
            "Text to recover"
        );
        assert!(!fs::read_to_string(settings).unwrap().contains(path));
    }

    #[test]
    fn voice_paths_do_not_follow_symlinks_or_escape_samples() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let samples = home.join("samples");
        fs::create_dir(&samples).unwrap();
        fs::write(home.join("private.md"), "not a sample").unwrap();
        std::os::unix::fs::symlink(home.join("private.md"), samples.join("file.md")).unwrap();
        std::os::unix::fs::symlink(home, samples.join("dir")).unwrap();
        let files = Files::new(home.into(), samples, None);
        for path in [
            "file.md",
            "dir/private.md",
            "../private.md",
            "/private.md",
            "dir//private.md",
        ] {
            assert!(files.sample(path, false).is_err(), "{path}");
        }
        assert!(files.sample("dir/new.md", true).is_err());
    }
}
