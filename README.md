# K Suite

Windows 11 with lighter programs of its own: the bar, Start, Files, Settings, Task Manager, Notepad, Paint, a terminal and
a browser, written in Rust. Everything but the browser, Spotify and the moving wallpaper draws on the processor, moves with
springs, and does nothing at all while nothing moves. All of it is sharp at every display scale, on each screen by itself.

![The bar and Start on a fresh Windows 11](pictures/desktop.png)

![Files](pictures/files.png)

**[Download the newest version](../../releases/latest)**: one file, `K Suite.exe`. It needs Windows 11 and a processor from 2013
or later, and takes about 420 MB. The file is not signed, so Windows says "Windows protected your PC" the first time: choose
"More info", then "Run anyway". Or build it yourself, see below.

It changes a lot: it takes the place of the taskbar, Start, Explorer's windows, Settings and more, removes Edge, the Xbox app and
other extras, and turns off ads and reports to Microsoft. Updates and virus protection stay on. Every part has a switch in
Settings. Settings > Apps > "K Suite" removes it again, and Windows gets its own programs and settings back; the extras are in the
Store. It is still a big change, so make a backup or a restore point first.

| Program  | What it is                                                        | Memory of its own |
|----------|-------------------------------------------------------------------|----------------|
| `kshell` | the bar on every screen, Start, Alt+Tab, Win+Tab, notifications and the keyboard shortcuts | about 4 MB |
| `kfiles` | Files, its save and open windows, and the right-click menus       | about 13 MB    |
| `ksettings` | Settings                                                       | about 8 MB     |
| `ktask`  | Task Manager                                                      | about 8 MB     |
| `knote`  | Notepad                                                           | about 7 MB     |
| `kpaint` | Paint: layers, 19 tools, 75 effects and adjustments               | about 16 MB    |
| `kterm`  | Terminal: tabs, splits, looks, pictures and GIFs behind the text  | about 13 MB    |
| `tangerine` | the browser, on Chromium's engine, with a blocker built in     |                |
| `ksound` | Soundboard: plays sounds and Spotify into the microphone          | about 9 MB     |
| `kwall`  | the moving wallpaper behind the desktop's icons                   | see below      |
| `kmusic` | Spotify's web player in a window of its own; not in the installer | see below      |
| `ksetup` | the installer, and what turns Windows' own versions off and on    |                |
| `kpick`  | puts Files in place of other programs' save and open windows      |                |
| `kdesk`  | hands the desktop's right-click to Files                          |                |
| `kmic`   | the plugin that lets Equalizer APO add sounds to the microphone   |                |
| `kit`    | the shared drawing, text, motion and window code                  |                |

## The installer

`sh bundle.sh` builds everything and makes `dist/K Suite.exe`, one file that brings along the whole suite and `kblur`, the
cursor blur, whose source it looks for in `kblur` here and then in the folder of the user. It needs Rust with the target
`i686-pc-windows-msvc`, Python with Pillow, Git Bash, and the internet once for the browser's engine.

- It installs for the user who starts it, into `%LOCALAPPDATA%\ksuite`, and asks for an administrator once. Without that
  permission everything of the suite still works, and Windows' own versions stay. The same file updates and repairs.
- Copies of four programs lie in `C:\Program Files\K Suite`, because Windows itself starts those. What was there
  before every change is written down in the same folder (`replace before.txt`, `tune before.txt`, `apps before.txt`, `signin before.txt`)
  and in `%LOCALAPPDATA%\ksuite` (`claims.txt`, `tuned.txt`, `tuned apps.txt`, `replaced apps.txt`, `removed.txt`, `removed apps.txt`, `pointers.txt`).
- Its window has no background. The text is dark or light depending on what lies behind it (`ksetup/src/behind.rs`), and clicks
  beside it go to what is there. `ksetup --play` shows it with all its animations and changes nothing.
- Settings > Apps > "K Suite" removes it: Windows gets everything back. Notes, sounds, settings and the browser's data stay. If
  Windows is busy with its own updates, Notepad, Paint and Terminal follow later by themselves (`packages::finish`).
- `ksetup --replace on|off`, `--tune on|off`, `--apps on|off` and `--signin on|off` do one part; Settings has a switch for
  each, and updates keep to it.
- `release.sh PROGRAM...` builds single programs for others, without the names of folders or people in them. `licences.py`
  collects the licences of all the code by other people.

## Apps that it removes

`ksetup/src/bloat.rs` has the lists. The first installation takes these away, for new accounts on the PC as well:

- advertising and front ends of web pages: Copilot, News, Weather, Office Hub, Dev Home, Feedback, Maps, Widgets and the like;
- Edge, and Copilot in both of its forms. Edge's favourites move to Tangerine; passwords and the rest of its data stay on the disk and are there again if Edge comes
  back. WebView2, which other programs show pages with, stays;
- the Xbox app, the Game Bar and the Xbox sign-in. What the games on the PC need stays: the app where games of the Game Pass
  are installed, the sign-in for Minecraft, the Game Bar on processors that have the large cache on one half only;
