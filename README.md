# K Suite

Windows 11 with lighter programs of its own: the bar, Start, Files, Settings, Task Manager, Notepad, Paint, a terminal and
a browser, written in Rust. Everything but the browser, Spotify and the moving wallpaper draws on the processor, moves with
springs, and does nothing at all while nothing moves. All of it is sharp at every display scale, on each screen by itself.

![The bar and Start on a fresh Windows 11](pictures/desktop.png)

![Files](pictures/files.png)

**[Download the newest version](../../releases/latest)**: one file, `K Suite.exe`. It needs Windows 11 and a processor from 2013
or later, and takes about 420 MB. On Windows 10 it installs Kcord alone, on any 64-bit processor. The file is not signed, so Windows says "Windows protected your PC" the first time: choose
"More info", then "Run anyway". Or build it yourself, see below.

**On Linux** (Mint, Arch, Hyprland, KDE and others), 22 of the programs, among them the bar, Start, Files and Settings, come as packages
at the same place. There they replace nothing. See [K Suite on Linux](linux/README.md).

It changes a lot: it takes the place of the taskbar, Start, Explorer's windows, Settings and more, removes Edge, the Xbox app and
other extras, and turns off ads and reports to Microsoft. Updates and virus protection stay on. Every part has a switch in
Settings. Settings > Apps > "K Suite" removes it again, and Windows gets its own programs and settings back; the extras are in the
Store. It is still a big change, so make a backup or a restore point first.

| Program  | What it is                                                        | Memory of its own |
|----------|-------------------------------------------------------------------|----------------|
| `kshell` | the bar on every screen, Start, Alt+Tab, Win+Tab, notifications and the keyboard shortcuts, and what stands in for Explorer | about 4 MB |
| `kfiles` | Files, its save and open windows, the right-click menus, and a desktop without Explorer | about 13 MB |
| `ksettings` | Settings, and in `kcontrol` the Control Panel                  | about 8 MB     |
| `ktask`  | Task Manager                                                      | about 8 MB     |
| `knote`  | Notepad                                                           | about 7 MB     |
| `kwrite` | Write: letters and other documents, in the files of Word and LibreOffice and in rich text. It reads the old `.doc` files, too. The editing itself is Windows' own library (`msftedit.dll`), and our own on Linux | about 25 MB |
| `kread`  | Reader: help files, saved mails, contacts, dates and XPS sheets. Nothing in them ever runs, and pictures from the web only come when they are asked for | about 25 MB |
| `kcalc`  | Calculator: standard, scientific, programmer, graphs, units and currencies, dates | about 7 MB |
| `kpaint` | Paint: layers, 19 tools, 75 effects and adjustments               | about 16 MB    |
| `kprint` | Print: a preview and everything there is to choose, for pictures and text, on paper or as a PDF | nothing, unless it is in use |
| `kway` | Stands where screens of Windows stood and opens ours for them: the Control Panel in `kcontrol`, everything else in Settings | nothing |
| `ksnip`  | Snipping Tool: areas, windows, free shapes, text and colours off the screen, films, and drawing on all of it | nothing, unless it is in use |
| `kview`  | Photos: a folder at a glance, slide shows, turning, printing      | about 20 MB, and the picture |
| `kplay`  | Player: films, music, MIDI and audio CDs, subtitles, languages, speed              | about 20 MB, and the film |
| `kclock` | Clock: alarms, timers, stopwatch, the time elsewhere. The bar rings the alarms | nothing, unless it is in use |
| `kstick` | Sticky Notes, from the same code as Notepad                       | about 5 MB, while one is on the desktop |
| `krec`   | Recorder: microphone, the sound of the PC, or both                | nothing, unless it is in use |
| `kpage`  | Scan: pages from a scanner into a PDF or pictures                 | nothing, unless it is in use |
| `kcam`   | Camera: photos, films, QR codes                                   | nothing, unless it is in use |
| `kremote` | Remote Desktop. The connection itself is Windows' own library (`mstscax.dll`) | nothing, unless it is in use |
| `khelp`  | Quick Help: somebody else sees this screen and helps, straight from PC to PC. The picture is Windows' own library (`rdpencom.dll`) | nothing, unless it is in use |
| `ksend`  | Quick Send: files to a phone or another PC and back, by a QR code, straight through the own network | nothing, unless it is in use |
| `kfont`  | shows a font file and installs it, the old `.fon` ones as well                                 | nothing, unless it is in use |
| `kapp`   | App Installer: shows an app package and has Windows install it    | nothing, unless it is in use |
| `kget`   | Get: finds programs, installs them and keeps them new, from the list that `winget` uses | nothing, unless it is in use |
| `kterm`  | Terminal: tabs, splits, looks, pictures and GIFs behind the text  | about 13 MB    |
| `kcord`  | Kcord: a program of our own for Discord, with calls, looks and plugins | about 14 MB |
| `tangerine` | the browser, on Chromium's engine, with a blocker built in     | about 70 MB, and what its pages take |
| `ksound` | Soundboard: plays sounds and Spotify into the microphone          | about 9 MB     |
| `kwall`  | the moving wallpaper behind the desktop's icons                   | see below      |
| `kmusic` | Kify: looks for the Spotify that is installed, with pictures, GIFs and films behind it | about 11 MB, only while its window is open |
| `ksetup` | the installer, and what turns Windows' own versions off and on    |                |
| `kguard` | the guard: a service that looks at new files, starting programs and scripts. Off until it is switched on, see below | about 10 MB |
| `kscan`  | reads the files for the guard, without rights and without a network | about 25 MB, while the guard is on |
| `kamsi`  | hands the guard every script before it runs                       |                |
| `kpick`  | puts Files in place of other programs' save and open windows      |                |
| `kdesk`  | hands the desktop's right-click to Files                          |                |
| `kmic`   | the sound effect that adds the Soundboard to the microphone       |                |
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
  Windows is busy with its own updates, Notepad, Paint, Terminal and Snipping Tool follow later by themselves (`packages::finish`).
