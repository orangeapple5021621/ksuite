fn main() {
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    let resources = format!("{}\\..\\icons\\{name}.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-cdylib={resources}");
}
