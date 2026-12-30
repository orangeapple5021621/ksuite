//! Turns off what Windows does for Microsoft and not for the user: reports, advertising, suggestions and
//! work in the background. Updates, virus protection, the firewall and everything else that keeps the PC
//! safe stay exactly as they are.

use crate::change::{lines, number, text, Change};
use kit::registry::{string, subkeys, MACHINE as COMPUTER};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

const POLICIES: &str = r"SOFTWARE\Policies\Microsoft\Windows";
const USER: &str = r"Software\Microsoft\Windows\CurrentVersion";
const GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const CONTROL: &str = r"SYSTEM\CurrentControlSet\Control";
const DISABLED: u32 = 4;

/// Switches in `POLICIES`.
const MACHINE: [(&str, &str, u32); 28] = [
    ("DataCollection", "AllowTelemetry", 0),
    ("DataCollection", "DoNotShowFeedbackNotifications", 1),
    ("DataCollection", "DisableOneSettingsDownloads", 1),
    ("DataCollection", "LimitDiagnosticLogCollection", 1),
    ("DataCollection", "LimitDumpCollection", 1),
    ("DataCollection", "AllowDeviceNameInTelemetry", 0),
    ("AdvertisingInfo", "DisabledByGroupPolicy", 1),
    ("AppCompat", "AITEnable", 0),
    ("AppCompat", "DisableInventory", 1),
    ("Windows Error Reporting", "Disabled", 1),
    ("System", "EnableActivityFeed", 0),
    ("System", "PublishUserActivities", 0),
    ("System", "UploadUserActivities", 0),
    ("Messaging", "AllowMessageSync", 0),
    ("TabletPC", "PreventHandwritingDataSharing", 1),
    ("HandwritingErrorReports", "PreventHandwritingErrorReports", 1),
    ("CloudContent", "DisableTailoredExperiencesWithDiagnosticData", 1),
    ("CloudContent", "DisableWindowsConsumerFeatures", 1),
    ("CloudContent", "DisableSoftLanding", 1),
    ("CloudContent", "DisableConsumerAccountStateContent", 1),
    ("WindowsCopilot", "TurnOffWindowsCopilot", 1),
    ("WindowsAI", "DisableAIDataAnalysis", 1),
    ("WindowsAI", "AllowRecallEnablement", 0),
    ("Windows Search", "AllowCortana", 0),
    ("Windows Search", "DisableWebSearch", 1),
    // Updates come from Microsoft and are not passed on to strangers.
    ("DeliveryOptimization", "DODownloadMode", 0),
    ("WindowsUpdate\\AU", "NoAutoRebootWithLoggedOnUsers", 1),
    // Apps from the Store rest while they are closed, except for those below.
    ("AppPrivacy", "LetAppsRunInBackground", 2),
];