- `ksetup --replace on|off`, `--tune on|off`, `--apps on|off`, `--signin on|off` and `--screens on|off` do one part; Settings has
  a switch for each, and updates keep to it. All but the last are on after installing.
- Settings > Look > "Remove Windows' own Settings" (`--screens`) takes away the Settings app, the Control Panel, its consoles and
  small tools, about 390 files. They move to `C:\Program Files\K Suite\Removed` with everything about them as it was
  (`ksetup/src/depart.rs`), `kway` stands under their names and opens our page, and off brings them back. Windows keeps another
  copy of its own, so `sfc /scannow` can always repair them. Nothing that runs on the sign-in screen is on the list, because there a
  program in Windows' place would be a way in without a password (`kway/src/ways.rs` has a test for it). A PIN for an account
  without Microsoft can only be set in Windows' own Settings: bring them back for that, it keeps working afterwards.
- Without Explorer, `ms-settings:` addresses hang the program that opens them. `ksetup --links on` leads them to our Settings for
  the whole PC; it comes with "Leave out Explorer" and has a switch of its own there ("Let programs open Settings"). Windows
  Security does not open without Explorer either: Settings > Tools > "Virus protection" shows what it says, looks for viruses and
  has no way to switch anything off.
- Most programs look like what Windows has for the same thing, in the highlight colour; Files has a white folder. The suite draws
  these icons from the files of the PC wherever it shows its programs (`kit/src/dress.rs`), so none of Windows' pictures are in here,
  and the program files stay byte for byte the way they were published. What they look like to others is in `icons`.
- `kget` has a feature `rehearse`: with it, `KGET_FROM` names another place for the list, which then needs no signature. What ships
  is built without it.
- Icons of your own: `kcord.ico` in `%LOCALAPPDATA%\ksuite\icons` takes the place of Kcord's icon at the next update, and so on
  for the other programs.
- `release.sh PROGRAM...` builds single programs for others, without the names of folders or people in them. `licences.py`
  collects the licences of all the code by other people.

## New versions

The suite keeps itself up to date (`ksetup/src/renew.rs`); a switch in Settings > Updates turns that off. Every six hours, and not
during a game, `ksetup` asks GitHub for `update.txt` of the newest release and says nothing about who asks. If the version there is higher,
it fetches the installer slowly, goes on later if the connection ends, and waits until nobody has touched the PC for three minutes
or for the next sign-in. A notification says once that there is an update, with a button to have it right away, and another one says when it
is there (`ksetup/src/notice.rs`). The files are exchanged without a window and without a question, in a few seconds. It waits while Tangerine is
open. If the new bar does not come up, the version before is back right away. The four programs in Program Files follow at the next sign-in.

- `update.txt` holds the version, the size and the SHA-256 of the installer, signed with ECDSA P-256. The public half of the key is
  `ksetup/src/key.txt`. What is not signed with the other half, is older or has not arrived whole is never started.
- The version of everything is in `Cargo.toml`. `bundle.sh` writes `dist/update.txt` if it finds the key (`RELEASE_KEY`). Both files belong
  to a release with the tag `v1.2.3`, the installer as `K.Suite.exe`.
- For versions of your own: `cargo run -p ksetup --features pack --example seal -- new KEY ksetup/src/key.txt` makes another key,
  and `place` in `renew.rs` is where they come from. Whoever loses the key can no longer reach the suites out there.
- `cargo build -p ksetup --features rehearse,pack --examples --bins` makes a version for trying this out with a server of one's own
  (`KSETUP_STAGE`), a key that is no secret and stand-ins for the programs.

## Apps that it removes

`ksetup/src/bloat.rs` has the lists. The first installation takes these away, for new accounts on the PC as well:

- advertising and front ends of web pages: Copilot, News, Weather, Office Hub, Dev Home, Feedback, Maps, Widgets and the like;
- Edge, and Copilot in both of its forms. Edge's favourites move to Tangerine; passwords and the rest of its data stay on the disk and are there again if Edge comes
  back. WebView2, which other programs show pages with, stays;
- the Xbox app, the Game Bar and the Xbox sign-in. What the games on the PC need stays: the app where games of the Game Pass
  are installed, the sign-in for Minecraft, the Game Bar on processors that have the large cache on one half only;
