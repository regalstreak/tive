//! Puts a description into the program for macOS, which has no folder of its own to
//! keep one in. Without it, macOS ends any program in a terminal of ours that wants the
//! microphone, the camera or the calendar, instead of asking the user.

const USES: &[(&str, &str)] = &[
    ("NSAppleEventsUsageDescription", "A program or agent in Tive wants to control another app."),
    ("NSAudioCaptureUsageDescription", "A program or agent in Tive wants to hear what this Mac plays."),
    ("NSBluetoothAlwaysUsageDescription", "A program or agent in Tive wants to use Bluetooth."),
    ("NSCalendarsFullAccessUsageDescription", "A program or agent in Tive wants to use your calendars."),
    ("NSCalendarsUsageDescription", "A program or agent in Tive wants to use your calendars."),
    ("NSCameraUsageDescription", "A program or agent in Tive wants to use the camera."),
    ("NSContactsUsageDescription", "A program or agent in Tive wants to use your contacts."),
    ("NSDesktopFolderUsageDescription", "A program or agent in Tive wants to use files on your desktop."),
    ("NSDocumentsFolderUsageDescription", "A program or agent in Tive wants to use your documents."),
    ("NSDownloadsFolderUsageDescription", "A program or agent in Tive wants to use your downloads."),
    ("NSLocalNetworkUsageDescription", "A program or agent in Tive wants to reach devices in your network."),
    ("NSLocationUsageDescription", "A program or agent in Tive wants to know where you are."),
    ("NSMicrophoneUsageDescription", "A program or agent in Tive wants to use the microphone."),
    ("NSNetworkVolumesUsageDescription", "A program or agent in Tive wants to use files on a network disk."),
    ("NSPhotoLibraryUsageDescription", "A program or agent in Tive wants to use your photos."),
    ("NSRemindersFullAccessUsageDescription", "A program or agent in Tive wants to use your reminders."),
    ("NSRemindersUsageDescription", "A program or agent in Tive wants to use your reminders."),
    ("NSRemovableVolumesUsageDescription", "A program or agent in Tive wants to use files on an external disk."),
    ("NSSpeechRecognitionUsageDescription", "A program or agent in Tive wants to write down what you say."),
    ("NSSystemAdministrationUsageDescription", "A program or agent in Tive wants to change settings of this Mac."),
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let known = [
        ("CFBundleIdentifier", "com.tivecode.bridge"),
        ("CFBundleName", "Tive"),
        ("CFBundleShortVersionString", &*version),
        ("CFBundleVersion", &*version),
    ];
    let rows: String =
        known.iter().chain(USES).map(|(key, text)| format!("  <key>{key}</key><string>{text}</string>\n")).collect();
    let list = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n{rows}</dict></plist>\n"
    );
    let path = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo says where")).join("Info.plist");
    std::fs::write(&path, list).expect("the folder is ours");
    println!("cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", path.display());
}
