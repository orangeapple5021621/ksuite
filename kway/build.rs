fn main() {
    let resources = format!("{}\\..\\icons\\kway.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-bins={resources}");
    println!("cargo:rustc-link-arg-cdylib={resources}");
}
