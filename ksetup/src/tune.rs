//! Turns off what Windows does for Microsoft and not for the user: reports, advertising, suggestions and
//! work in the background. Updates, virus protection, the firewall and everything else that keeps the PC
//! safe stay exactly as they are.

use crate::change::{number, text, Change};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

const POLICIES: &str = r"SOFTWARE\Policies\Microsoft\Windows";
const USER: &str = r"Software\Microsoft\Windows\CurrentVersion";
const GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const DISABLED: u32 = 4;

/// Switches in `POLICIES`.
const MACHINE: [(&str, &str, u32); 27] = [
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
];

/// Values elsewhere on the machine.
const ELSEWHERE: [(&str, &str, u32); 9] = [
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "AllowTelemetry", 0),
    (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "MaxTelemetryAllowed", 0),
    (r"SOFTWARE\Policies\Microsoft\SQMClient\Windows", "CEIPEnable", 0),
    (r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0),
    (r"SOFTWARE\Policies\Microsoft\Speech", "AllowSpeechModelUpdate", 0),
    // Games come first: less time is held back for other programs, and their network is not slowed down.
    (GAMES, "SystemResponsiveness", 10),
    (GAMES, "NetworkThrottlingIndex", u32::MAX),
    (r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games", "GPU Priority", 8),
    (r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games", "Priority", 6),
];

/// Values of the user, below `USER`.
const OWN: [(&str, &str, u32); 35] = [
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
const OWN_ELSEWHERE: [(&str, &str, u32); 8] = [
    (r"System\GameConfigStore", "GameDVR_Enabled", 0),
    (r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1),
    (r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1),
    (r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0),
    (r"Software\Microsoft\Personalization\Settings", "AcceptedPrivacyPolicy", 0),
    (r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted", 0),
    (r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0),
    (r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
];

/// Reports, demo mode, offline maps, the store of Microsoft's old Mail and People apps, and the search
/// index, which Start and Files do without.
const SERVICES: [&str; 11] = [
    "DiagTrack",
    "dmwappushservice",
    "diagnosticshub.standardcollector.service",
    "WerSvc",
    "RetailDemo",
    "MapsBroker",
    "OneSyncSvc",
    "PimIndexMaintenanceSvc",
    "UnistoreSvc",
    "UserDataSvc",
    "WSearch",
];

const TASKS: [&str; 23] = [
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
    // Laptops keep saving power, which is worth more there.
    if !has_battery() {
        changes.push(number(true, r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling", "PowerThrottlingOff", 1));
    }
    // Outlook finds nothing without the index.
    let index = |name: &&&str| **name != "WSearch" || !has_outlook();
    changes.extend(SERVICES.iter().filter(index).map(|name| Change::Service { name: name.to_string(), start: DISABLED }));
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

fn has_outlook() -> bool {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    kit::registry::string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Classes\Outlook.Application\CurVer", "").is_some()
}
