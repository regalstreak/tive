//! The bridge as a service of this Mac: put in place on the first start, kept
//! up to date with the app, and restarted when it does not answer.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// Where things go. Tests use a place and a name of their own.
pub struct Service {
    home: PathBuf,
    label: String,
    port: u16,
}

type Outcome<T> = Result<T, String>;

impl Service {
    pub fn of_this_mac() -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        // To try the first start on a Mac that has Tive already, with another `HOME`.
        match std::env::var("TIVE_SERVICE") {
            Ok(label) => Self { home, label, port: 18_787 },
            Err(_) => Self { home, label: "com.tivecode.bridge".into(), port: 8787 },
        }
    }

    fn state(&self) -> PathBuf {
        self.home.join(".tivecode")
    }

    fn config(&self) -> PathBuf {
        self.state().join("config.json")
    }

    fn program(&self) -> PathBuf {
        self.state().join("bin/tive-bridge")
    }

    fn plist(&self) -> PathBuf {
        self.home.join(format!("Library/LaunchAgents/{}.plist", self.label))
    }

    pub fn log(&self) -> PathBuf {
        self.state().join("bridge.log")
    }

    pub fn is_set_up(&self) -> bool {
        self.config().exists()
    }

    /// The bridge that came with the app is not the one that runs.
    pub fn is_outdated(&self) -> bool {
        let Some(ours) = bundled().and_then(|path| std::fs::read(path).ok()) else { return false };
        std::fs::read(self.program()).is_ok_and(|theirs| theirs != ours)
    }

    /// Installs the bridge that came with the app and starts it.
    pub fn install(&self, bundled: &Path) -> Outcome<()> {
        let say = |what: &str, error: std::io::Error| format!("Could not {what}: {error}");
        private_folder(&self.state()).map_err(|error| say("create ~/.tivecode", error))?;
        let config = self.write_config().map_err(|error| say("save the settings", error))?;
        let bin = self.state().join("bin");
        std::fs::create_dir_all(&bin).map_err(|error| say("create a folder", error))?;
        // Replaced, not overwritten: macOS kills a signed program that changes
        // in place.
        std::fs::remove_file(self.program()).ok();
        std::fs::copy(bundled, self.program()).map_err(|error| say("copy the bridge", error))?;
        self.extend_pi();
        let plist = self.plist();
        std::fs::create_dir_all(plist.parent().unwrap_or(&self.home)).map_err(|error| say("create a folder", error))?;
        std::fs::write(&plist, self.describe(&config, &login_path()))
            .map_err(|error| say("save the service", error))?;
        private_file(&plist).map_err(|error| say("protect the service", error))?;
        self.restart()
    }

    /// Lets chats in a terminal show up here, for whoever has pi.
    fn extend_pi(&self) {
        let extensions = self.home.join(".pi/agent/extensions");
        let ours = std::env::current_exe().ok().and_then(|exe| {
            Some(exe.parent()?.parent()?.join("Resources/tivecode-live")).filter(|folder| folder.is_dir())
        });
        let Some(ours) = ours.filter(|_| self.home.join(".pi/agent").is_dir()) else { return };
        let theirs = extensions.join("tivecode-live");
        // One that is linked to its source is somebody's work.
        if !theirs.is_symlink() {
            std::fs::create_dir_all(&theirs).ok();
            for file in std::fs::read_dir(ours).into_iter().flatten().flatten().filter(|file| file.path().is_file()) {
                std::fs::copy(file.path(), theirs.join(file.file_name())).ok();
            }
        }
    }

    /// Keeps what is there; a token is made up only once.
    fn write_config(&self) -> std::io::Result<Value> {
        let stored = std::fs::read(self.config()).unwrap_or_default();
        let mut config: Value = serde_json::from_slice(&stored).unwrap_or_else(|_| json!({}));
        let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        for (key, value) in
            [("version", json!(1)), ("token", json!(token)), ("cwd", json!(self.home)), ("port", json!(self.port))]
        {
            if config.get(key).is_none() {
                config[key] = value;
            }
        }
        std::fs::write(self.config(), serde_json::to_vec_pretty(&config)?)?;
        private_file(&self.config())?;
        Ok(config)
    }

    fn describe(&self, config: &Value, path: &str) -> String {
        let text = |value: &str| value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let string = |key: &str| text(config[key].as_str().unwrap_or_default());
        let (program, log) = (text(&self.program().to_string_lossy()), text(&self.log().to_string_lossy()));
        let mut env = vec![
            ("PATH", text(path)),
            ("PI_CWD", string("cwd")),
            ("PI_TOKEN", string("token")),
            ("PORT", config["port"].to_string()),
            ("TIVECODE_OWNER", "service".into()),
        ];
        if self.label != "com.tivecode.bridge" {
            env.push(("TIVECODE_STATE_DIR", text(&self.state().to_string_lossy())));
        }
        let env: String =
            env.iter().map(|(name, value)| format!("<key>{name}</key><string>{value}</string>\n")).collect();
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{label}</string>
<key>ProgramArguments</key><array><string>{program}</string></array>
<key>WorkingDirectory</key><string>{cwd}</string>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>StandardOutPath</key><string>{log}</string>
<key>StandardErrorPath</key><string>{log}</string>
<key>EnvironmentVariables</key><dict>
{env}</dict>
</dict></plist>
"#,
            label = self.label,
            cwd = string("cwd"),
        )
    }

    /// Stops the service until it is started again, or the user logs in.
    pub fn stop(&self) -> Outcome<()> {
        let (_, service) = self.address()?;
        let launchctl = |args: &[&str]| Command::new("launchctl").args(args).output();
        launchctl(&["bootout", &service]).map_err(|error| error.to_string())?;
        // It is gone only a moment later, and until then cannot be started.
        for _ in 0..50 {
            if !launchctl(&["print", &service]).is_ok_and(|output| output.status.success()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(())
    }

    /// Where launchd has it: the session of the user, and its name there.
    fn address(&self) -> Outcome<(String, String)> {
        if !self.plist().exists() {
            return Err("the bridge is not installed as a service".into());
        }
        let user = Command::new("id").arg("-u").output().map_err(|error| error.to_string())?;
        let domain = format!("gui/{}", String::from_utf8_lossy(&user.stdout).trim());
        let service = format!("{domain}/{}", self.label);
        Ok((domain, service))
    }

    /// Starts the service, or starts it again.
    pub fn restart(&self) -> Outcome<()> {
        let (domain, _) = self.address()?;
        self.stop()?;
        let plist = self.plist();
        let started = Command::new("launchctl").args(["bootstrap", &domain]).arg(&plist).output();
        let started = started.map_err(|error| error.to_string())?;
        match started.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&started.stderr).trim().to_owned()),
        }
    }
}

