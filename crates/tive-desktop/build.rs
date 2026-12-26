//! Gives the program its icon on Windows.

fn main() {
    // Set where the app is made of views of the system, which `elsewhere` turns off to
    // look at what it is on Windows and Linux.
    println!("cargo::rustc-check-cfg=cfg(mac)");
    let is_mac = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos");
    if is_mac && std::env::var_os("CARGO_FEATURE_ELSEWHERE").is_none() {
        println!("cargo::rustc-cfg=mac");
    }

    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("assets/app-icon.ico").compile().expect("the icon can be added");
}
