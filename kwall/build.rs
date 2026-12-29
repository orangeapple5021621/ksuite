use windows::core::{s, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::*;

fn main() {
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let resources = format!("{folder}\\..\\icons\\kwall.res");
    println!("cargo:rerun-if-changed={resources}");
    println!("cargo:rustc-link-arg-bins={resources}");
    // Built in advance, so the program never loads the shader compiler.
    let source = format!("{folder}\\src\\picture.hlsl");
    println!("cargo:rerun-if-changed={source}");
    let text = std::fs::read(source).unwrap();
    for (entry, target, name) in [(s!("place"), s!("vs_5_0"), "place"), (s!("colour"), s!("ps_5_0"), "colour")] {
        let (mut code, mut problems) = (None, None);
        let done = unsafe {
            let flags = D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_WARNINGS_ARE_ERRORS;
            D3DCompile(text.as_ptr().cast(), text.len(), PCSTR::null(), None, None, entry, target, flags, 0, &mut code, Some(&mut problems))
        };
        let bytes = |blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob>| {
            blob.map_or_else(Vec::new, |blob| unsafe {
                std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
            })
        };
        if done.is_err() {
            panic!("{}", String::from_utf8_lossy(&bytes(problems)));
        }
        std::fs::write(format!("{}\\{name}.cso", std::env::var("OUT_DIR").unwrap()), bytes(code)).unwrap();
    }
}
