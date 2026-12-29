//! The bridge as a service of this computer (launchd on a Mac, systemd on
//! Linux, started at login on Windows): put in place on the first start, kept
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

const LABEL: &str = "com.tivecode.bridge";

type Outcome<T> = Result<T, String>;

impl Service {
    pub fn of_this_mac() -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        // To try the first start on a Mac that has Tive already, with another `HOME`.
        match std::env::var("TIVE_SERVICE") {
            Ok(label) => Self { home, label, port: 18_787 },
            Err(_) => Self { home, label: LABEL.into(), port: 8787 },
        }
    }

    fn state(&self) -> PathBuf {
        self.home.join(".tivecode")
    }

    fn config(&self) -> PathBuf {
        self.state().join("config.json")
    }

    fn program(&self) -> PathBuf {
        self.state().join("bin").join(PROGRAM)
    }

    /// What describes the service to the system.
    #[cfg(target_os = "macos")]
    fn unit(&self) -> PathBuf {
        self.home.join(format!("Library/LaunchAgents/{}.plist", self.label))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn unit(&self) -> PathBuf {
        let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| self.home.join(".config"), PathBuf::from);
        config.join("systemd/user").join(self.name())
    }

    /// Windows runs what is in this folder when someone logs in.
    #[cfg(windows)]
    fn unit(&self) -> PathBuf {
        let data = std::env::var_os("APPDATA").map_or_else(|| self.home.join("AppData/Roaming"), PathBuf::from);
        data.join(r"Microsoft\Windows\Start Menu\Programs\Startup").join(format!("{}.vbs", self.label))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn name(&self) -> String {
        format!("{}.service", self.label)
    }

    pub fn log(&self) -> PathBuf {
        self.state().join("bridge.log")
    }

    /// The system knows the service by its name alone. So with another home, as in
    /// tests, it would be the one of the user that is stopped and replaced.
    fn is_ours(&self) -> Outcome<()> {
        if self.label != LABEL || std::env::home_dir().is_none_or(|home| home == self.home && is_real_home(&home)) {
            return Ok(());
        }
        Err("HOME is not the home of this user, so its service is left alone".into())
    }

    /// Takes the service away, but nothing that it keeps.
    pub fn remove(&self) -> Outcome<()> {
        self.stop()?;
        std::fs::remove_file(self.unit()).map_err(|error| error.to_string())
    }

    pub fn is_installed(&self) -> bool {
        self.unit().exists()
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
        self.is_ours()?;
        let say = |what: &str, error: std::io::Error| format!("Could not {what}: {error}");
        private_folder(&self.state()).map_err(|error| say("create ~/.tivecode", error))?;
        let config = self.write_config().map_err(|error| say("save the settings", error))?;
        let bin = self.state().join("bin");
        std::fs::create_dir_all(&bin).map_err(|error| say("create a folder", error))?;
        // Windows holds on to a program that runs.
        #[cfg(windows)]
        self.stop().ok();
        // Replaced, not overwritten: macOS kills a signed program that changes
        // in place.
        let same = bundled.canonicalize().ok().zip(self.program().canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if !same {
            std::fs::remove_file(self.program()).ok();
            std::fs::copy(bundled, self.program()).map_err(|error| say("copy the bridge", error))?;
        }
        self.extend_pi();
        let plist = self.unit();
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
            let beside = exe.parent()?;
            let places = [beside.parent()?.join("Resources/tivecode-live"), beside.join("tivecode-live")];
            places.into_iter().find(|folder| folder.is_dir())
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

    #[cfg(target_os = "macos")]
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

    #[cfg(target_os = "macos")]
    /// Stops the service until it is started again, or the user logs in.
    pub fn stop(&self) -> Outcome<()> {
        self.is_ours()?;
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

    #[cfg(target_os = "macos")]
    /// Where launchd has it: the session of the user, and its name there.
    fn address(&self) -> Outcome<(String, String)> {
        if !self.unit().exists() {
            return Err("the bridge is not installed as a service".into());
        }
        let user = Command::new("id").arg("-u").output().map_err(|error| error.to_string())?;
        let domain = format!("gui/{}", String::from_utf8_lossy(&user.stdout).trim());
        let service = format!("{domain}/{}", self.label);
        Ok((domain, service))
    }

    #[cfg(target_os = "macos")]
    /// Starts the service, or starts it again.
    pub fn restart(&self) -> Outcome<()> {
        self.is_ours()?;
        let (domain, _) = self.address()?;
        self.stop()?;
        let plist = self.unit();
        let started = Command::new("launchctl").args(["bootstrap", &domain]).arg(&plist).output();
        let started = started.map_err(|error| error.to_string())?;
        match started.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&started.stderr).trim().to_owned()),
        }
    }

    /// Name and value of everything the bridge is told.
    #[cfg(not(target_os = "macos"))]
    fn told(&self, config: &Value, path: &str) -> Vec<(&'static str, String)> {
        let text = |key: &str| config[key].as_str().unwrap_or_default().to_owned();
        vec![
            ("PATH", path.to_owned()),
            ("PI_CWD", text("cwd")),
            ("PI_TOKEN", text("token")),
            ("PORT", config["port"].to_string()),
            ("TIVECODE_OWNER", "service".into()),
            ("TIVECODE_STATE_DIR", self.state().to_string_lossy().into_owned()),
        ]
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn describe(&self, config: &Value, path: &str) -> String {
        // In quotes, `\`, `"`, `%` and `$` mean something to systemd.
        let quoted = |text: &str| {
            let text = text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
            format!("\"{text}\"")
        };
        let told = self.told(config, path).into_iter();
        let told: String =
            told.map(|(name, value)| format!("Environment={}\n", quoted(&format!("{name}={value}")))).collect();
        let program = quoted(&self.program().to_string_lossy()).replace('$', "$$");
        let log = self.log().to_string_lossy().replace('%', "%%");
        format!(
            "[Unit]\nDescription=Tive\n\n[Service]\nExecStart={program}\nRestart=always\nRestartSec=2\nKillMode=process\n\
             StandardOutput=append:{log}\nStandardError=append:{log}\n{told}\n[Install]\nWantedBy=default.target\n"
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub fn stop(&self) -> Outcome<()> {
        self.is_ours()?;
        systemctl(&["stop", &self.name()])
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub fn restart(&self) -> Outcome<()> {
        self.is_ours()?;
        if !self.unit().exists() {
            return Err("the bridge is not installed as a service".into());
        }
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", &self.name()])?;
        systemctl(&["restart", &self.name()])
    }

    /// A script, as only those can start a program without a window.
    #[cfg(windows)]
    fn describe(&self, config: &Value, path: &str) -> String {
        let quoted = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
        let told = self.told(config, path).into_iter();
        let told: String =
            told.map(|(name, value)| format!("env({}) = {}\r\n", quoted(name), quoted(&value))).collect();
        let program = quoted(&format!("\"{}\"", self.program().display()));
        format!(
            "Set shell = CreateObject(\"WScript.Shell\")\r\nSet env = shell.Environment(\"Process\")\r\n{told}\
             shell.Run {program}, 0, False\r\n"
        )
    }

    #[cfg(windows)]
    pub fn stop(&self) -> Outcome<()> {
        self.is_ours()?;
        let lock = std::fs::read(self.state().join("bridge.lock")).unwrap_or_default();
        let lock: Value = serde_json::from_slice(&lock).unwrap_or_default();
        let Some(pid) = lock["pid"].as_u64() else { return Ok(()) };
        // By name as well: the number may be another program's by now.
        let (pid, name) = (format!("PID eq {pid}"), format!("IMAGENAME eq {PROGRAM}"));
        // Only the bridge: the holder it started goes on.
        hidden("taskkill").args(["/F", "/FI", &pid, "/FI", &name]).output().map_err(|error| error.to_string())?;
        std::thread::sleep(std::time::Duration::from_millis(500));
        Ok(())
    }

    #[cfg(windows)]
    pub fn restart(&self) -> Outcome<()> {
        self.is_ours()?;
        if !self.unit().exists() {
            return Err("the bridge is not installed as a service".into());
        }
        self.stop()?;
        hidden("wscript").arg("//B").arg(self.unit()).spawn().map(drop).map_err(|error| error.to_string())
    }
}

#[cfg(unix)]
fn is_real_home(home: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    // What the system says, whatever `HOME` does.
    let entry = unsafe { libc::getpwuid(libc::getuid()) };
    if entry.is_null() {
        return true;
    }
    let known = unsafe { std::ffi::CStr::from_ptr((*entry).pw_dir) };
    let known = Path::new(std::ffi::OsStr::from_bytes(known.to_bytes()));
    known == home || known.canonicalize().ok().is_some_and(|known| home.canonicalize().is_ok_and(|home| home == known))
}

#[cfg(windows)]
fn is_real_home(_: &Path) -> bool {
    true
}

#[cfg(windows)]
const PROGRAM: &str = "tive-bridge.exe";
#[cfg(not(windows))]
const PROGRAM: &str = "tive-bridge";

#[cfg(all(unix, not(target_os = "macos")))]
fn systemctl(args: &[&str]) -> Outcome<()> {
    let done = Command::new("systemctl").arg("--user").args(args).output();
    let done = done.map_err(|error| format!("Tive needs systemd to run in the background: {error}"))?;
    match done.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&done.stderr).trim().to_owned()),
    }
}

/// Programs of the console would show one.
#[cfg(windows)]
fn hidden(program: &str) -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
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
    let path = std::env::current_exe().ok()?.with_file_name(PROGRAM);
    path.is_file().then_some(path)
}