- Microsoft's versions of what the suite has itself: Notepad, Paint, Calculator, Terminal, Snipping Tool, Photos, Media Player, Clock,
  Sticky Notes, Sound Recorder and Camera. One that holds something, such as an album or an alarm, stays;
- what was never opened: Teams, Outlook, To Do, Clipchamp, Phone Link, Solitaire, Candy Crush, TikTok and so on.
  An app that has saved something stays;
- OneDrive, if nobody has signed in to it and its folder is empty.

The Store, Quick Assist, parental control, virus protection and the apps of the PC's maker stay. An app that is open goes at the next sign-in. What has gone once and is installed again is left
alone. Apps come back from the Store, and Edge once the switch in Settings > Apps is off: that lets its updater fetch it again,
and microsoft.com/edge works then too.

## What it turns off

`ksetup/src/tune/lists.rs` has the lists. Settings > Tools > "Keep Windows lean" shows every single entry, turns each topic off
or gives it back, and says what Windows has turned on again. `ksetup --tune on|off [topics]` does the same, `ksetup --tune list`
prints it.

| Topic        | What goes |
|--------------|-----------|
| `reports`    | reports to Microsoft and the services and tasks behind them, problem reports, what is typed and written by hand |
| `ads`        | ads and suggestions in Start, search, Settings, notifications and on the lock screen, the advertising ID |
| `ai`         | Recall, Click to Do, Copilot, the AI in Paint, Notepad and Settings |
| `background` | the search index (unless Outlook needs it), offline maps, records of how Windows starts, Store apps that run unseen, except alarms and messengers |
| `devices`    | listening for phones and other PCs, and copies of apps and settings for the next PC. Stays with Phone Link or nearby sharing |
| `makers`     | reports of NVIDIA, Office, Visual Studio, .NET, Intel, HP, AMD, Firefox and Google's updater, where they are installed |
| `doors`      | asking the network for names (LLMNR) and for a proxy, starting what is on a stick, joining open Wi-Fi by itself |
| `speed`      | brakes for games and for programs that start with Windows, and a program of its own for every service |

What an update of Windows turns on again goes off at the next sign-in. What you turn on yourself stays on: without an update in
between it was not Windows. A new version of the suite never turns off more than before by itself; it says so and the page has a
button. On a PC with everything off, the only calls after a sign-in were those of virus protection and of push messages, which
messengers from the Store need.

The same page removes old parts of Windows (Internet Explorer mode, Steps Recorder, PowerShell ISE, WordPad and others; Windows
Update brings them back) and leads to "Leftovers": entries that start, open or uninstall a program that is gone. A copy of each is
kept in `%LOCALAPPDATA%\ksuite\leftovers`.

Updates, the firewall, virus protection, protection against faked pages and memory isolation are left as they are.

## Mouse pointers

`icons/pointers.py` draws the suite's own set, white with a black edge and orange badges, in four sizes. The installer sets it
where Windows' standard pointers are in use; whoever has chosen others keeps those. Settings > Mouse & keys has a switch.

## Changing how it looks

Settings, "Look", "Light or dark mode" turns the whole suite black or white, the browser and
the menu of Cursor Blur included. Programs that are open follow at once. Another look picked in the browser's own settings
stays until the suite is switched the next time (`tangerine/src/look.rs`).

Right-click the bar's home button, choose "Customise the bar", edit `settings.txt` and save. The bar
follows straight away. The file is `%LOCALAPPDATA%\ksuite\settings.txt`; every line is explained in it.

## Shortcuts

| Keys                          | What happens                          |
|-------------------------------|---------------------------------------|
| Win, Ctrl+Esc, Win+S          | Start: type, and it finds programs, settings, files, sums and websites |
| Win+1 to Win+9                | the first nine programs pinned in Start: opens them, goes to them, puts them away |
| Win+X                         | a menu of what has to do with the PC itself |
| Win+U, Win+Pause              | Accessibility, This PC                |
| Win+E, Win+I                  | Files, Settings                       |
| Win+B, Win+Home               | programs in the background, puts away every window but this one |
| Win+N, Win+P                  | notifications, screens                |
| Win+H                         | writes what you say: recognized on this PC, by the engine that Windows brings along |
| Win+G                         | for games: a picture, a film, how busy the PC is, and how loud every program is |
| Win+Alt+R, Win+Alt+Print Screen | films the window in front, or takes a picture of it |
| Win+Ctrl+Q                    | Quick Help                            |
| Win+R                         | opens a program, folder or address by its name; Ctrl+Shift+Enter as administrator |
| Win+Shift+S, Print Screen     | takes a part of the screen: drag, or click a window |
| Win+Print Screen              | takes everything, straight into the folder for screenshots |
| Win+Shift+R                   | films a part of the screen; the same keys end the film |
| Win+Shift+T                   | copies the text in a part of the screen |
| Alt+Tab, Alt+Shift+Tab        | next or previous window; also with the arrows or the mouse |
| In Alt+Tab: Esc, Delete       | stay where you are, close the chosen window |
| Win+Tab                       | every open window at once, and your desktops at the top: click one, drag a window onto one, + for another |
| Win+Ctrl+D, Win+Ctrl+F4       | another desktop, closes this one (its windows move next door) |
| Win+Ctrl+Left, Right          | the desktop beside this one; with Shift the window in front comes along |
| Win+Z                         | ways to put windows side by side: click the place for this one, then for the next |
| Dragging a window to an edge  | half of the screen, a quarter in the corners, all of it at the top; Ctrl leaves it where it is |
| Ctrl+Shift+Esc                | Task Manager                          |
| Shift and right-click         | every entry that Windows would show   |
| In Files: Ctrl+F              | search this folder and everything below |
| In Files: Ctrl+L              | type a path                           |
| In Files: Ctrl+1, Ctrl+2      | icons or list                         |
| In Files: Ctrl+H              | show or hide hidden files             |
| In Files: Ctrl+Shift+N        | new folder                            |
| In Files: Ctrl+Z, Ctrl+Y      | undoes what was done with files last, or does it again; also on the desktop |
| In Files: right-drag          | asks whether to copy, move or link    |
| In Files: Ctrl+Shift+C        | copy the path                         |

