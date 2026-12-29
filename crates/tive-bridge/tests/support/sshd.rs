//! A computer that `ssh` gets to: an `sshd` of our own on this one, with keys and
//! settings made for it. Nothing of the user's `~/.ssh` is read or written.
#![allow(dead_code)]

use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Sshd {
    server: Option<Child>,
    pub dir: PathBuf,
    pub port: u16,
}

fn run(program: &str, args: &[&str]) {
    let ran = Command::new(program).args(args).stdin(Stdio::null()).output().unwrap();
    assert!(ran.status.success(), "{program}: {}", String::from_utf8_lossy(&ran.stderr));
}

impl Sshd {
    /// Each name is a computer of its own, with a key and a home. A passphrase is for its key.
    /// None where there is no `sshd` to try it with.
    pub fn start(computers: &[(&str, &Path, &str)]) -> Option<Self> {
        let program = ["/usr/sbin/sshd", "/usr/bin/sshd"].into_iter().find(|path| Path::new(path).exists());
        let Some(program) = program else {
            println!("there is no sshd here, so this was not tried");
            return None;
        };
        let dir = std::env::temp_dir().join(format!("tive-sshd-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", &at("host")]);
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
        let (mut allowed, mut hosts) = (String::new(), String::new());
        for (name, home, passphrase) in computers {
            std::fs::create_dir_all(home).unwrap();
            run("ssh-keygen", &["-q", "-t", "ed25519", "-N", passphrase, "-f", &at(name)]);
            let key = std::fs::read_to_string(at(&format!("{name}.pub"))).unwrap();
            // As if this were another home, on whatever is run there.
            let script = dir.join(format!("{name}.sh"));
            let home = home.display();
            let body = format!(
                "#!/bin/sh\nexport HOME='{home}' SHELL=/bin/sh\nunset TIVE_HOME TIVE_CHAT\ncd \"$HOME\"\n\
                 echo welcome to a noisy shell\nexec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"\n"
            );
            std::fs::write(&script, body).unwrap();
            allowed += &format!("command=\"/bin/sh {}\" {key}", script.display());
            hosts += &format!(
                "Host {name}\n  HostName 127.0.0.1\n  Port {port}\n  User {}\n  IdentityFile {}\n",
                user.trim(),
                at(name)
            );
        }
        std::fs::write(at("allowed"), allowed).unwrap();
        let known = std::fs::read_to_string(at("host.pub")).unwrap();
        std::fs::write(at("known"), format!("[127.0.0.1]:{port} {known}")).unwrap();
        hosts += &format!("Host *\n  IdentitiesOnly yes\n  IdentityAgent none\n  UserKnownHostsFile {}\n", at("known"));
        std::fs::write(at("ssh_config"), hosts).unwrap();
        let settings = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\nPidFile none\nStrictModes no\n\
             PasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\n",
            at("host"),
            at("allowed")
        );
        std::fs::write(at("sshd_config"), settings).unwrap();
        let mut sshd = Self { server: None, dir, port };
        sshd.launch(program);
        Some(sshd)
    }

    fn launch(&mut self, program: &str) {
        let log = std::fs::File::create(self.dir.join("sshd.log")).unwrap();
        let mut command = Command::new(program);
        command.args(["-D", "-e", "-f"]).arg(self.dir.join("sshd_config")).stdin(Stdio::null()).stderr(log);
        self.server = Some(command.spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(10);
        while TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_err() {
            let log = std::fs::read_to_string(self.dir.join("sshd.log")).unwrap_or_default();
            assert!(Instant::now() < until, "sshd does not start: {log}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The `ssh` that knows these computers and nothing of the user's.
    pub fn ssh(&self) -> String {
        format!("ssh -F {}", self.dir.join("ssh_config").display())
    }

    /// Forgets which key the computer has, as before the first time.
    pub fn forget(&self) {
        std::fs::write(self.dir.join("known"), "").unwrap();
    }

    /// Cuts all connections, as a network that goes away does.
    pub fn cut(&self) {
        let Some(server) = &self.server else { return };
        // Each connection is several processes, one the child of the other.
        let children = |of: &str| {
            let found = Command::new("pgrep").args(["-P", of]).output().map(|output| output.stdout).unwrap_or_default();
            String::from_utf8_lossy(&found).lines().map(str::to_owned).collect::<Vec<_>>()
        };
        let mut all = children(&server.id().to_string());
        let mut at = 0;
        while at < all.len() {
            all.extend(children(&all[at]));
            at += 1;
        }
        if !all.is_empty() {
            Command::new("kill").arg("-9").args(all).status().ok();
        }
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        self.cut();
        if let Some(mut server) = self.server.take() {
            server.kill().ok();
            server.wait().ok();
        }
        std::fs::remove_dir_all(&self.dir).ok();
    }
}
