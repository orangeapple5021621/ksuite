//! What of ours does the work of a program, a page or a console of Windows.

#[derive(Debug, PartialEq)]
pub enum Way {
    /// A page of Settings.
    Page(&'static str),
    /// Another program of the suite, and what it is told.
    Program(&'static str, Vec<String>),
    /// Only Windows' own does this.
    Original,
}

const CONTROL: &str = "kcontrol.exe";

/// Files of Windows, and Settings' page for them.
const PAGES: &[(&str, &[&str])] = &[
    ("about", &["msinfo32.exe", "dxdiag.exe", "winver.exe", "systempropertiescomputername.exe", "systempropertieshardware.exe"]),
    ("adapters", &["ncpa.cpl"]),
    ("apps", &["appwiz.cpl", "computerdefaults.exe"]),
    ("care", &["wscui.cpl"]),
    ("certificates", &["certmgr.msc", "certlm.msc"]),
    ("checks", &["sigverif.exe"]),
    ("calibrate", &["dccw.exe"]),
    ("backups", &["filehistory.exe", "sdclt.exe"]),
    ("controllers", &["joy.cpl"]),
    ("devices", &["bthprops.cpl", "irprops.cpl", "printmanagement.msc", "devicepairingwizard.exe"]),
    ("disks", &["diskmgmt.msc", "dfrgui.exe"]),
    ("display", &["desk.cpl", "colorcpl.exe", "dpiscaling.exe"]),
    ("distant", &["iscsicpl.exe", "iscsicpl.cpl"]),
    ("drawn", &["eudcedit.exe"]),
    ("drivers", &["devmgmt.msc", "hdwwiz.cpl", "hdwwiz.exe"]),
    ("effects", &["systempropertiesperformance.exe", "cttune.exe"]),
    ("encryption", &["tpm.msc", "bitlockerwizard.exe", "bitlockerwizardelev.exe", "rekeywiz.exe"]),
    ("events", &["eventvwr.exe", "eventvwr.msc"]),
    ("features", &["optionalfeatures.exe"]),
    ("firewall", &["wf.msc", "firewall.cpl"]),
    ("mobile", &["mblctr.exe", "presentationsettings.exe"]),
    ("mouse", &["main.cpl"]),
    ("internet", &["inetcpl.cpl"]),
    ("parts", &["dcomcnfg.exe", "comexp.msc"]),
    ("people", &["lusrmgr.msc", "netplwiz.exe"]),
    ("phone", &["telephon.cpl"]),
    ("power", &["powercfg.cpl"]),
    ("registry", &["regedt32.exe"]),
    ("repairs", &["msdt.exe", "mdsched.exe", "recoverydrive.exe", "recdisc.exe", "wmimgmt.msc"]),
    ("policies", &["gpedit.msc", "rsop.msc"]),
    ("rules", &["secpol.msc"]),
    ("secrets", &["credwiz.exe"]),
    ("services", &["services.msc"]),
    ("shares", &["fsmgmt.msc", "shrpubw.exe"]),
    ("sound", &["sndvol.exe"]),
    ("sounds", &["mmsys.cpl"]),
    ("sources", &["odbcad32.exe"]),
    ("storage", &["cleanmgr.exe"]),
    ("system", &["sysdm.cpl", "rstrui.exe", "msconfig.exe", "useraccountcontrolsettings.exe", "systempropertiesadvanced.exe", "systempropertiesprotection.exe", "systempropertiesremote.exe", "systempropertiesdataexecutionprevention.exe"]),
    ("speech", &["sapi.cpl"]),
    ("tasks", &["taskschd.msc"]),
    ("time", &["timedate.cpl", "intl.cpl"]),
    ("tools", &["compmgmt.msc", "compmgmtlauncher.exe"]),
    ("touch", &["tabletpc.cpl"]),
];

/// Those that need more than a page.
const OTHERS: [&str; 15] = ["mstsc.exe", "msra.exe", "calc.exe", "charmap.exe", "control.exe", "fontview.exe", "taskmgr.exe", "resmon.exe", "perfmon.exe", "perfmon.msc", "notepad.exe", "hh.exe", "wfs.exe", "wiaacmgr.exe", "write.exe"];

/// Every file of Windows whose work is done by ours.
pub fn files() -> impl Iterator<Item = &'static str> {
    PAGES.iter().flat_map(|(_, files)| *files).copied().chain(OTHERS)
}

/// What `control.exe` calls its pages, without the "Microsoft." in front of the long names.
const PANELS: &[(&str, &[&str])] = &[
    ("about", &["system", "recovery"]),
    ("access", &["easeofaccesscenter"]),
    ("account", &["useraccounts", "userpasswords"]),
    ("adapters", &["netconnections"]),
    ("apps", &["programsandfeatures", "defaultprograms"]),
    ("controllers", &["gamecontrollers"]),
    ("distant", &["iscsiinitiator"]),
    ("devices", &["devicesandprinters", "printers", "scannersandcameras", "bluetoothdevices"]),
    ("backups", &["filehistory", "backupandrestorecenter", "backupandrestore"]),
    ("care", &["actioncenter", "securityandmaintenance"]),
    ("display", &["display", "colormanagement"]),
    ("drivers", &["devicemanager"]),
    ("encryption", &["bitlockerdriveencryption"]),
    ("firewall", &["windowsfirewall"]),
    ("folders", &["folderoptions", "folders"]),
    ("indexing", &["indexingoptions"]),
    ("internet", &["internetoptions"]),
    ("look", &["personalization", "desktop", "color", "fonts", "taskbar", "taskbarandstartmenu"]),
    ("mobile", &["mobilitycenter", "windowsmobilitycenter"]),
    ("mouse", &["mouse", "keyboard"]),
    ("network", &["networkandsharingcenter"]),
    ("notifications", &["notificationareaicons"]),
    ("people", &["userpasswords2"]),
    ("paneltools", &["administrativetools", "admintools"]),
    ("phone", &["phoneandmodem", "phoneandmodemoptions", "telephony"]),
    ("plugged", &["autoplay"]),
    ("pools", &["storagespaces"]),
    ("power", &["poweroptions"]),
    ("protection", &["windowsdefender"]),
    ("remote", &["remoteappanddesktopconnections"]),
    ("repairs", &["troubleshooting"]),
    ("secrets", &["credentialmanager"]),
    ("shares", &["homegroup"]),
    ("sounds", &["sound"]),
    ("speech", &["speechrecognition", "texttospeech"]),
    ("sync", &["synccenter"]),
    ("tasks", &["schedtasks"]),
    ("time", &["dateandtime", "date/time", "regionandlanguage", "region", "language", "international"]),
    ("touch", &["tabletpcsettings", "penandtouch"]),
    ("updates", &["windowsupdate"]),
];

/// These also work without a window, if they are told what to do.
const TALKATIVE: [&str; 4] = ["cleanmgr.exe", "dxdiag.exe", "msinfo32.exe", "rstrui.exe"];

/// `program` is the file that was started or opened, and `words` what came with it.
pub fn lead(program: &str, words: &[String]) -> Way {
    let first = words.first().map(|word| word.to_lowercase()).unwrap_or_default();
    match name(program).as_str() {
        "control.exe" => panel(&first, words.get(1)),
        "taskmgr.exe" | "resmon.exe" | "perfmon.exe" | "perfmon.msc" => Way::Program("ktask.exe", Vec::new()),
        "notepad.exe" => Way::Program("knote.exe", words.into()),
        "write.exe" => Way::Program("kwrite.exe", words.into()),
        "calc.exe" => Way::Program("kcalc.exe", Vec::new()),
        // Taking a help file apart is for those who write some.
        "hh.exe" if !first.starts_with("-decompile") => Way::Program("kread.exe", words.into()),
        // The second one comes when somebody presses the button of a scanner.
        "wfs.exe" | "wiaacmgr.exe" => Way::Program("kpage.exe", Vec::new()),
        // Watching somebody else's desktop, and moving old settings, are for whoever looks after a company's PCs.
        "mstsc.exe" if !["/shadow", "/migrate", "/edit", "/l", "/?"].iter().any(|word| first.starts_with(word)) => Way::Program("kremote.exe", words.into()),
        // The rest is for companies, and for invitations of the old kind.
        "msra.exe" if ["", "/novice", "/expert"].contains(&first.as_str()) => Way::Program("khelp.exe", words.into()),
        // With `/p` it prints.
        "fontview.exe" if words.len() == 1 && !first.starts_with('/') => Way::Program("kfont.exe", words.into()),
        "charmap.exe" => Way::Program("kshell.exe", vec!["--insert".into(), "symbols".into()]),
        "presentationsettings.exe" if ["/start", "/stop"].contains(&first.as_str()) => Way::Program("kshell.exe", vec!["--talk".into(), if first == "/start" { "on" } else { "off" }.into()]),
        name if TALKATIVE.contains(&name) && first.starts_with(['/', '-']) => Way::Original,
        name => page(PAGES, name),
    }
}

/// `sysdm.cpl,,3` asks for a tab of that page, and programs may leave out their ending.
fn name(program: &str) -> String {
    let file = program.split(',').next().unwrap_or_default().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    if file.contains('.') { file } else { file + ".exe" }
}

fn page(pages: &[(&'static str, &[&str])], name: &str) -> Way {
    pages.iter().find(|(_, names)| names.contains(&name)).map_or(Way::Original, |(page, _)| Way::Page(page))
}

fn panel(first: &str, second: Option<&String>) -> Way {
    let way = match first {
        "" | "/page" => return Way::Program(CONTROL, Vec::new()),
        "/name" => {
            let name = second.map(|name| name.to_lowercase()).unwrap_or_default();
            page(PANELS, name.trim_start_matches("microsoft."))
        }
        file if file.contains(".cpl") => page(PAGES, &name(file)),
        name => page(PANELS, name),
    };
    match way {
        Way::Page(page) => Way::Program(CONTROL, vec![page.into()]),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(program: &str, words: &[&str]) -> Way {
        lead(program, &words.iter().map(|word| word.to_string()).collect::<Vec<_>>())
    }

    fn item(page: &str) -> Way {
        Way::Program(CONTROL, vec![page.into()])
    }

    #[test]
    fn old_names_lead_to_our_pages() {
        assert_eq!(go(r"C:\Windows\System32\SndVol.exe", &["-f", "123"]), Way::Page("sound"));
        assert_eq!(go(r"C:\Windows\System32\devmgmt.msc", &[]), Way::Page("drivers"));
        assert_eq!(go("sysdm.cpl,,3", &[]), Way::Page("system"));
        assert_eq!(go(r"C:\Windows\System32\gpedit.msc", &[]), Way::Page("policies"));
        assert_eq!(go("control.exe", &[]), Way::Program(CONTROL, Vec::new()));
        assert_eq!(go("control", &["mmsys.cpl,,1"]), item("sounds"));
        assert_eq!(go("control", &["/name", "Microsoft.PowerOptions"]), item("power"));
        assert_eq!(go("control", &["/name", "Microsoft.PhoneAndModem"]), item("phone"));
        assert_eq!(go("control", &["Printers"]), item("devices"));
        assert_eq!(go(r"C:\Windows\System32\inetcpl.cpl", &[]), Way::Page("internet"));
        assert_eq!(go("calc", &[]), Way::Program("kcalc.exe", Vec::new()));
        assert_eq!(go(r"C:\Windows\System32\comexp.msc", &[]), Way::Page("parts"));
        assert_eq!(go("sigverif", &[]), Way::Page("checks"));
        assert_eq!(go("control", &["/name", "Microsoft.MobilityCenter"]), item("mobile"));
        assert_eq!(go("PresentationSettings.exe", &["/start"]), Way::Program("kshell.exe", vec!["--talk".into(), "on".into()]));
        assert_eq!(go("PresentationSettings.exe", &[]), Way::Page("mobile"));
        assert_eq!(go("fontview.exe", &[r"C:\a b.ttf"]), Way::Program("kfont.exe", vec![r"C:\a b.ttf".into()]));
        assert_eq!(go("mstsc", &["/v:office"]), Way::Program("kremote.exe", vec!["/v:office".into()]));
        assert_eq!(go("mstsc.exe", &["/shadow:2"]), Way::Original);
        assert_eq!(go("msra", &["/novice"]), Way::Program("khelp.exe", vec!["/novice".into()]));
        assert_eq!(go("msra.exe", &["/offerra", "office"]), Way::Original);
        assert_eq!(go("fontview.exe", &["/p", r"C:\a b.ttf"]), Way::Original);
        assert_eq!(go("wiaacmgr.exe", &["-Embedding"]), Way::Program("kpage.exe", Vec::new()));
        assert_eq!((go("hh", &["a.chm"]), go("hh", &["-decompile", "b", "a.chm"])), (Way::Program("kread.exe", vec!["a.chm".into()]), Way::Original));
        assert_eq!(go("write", &["/p", "a.rtf"]), Way::Program("kwrite.exe", vec!["/p".into(), "a.rtf".into()]));
        assert_eq!(go("notepad.exe", &[r"C:\a b.txt"]), Way::Program("knote.exe", vec![r"C:\a b.txt".into()]));
    }

    #[test]
    fn the_firewall_is_found_by_its_old_names() {
        let wall = Way::Page("firewall");
        assert_eq!(go("control", &["firewall.cpl"]), item("firewall"));
        assert_eq!(go("control", &["/name", "Microsoft.WindowsFirewall"]), item("firewall"));
        assert_eq!(go(r"C:\Windows\System32\firewall.cpl", &[]), wall);
        assert_eq!(go(r"C:\Windows\System32\wf.msc", &[]), wall);
    }

    #[test]
    fn what_only_windows_can_do_stays_with_it() {
        assert_eq!(go("cleanmgr.exe", &["/autoclean", "/d", "C:"]), Way::Original);
        assert_eq!(go("cleanmgr.exe", &[]), Way::Page("storage"));
        assert_eq!(go("dxdiag.exe", &["/t", "about.txt"]), Way::Original);
        assert_eq!(go("control", &["/name", "Microsoft.WorkFolders"]), Way::Original);
    }

    /// Some windows share the name of a program that Windows cannot live without, and some programs also run
    /// on the sign-in screen, where another one in their place would be a way in without a password.
    #[test]
    fn nothing_that_windows_needs_is_listed() {
        // The last one is a command that writes its answer into the console, which a stand-in without one cannot.
        const NEEDED: [&str; 9] = ["services.exe", "mmc.exe", "explorer.exe", "powercfg.exe", "rundll32.exe", "userinit.exe", "winlogon.exe", "cmd.exe", "verifier.exe"];
        const SIGN_IN: [&str; 14] = [
            "atbroker.exe", "consent.exe", "credentialenrollmentmanager.exe", "credentialuibroker.exe", "displayswitch.exe", "easeofaccessdialog.exe",
            "lockapphost.exe", "logonui.exe", "magnify.exe", "narrator.exe", "osk.exe", "rasphone.exe", "sethc.exe", "utilman.exe",
        ];
        for file in NEEDED.into_iter().chain(SIGN_IN) {
            assert!(!files().any(|listed| listed == file), "{file}");
        }
        assert!(files().all(|file| [".exe", ".cpl", ".msc"].iter().any(|ending| file.ends_with(ending)) && file == file.to_lowercase()));
    }

    #[test]
    fn no_name_is_listed_twice() {
        let panels = PANELS.iter().flat_map(|(_, names)| *names).copied();
        for mut names in [files().collect::<Vec<_>>(), panels.collect()] {
            let count = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), count);
        }
    }
}