## Working on it

`cargo build --profile fast` is quick, `sh release.sh PROGRAM` makes what is installed, `cargo test` tests. Run the timing
tests (`busy_cores...` in kit, `readings_make_sense` in ktask) without other load. `cargo test --release -p PROGRAM cost --
--ignored --nocapture --test-threads=1` shows how long a frame, a reading or opening takes. Everything but the installer needs
a processor from 2013 or later, which draws about twice as fast. Most programs have `--shot`, which saves a picture of a page
without opening a window. `KSUITE_SCALE=1.5` makes a program draw as on a screen at 150 %.

## Tangerine

`tangerine` is Chromium's engine (CEF) with everything around it in Rust: 6 processes and about 160 MB with one page open.

- **Its own pages** are called `tangerine://settings`, `tangerine://history` and so on (`names.rs`). The engine has `chrome://` built in, so
  four of its functions are led through Tangerine first. Their places are known for one version of the engine only. After a change of
  engine they have to be looked up again in its symbols; until then the old names show. Sites can't open any of these pages.
- **The shield** (`guard.rs`, `shield`) keeps advertising, trackers and harmful sites away, and shortens links that follow people around.
- **Pages are locked in twice** (`lock.rs`): in the engine's own sandbox, and in one of Windows' that has no network and no files. The
  second one is only used if the program's files can be read from inside, because pages would not start otherwise.
- **Moving in** brings bookmarks, history and open tabs from Brave, Opera, Chrome, Edge, Firefox, Vivaldi and others (`bring`), and offers
  their extensions from the store. Passwords and sign-ins stay out: browsers lock them so that no other program can take them.
- **Tabs come back** when it opens again, unless "On startup" in its settings says something else. Those of private windows never do.
- **Off:** reports, field trials, Google's assistants and sign-in, other sites' cookies, motion sensors, and telling sites when somebody is away.
- **Start options** that steer a browser from outside or take its protection away are ignored (`HARMFUL` in `lib.rs`).
- Hidden tabs are cleaned up after 15 to 30 seconds, rest when more than five are open, and give their memory back after two hours.
- When none of its windows can be seen for two minutes, minimised or behind a game, every page throws away what it only keeps to be quicker
  (`rest.rs`), and again every quarter of an hour: 763 MB with four pages became 644 MB, 233 MB of them in RAM. Sound goes on meanwhile.
- `TANGERINE_HOME` is another folder for everything it keeps, for trying things out.
- **Links that open other programs**, such as Roblox's "Play": the engine drops them, so `outside.rs` asks and opens them. It keeps
  what was allowed for good where Chromium does. Kinds that reach into Windows itself are never opened.
- **WebGL** has a page of its own (`webgl.rs`, `tangerine://home/webgl`): it tries it out, names the graphics card, and can lift Chromium's list
  of cards that it does not trust, or switch 3D off. The choice is a file beside the profile, because the engine wants to know before it starts.
- **One engine for the browser and for Kcord.** Discord's own app in Kcord is one more page of the Tangerine that is running (`web.rs`), in
  a folder of its own beside the browser's (`User Data\Kcord`). Whichever of the two starts first runs the engine (`turn.rs`), the other
  one joins it, and it ends when the last window and Kcord's page are gone. Kcord and Tangerine talk through two pipes that Kcord makes
  for this account alone, and Tangerine only takes them from the program that owns the window. Bringing things in from another browser
  needs the engine to end, so it closes Kcord's page too, and Kcord asks for it again. A copy of `kcord.exe` outside the suite only
  starts the installed one, because a copy doesn't renew itself and the engine does.

## Kcord

**Kcord is not Discord's app, and Discord neither made nor allows it.** Discord's terms forbid other apps. It can sign an account out or
close it for using one, so use Kcord at your own risk, and best with a second account. Kcord says so too before it is used for the first time.
Both times we really signed in to its own view, Discord ended the session within ten seconds and took the key back. So the first page asks
how Discord should be shown, and nothing is sent to Discord before that.

- **On Windows 10** (1809 or newer) the installer brings nothing but Kcord and Tangerine's engine (`ksetup/src/alone.rs`), without asking for
  Windows' permission. No bar is there to look for new versions, so Kcord does it (`renew.rs`) and tells of them in its title bar. Both are built
  for every 64-bit processor, icons and letters come from the older fonts there (`kit/src/text.rs`), and files are chosen in Windows' own window.
