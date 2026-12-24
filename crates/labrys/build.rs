fn main() {
    // Rebuild when a translation is added, changed or removed: the files are embedded and `fl!`
    // checks call sites against en-US.
    println!("cargo:rerun-if-changed=../../locales");
    println!("cargo:rerun-if-changed=i18n.toml");
}
