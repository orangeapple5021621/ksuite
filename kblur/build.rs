use std::{env, fs, path::Path};
use windows::core::{s, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};

const SOURCE: &str = "src/shaders.hlsl";

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=assets");
    embed_resource::compile("assets/kblur.rc", embed_resource::NONE).manifest_required().unwrap();
    let source = fs::read(SOURCE).unwrap();
    let output = env::var("OUT_DIR").unwrap();
    let shaders = [
        (s!("stamp_vs"), s!("vs_5_0")),
        (s!("stamp_ps"), s!("ps_5_0")),
        (s!("resolve_vs"), s!("vs_5_0")),
        (s!("resolve_ps"), s!("ps_5_0")),
    ];
    for (entry, target) in shaders {
        let name = unsafe { entry.to_string() }.unwrap();
        fs::write(Path::new(&output).join(format!("{name}.cso")), compile(&source, entry, target)).unwrap();
    }
}

fn compile(source: &[u8], entry: PCSTR, target: PCSTR) -> Vec<u8> {
    let (mut code, mut errors) = (None, None);
    unsafe {
        let data = source.as_ptr() as *const _;
        let flags = D3DCOMPILE_OPTIMIZATION_LEVEL3;
        let _ = D3DCompile(
            data, source.len(), None, None, None, entry, target, flags, 0, &mut code, Some(&mut errors),
        );
        if let (None, Some(errors)) = (&code, &errors) {
            panic!("{}", std::ffi::CStr::from_ptr(errors.GetBufferPointer() as *const _).to_string_lossy());
        }
        let code = code.expect("shader compiler gave no output");
        std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()).to_vec()
    }
}