- **Discord's own app in the window** (`app.rs`, `page.rs`, Tangerine's `web.rs`) is the way for an account that matters. It is Discord's
  page in Tangerine's engine, and it says honestly that it is a browser. Kcord adds notifications, downloads, links that open
  in your browser, screen sharing, and rest while nobody looks. It also gives the page its own colours (`dress.rs`). Discord's rules don't
  allow changed apps either, so "Look > Discord's own" in the menu leaves the colours as Discord made them. If you switch it on,
  Ctrl+Shift+M and Ctrl+Shift+D mute and deafen you during calls while another program is in front. Reports on what people do are not let
  out. Films in MP4 don't play in it. Its sign-in
  lies in `%LOCALAPPDATA%\Tangerine\User Data\Kcord`, and "Forget this sign-in" in its menu deletes it. If Tangerine ends, Kcord asks for
  the page again by itself (`page.rs`, `pipes.rs`). The next point is about this view too, everything after it about Kcord's own.
- **What it needs:** far more memory than Kcord's own view, because it is a page in a browser. While Tangerine is open it shares the
  browser's engine: Discord's page before the sign-in then cost 245 MB more, instead of 511 MB for an engine of its own. And it saves
  where nobody notices. After nobody has touched it for half a minute it tidies up, also while it can be seen: 362 MB in RAM became
  less than 50 with a test page, which kept drawing. In the background,
  minimised, or behind a game that covers it (`kit/src/sight.rs`), the page draws nothing, and after 20 seconds it throws away what it only keeps
  to be quicker: 442 MB became 341 MB with Discord's page before the sign-in, 163 MB of them in RAM. In a test call without a person no sound was
  lost by that. Next to another window it draws 30 pictures a second instead of as many as the screen shows, which took a third of the processor's
  time, until you point at it or watch something in it. Streams are packed by graphics cards that can do AV1: 6 % of a core instead of 21 % for 1080p at 60.
- It says who it is (`Kcord/1.0`) and does nothing a person wouldn't do by hand. If Discord wants to see that somebody is
  human, that person answers on Discord's own page.
- There is no browser engine in this view. Signing in works with a code that Discord's app on the phone reads (`door.rs`), or with email and
  password on Discord's own page, which Tangerine shows inside the window for that moment and forgets afterwards (`page.rs`). No password
  passes through this program. The key that comes back is kept by Windows (Credential Manager, "Kcord") and only ever goes to discord.com.
  Signing out deletes it.
- `net.rs` talks through Windows' own library, `wire.rs` reads what comes, `line.rs` holds the line, `ask.rs` asks for things, and pictures
  are fetched in the size in which they are shown (`picture.rs`).
- **What it can do.** Messages, answers, reactions, files, pins, threads, mentions and a server's own emoji; friends, requests, blocking,
  notes, groups and statuses; the people of a server; and for those who may, a server's name, invitations, bans, roles, emoji and log
  (`book.rs`). Tabs, eight looks, and Discord's shortcuts.
- **Calls** (`call.rs`, `voice.rs`, `lock.rs`) are encrypted from end to end the way Discord wants it (DAVE), and send no more than the
  bitrate of their channel. Streams, cameras, forums and the controls of stages are missing.
- **Plugins** (`plugins.rs`) are DLLs in `Kcord plugins`, made in Rust with `kcord/plugins/sdk` (start with a copy of
  `kcord/plugins/template`) or in C++ for Akeno, as long as they only use its interface. They are programs by other people that can do
  everything Kcord can and read your messages, so all of them are off until somebody switches them on.
- **Privacy.** It sends no usage reports and has no address to send any to: `net.rs` refuses every host but Discord's, sends no cookies and
  follows no redirects, so pictures from elsewhere only ever come through Discord. Photos and films lose their place, time, camera and
  what cameras hide behind the picture while they go out (`veil.rs`; jpg, png, webp, mp4, mov), and links lose what follows people around.
  Others don't see typing unless the settings say so, and there is "Hide from screen sharing".
  Conversations are never written to the disk. What Discord itself keeps, like messages and the address of the PC, no app can change.
- When Discord ends a sign-in, `kcord problem.txt` in `%LOCALAPPDATA%\ksuite` says with which number and after how long, without any key.
- `KCORD_ICON` is the path of another `.res` file with an icon, for a build of one's own.
- `kcord FILE...` puts files into the message that is being written. Closing the window leaves it running, for notifications;
  its settings can change that, and the menu at your name quits it.
- `python kcord/stage.py 8765` plays a small made-up Discord. A build with `--features rehearse` talks to it when `KCORD_STAGE` is
  `127.0.0.1:8765`; other builds don't know that variable. `kcord --shot LAYOUT W H OUT` draws the window with made-up people.
- The looks, the interface for plugins and the two examples come from Akeno (`kcord/plugins/LICENSE-Akeno`). The rest is written from scratch.

## Guard

Settings > Guard switches it on. It works beside Windows' own virus protection and firewall and changes nothing about them; both
stay on. It is off after installing.