/// A newer version, and where to get it, if the app was built to look for one.
pub fn newer_version() -> Option<(String, String)> {
    let feed = option_env!("TIVE_UPDATES")?;
    let answer = Command::new("curl").args(["-fsSL", "--max-time", "10", feed]).output().ok()?;
    let latest: Value = serde_json::from_slice(&answer.stdout).ok()?;
    let version = latest["version"].as_str()?;
    let base = feed.rsplit_once('/')?.0;
    is_newer(version, env!("CARGO_PKG_VERSION"))
        .then(|| (version.to_owned(), format!("{base}/{}", latest["file"].as_str().unwrap_or_default())))
}

fn is_newer(version: &str, than: &str) -> bool {
    let parts = |version: &str| version.split('.').map(|part| part.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parts(version) > parts(than)
}

/// The bridge inside the app, next to its own program.
pub fn bundled() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name("tive-bridge");
    path.is_file().then_some(path)
}

fn private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    set_mode(path, 0o700)
}

fn private_file(path: &Path) -> std::io::Result<()> {
    set_mode(path, 0o600)
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// The `PATH` of a terminal, which has the agents and what they need. An app
/// and its services start with next to nothing in it.
fn login_path() -> String {
    let usual = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    // Marked, as startup files print things too.
    let asked = Command::new(shell)
        .args(["-lic", "printf 'TIVE_PATH=%s\\n' \"$PATH\""])
        .stdin(std::process::Stdio::null())
        .output();
    let said = asked.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let path = said.lines().find_map(|line| line.split_once("TIVE_PATH=")).map(|(_, path)| path.trim().to_owned());
    path.filter(|path| !path.is_empty()).map_or_else(|| usual.into(), |path| format!("{path}:{usual}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> Service {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let home = std::env::temp_dir().join(format!("tive-home-{id}"));
        Service { home, label: format!("com.tivecode.test.{id}"), port: 1 }
    }

    #[test]
    fn a_token_is_made_up_once_and_kept_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let service = scratch();
        private_folder(&service.state()).unwrap();
        let first = service.write_config().unwrap();
        assert_eq!(service.write_config().unwrap(), first);
        assert!(first["token"].as_str().unwrap().len() >= 64);
        assert_eq!(service.config().metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&service.home).unwrap();
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("3.10.0", "3.9.1") && !is_newer("3.0.0", "3.0.0") && !is_newer("2.9", "3.0.0"));
    }

    #[test]
    fn the_description_survives_odd_characters() {
        let service = scratch();
        let config = json!({"cwd": "/a & b", "token": "t<>", "port": 9});
        let plist = service.describe(&config, "/x");
        assert!(plist.contains("/a &amp; b") && plist.contains("t&lt;&gt;") && plist.contains("<string>9</string>"));
    }

    /// Installs a real service under a name of its own, and removes it.
    /// `cargo test -p tive-desktop -- --ignored` with `TIVE_BRIDGE` set to one.
    #[test]
    #[ignore = "starts a service on this Mac"]
    fn installs_and_answers() {
        let bridge = PathBuf::from(std::env::var_os("TIVE_BRIDGE").expect("a bridge to install"));
        let service = Service { port: 18_787, ..scratch() };
        service.install(&bridge).unwrap();
        let answers = || std::net::TcpStream::connect(("127.0.0.1", service.port)).is_ok();
        let came_up = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            answers()
        });
        service.restart().unwrap();
        let user = Command::new("id").arg("-u").output().unwrap();
        let target = format!("gui/{}/{}", String::from_utf8_lossy(&user.stdout).trim(), service.label);
        Command::new("launchctl").args(["bootout", &target]).output().unwrap();
        std::fs::remove_dir_all(&service.home).ok();
        assert!(came_up, "the bridge did not answer");
    }
}
