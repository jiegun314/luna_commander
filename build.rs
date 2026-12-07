fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/AppIcon.ico");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/windows/AppIcon.ico");
        res.set("ProductName", "Luna Commander");
        res.set("FileDescription", "Luna Commander - Dual-Pane File Manager");
        res.set("LegalCopyright", "Luna Commander Contributors");
        if let Err(err) = res.compile() {
            panic!("failed to compile Windows resources: {err}");
        }
    }
}
