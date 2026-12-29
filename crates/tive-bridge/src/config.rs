use std::env;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    /// Comma-separated allowlist. Empty lets nobody in.
    pub token: String,
    pub cwd: PathBuf,
    pub agent: PathBuf,
    pub sessions_dir: PathBuf,
    /// Set when the sessions directory was chosen explicitly, and so has to be
    /// passed on to the agent.
    pub sessions_dir_is_custom: bool,
    pub state_dir: PathBuf,
    pub schedules: PathBuf,
    pub max_processes: usize,
    pub process_idle: Duration,
    pub live_socket: PathBuf,
    pub live_token: Option<String>,
    pub owner: String,
    /// One that was only started for someone, once nobody needs it.
    pub leaves_after: std::time::Duration,
    /// What wakes phones, see `tive-push`.
    pub push: String,
    /// Relays to use besides those of n0, or with `only ` before them instead.
    pub relays: String,
}

impl Config {
    pub fn from_env() -> Self {
        let var = |name: &str| env::var(name).ok().filter(|v| !v.is_empty());
        let number = |name: &str, default: u64| var(name).and_then(|v| v.parse().ok()).unwrap_or(default).max(1);
        let home = PathBuf::from(var("HOME").or_else(|| var("USERPROFILE")).unwrap_or_else(|| ".".into()));
        let state_dir = var("TIVECODE_STATE_DIR").map_or_else(|| home.join(".tivecode"), PathBuf::from);
        let sessions = var("PI_SESSIONS_DIR").map(PathBuf::from);
        let cwd = PathBuf::from(var("PI_CWD").unwrap_or_else(|| ".".into()));
        Self {
            port: number("PORT", 8788) as u16,
            token: var("PI_TOKEN").unwrap_or_default(),
            cwd: std::path::absolute(&cwd).unwrap_or(cwd),
            agent: var("PI_BIN").unwrap_or_else(|| "pi".into()).into(),
            sessions_dir_is_custom: sessions.is_some(),
            sessions_dir: sessions.unwrap_or_else(|| home.join(".pi/agent/sessions")),
            schedules: var("TIVECODE_SCHEDULES").map_or_else(|| state_dir.join("schedules.json"), PathBuf::from),
            max_processes: number("PI_MAX_PROCS", 4) as usize,
            process_idle: Duration::from_secs(60 * number("PI_IDLE_MINUTES", 5)),
            live_socket: var("TIVECODE_LIVE_SOCK").map_or_else(|| state_dir.join("live.sock"), PathBuf::from),
            live_token: var("TIVECODE_LIVE_TOKEN"),
            owner: var("TIVECODE_OWNER").unwrap_or_else(|| "manual".into()),
            leaves_after: std::time::Duration::from_secs(
                var("TIVE_LEAVES_AFTER").and_then(|seconds| seconds.parse().ok()).unwrap_or(30 * 60),
            ),
            push: var("TIVE_PUSH_URL").unwrap_or_else(|| "https://tive.310898.xyz".into()),
            relays: var("TIVE_RELAYS").unwrap_or_else(|| "https://tive.310898.xyz".into()),
            state_dir,
        }
    }

    /// Without a token, any website could come in. So there always is one, kept
    /// where `tive` looks for it too.
    pub fn with_token(mut self) -> anyhow::Result<Self> {
        if self.token.trim_matches([',', ' ']).is_empty() {
            let path = self.state_dir.join("config.json");
            let stored = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
            let mut stored = stored.unwrap_or_else(|| serde_json::json!({"version": 1, "port": self.port}));
            if stored["token"].as_str().is_none_or(str::is_empty) {
                let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
                stored["token"] = token.into();
                write_private(&path, &serde_json::to_vec_pretty(&stored)?)?;
            }
            self.token = stored["token"].as_str().unwrap_or_default().to_owned();
            crate::log!("PI_TOKEN is not set; using the token in {}", path.display());
        }
        Ok(self)
    }

    pub fn allows(&self, candidate: &str) -> bool {
        self.token.split(',').map(str::trim).any(|token| !token.is_empty() && same_token(token, candidate))
    }
}

pub fn hostname() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

/// Ours, and nothing for what is run from here.
pub const SECRETS: [&str; 2] = ["PI_TOKEN", "TIVECODE_LIVE_TOKEN"];

/// Where a path really is, as programs write it. What Windows says of itself
/// (`\\\\?\\C:\\..`) is something that git and many others do not take.
pub fn real(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    #[cfg(windows)]
    if let Some(plain) =
        real.to_str().and_then(|path| path.strip_prefix(r"\\?\")).filter(|path| !path.starts_with("UNC"))
    {
        return Ok(plain.into());
    }
    Ok(real)
}

/// A folder only its owner can look into.
pub fn private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    std::fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// Compares without revealing how much of a guess was right.
pub fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// Replaces a file in one step, so readers and crashes never see half of it.
pub fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&temporary).and_then(|mut file| file.write_all(body));
    let result = written.and_then(|()| std::fs::rename(&temporary, path));
    if let Err(error) = &result {
        std::fs::remove_file(&temporary).ok();
        if error.kind() == std::io::ErrorKind::StorageFull {
            FULL.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    result
}

/// Something could not be written since this was last asked, as there is no room for it.
pub fn was_full() -> bool {
    FULL.swap(false, std::sync::atomic::Ordering::Relaxed)
}

static FULL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_a_token() {
        let folder = std::env::temp_dir().join(format!("tive-config-{}", uuid::Uuid::new_v4()));
        private_folder(&folder).unwrap();
        let config = |token: &str| Config { token: token.into(), state_dir: folder.clone(), ..Config::from_env() };
        assert!(!config("").allows(""));
        let made = config(" ").with_token().unwrap();
        assert!(made.token.len() == 64 && made.allows(&made.token) && !made.allows(""));
        assert_eq!(config("").with_token().unwrap().token, made.token);
        assert_eq!(config("mine").with_token().unwrap().token, "mine");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
