fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for name in ["ksettings", "kcontrol"] {
        let resources = format!("{}\\..\\icons\\{name}.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
        println!("cargo:rerun-if-changed={resources}");
        println!("cargo:rustc-link-arg-bin={name}={resources}");
    }
}