- what was never opened: Teams, Outlook, To Do, Sticky Notes, Clipchamp, Phone Link, Solitaire, Candy Crush, TikTok and so on.
  An app that has saved something stays;
- OneDrive, if nobody has signed in to it.

The Store, Photos, Calculator, Camera, Media Player, Snipping Tool, Quick Assist, parental control, virus protection and the
apps of the PC's maker stay. An app that is open goes at the next sign-in. What has gone once and is installed again is left
alone. Apps come back from the Store, and Edge once the switch in Settings > Apps is off: that lets its updater fetch it again,
and microsoft.com/edge works then too.

## Mouse pointers

`icons/pointers.py` draws the suite's own set, white with a black edge and orange badges, in four sizes. The installer sets it
where Windows' standard pointers are in use; whoever has chosen others keeps those. Settings > Mouse & keys has a switch.

## Changing how it looks

Settings, "Look", "Light or dark mode" turns the whole suite black or white. Programs that are open follow at once.

Right-click the bar's home button, choose "Customise the bar", edit `settings.txt` and save. The bar
follows straight away. The file is `%LOCALAPPDATA%\ksuite\settings.txt`; every line is explained in it.

## Shortcuts

| Keys                          | What happens                          |
|-------------------------------|---------------------------------------|
| Win                           | Start menu                            |
| Win+E, Win+I                  | Files, Settings                       |
| Win+N, Win+P                  | notifications, screens                |
| Alt+Tab, Alt+Shift+Tab        | next or previous window; also with the arrows or the mouse |
| In Alt+Tab: Esc, Delete       | stay where you are, close the chosen window |
| Win+Tab                       | every open window at once             |
| Ctrl+Shift+Esc                | Task Manager                          |
| Shift and right-click         | every entry that Windows would show   |
| In Files: Ctrl+F              | search this folder and everything below |
| In Files: Ctrl+L              | type a path                           |
| In Files: Ctrl+1, Ctrl+2      | icons or list                         |
| In Files: Ctrl+H              | show or hide hidden files             |
| In Files: Ctrl+Shift+N        | new folder                            |
| In Files: Ctrl+Shift+C        | copy the path                         |

## Working on it

`cargo build --profile fast` is quick, `sh release.sh PROGRAM` makes what is installed, `cargo test` tests. Run the timing
tests (`busy_cores...` in kit, `readings_make_sense` in ktask) without other load. `cargo test --release -p PROGRAM cost --
--ignored --nocapture --test-threads=1` shows how long a frame, a reading or opening takes. Everything but the installer needs
a processor from 2013 or later, which draws about twice as fast. Most programs have `--shot`, which saves a picture of a page
without opening a window. `KSUITE_SCALE=1.5` makes a program draw as on a screen at 150 %.

## Worth knowing

- `kmusic` shows Spotify's official web player in the WebView2 engine that comes with Windows, and only
  changes how it looks. That engine takes 7 processes and about 430 MB while open, and about
  160 MB once it has been minimised for a while. Its sign-in is kept in `%LOCALAPPDATA%\ksuite\spotify`.
- The Soundboard needs Equalizer APO on the microphone. Going live the first time adds one line,
  `Include: ksound.txt`, to the end of its `config.txt` and keeps a copy of the file from before in
  `%LOCALAPPDATA%\ksuite\equalizer config before.txt`. `ksound --detach` takes the line and the plugin out.
- While the Soundboard is open, Spotify is heard through it: Spotify's own volume in Windows goes down to
  nothing and the changed version plays instead. "Hear it with your changes" in the menu under Spotify
  turns that off. The volume comes back on closing, and a small second `ksound --guard` process gives it
  back if the Soundboard crashes or is ended.
- The plugin passes the microphone through bit for bit while the Soundboard is closed or not live, and
  goes back to that five seconds after the app is gone, even if it crashed.
- `cargo test -p ksound real_microphone -- --ignored` plays a tone into the real microphone and listens for it.
- If Spotify redesigns its page, colours can go wrong until `kmusic\src\page.css` follows. Setting
  `spotify theme = original` shows the page as Spotify made it.
- Settings > Wallpaper lists the moving wallpapers that Steam has put on the PC for Wallpaper Engine and that `kwall` can show
  (`kwall --list`). `kwall --use FOLDER` takes one out of there (`steamapps\workshop\content\431960\NUMBER`),
  keeps its own copy in `%LOCALAPPDATA%\ksuite\wallpapers` and starts it; Wallpaper Engine is not needed any more.
  It shows scenes made of one picture with the effects "shake" and "water flow", without their sound, and says in
  `wallpaper problem.txt` why it refuses others. It stands still while windows or a game cover it, the screens are off or
  the PC is locked. `wallpaper frames` is in `settings.txt`. Windows' own wallpaper becomes a still
  of it, so nothing else shows before it has started; `kwall --stop` gives the old one back,
  and it also gives way when any program sets another picture. The bar offers the pictures in `Pictures\Wallpapers`, or
  Windows' own while that folder is empty.
