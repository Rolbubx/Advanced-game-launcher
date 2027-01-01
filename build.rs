//! Gives the Windows exe its icon.

fn main() {
    println!("cargo:rerun-if-changed=assets/app/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("assets/app/icon.ico")
            .set("ProductName", "Advanced Game Launcher")
            .set("FileDescription", "Advanced Game Launcher");
        resource.compile().expect("could not embed the icon");
    }
}
