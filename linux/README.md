# K Suite on Linux

The bar, Start, Files, Settings and the small programs, for Linux Mint, Arch, Hyprland, KDE and others, from the same code as
on Windows. They draw with Wayland or X11 directly, without GTK, Qt or OpenGL, and need nothing but a kernel and a desktop:
each one is a single file with everything inside. They take nothing away from the desktop that is there, and change nothing of it
until a switch in Settings says so.

| Program | What it is |
|---------|------------|
| `ksuite-kshell` | the bar on every screen, and Start. Notifications and the wallpaper as well, where the desktop has none of its own |
| `ksuite-kfiles` | Files, with archives, the trash, drives, tags and undo |
| `ksuite-ksettings` | Settings: screens, sound, Wi-Fi, Bluetooth, the look, standard programs, drives, power, time and this PC |
| `ksuite-ksnip` | Snipping Tool: areas, windows, free shapes, colours and text off the screen, and drawing on all of it |
| `ksuite-ktask`, `ksuite-kterm` | Task Manager, Terminal |
| `ksuite-kwrite` | Write: letters and other documents, in the files of Word and LibreOffice and in rich text |
| `ksuite-kread` | Reader: saved mails, contacts, dates, help files and XPS sheets. Nothing in them ever runs |
| `ksuite-knote`, `ksuite-kstick` | Notepad, Sticky Notes |
| `ksuite-kpaint`, `ksuite-kview`, `ksuite-kpage` | Paint, Photos, Scan |
| `ksuite-kplay`, `ksuite-krec`, `ksuite-kcam` | Player for films and music, Recorder, Camera |
| `ksuite-kcalc`, `ksuite-kclock` | Calculator, Clock |
| `ksuite-kget` | Get: finds programs, installs them and keeps them new, with apt, pacman and Flatpak |
| `ksuite-ksend` | Quick Send: files to a phone and back with a code to scan, straight through your own network |
| `ksuite-kprint`, `ksuite-kfont` | what the others print with, through CUPS or into a PDF, and a look at font files |

## Installing

The files are at the [newest version](../../../releases/latest). They need a 64-bit processor from about 2009 or later.

- **Linux Mint, Debian, Ubuntu:** `sudo apt install ./ksuite_*_amd64.deb`
- **Arch and what comes from it:** `sudo pacman -U ksuite-*-x86_64.pkg.tar.gz`
- **Everything else:** `sudo tar -C / --no-same-owner -xzf ksuite-*-linux-x86_64.tar.gz`

`sudo apt remove ksuite` or `sudo pacman -R ksuite` removes it. What the programs remember stays in `~/.local/share/ksuite`. The bar
says once when a newer version is there, and Settings > This PC fetches it, checks its signature and hands it to Get, which installs it.

Then open "K Suite" from the menu of the desktop, or run `ksuite-kshell`. Right-click the button on the left of the bar for the rest:
"Start it with the desktop", "Super key opens Start" and "Print key takes a picture".

### Linux Mint

The bar goes to the top of the screen, and Mint's own panel stays where it is. Mint opens its menu with the Super key. To have Start
there instead, right-click Mint's menu button, choose "Configure", remove the key under "Keyboard shortcut", and then switch on "Super
key opens Start" in the bar. In a session with Wayland (Mint 27), the bar puts Super and Print among Mint's own "Custom Shortcuts" for
that, and takes them out again when it is switched off or closed. Switch them off before removing the package.

### Hyprland

Hyprland has no list of programs that start by themselves, so the bar goes into its settings. "Start it with the desktop" in the bar
writes the first line there, and takes it out again. From 0.55 on that is `~/.config/hypr/hyprland.lua`:

```lua
hl.on("hyprland.start", function () hl.exec_cmd("ksuite-kshell") end)
hl.layer_rule({ match = { namespace = "ksuite" }, blur = true, ignore_alpha = 0.5 })
```

and before that `~/.config/hypr/hyprland.conf`, which 0.57 no longer reads:

```
exec-once = ksuite-kshell
layerrule = blur, ksuite
layerrule = ignorealpha 0.5, ksuite
```

