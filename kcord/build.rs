fn main() {
    // KCORD_ICON is another icon file, for a build of one's own.
    let own = format!("{}\\..\\icons\\kcord.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let resources = std::env::var("KCORD_ICON").unwrap_or(own);
    println!("cargo:rerun-if-env-changed=KCORD_ICON");
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-bins={resources}");
}
