fn main() {
    // The engine is large. It is only opened once the fruit is on the screen.
    println!("cargo:rustc-link-arg=/DELAYLOAD:libcef.dll");
    println!("cargo:rustc-link-lib=delayimp");
    let resources = format!("{}\\..\\icons\\tangerine.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-cdylib={resources}");
}
