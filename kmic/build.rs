fn main() {
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    let resources = format!("{}\\..\\icons\\{name}.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-cdylib={resources}");
    // Other parts of the suite have entrances of the same names, and share code with this one.
    for (name, own) in [("DllGetClassObject", "kmic_class_object"), ("DllCanUnloadNow", "kmic_can_unload")] {
        println!("cargo:rustc-link-arg-cdylib=/EXPORT:{name}={own},PRIVATE");
    }
}