- It looks at every file that is saved, fetched or unpacked, at every program that starts, and at scripts before they run, in
  PowerShell and in whatever else lets Windows check its scripts. What is dangerous is put away: packed so that it cannot start, and brought back with one
  click. What is only odd is told. A program that renames or overwrites one of your files after the other is stopped, and what
  starts to start by itself is told with the name of whoever signed it.
- What counts as dangerous are patterns (YARA, with the `yara-x` library) and the way a program is built, not a list of
  fingerprints. Its own rules (`kscan/rules/own.yar`) are few, and about what goes around among players: programs that take sign-ins
  of Discord, browsers and Roblox or empty wallets, hidden PowerShell, and back doors in Roblox models. "Fetch" adds the free collection of
  [YARA Forge](https://github.com/YARAHQ/yara-forge), straight from GitHub. It does not ship with the suite, and nothing is
  fetched before that. Rules of your own can be added as a file.
- Nothing is ever sent anywhere. There is no account and no cloud, so it also knows less than a virus protection that asks one.
- "Who may go online" is a firewall for programs, off as well: ask for each unknown one, let only chosen ones out, or cut the PC
  off at once. Signed programs may go online from the start, if you leave that on. One that does so within its first tenth of a
  second can fail once.
- "Look inside a file" and "Check for danger" in the right-click menu say what a program can do, who signed it and whom it talks to.
- Everybody on the PC can ask it and make it stricter. Making it less strict takes an administrator.
- It hears of a program when that has just started, and holds it until it was looked at. Stopping it earlier needs a driver that
  Microsoft has signed. Sticks are not watched, because they could not be taken out then, but what starts from them is. And an
  administrator, or a program that has become one, can always end it. It is a second pair of eyes and no reason to open
  everything.

## Worth knowing

- Start begins with Files, Settings, Kcord and Kify and shows what you pin. An update never pins anything. Files are found by walking through the
  folders while you type (`kshell/src/hunt.rs`): no index, nothing that runs in the background, and all of it is forgotten when
  Start closes. Your own folders come first. Hidden folders, Windows itself and what programs can make again are left out.

- `kmusic` (Kify) gives the Spotify that is installed another look, the way Spicetify does, but written from scratch: colours, glass,
  letters, motion, and a picture, GIF or film (MP4, WebM) behind everything. Spotify reads its pages from a package or a folder, so Kify
  unpacks the package, turns the fixed colours in its styles into changeable ones (`relight.rs`) and adds one style sheet and one script
  (`inside`). Nothing runs beside Spotify, and changes show at once. The package is kept in `%LOCALAPPDATA%\ksuite\music`; "Take it out"
  puts everything back as it was, Spicetify's look included. After an update of Spotify, opening it through Kify (`kmusic --play`) puts the
  look on again.
- Kify hides buttons and banners that sell Premium. Songs, signing in and the spoken adverts of free accounts are Spotify's business and stay.
- A look is one small file in `%LOCALAPPDATA%\ksuite\music\looks`. Drop one from somebody else on Kify's window to wear it.
- Plugins in Kify are those of [Spicetify](https://github.com/spicetify/cli) and its [Marketplace](https://github.com/spicetify/marketplace).
  They are not in this source or in the installer: Kify fetches their official releases once, checks their SHA-256 and lets Spicetify
  work on a copy of Spotify's pages (`plugins.rs`). They are programs by other people that can see everything in Spotify, and each has a
  switch. Spotify takes a change over when it starts anew.
- Kify and Spotify are one entry in Start and Alt+Tab. The looks open from the brush in Spotify, next to your picture, and from the one in
  the bar's music card. Spotify's page can start no program, so it asks the bar (`kshell/src/brush.rs`), which listens on this PC only and
  for one address that nobody else knows (`kit/src/door.rs`).
- While Spotify is not in front, the bar has Windows take back the memory it doesn't need (`kshell/src/thrift.rs`): 673 MB became 93 MB here.
- The Soundboard needs no driver from anyone else. `kmic` is a sound effect (an APO) that Windows' own sound engine loads. The installer
  copies it to `C:\Program Files\K Suite`, tells Windows about it and allows effects that Microsoft has not signed
  (`DisableProtectedAudioDG`, the same as Equalizer APO). Going live the first time puts it behind the effects that the microphone has,
  which takes no administrator. What was there is kept in `%LOCALAPPDATA%\ksuite\microphones before.txt`.
- Where Equalizer APO already looks after the microphone, the Soundboard goes through that instead: it adds one line,
  `Include: ksound.txt`, to the end of its `config.txt` and keeps a copy of the file from before in
  `%LOCALAPPDATA%\ksuite\equalizer config before.txt`.
- `ksound --detach` puts every microphone back as it was, either way.
- While the Soundboard is open, Spotify is heard through it: Spotify's own volume in Windows goes down to
  nothing and the changed version plays instead. "Hear it with your changes" in the menu under Spotify
  turns that off. The volume comes back on closing, and a small second `ksound --guard` process gives it
  back if the Soundboard crashes or is ended.
- The plugin passes the microphone through bit for bit while the Soundboard is closed or not live, and
  goes back to that five seconds after the app is gone, even if it crashed.
- `cargo test -p ksound real_microphone -- --ignored` plays a tone into the real microphone and listens for it.
- If Spotify redesigns its pages, a look can go wrong in places until `kmusic\src\inside` follows. "As Spotify made it" under Colours
  leaves the colours alone.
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
- The bar shows the battery of a laptop (`kshell/src/battery.rs`), red from 20% on. Where nothing else warns, it does at 20% and at 7%.
  Parts that the bar got later are put into an older `settings.txt` once (`kshell/src/parts.rs`), so one that is taken out stays out.
- The lock in the bar is Mullvad: closed while connected, faint and open while not, red while Mullvad blocks
  the internet. A click connects or disconnects, a right-click opens Mullvad's window. It only asks Mullvad
  when the network changes. Remove the word `mullvad` from `settings.txt` to hide it.
- Settings covers what people change most, with a page "Tools" for what used to be in the Control Panel and its consoles: devices and
  drivers, disks, services, tasks, events, accounts, variables, Windows' features, restore points, network cards, VPN, power plans,
  visual effects, colours of the screen, the firewall, characters of one's own, mouse pointers, saved passwords, certificates, controllers, databases, shared components, drives in the network, a check
  of all drivers and a stick that starts a broken PC (`pages/tools/rescue.rs`). Printers are under Devices, the hotspot under
  Network, PIN, fingerprint and face under Account. When another program opens Windows' Settings, the bar hides that window
  and shows ours at the same page (`kshell/src/usurp.rs`). A new resolution or refresh rate goes back by itself after
  12 seconds without a "Keep".
- `cargo test -p ksettings set_again -- --ignored` gives Windows the values it already has. The bar starts
  afresh during it, as it does whenever a screen changes.
- The pictures in the Control Panel are Windows' own. `kit::art` reads them from the PC and gives them the highlight colour, so none of
  them ships with the suite. Which one belongs to which item stands in `kit/src/panel.rs`; a Windows without it shows a sign.
- Every colour comes from `kit::theme`, which knows a light and a dark value for each; never write a white or black into
  a view, unless it stays white in both (`theme::WHITE`, on the highlight colour). `mode` in `settings.txt` decides.
  `settings::change` tells all open windows of the suite, the bar does the same when it starts. Windows' own menus turn
  dark through two functions of `uxtheme.dll` that only have numbers. Spotify shows its own black look in dark mode.
- Animations keep the beat of the screen the window is on (`kit::pace`). `DwmFlush` would wake for every screen,
  which next to a second one with another refresh rate means uneven steps and frames nobody sees.
- Start shows no blank icons: a game of Steam gets the cover Steam keeps of it, whatever else has none its first letter
  (`kshell/src/tile.rs`), and icons that only exist in small are not left in the middle of Windows' empty frame.
- The bar, Start and Alt+Tab share one thread, so nothing slow may run there: the look at the wallpaper that
  picks dark or light ink has a thread of its own, and Windows reports volume changes instead of being asked.
- Settings > Look > "Leave out Explorer" (`kshell --desktop on|off`) does without `explorer.exe` altogether, see below. Off after installing.
- Otherwise `explorer.exe` keeps running: it still draws the desktop and hosts the tray and notifications. When it ends, the
  desktop goes black, so the bar starts it again within a second (`kshell/src/explorer.rs`). Windows only does that
  for the Explorer it started at sign-in. After a proper close, as installers do it, the bar waits 20 seconds.
- Task Manager, Settings and Files minimise into their button in the bar and grow, shrink, open and close as on a Mac; hold
  Shift for slow motion. `kit::act` plans the movement and `kit::ghost` lets Windows' compositor bend a picture of the
  window, without a graphics driver. `win.lively(button)` turns it on for a window. The bar writes where its
  buttons are on its own window (`SetPropW`). It follows Windows' "Animation effects" switch.
- No folder opens in an Explorer window any more. Folders, drives, Win+E and the Recycle Bin are sent to Files in the
  registry; what still starts `explorer.exe` itself is made invisible while its window appears, and closed once Files
  shows the same place (`kshell/src/adopt.rs`). The Control Panel becomes ours in the same way. Only the inside of zip files keeps
  Explorer's window.
- Programs that save or open a file get Files too: `kpick.dll` stands in for Windows' two dialog objects, for this user
  only, and starts `kfiles --pick`. Older programs, and those that were open before the suite was installed, still make
  Windows' own window; the bar keeps that one invisible, shows Files and hands the choice to it (`kshell/src/dialogs.rs`). The
  same goes for "Browse For Folder".
- None of that may ever end in nothing at all. `kpick.dll` falls back to Windows' own window if Files is missing, breaks down or shows
  no window within a few seconds. Folders and drives that do not answer are not waited for (`kit::in_time`).
- What Windows starts for other programs follows when a file of the suite disappears or comes back: the bar watches its folder
  (`kshell/src/losses.rs`) and gives back what leads to a missing file, as Windows would not fall back to its own by itself.
- If virus protection takes the bar away, the desktop gives everything back to Explorer, at the next sign-in too, and says so
  (`kfiles/src/windows/alone.rs`). Where Explorer was the desktop all along, the watcher (`give_way` in `ksetup/src/machine.rs`) starts the
  same program, and its taskbar stops hiding. Nothing of the suite is ever put back by force.
- What happens when a drive, a disc or a phone is plugged in is decided in `kshell/src/arrivals.rs` on our own desktop, by the choices
  that Windows keeps for AutoPlay.
- `kfiles --with FILE` asks what opens a file, and `kfiles --for .ENDING` what opens all of a kind (`kfiles/src/chooser.rs`). "Always" is only offered where nobody has chosen a
  program yet: Windows guards such a choice, and the suite leaves it alone. Its own page for that
  opens instead, and the bar does not replace it then (`usurp::open_theirs`).
- `ksettings --file PATH…` is the window with the properties of files, which Files opens. Other programs still get Windows' own, as that
  one runs inside of them.
- Without Explorer nobody tells Windows' screen capture which screens and windows there are. Our desktop does (`kfiles/src/windows/screens.rs`).
  Windows' window stays for programs that run as administrator and those that add controls of their own to it.
  `replace explorer = no` gives it back everywhere. `cargo run -p kpick --example who` shows whose window comes.
- The lock and sign-in screens belong to Windows, and replacing them would mean handling passwords. The bar only gives
  them a picture: the wallpaper, softened and darkened until white letters can be read on it (`kshell/src/lock.rs`,
  again whenever the wallpaper changes, `lock screen = no` stops it). `ksetup --signin on` takes the clutter off.
- `ksnip` runs only while it is in use. Pictures go to `Pictures\Screenshots`, films to `Videos\Screen Recordings`, and both to the
  clipboard; Settings > Mouse & keys changes that. A film can be shortened or made into a GIF in its card. Hiding something in a picture
  replaces it with coarse squares that are shifted at random, so it can't be worked out again, and shortening a film leaves nothing of the
  cut parts in the file.
- Windows' processor time counters are far off on some PCs; everything here counts processor cycles.
- An update of Windows can put fresh files of its Start menu, search and notifications in place. The task "K Suite" bans them
  again at the next sign-in. Task Manager and Notepad are redirected by name, which updates leave alone.
- The programs are not signed, so Windows' SmartScreen warns about the installer until enough people have used it.


## Without Explorer

- `kshell --shell` is the guardian (`kshell/src/host`): 2 MB that stand where Explorer's taskbar stood. It keeps the list of icons
  that programs put into the tray, hands out the edges of the screens to bars, tells them when a game fills a screen, starts
  what is meant to start with Windows, and brings the bar and the desktop back when one of them ends. The bar does the same for it.
- `kfiles --desktop` is the desktop (`kfiles/src/windows/board.rs` for the icons, `ground.rs` for the wallpaper): about 10 MB. Windows
  takes its window for the desktop, so minimised windows go away properly and moving wallpapers find their place behind the icons.
  `--learn-desktop` copies size and places of the icons from Explorer before the change; they lie in `desktop.txt`.
- The sign-in starts the guardian through `Shell` below `HKEY_CURRENT_USER\...\Winlogon`, for this user only. If the program is
  gone, Windows starts Explorer. If the guardian cannot keep the rest alive, it takes the entry back and starts Explorer itself.
- `kshell --insert emoji|clips` are the panels for Win+. and Win+V (`kshell/src/insert`). What was copied comes from Windows' own
  history, which leaves out what password managers mark as secret. The names of the emoji are those of the Unicode standard.
- Desktops (`kshell/src/spaces.rs`), windows that snap when they are dragged (`kshell/src/snap`), backgrounds that change
  (`kit/src/slides.rs`) and phones in Files (`kfiles/src/windows/phone.rs`) are Explorer's as well, so they are ours here. Windows of
  programs that run as administrator are on every desktop.
- What does not work without Explorer: apps from the Store that Windows shows in a frame of its own, such as the Store
  and Windows Security. Their frame needs a right that only programs of Microsoft get. Ordinary programs and newer apps are fine.
  Links to the Store lead to Get meanwhile, which names what the link was for and opens its page in the browser (`kget/src/windows/store.rs`).
- Images of discs and drives (`.iso`, `.img`, `.vhd`, `.vhdx`) are attached by Files (`kfiles/src/windows/attach.rs`), as Explorer does it
  otherwise. "Eject" takes them out again. Windows wants an administrator for those of drives.
- Email addresses, phone numbers and calendar links that no program opens lead to a window of Files that helps (`kit/src/address.rs`),
  instead of one that only knows the Store. It goes out of the way once a program for them is installed.

## Licence

K Suite is free and open source under the MIT licence (`LICENSE`). Two parts by others keep their own:

- `tangerine/shield/scripts.txt` holds the helper scripts of [uBlock Origin](https://github.com/gorhill/uBlock) by Raymond Hill
  and contributors, under the GPL 3.0 (`tangerine/shield/LICENCE.txt`). Whoever passes on Tangerine with them follows that licence.
- `engine/console` holds two files of Microsoft's [Windows Terminal](https://github.com/microsoft/terminal), under the MIT licence.

The installer brings `Licences.txt` with the licences of every library in it, and those of Chromium and its framework.

K Suite is not made or endorsed by Microsoft, Google, Spotify, Mullvad or Wallpaper Engine, whose names belong to them.
