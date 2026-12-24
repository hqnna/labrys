fn main() {
    // Rebuild when a translation is added, changed or removed: the files are embedded and `fl!`
    // checks call sites against en-US.
    println!("cargo:rerun-if-changed=../../locales");
    println!("cargo:rerun-if-changed=i18n.toml");

    // GPUI's Windows backend loads the window and taskbar icon from resource 1 of the exe.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/brand/labrys.ico");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/brand/labrys.ico").set("ProductName", "Labrys");
        resource.compile().expect("failed to embed the Windows icon");
    }
}
