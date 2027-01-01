//! Our own rules go into the program packed, so that it does not find itself.

fn main() {
    println!("cargo:rerun-if-changed=rules/own.yar");
    let rules = std::fs::read("rules/own.yar").expect("the rules");
    let packed = miniz_oxide::deflate::compress_to_vec(&rules, 9);
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("own.packed"), packed).unwrap();
    let resources = format!("{}\\..\\icons\\kscan.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-bins={resources}");
}
