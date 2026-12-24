//! Gives the program its icon on Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("assets/app-icon.ico").compile().expect("the icon can be added");
}
