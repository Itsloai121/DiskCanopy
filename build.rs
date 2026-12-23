fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows();
    }
}

#[cfg(windows)]
fn windows() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Load system libraries from System32 only, never from the folder the program happens to be in.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("res/app.ico").set_manifest_file("res/app.manifest");
    res.set("ProductName", "DiskCanopy").set("FileDescription", "DiskCanopy");
    res.set("LegalCopyright", "Copyright (c) 2026 Itsloai121");
    res.compile().expect("the icon and manifest could not be added");
}
