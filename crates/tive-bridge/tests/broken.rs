//! What goes wrong around the bridge, on purpose: a full disk, and files that a
//! crash or another program left damaged.

mod support;

use std::time::Duration;

use serde_json::json;
use support::Bridge;

/// Files that are cut off or are not what they should be, all at once.
#[test]
fn damaged_files_do_not_keep_it_from_starting() {
    let mut bridge = Bridge::start();
    let mut app = bridge.connect();
    let (sid, _) = app.new_chat(&bridge.project("a"));
    app.turn(&sid, "hello", "p");
    app.send(json!({"type": "mark", "sid": sid, "pinned": true}));
    app.listen(Duration::from_millis(300));
    bridge.kill_all();
    let state = bridge.dir.join("state");
    let mut broken = 0;
    for file in std::fs::read_dir(&state).unwrap().flatten().filter(|file| file.path().is_file()) {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") && name != "config.json" {
            let body = std::fs::read(file.path()).unwrap();
            std::fs::write(file.path(), &body[..body.len() / 2]).unwrap();
            broken += 1;
        }
    }
    assert!(broken > 1, "there was something to damage");
    bridge.launch();
    let mut app = bridge.connect();
    let opened = app.open(&sid);
    assert!(opened["messages"].as_array().unwrap().len() >= 2, "the chat is pi's and still there");
    app.turn(&sid, "again", "p2");
}

/// A disk of our own of the size of a few programs, which is then filled.
#[cfg(target_os = "macos")]
#[test]
fn a_full_disk_is_told_and_survived() {
    use std::process::Command;

    struct Disk(std::path::PathBuf);
    impl Drop for Disk {
        fn drop(&mut self) {
            // It is not where `Bridge` looks for it, and would run on for good without its disk.
            let holder = std::fs::read(self.0.join("disk/state/holder.json")).unwrap_or_default();
            let holder: serde_json::Value = serde_json::from_slice(&holder).unwrap_or_default();
            if let Some(pid) = holder["pid"].as_u64() {
                Command::new("kill").args(["-9", &pid.to_string()]).status().ok();
            }
            Command::new("hdiutil").args(["detach", "-force", "-quiet"]).arg(self.0.join("disk")).status().ok();
            std::fs::remove_dir_all(&self.0).ok();
        }
    }
    let folder = std::env::temp_dir().join(format!("tive-full-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(folder.join("disk")).unwrap();
    let disk = Disk(folder);
    let image = disk.0.join("image.sparseimage");
    let ran = |command: &mut Command| {
        let ran = command.output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    };
    ran(Command::new("hdiutil")
        .args(["create", "-size", "220m", "-type", "SPARSE", "-fs", "HFS+", "-quiet"])
        .arg(&image));
    ran(Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-quiet", "-mountpoint"])
        .arg(disk.0.join("disk"))
        .arg(&image));
    let state = disk.0.join("disk/state");
    let mut bridge = Bridge::start_with_acp(&[("TIVECODE_STATE_DIR", state.to_str().unwrap())]);
    let mut app = bridge.connect();
    let from = app.mark();
    app.send(json!({"type": "new", "localId": "x", "agent": "opencode", "cwd": bridge.project("a")}));
    let sid = app.wait_type(from, "created")["sid"].as_str().unwrap().to_owned();
    app.turn(&sid, "one", "p1");
    // Fill it to the last byte.
    let filler = disk.0.join("disk/filler");
    let mut room = 8 << 20;
    let mut file = std::fs::File::create(&filler).unwrap();
    while room > 0 {
        // Zeroes would do as well, but this is what a real one looks like.
        if std::io::Write::write_all(&mut file, &vec![1; room]).is_err() {
            room /= 2;
        }
    }
    drop(file);
    let from = app.mark();
    app.turn(&sid, "two", "p2");
    let told = |frame: &serde_json::Value| frame["type"] == "toast" && support::text(frame, "text").contains("is full");
    app.wait(from, "to hear that the disk is full", told);
    // The work goes on meanwhile, and is kept once there is room.
    std::fs::remove_file(&filler).unwrap();
    app.turn(&sid, "three", "p3");
    app.listen(Duration::from_millis(500));
    bridge.kill_all();
    bridge.launch();
    let mut app = bridge.connect();
    let opened = app.open(&sid);
    let said = serde_json::to_string(&opened["messages"]).unwrap();
    assert!(["one", "two", "three"].iter().all(|word| said.contains(word)), "{said}");
    drop(bridge);
}