- `frame_cost` and `running_share` measure `kwall`, with the environment variable `KWALL` set to a `scene.pkg`. The
  processor time of a real run can only be measured behind the real desktop; a hidden one gives other numbers.
- Alt+Tab shows an icon for every open window, the last used first. Letting go within 60 ms switches without
  showing the panel. `alt tab = no` in `settings.txt` gives Windows' own back, which also still appears over
  programs that run as administrator, because Windows hides their keys from everyone else.
- The lock in the bar is Mullvad: closed while connected, faint and open while not, red while Mullvad blocks
  the internet. A click connects or disconnects, a right-click opens Mullvad's window. It only asks Mullvad
  when the network changes. Remove the word `mullvad` from `settings.txt` to hide it.
- Settings covers what people change most and links to Windows' own page for the rest. When another program opens Windows'
  Settings, the bar hides that window and shows ours at the same page (`kshell/src/usurp.rs`). The address
  `ms-settings:` itself stays Windows': redirecting it is how malware becomes administrator, so virus scanners step in. A new resolution or refresh rate goes back by itself after
  12 seconds without a "Keep".
- `cargo test -p ksettings set_again -- --ignored` gives Windows the values it already has. The bar starts
  afresh during it, as it does whenever a screen changes.
- Every colour comes from `kit::theme`, which knows a light and a dark value for each; never write a white or black into
  a view, unless it stays white in both (`theme::WHITE`, on the highlight colour). `mode` in `settings.txt` decides.
  `settings::change` tells all open windows of the suite, the bar does the same when it starts. Windows' own menus turn
  dark through two functions of `uxtheme.dll` that only have numbers. Spotify shows its own black look in dark mode.
- Animations keep the beat of the screen the window is on (`kit::pace`). `DwmFlush` would wake for every screen,
  which next to a second one with another refresh rate means uneven steps and frames nobody sees.
- The bar, Start and Alt+Tab share one thread, so nothing slow may run there: the look at the wallpaper that
  picks dark or light ink has a thread of its own, and Windows reports volume changes instead of being asked.
- `explorer.exe` keeps running: it still draws the desktop and hosts the tray and notifications. When it ends, the
  desktop goes black, so the bar starts it again within a second (`kshell/src/explorer.rs`). Windows only does that
  for the Explorer it started at sign-in. After a proper close, as installers do it, the bar waits 20 seconds.
- Task Manager, Settings and Files minimise into their button in the bar and grow, shrink, open and close as on a Mac; hold
  Shift for slow motion. `kit::act` plans the movement and `kit::ghost` lets Windows' compositor bend a picture of the
  window, without a graphics driver. `win.lively(button)` turns it on for a window. The bar writes where its
  buttons are on its own window (`SetPropW`). It follows Windows' "Animation effects" switch.
- No folder opens in an Explorer window any more. Folders, drives, Win+E and the Recycle Bin are sent to Files in the
  registry; what still starts `explorer.exe` itself is made invisible while its window appears, and closed once Files
  shows the same place (`kshell/src/adopt.rs`). The Control Panel and the inside of zip files keep Explorer's window.
- Programs that save or open a file get Files too: `kpick.dll` stands in for Windows' two dialog objects, for this user
  only, and starts `kfiles --pick`. Older programs, and those that were open before the suite was installed, still make
  Windows' own window; the bar keeps that one invisible, shows Files and hands the choice to it (`kshell/src/dialogs.rs`).
  Windows' window stays for programs that run as administrator and those that add controls of their own to it.
  `replace explorer = no` gives it back everywhere. `cargo run -p kpick --example who` shows whose window comes.
- The lock and sign-in screens belong to Windows, and replacing them would mean handling passwords. The bar only gives
  them a picture: the wallpaper, softened and darkened until white letters can be read on it (`kshell/src/lock.rs`,
  again whenever the wallpaper changes, `lock screen = no` stops it). `ksetup --signin on` takes the clutter off.
- Windows' processor time counters are far off on some PCs; everything here counts processor cycles.
- An update of Windows can put fresh files of its Start menu, search and notifications in place. The task "K Suite" bans them
  again at the next sign-in. Task Manager and Notepad are redirected by name, which updates leave alone.
- The programs are not signed, so Windows' SmartScreen warns about the installer until enough people have used it.

## Licence

K Suite is free and open source under the MIT licence (`LICENSE`). Two parts by others keep their own:

- `tangerine/shield/scripts.txt` holds the helper scripts of [uBlock Origin](https://github.com/gorhill/uBlock) by Raymond Hill
  and contributors, under the GPL 3.0 (`tangerine/shield/LICENCE.txt`). Whoever passes on Tangerine with them follows that licence.
- `engine/console` holds two files of Microsoft's [Windows Terminal](https://github.com/microsoft/terminal), under the MIT licence.

The installer brings `Licences.txt` with the licences of every library in it, and those of Chromium and its framework.

K Suite is not made or endorsed by Microsoft, Google, Spotify, Mullvad or Wallpaper Engine, whose names belong to them.