(0.53 and 0.54 write the two rules as `layerrule = blur on, match:namespace ksuite` and `layerrule = ignore_alpha 0.5, match:namespace ksuite`.)
The second part is only for the blur behind Start and the cards. The bar takes Super and Print by itself, unless the settings already have
something on them, and shows the workspaces of its screen: a click goes there. To have the two on other keys, switch that off in the bar and bind `ksuite-kshell --toggle` and `ksuite-ksnip`. What
Settings changes about the screens lasts until Hyprland reads its settings again; it shows the line that keeps it.

### KDE

Plasma hands over Super and Print as soon as the bar asks for them, and has them back when that is switched off. Switch it off before
removing the package.

### Get

Get uses what the system has for that: apt on Mint, Debian and Ubuntu, pacman on Arch, and Flatpak everywhere. Where Flathub is missing it
offers to add it. The desktop asks for the password before anything is installed, renewed or removed; only fetching newer lists is free.
On Hyprland that needs a program which asks, such as `hyprpolkitagent`. What the system has is always renewed as a whole, never one
package alone, as its parts are made for each other. The AUR and snaps are left to their own tools.

### Quick Send

It listens at port 27801 of this PC, only while its window is open. Where `ufw` (Mint, Ubuntu) or `firewalld` is switched on, it offers to let
the phone in at that one port.

### GNOME

GNOME on Wayland lets no program have a bar, and asks with a window of its own before a picture of the screen. Everything else works.

## Worth knowing

- Starting a word for the command line: `ksuite-kshell --toggle | --quit | --super on|off | --print on|off`,
  `ksuite-ksnip [--whole | --front | --text | --colour]`.
- Copying text off the screen is done by [Tesseract](https://github.com/tesseract-ocr/tesseract) (`tesseract-ocr` on Mint, `tesseract` and
  `tesseract-data-eng` on Arch). Everything else works without it.
- The Camera takes photos by itself, and needs `ffmpeg` for films. It sees webcams that the kernel drives alone; the built-in ones of some
  newer laptops (Intel IPU6) only work through `libcamera`, and are not found.
- Scan drives every scanner that [SANE](http://www.sane-project.org) knows, through its `scanimage` (`sane-utils` on Mint, `sane` on Arch).
- The Player reads MP3, AAC, FLAC, Vorbis, WAV and AIFF by itself. Films, Opus, WMA and AC3 need the program `ffmpeg`, which Mint and Arch
  have under that name.
- Files opens RAR archives and disc images (ISO) with the `bsdtar` or the `7z` that is installed. Arch always has `bsdtar`; on Mint it is in
  `libarchive-tools`. Without either they open with the program that the desktop has for them.
- The Recorder writes FLAC files, which lose nothing and which every player reads.
- Networks need NetworkManager, Bluetooth needs BlueZ, and sound PulseAudio or PipeWire with its stand-in for it. Mint has all of them.
- The colours and the text of the bar, and what it shows: right-click the button on the left, "This bar", "Customise".
- Not there yet: pictures in HEIC and AVIF, films of the screen, moving wallpapers, MIDI, audio CDs, and typing Japanese, Chinese and
  others through an input method. An area for a picture cannot reach across two screens on Wayland.
- It was tried on Debian 13 with KDE, on Wayland and on X11. Mint and Hyprland were written after their source code and documentation,
  but nobody has used it there yet. Please say what does not work.

## Building it

`sh linux/build.sh` makes all three packages in `dist/linux`, on Linux as well as in Git Bash on Windows. It needs Rust with the target
`x86_64-unknown-linux-musl`, and Python. Nothing in C is compiled and nothing of the system is linked, so what is built in one place runs
everywhere. In each program, `src/windows` and `src/linux` hold what differs; `kit/src/linux` has the windows, letters, pictures, sound and
the bus, and `linux/windows` the names of Windows that the code shares. `linux/icons` are our own drawings, and the small symbols are
Microsoft's Fluent System Icons (MIT), made into a font by `linux/icons.py`.
