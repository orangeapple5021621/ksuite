//! Everything that is turned off, by topic. Only what has an effect on today's Windows is worth a line.

use super::{Lists, Text, Topic, When, NONE};

const GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const GAME_TASK: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
const TELEMETRY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection";
const EXPLORER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const PAINT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint";
const OWN_CLOUD: &str = r"Software\Policies\Microsoft\Windows\CloudContent";

pub const TOPICS: [Topic; 8] = [
    Topic { name: "reports", parts: &[(When::Always, REPORTS)] },
    Topic { name: "ads", parts: &[(When::Always, ADS)] },
    Topic { name: "ai", parts: &[(When::Always, AI)] },
    Topic {
        name: "background",
        parts: &[
            (When::Always, BACKGROUND),
            (When::NoOutlook, Lists { services: &["WSearch"], ..NONE }),
            (When::Unlocated, Lists { services: &["lfsvc"], ..NONE }),
            (When::NoXbox, Lists { tasks: &[r"\Microsoft\XblGameSave\XblGameSaveTask"], ..NONE }),
            // Counting what goes over a phone network, and its text messages: for PCs that are carried around.
            (When::Desktop, Lists { services: &["DusmSvc", "SmsRouter"], tasks: &[r"\Microsoft\Windows\DUSM\dusmtask", r"\Microsoft\Windows\WwanSvc\OobeDiscovery"], ..NONE }),
        ],
    },
    Topic { name: "devices", parts: &[(When::Alone, DEVICES)] },
    Topic {
        name: "makers",
        parts: &[
            (When::Has(r"SOFTWARE\NVIDIA Corporation"), NVIDIA),
            (When::Has(r"SOFTWARE\Microsoft\Office"), OFFICE_REPORTS),
            (When::Has(r"SOFTWARE\WOW6432Node\Microsoft\VisualStudio"), STUDIO),
            (When::Has(r"SOFTWARE\dotnet"), Lists { texts: &[Text::own("Environment", "DOTNET_CLI_TELEMETRY_OPTOUT", "1")], ..NONE }),
            (When::Has(r"SOFTWARE\Microsoft\PowerShellCore"), Lists { texts: &[Text::own("Environment", "POWERSHELL_TELEMETRY_OPTOUT", "1")], ..NONE }),
            (When::Always, MAKERS),
        ],
    },
    Topic { name: "doors", parts: &[(When::Always, DOORS), (When::AtHome, NO_PROXY)] },
    // Laptops keep saving power, which is worth more there.
    Topic { name: "speed", parts: &[(When::Always, SPEED), (When::Desktop, Lists { values: &[(r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling", "PowerThrottlingOff", 1)], ..NONE })] },
];

/// What the PC tells Microsoft about itself and whoever uses it.
const REPORTS: Lists = Lists {
    policies: &[
        ("DataCollection", "AllowTelemetry", 0),
        ("DataCollection", "DoNotShowFeedbackNotifications", 1),
        ("DataCollection", "DisableOneSettingsDownloads", 1),
        ("DataCollection", "DisableTelemetryOptInChangeNotification", 1),
        ("DataCollection", "LimitDiagnosticLogCollection", 1),
        ("DataCollection", "LimitDumpCollection", 1),
        ("DataCollection", "AllowDeviceNameInTelemetry", 0),
        ("AppCompat", "AITEnable", 0),
        ("AppCompat", "DisableInventory", 1),
        ("AppCompat", "DisableAPISampling", 1),
        ("AppCompat", "DisableApplicationFootprint", 1),
        ("AppCompat", "DisableInstallTracing", 1),
        ("AppCompat", "DisableWin32AppBackup", 1),
        ("Windows Error Reporting", "Disabled", 1),
        ("System", "EnableActivityFeed", 0),
        ("System", "PublishUserActivities", 0),
        ("System", "UploadUserActivities", 0),
        ("TabletPC", "PreventHandwritingDataSharing", 1),
        ("HandwritingErrorReports", "PreventHandwritingErrorReports", 1),
        ("CloudContent", "DisableTailoredExperiencesWithDiagnosticData", 1),
    ],
    values: &[
        (TELEMETRY, "AllowTelemetry", 0),
        (TELEMETRY, "MaxTelemetryAllowed", 0),
        (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\TextInput", "AllowLinguisticDataCollection", 0),
        (r"SOFTWARE\Policies\Microsoft\SQMClient\Windows", "CEIPEnable", 0),
        (r"SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1),
        (r"SOFTWARE\Policies\Microsoft\MRT", "DontReportInfectionInformation", 1),
    ],
    own: &[
        ("Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", 0),
        (r"Diagnostics\DiagTrack", "ShowedToastAtLevel", 1),
        (r"Explorer\Advanced", "Start_TrackProgs", 0),
    ],
    own_values: &[
        (r"Software\Microsoft\InputPersonalization", "RestrictImplicitInkCollection", 1),
        (r"Software\Microsoft\InputPersonalization", "RestrictImplicitTextCollection", 1),
        (r"Software\Microsoft\InputPersonalization\TrainedDataStore", "HarvestContacts", 0),
        (r"Software\Microsoft\Personalization\Settings", "AcceptedPrivacyPolicy", 0),
        (r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted", 0),
        (r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0),
        (OWN_CLOUD, "DisableTailoredExperiencesWithDiagnosticData", 1),
        // Websites otherwise learn every language that somebody has set up.
        (r"Control Panel\International\User Profile", "HttpAcceptLanguageOptOut", 1),
    ],
    services: &["DiagTrack", "dmwappushservice", "diagnosticshub.standardcollector.service", "WerSvc", "wercplsupport", "InventorySvc"],
    tasks: &[
        r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
        r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser Exp",
        r"\Microsoft\Windows\Application Experience\ProgramDataUpdater",
        r"\Microsoft\Windows\Application Experience\StartupAppTask",
        r"\Microsoft\Windows\Application Experience\PcaPatchDbTask",
        r"\Microsoft\Windows\Application Experience\MareBackup",
        r"\Microsoft\Windows\Autochk\Proxy",
        r"\Microsoft\Windows\ConsentUX\UnifiedConsent\UnifiedConsentSyncTask",
        r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
        r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
        r"\Microsoft\Windows\Device Information\Device",
        r"\Microsoft\Windows\Device Information\Device User",
        r"\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector",
        r"\Microsoft\Windows\DiskFootprint\Diagnostics",
        r"\Microsoft\Windows\Feedback\Siuf\DmClient",
        r"\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload",
        r"\Microsoft\Windows\Flighting\FeatureConfig\BootstrapUsageDataReporting",
        r"\Microsoft\Windows\Flighting\FeatureConfig\GovernedFeatureUsageProcessing",
        r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataFlushing",
        r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataReceiver",
        r"\Microsoft\Windows\Flighting\FeatureConfig\UsageDataReporting",
        r"\Microsoft\Windows\Flighting\OneSettings\RefreshCache",
        r"\Microsoft\Windows\NetTrace\GatherNetworkInfo",
        r"\Microsoft\Windows\PI\Sqm-Tasks",
        r"\Microsoft\Windows\Sustainability\SustainabilityTelemetry",
        r"\Microsoft\Windows\Windows Error Reporting\QueueReporting",
    ],
    traces: &["Diagtrack-Listener", "AutoLogger-Diagtrack-Listener"],
    ..NONE
};

/// Advertising, tips, suggestions and reminders of an account.
const ADS: Lists = Lists {
    policies: &[
        ("AdvertisingInfo", "DisabledByGroupPolicy", 1),
        ("CloudContent", "DisableWindowsConsumerFeatures", 1),
        ("CloudContent", "DisableSoftLanding", 1),
        ("CloudContent", "DisableConsumerAccountStateContent", 1),
        ("CloudContent", "DisableCloudOptimizedContent", 1),
        ("CloudContent", "DisableGetStarted", 1),
        ("Windows Search", "AllowCortana", 0),
        ("Windows Search", "DisableWebSearch", 1),
        ("Windows Search", "EnableDynamicContentInWSB", 0),
        ("Explorer", "HideRecommendedPersonalizedSites", 1),
        ("Explorer", "DisableGraphRecentItems", 1),
    ],
    values: &[
        (r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0),
        (r"SOFTWARE\Policies\Microsoft\WindowsInkWorkspace", "AllowSuggestedAppsInWindowsInkWorkspace", 0),
        (EXPLORER, "AllowOnlineTips", 0),
    ],
    own: &[
        ("AdvertisingInfo", "Enabled", 0),
        ("UserProfileEngagement", "ScoobeSystemSettingEnabled", 0),
        ("Search", "BingSearchEnabled", 0),
        ("Search", "CortanaConsent", 0),
        ("SearchSettings", "IsDynamicSearchBoxEnabled", 0),
        (r"Explorer\Advanced", "Start_IrisRecommendations", 0),
        (r"Explorer\Advanced", "Start_AccountNotifications", 0),
        (r"Explorer\Advanced", "ShowSyncProviderNotifications", 0),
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
        (r"SystemSettings\AccountNotifications", "EnableAccountNotifications", 0),
    ],
    own_values: &[
        (r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1),
        (OWN_CLOUD, "DisableThirdPartySuggestions", 1),
        (OWN_CLOUD, "DisableWindowsSpotlightOnActionCenter", 1),
        (OWN_CLOUD, "DisableWindowsSpotlightOnSettings", 1),
        (OWN_CLOUD, "DisableWindowsSpotlightWindowsWelcomeExperience", 1),
    ],
    services: &["RetailDemo"],
    tasks: &[
        r"\Microsoft\Windows\AccountHealth\RecoverabilityToastTask",
        r"\Microsoft\Windows\PerformanceTrace\ShowFeedbackToast",
        r"\Microsoft\Windows\PerformanceTrace\WhesvcToast",
        // Installs what somebody picks on the website of the Store.
        r"\Microsoft\Windows\PushToInstall\LoginCheck",
        r"\Microsoft\Windows\PushToInstall\Registration",
        r"\Microsoft\Windows\RetailDemo\CleanupOfflineContent",
        r"\SoftLanding\*",
    ],
    ..NONE
};

/// Copilot, Recall, and what Paint, Notepad and Settings do with AI.
const AI: Lists = Lists {
    policies: &[
        ("WindowsCopilot", "TurnOffWindowsCopilot", 1),
        ("CloudContent", "DisableCopilotPinScreen", 1),
        ("WindowsAI", "DisableAIDataAnalysis", 1),
        ("WindowsAI", "AllowRecallEnablement", 0),
        ("WindowsAI", "AllowRecallExport", 0),
        ("WindowsAI", "DisableClickToDo", 1),
        ("WindowsAI", "DisableSettingsAgent", 1),
    ],
    values: &[
        (PAINT, "DisableImageCreator", 1),
        (PAINT, "DisableCocreator", 1),
        (PAINT, "DisableGenerativeFill", 1),
        (r"SOFTWARE\Policies\WindowsNotepad", "DisableAIFeatures", 1),
    ],
    own: &[(r"Explorer\Advanced", "ShowCopilotButton", 0)],
    own_values: &[
        (r"Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1),
        (r"Software\Policies\Microsoft\Windows\WindowsAI", "DisableAIDataAnalysis", 1),
        (r"Software\Policies\Microsoft\Windows\WindowsAI", "DisableClickToDo", 1),
    ],
    services: &["WSAIFabricSvc"],
    ..NONE
};

/// Services, tasks and records that work for nobody. Not among them, however it looks: `PI\Secure-Boot-Update`,
/// `Hotpatch` and `Flighting\FeatureConfig\Reconcile*` keep the PC safe or take back broken updates.
const BACKGROUND: Lists = Lists {
    policies: &[
        // Updates come from Microsoft and are not passed on to strangers.
        ("DeliveryOptimization", "DODownloadMode", 0),
        (r"WindowsUpdate\AU", "NoAutoRebootWithLoggedOnUsers", 1),
        // Apps from the Store rest while they are closed, except for those that have to be heard.
        ("AppPrivacy", "LetAppsRunInBackground", 2),
        // A window of Explorer that waits out of sight to be needed.
        ("Explorer", "DisableFileExplorerPrelaunch", 1),
        (r"Troubleshooting\AllowRecommendations", "TroubleshootingAllowRecommendations", 0),
    ],
    values: &[(r"SOFTWARE\Policies\Microsoft\Speech", "AllowSpeechModelUpdate", 0)],
    // The store of Microsoft's old Mail and People apps, watching for problems, following files that were moved,
    // paying with a phone's chip and offline maps.
    services: &["PcaSvc", "DPS", "WdiServiceHost", "WdiSystemHost", "whesvc", "TrkWks", "SEMgrSvc", "MapsBroker", "OneSyncSvc", "PimIndexMaintenanceSvc", "UnistoreSvc", "UserDataSvc"],
    tasks: &[
        r"\Microsoft\Windows\Application Experience\PcaWallpaperAppDetect",
        r"\Microsoft\Windows\Diagnosis\RecommendedTroubleshootingScanner",
        r"\Microsoft\Windows\Diagnosis\Scheduled",
        r"\Microsoft\Windows\Diagnosis\UnexpectedCodepath",
        r"\Microsoft\Windows\Location\Notifications",
        r"\Microsoft\Windows\Location\WindowsActionDialog",
        r"\Microsoft\Windows\Maintenance\WinSAT",
        r"\Microsoft\Windows\Maps\MapsToastTask",
        r"\Microsoft\Windows\Maps\MapsUpdateTask",
        r"\Microsoft\Windows\Power Efficiency Diagnostics\AnalyzeSystem",
        r"\Microsoft\Windows\Shell\ThemesSyncedImageDownload",
        r"\Microsoft\Windows\Speech\SpeechModelDownloadTask",
        r"\Microsoft\Windows\Sustainability\PowerGridForecastTask",
        r"\Microsoft\Windows\WDI\ResolutionHost",
        r"\Microsoft\Windows\Windows Media Sharing\UpdateLibrary",
    ],
    // Records of every start of Windows that nobody reads.
    traces: &["Microsoft-Windows-Rdp-Graphics-RdpIdd-Trace", "LwtNetLog", "WiFiSession", "WiFiDriverIHVSession", "iclsClient", "iclsProxy", "PlatformLicenseManagerService"],
    ..NONE
};

/// Listening for phones and other PCs, and copying apps, messages and settings to them.
const DEVICES: Lists = Lists {
    policies: &[("System", "EnableCdp", 0), ("Messaging", "AllowMessageSync", 0)],
    services: &["MessagingService"],
    tasks: &[
        r"\Microsoft\Windows\AppListBackup\Backup",
        r"\Microsoft\Windows\AppListBackup\BackupNonMaintenance",
        r"\Microsoft\Windows\CloudRestore\Backup",
        r"\Microsoft\Windows\CloudRestore\Restore",
    ],
    managed: &[("Connectivity", "DisableCrossDeviceResume", 1)],
    ..NONE
};

const NVIDIA: Lists = Lists {
    values: &[(r"SOFTWARE\NVIDIA Corporation\NvControlPanel2\Client", "OptInOrOutPreference", 0)],
    services: &["NvTelemetryContainer"],
    tasks: &[r"\NvTmRep*", r"\NvTmMon*"],
    ..NONE
};

const OFFICE_REPORTS: Lists = Lists {
    own_values: &[
        (r"Software\Policies\Microsoft\Office\Common\ClientTelemetry", "SendTelemetry", 3),
        (r"Software\Policies\Microsoft\Office\16.0\Common", "QMEnable", 0),
        (r"Software\Policies\Microsoft\Office\16.0\OSM", "EnableLogging", 0),
        (r"Software\Policies\Microsoft\Office\16.0\OSM", "EnableUpload", 0),
    ],
    tasks: &[r"\Microsoft\Office\OfficeTelemetryAgent*"],
    ..NONE
};

const STUDIO: Lists = Lists {
    values: &[(r"SOFTWARE\Policies\Microsoft\VisualStudio\SQM", "OptIn", 0)],
    own_values: &[(r"Software\Microsoft\VisualStudio\Telemetry", "TurnOffSwitch", 1)],
    ..NONE
};

/// Reports of other makers. Their updates stay, and so do browsers, which would say that an organisation manages them.
const MAKERS: Lists = Lists {
    services: &["ESRV_SVC_QUEENCREEK", "SystemUsageReportSvc_QUEENCREEK", "HpTouchpointAnalyticsService"],
    tasks: &[r"\Intel\Intel Telemetry*", r"\USER_ESRV_SVC_QUEENCREEK", r"\GoogleUserPEH\RunPlatformExperienceHelper_Metrics", r"\Mozilla\Firefox Default Browser Agent*", r"\StartAUEP"],
    ..NONE
};

/// What lets others in the same network, or a stick, do something without being asked.
const DOORS: Lists = Lists {
    values: &[
        // Asks the whole network for a name that nobody knows, which anyone there may answer.
        (r"SOFTWARE\Policies\Microsoft\Windows NT\DNSClient", "EnableMulticast", 0),
        (EXPLORER, "NoDriveTypeAutoRun", 255),
        (EXPLORER, "NoAutorun", 1),
        // Open hotspots that Microsoft or the maker of the PC suggests.
        (r"SOFTWARE\Microsoft\wcmsvc\wifinetworkmanager\config", "AutoConnectAllowedOEM", 0),
    ],
    ..NONE
};

/// Whoever answers to the name `wpad` could read along otherwise. Companies use it.
const NO_PROXY: Lists = Lists { values: &[(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Internet Settings\WinHttp", "DisableWpad", 1)], ..NONE };

/// Games come first: less time is held back for other programs, and their network is not slowed down.
const SPEED: Lists = Lists {
    values: &[(GAMES, "SystemResponsiveness", 10), (GAMES, "NetworkThrottlingIndex", u32::MAX), (GAME_TASK, "GPU Priority", 8), (GAME_TASK, "Priority", 6)],
    own: &[
        // Start-up programs, the bar among them, otherwise wait until Windows has nothing else to do.
        (r"Explorer\Serialize", "StartupDelayInMSec", 0),
        (r"Explorer\Serialize", "WaitforIdleState", 0),
        ("GameDVR", "AppCaptureEnabled", 0),
    ],
    own_values: &[(r"System\GameConfigStore", "GameDVR_Enabled", 0)],
    texts: &[Text::machine(GAME_TASK, "Scheduling Category", "High"), Text::machine(GAME_TASK, "SFIO Priority", "High")],
    ..NONE
};
