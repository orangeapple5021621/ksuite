# kblur

System-wide motion blur for the Windows cursor. Run `kblur.exe` (one file, nothing to install); it lives in the tray.

- Left-click the tray icon: on / off
- Right-click: trail length, strength, start with Windows, exit

Build: `cargo build --release`; the app is `target/release/kblur.exe`.
Test: `cargo test --release`. `kblur.exe --demo > out.txt` sweeps a fake cursor and prints timing.

Icon: `python assets/make_icon.py` redraws both icons (needs Pillow and NumPy).

Custom values: `HKCU\Software\kblur`, `LengthMs` (10-500) and `StrengthPercent` (5-100), read at start.

Known limits: no trail over the Start menu, UAC prompts or exclusive-fullscreen games (Windows draws
those above normal apps). The trail is not scaled on monitors set above 100% display scaling.
