use std::fmt;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<secret>)")
    }
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub token: Secret,
}

impl Credentials {
    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join(".config")))?;
        Some(base.join("venue").join("upstox").join("live"))
    }

    pub fn load(path: &Path) -> Result<Credentials, String> {
        let shown = path.display();
        let m = fs::symlink_metadata(path).map_err(|e| format!("{shown}: {e}"))?;
        if !m.file_type().is_file() {
            return Err(format!("{shown}: not a regular file"));
        }
        if m.permissions().mode() & 0o077 != 0 {
            return Err(format!("{shown}: readable by others, chmod 600"));
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let d = fs::metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if d.permissions().mode() & 0o022 != 0 {
            return Err(format!("{}: writable by others, chmod 700", dir.display()));
        }
        if let Some(home) = std::env::home_dir()
            && let Ok(h) = fs::metadata(home)
            && (h.uid() != m.uid() || h.uid() != d.uid())
        {
            return Err(format!("{shown}: not owned by the home directory's owner"));
        }
        let text = fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
        Credentials::parse(&text).map_err(|e| format!("{shown}: {e}"))
    }

    pub fn parse(text: &str) -> Result<Credentials, String> {
        let mut token = None;
        for (n, line) in text.lines().enumerate().map(|(n, l)| (n + 1, l.trim())) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once(char::is_whitespace)
                .map(|(k, v)| (k, v.trim()))
                .ok_or_else(|| format!("line {n}: expected \"<key> <value>\""))?;
            if key != "access_token" {
                return Err(format!("line {n}: unknown key {key}"));
            }
            if token.replace(value.to_owned()).is_some() {
                return Err(format!("line {n}: {key} given twice"));
            }
        }
        token
            .map(|t| Credentials {
                token: Secret::new(t),
            })
            .ok_or_else(|| "missing access_token".to_owned())
    }
}