fn private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    set_mode(path, 0o700)
}

/// All of it or nothing, and for nobody else to read.
pub fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let partial = path.with_extension("tmp");
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    std::fs::write(&partial, b"")?;
    private_file(&partial)?;
    std::fs::write(&partial, body)?;
    std::fs::rename(partial, path)
}

fn private_file(path: &Path) -> std::io::Result<()> {
    set_mode(path, 0o600)
}

/// Windows keeps the home folder of a user from others as it is.
#[cfg(windows)]
fn set_mode(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// The `PATH` of a terminal, which has the agents and what they need. An app
/// and its services start with next to nothing in it.
#[cfg(windows)]
pub fn login_path() -> String {
    std::env::var("PATH").unwrap_or_default()
}

#[cfg(unix)]
pub fn login_path() -> String {
    let usual = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    // Marked, as startup files print things too.
    let asked = Command::new(shell)
        .args(["-lic", "printf 'TIVE_PATH=%s\\n' \"$PATH\""])
        .stdin(std::process::Stdio::null())
        .output();
    let said = asked.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let path = said.lines().find_map(|line| line.split_once("TIVE_PATH=")).map(|(_, path)| path.trim().to_owned());
    path.filter(|path| !path.is_empty()).map_or_else(|| usual.into(), |path| format!("{path}:{usual}"))
}

#[cfg(all(test, target_os = "macos"))]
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
    /// `cargo test -p tive-core --features ssh -- --ignored` with `TIVE_BRIDGE` set to one.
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
