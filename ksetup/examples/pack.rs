//! `pack PROGRAM FOLDER OUT`: makes an installer that brings along the files of a folder.
#[path = "../src/bundle.rs"]
#[allow(dead_code)]
mod bundle;

fn main() -> std::io::Result<()> {
    let paths: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [program, folder, out] = &paths[..] else { return Err(std::io::Error::other("pack PROGRAM FOLDER OUT")) };
    bundle::pack(program, folder, out)?;
    let bundle = bundle::Bundle::open(out).ok_or(std::io::Error::other("the installer cannot be read"))?;
    println!("{} files, {} MB, packed into {} MB", bundle.names().count(), bundle.size() / 1_000_000, std::fs::metadata(out)?.len() / 1_000_000);
    Ok(())
}
