#![windows_subsystem = "windows"]

/// There is no Control Panel where there is no Windows.
fn main() {
    #[cfg(windows)]
    ksettings::main(ksettings::Program::Panel);
}