/// Closed apps that still have to be heard: alarms and messages.
const HEARD: [&str; 3] = ["Microsoft.WindowsAlarms_8wekyb3d8bbwe", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm"];

/// Values elsewhere on the machine.
const ELSEWHERE: [(&str, &str, u32); 14] = [
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "AllowTelemetry", 0),
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "MaxTelemetryAllowed", 0),
    (r"SOFTWARE\Policies\Microsoft\SQMClient\Windows", "CEIPEnable", 0),
    (r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0),
    (r"SOFTWARE\Policies\Microsoft\Speech", "AllowSpeechModelUpdate", 0),
    (r"SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1),
    (r"SOFTWARE\Policies\Microsoft\MRT", "DontReportInfectionInformation", 1),
    // Asks the whole network for a name that nobody knows, which anyone there may answer.
    (r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient", "EnableMulticast", 0),
    // Nothing on a stick or a disc starts by itself.
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "NoDriveTypeAutoRun", 255),
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", "NoAutorun", 1),
    // Games come first: less time is held back for other programs, and their network is not slowed down.
    (GAMES, "SystemResponsiveness", 10),
    (GAMES, "NetworkThrottlingIndex", u32::MAX),
    (r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games", "GPU Priority", 8),
    (r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games", "Priority", 6),
];

/// Values of the user, below `USER`.
const OWN: [(&str, &str, u32); 36] = [
    // Start-up programs, the bar among them, otherwise wait until Windows has nothing else to do.
    (r"Explorer\Serialize", "StartupDelayInMSec", 0),
    (r"Explorer\Serialize", "WaitforIdleState", 0),
    ("AdvertisingInfo", "Enabled", 0),
    ("Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0),
    ("Diagnostics\\DiagTrack", "ShowedToastAtLevel", 1),
    ("UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
    ("GameDVR", "AppCaptureEnabled", 0),
    ("Search", "BingSearchEnabled", 0),
    ("Search", "CortanaConsent", 0),
    ("Explorer\\Advanced", "Start_TrackProgs", 0),
    ("Explorer\\Advanced", "Start_IrisRecommendations", 0),
    ("Explorer\\Advanced", "Start_AccountNotifications", 0),
    ("Explorer\\Advanced", "ShowSyncProviderNotifications", 0),
    ("Explorer\\Advanced", "ShowCopilotButton", 0),
    ("ContentDeliveryManager", "ContentDeliveryAllowed", 0),
    ("ContentDeliveryManager", "FeatureManagementEnabled", 0),
    ("ContentDeliveryManager", "OemPreInstalledAppsEnabled", 0),
    ("ContentDeliveryManager", "PreInstalledAppsEnabled", 0),
    ("ContentDeliveryManager", "PreInstalledAppsEverEnabled", 0),
    ("ContentDeliveryManager", "SilentInstalledAppsEnabled", 0),
    ("ContentDeliveryManager", "SoftLandingEnabled", 0),
    ("ContentDeliveryManager", "SystemPaneSuggestionsEnabled", 0),
    ("ContentDeliveryManager", "RotatingLockScreenOverlayEnabled", 0),
    ("ContentDeliveryManager", "SubscribedContentEnabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-310093Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-314559Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-314563Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-338387Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-338388Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-338389Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-338393Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-353694Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-353696Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-353698Enabled", 0),
    ("ContentDeliveryManager", "SubscribedContent-88000326Enabled", 0),
    ("SystemSettings\\AccountNotifications", "EnableAccountNotifications", 0),
];

/// Values of the user elsewhere.
const OWN_ELSEWHERE: [(&str, &str, u32); 11] = [
    (r"System\GameConfigStore", "GameDVR_Enabled", 0),
    (r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1),
    (r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1),
    (r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0),
    (r"Software\Microsoft\Personalization\Settings", "AcceptedPrivacyPolicy", 0),
    (r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted", 0),
    (r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0),
    (r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
    (r"Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1),
    (r"Software\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1),
    (r"Software\Policies\Microsoft\Windows\CloudContent", "DisableTailoredExperiencesWithDiagnosticData", 1),
];

/// Reports, demo mode, offline maps, the store of Microsoft's old Mail and People apps, the list of what is
/// installed, watching for problems to report, what Windows does with AI, following files that were moved, paying with a phone's chip,
/// and the search index, which Start and Files do without.
const SERVICES: [&str; 22] = [
    "DiagTrack",
    "dmwappushservice",
    "diagnosticshub.standardcollector.service",
    "WerSvc",
    "wercplsupport",
    "InventorySvc",
    "PcaSvc",
    "DPS",
    "WdiServiceHost",
    "WdiSystemHost",
    "whesvc",
    "WSAIFabricSvc",
    "TrkWks",
    "SEMgrSvc",
    "RetailDemo",
    "MapsBroker",
    "OneSyncSvc",
    "PimIndexMaintenanceSvc",
    "MessagingService",
    "UnistoreSvc",
    "UserDataSvc",
    "WSearch",
];

/// Counting what goes over a phone network, and its text messages: for PCs that are carried around.
const MOBILE: [&str; 2] = ["DusmSvc", "SmsRouter"];

/// Records of every start of Windows that nobody reads.
const TRACES: [&str; 9] = [
    "Diagtrack-Listener",
    "AutoLogger-Diagtrack-Listener",
    "Microsoft-Windows-Rdp-Graphics-RdpIdd-Trace",
    "LwtNetLog",
    "WiFiSession",
    "WiFiDriverIHVSession",
    "iclsClient",
    "iclsProxy",
    "PlatformLicenseManagerService",
];

/// Not among them, however it looks: `PI\Secure-Boot-Update` keeps the PC's start safe.
const TASKS: [&str; 45] = [
    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser Exp",
    r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
    r"\Microsoft\Windows\Application Experience\StartupAppTask",
    r"\Microsoft\Windows\Application Experience\PcaPatchDbTask",
    // Copies the list of apps to Microsoft, and installs what somebody picks on their website.
    r"\Microsoft\Windows\AppListBackup\Backup",
    r"\Microsoft\Windows\AppListBackup\BackupNonMaintenance",
    r"\Microsoft\Windows\CloudRestore\Backup",
    r"\Microsoft\Windows\CloudRestore\Restore",
    r"\Microsoft\Windows\PushToInstall\LoginCheck",
    r"\Microsoft\Windows\PushToInstall\Registration",
    r"\Microsoft\Windows\Shell\ThemesSyncedImageDownload",
    r"\Microsoft\Windows\Autochk\Proxy",
    r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
    r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
    r"\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector",
    r"\Microsoft\Windows\Feedback\Siuf\DmClient",
    r"\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload",
    r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataFlushing",
    r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataReporting",
    r"\Microsoft\Windows\Maps\MapsToastTask",
    r"\Microsoft\Windows\Maps\MapsUpdateTask",
    r"\Microsoft\Windows\Windows Error Reporting\QueueReporting",
    r"\Microsoft\Windows\Application Experience\MareBackup",
    r"\Microsoft\Windows\Application Experience\PcaWallpaperAppDetect",
    r"\Microsoft\Windows\Device Information\Device",
    r"\Microsoft\Windows\Device Information\Device User",
    r"\Microsoft\Windows\Diagnosis\RecommendedTroubleshootingScanner",
    r"\Microsoft\Windows\Diagnosis\Scheduled",
    r"\Microsoft\Windows\Diagnosis\UnexpectedCodepath",
    r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataReceiver",
    r"\Microsoft\Windows\Flighting\FeatureConfig\BootstrapUsageDataReporting",
    r"\Microsoft\Windows\Location\Notifications",
    r"\Microsoft\Windows\Location\WindowsActionDialog",
    r"\Microsoft\Windows\Maintenance\WinSAT",
    r"\Microsoft\Windows\NetTrace\GatherNetworkInfo",
    r"\Microsoft\Windows\PI\Sqm-Tasks",
    r"\Microsoft\Windows\Power Efficiency Diagnostics\AnalyzeSystem",
    r"\Microsoft\Windows\RetailDemo\CleanupOfflineContent",
    r"\Microsoft\Windows\Speech\SpeechModelDownloadTask",
    r"\Microsoft\Windows\WDI\ResolutionHost",
    r"\Microsoft\Windows\Windows Media Sharing\UpdateLibrary",
    r"\Intel\Intel Telemetry 3",
    r"\USER_ESRV_SVC_QUEENCREEK",
    r"\GoogleUserPEH\RunPlatformExperienceHelper_Metrics",
];

/// Parts of Windows that it calls its own and does not offer to uninstall: advertising, the bar of people,
/// phone calls, the browser for exams, the screen of shop displays, the tools of the first Edge, and the
/// question whether to pin something to a Start menu that is gone. Signing in, safety and what helps people
/// to use the PC are not among them.
pub const SYSTEM_APPS: [&str; 7] = [
    "Microsoft.Windows.ContentDeliveryManager",
    "Microsoft.Windows.PeopleExperienceHost",
    "Microsoft.Windows.CallingShellApp",
    "Microsoft.Windows.SecureAssessmentBrowser",
    "Microsoft.Windows.AssignedAccessLockApp",
    "Microsoft.MicrosoftEdgeDevToolsClient",
    "Microsoft.Windows.PinningConfirmationDialog",
];

/// Windows lets go of its own apps once they are listed here.
const ENDED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife";

/// What needs an administrator.
pub fn machine(user: &str) -> Vec<Change> {
    let policy = |(key, name, to): &(&str, &str, u32)| number(true, &format!(r"{POLICIES}\{key}"), name, *to);
    let value = |(key, name, to): &(&str, &str, u32)| number(true, key, name, *to);
    let games = format!(r"{GAMES}\Tasks\Games");
    let mut changes: Vec<Change> = MACHINE.iter().map(policy).chain(ELSEWHERE.iter().map(value)).collect();
    changes.extend(["Scheduling Category", "SFIO Priority"].map(|name| text(true, &games, name, "High")));
    changes.push(lines(true, &format!(r"{POLICIES}\AppPrivacy"), "LetAppsRunInBackground_ForceAllowTheseApps", &HEARD));
    let disabled = |name: &str| Change::Service { name: name.into(), start: DISABLED };
    // Laptops keep saving power, which is worth more there.
    if !has_battery() {
        changes.push(number(true, &format!(r"{CONTROL}\Power\PowerThrottling"), "PowerThrottlingOff", 1));
        changes.extend(MOBILE.map(disabled));
    }
    if is_location_off() {
        changes.push(disabled("lfsvc"));
    }
    // With this much memory, Windows gives every service a program of its own: some fifty more. Twice what
    // is there leaves room for more memory later.
    changes.extend(memory().map(|kilobytes| number(true, CONTROL, "SvcHostSplitThresholdInKB", kilobytes.saturating_mul(2))));
    let traces = format!(r"{CONTROL}\WMI\Autologger");
    let known = subkeys(COMPUTER, &traces);
    changes.extend(TRACES.iter().filter(|name| known.iter().any(|key| key == *name)).map(|name| number(true, &format!(r"{traces}\{name}"), "Start", 0)));
    // Outlook finds nothing without the index.
    let index = |name: &&&str| **name != "WSearch" || !has_outlook();
    changes.extend(SERVICES.iter().filter(index).map(|name| disabled(name)));
    changes.extend(TASKS.map(|path| Change::Task(path.into())));
    changes.extend(crate::packages::full_names(&SYSTEM_APPS, user).iter().map(|name| Change::Key(format!(r"{ENDED}\{user}\{name}"))));
    changes
}

pub fn user() -> Vec<Change> {
    let own = |(key, name, to): &(&str, &str, u32)| number(false, &format!(r"{USER}\{key}"), name, *to);
    let value = |(key, name, to): &(&str, &str, u32)| number(false, key, name, *to);
    OWN.iter().map(own).chain(OWN_ELSEWHERE.iter().map(value)).collect()
}

fn has_battery() -> bool {
    const NONE: u8 = 128;
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.BatteryFlag & NONE == 0
}

/// The memory that Windows can use, in kilobytes.
fn memory() -> Option<u32> {
    let mut about = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut about) }.ok()?;
    u32::try_from(about.ullTotalPhys / 1024).ok().filter(|kilobytes| *kilobytes > 0)
}

fn is_location_off() -> bool {
    string(COMPUTER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location", "Value").is_some_and(|value| value == "Deny")
}

fn has_outlook() -> bool {
    string(COMPUTER, r"SOFTWARE\Classes\Outlook.Application\CurVer", "").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_keeps_a_pc_safe_is_left_alone() {
        let all = format!("{:?}{:?}", machine("S-1-5-21-1"), user());
        for word in ["Secure-Boot", "WinDefend", "MpsSvc", "BFE", "wuauserv", "UsoSvc", "AUOptions", "NoAutoUpdate", "EnableVirtualizationBasedSecurity", "HypervisorEnforced", "PhishingProtection", "webthreatdef", "WpcMonSvc", "FamilySafety"] {
            assert!(!all.contains(word), "{word}");
        }
    }

    #[test]
    fn nothing_is_there_twice() {
        let all: Vec<String> = machine("S-1-5-21-1").iter().chain(&user()).map(Change::place).collect();
        for (i, place) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(place), "{place}");
        }
    }

    #[test]
    fn services_share_programs_on_every_pc() {
        let kilobytes = memory().unwrap();
        assert!(kilobytes >= 1 << 20, "{kilobytes}");
    }
}
