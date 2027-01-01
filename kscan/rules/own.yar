// What goes around among players: thieves of accounts, and scripts that open the door for the rest.
// "score" is how bad it is from 0 to 100. With "sure" it is known to be malware, not only suspicious.

rule test_file {
    meta:
        description = "The harmless test file for virus scanners"
        score = 100
        sure = true
    strings:
        $a = "X5O!P%@AP[4\\PZX54(P^)7CC)7}$EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*"
    condition:
        $a at 0 and filesize < 200
}

rule takes_discord_accounts {
    meta:
        description = "Looks for Discord sign-ins and sends them away"
        score = 80
        sure = true
    strings:
        $where1 = "discordcanary" ascii wide nocase
        $where2 = "discordptb" ascii wide nocase
        $where3 = "\\Local Storage\\leveldb" ascii wide nocase
        $where4 = "Local Storage\\\\leveldb" ascii wide nocase
        $token1 = "[\\w-]{24}\\.[\\w-]{6}\\.[\\w-]" ascii wide
        $token2 = "dQw4w9WgXcQ:" ascii wide
        $token3 = "mfa\\.[\\w-]{84}" ascii wide
        $away1 = "/api/webhooks/" ascii wide
        $away2 = "api.telegram.org/bot" ascii wide
        $away3 = "/api/v9/users/@me" ascii wide
        $away4 = "/billing/payment-sources" ascii wide
    condition:
        (any of ($where*) and any of ($token*) and any of ($away*)) or 2 of ($token*)
}

rule takes_browser_passwords {
    meta:
        description = "Takes saved passwords out of browsers"
        score = 60
    strings:
        $file1 = "Login Data" ascii wide
        $file2 = "Local State" ascii wide
        $file3 = "Web Data" ascii wide
        $file4 = "key4.db" ascii wide
        $file5 = "logins.json" ascii wide
        $open1 = "os_crypt" ascii wide
        $open2 = "CryptUnprotectData" ascii wide
        $open3 = "encrypted_key" ascii wide
        $ask1 = "password_value" ascii wide
        $ask2 = "encrypted_value" ascii wide
        $ask3 = "SELECT origin_url" ascii wide nocase
        $many1 = "\\BraveSoftware\\" ascii wide nocase
        $many2 = "\\Opera Software\\" ascii wide nocase
        $many3 = "\\Yandex\\YandexBrowser" ascii wide nocase
        $many4 = "\\Vivaldi\\" ascii wide nocase
    condition:
        filesize < 60MB and 2 of ($file*) and any of ($open*) and any of ($ask*) and 2 of ($many*)
}

rule sends_browser_passwords {
    meta:
        description = "Takes passwords or cookies out of browsers and sends them away"
        score = 85
        sure = true
    strings:
        $file1 = "Login Data" ascii wide
        $file2 = "\\Network\\Cookies" ascii wide
        $file3 = "Local State" ascii wide
        $open1 = "CryptUnprotectData" ascii wide
        $open2 = "encrypted_key" ascii wide
        $away1 = "discord.com/api/webhooks/" ascii wide
        $away2 = "discordapp.com/api/webhooks/" ascii wide
        $away3 = "api.telegram.org/bot" ascii wide
        $away4 = "api.gofile.io" ascii wide
    condition:
        any of ($file*) and any of ($open*) and any of ($away*)
}

rule takes_roblox_accounts {
    meta:
        description = "Takes Roblox sign-ins and sends them away"
        score = 85
        sure = true
    strings:
        $cookie = ".ROBLOSECURITY" ascii wide nocase
        $warning = "_|WARNING:-DO-NOT-SHARE-THIS" ascii wide
        $away1 = "/api/webhooks/" ascii wide
        $away2 = "api.telegram.org/bot" ascii wide
        $away3 = "robloxcookies.dat" ascii wide nocase
        $browser = "browser_cookie3" ascii wide
    condition:
        ($cookie or $warning) and (any of ($away*) or $browser)
}

rule takes_wallets {
    meta:
        description = "Looks for several crypto wallets"
        score = 60
    strings:
        $a = "\\Exodus\\exodus.wallet" ascii wide nocase
        $b = "\\Electrum\\wallets" ascii wide nocase
        $c = "\\atomic\\Local Storage" ascii wide nocase
        $d = "nkbihfbeogaeaoehlefnkodbefgpgknn" ascii wide
        $e = "\\Ethereum\\keystore" ascii wide nocase
        $f = "\\Coinomi\\" ascii wide nocase
        $g = "bfnaelmomeimhlpmgjnjophhpkkoljpa" ascii wide
    condition:
        3 of them
}

rule hidden_powershell {
    meta:
        description = "Starts PowerShell unseen with hidden commands"
        score = 55
    strings:
        $shell = /powershell(\.exe)?/ ascii wide nocase
        $unseen = /-w(indowstyle)?\s+(hidden|1)\b/ ascii wide nocase
        $packed = /-e(nc|ncodedcommand|c)?\s+[A-Za-z0-9+\/=]{60}/ ascii wide nocase
    condition:
        filesize < 5MB and $shell and $packed and ($unseen or #packed > 0)
}

rule fetches_and_runs {
    meta:
        description = "Fetches something from the internet and runs it at once"
        score = 50
    strings:
        $fetch1 = "DownloadString(" ascii wide nocase
        $fetch2 = "DownloadData(" ascii wide nocase
        $fetch3 = "Invoke-WebRequest" ascii wide nocase
        $fetch4 = "Net.WebClient" ascii wide nocase
        $fetch5 = /\birm\s+['"]?https?:/ ascii wide nocase
        $fetch6 = /\biwr\s+['"]?https?:/ ascii wide nocase
        $run1 = "Invoke-Expression" ascii wide nocase
        $run2 = /\|\s*iex\b/ ascii wide nocase
        $run3 = /\biex\s*[\(\$]/ ascii wide nocase
        $run4 = "[Reflection.Assembly]::Load(" ascii wide nocase
        $run5 = "[System.Reflection.Assembly]::Load(" ascii wide nocase
    condition:
        filesize < 2MB and any of ($fetch*) and any of ($run*)
}

rule borrows_windows_tools {
    meta:
        description = "Uses a tool of Windows to fetch or start something hidden"
        score = 60
    strings:
        $a = /mshta(\.exe)?["']?\s+["']?(https?:|javascript:|vbscript:)/ ascii wide nocase
        $b = /certutil(\.exe)?["']?\s+.{0,40}-(urlcache|decode)/ ascii wide nocase
        $c = /regsvr32(\.exe)?["']?\s+.{0,40}\/i:https?:/ ascii wide nocase
        $d = /rundll32(\.exe)?["']?\s+javascript:/ ascii wide nocase
        $e = /bitsadmin(\.exe)?["']?\s+.{0,40}\/transfer/ ascii wide nocase
        $f = /wmic(\.exe)?["']?\s+.{0,60}process\s+call\s+create/ ascii wide nocase
    condition:
        filesize < 5MB and any of them
}

rule blinds_the_scanner {
    meta:
        description = "Tries to blind virus protection"
        score = 75
    strings:
        $amsi1 = "amsiInitFailed" ascii wide nocase
        $amsi2 = "System.Management.Automation.AmsiUtils" ascii wide nocase
    condition:
        filesize < 20MB and any of them
}

// The same bytes also stand in programs of .NET, which hand their code over for a look themselves.
rule could_blind_the_scanner {
    meta:
        description = "Has everything it takes to blind virus protection"
        score = 45
    strings:
        $patch1 = { B8 57 00 07 80 C3 }
        $patch2 = "AmsiScanBuffer" ascii wide
        $write = "VirtualProtect" ascii wide
        $net = "coreclr" ascii wide nocase
    condition:
        filesize < 20MB and $patch1 and $patch2 and $write and not $net
}

rule switches_protection_off {
    meta:
        description = "Changes the settings of virus protection"
        score = 40
    strings:
        $a = "Add-MpPreference" ascii wide nocase
        $b = "-ExclusionPath" ascii wide nocase
        $c = "DisableRealtimeMonitoring" ascii wide nocase
        $d = "Set-MpPreference" ascii wide nocase
    condition:
        filesize < 60MB and (($a and $b) or ($c and $d))
}

rule takes_the_way_back {
    meta:
        description = "Deletes what Windows could go back to, as blackmailers do before they lock files"
        score = 80
    strings:
        $a = /vssadmin(\.exe)?["']?\s+delete\s+shadows/ ascii wide nocase
        $b = /wmic(\.exe)?["']?\s+shadowcopy\s+delete/ ascii wide nocase
        $c = /wbadmin(\.exe)?["']?\s+delete\s+(catalog|systemstatebackup)/ ascii wide nocase
        $d = /bcdedit(\.exe)?["']?\s+.{0,40}recoveryenabled\s+no/ ascii wide nocase
    condition:
        filesize < 60MB and ($a or $b or 2 of them)
}

rule becomes_administrator {
    meta:
        description = "Tries to become administrator without asking"
        score = 65
    strings:
        $where = "\\ms-settings\\shell\\open\\command" ascii wide nocase
        $where2 = "\\mscfile\\shell\\open\\command" ascii wide nocase
        $how = "DelegateExecute" ascii wide nocase
        $who1 = "fodhelper" ascii wide nocase
        $who2 = "computerdefaults" ascii wide nocase
        $who3 = "eventvwr" ascii wide nocase
        $user = "HKCU" ascii wide nocase
        $user2 = "HKEY_CURRENT_USER" ascii wide nocase
    condition:
        filesize < 20MB and any of ($where*) and any of ($who*) and ($how or any of ($user*))
}

rule macro_that_starts_by_itself {
    meta:
        description = "Its macro starts by itself and runs programs"
        score = 70
    strings:
        $start1 = "AutoOpen" ascii wide nocase
        $start2 = "Document_Open" ascii wide nocase
        $start3 = "Workbook_Open" ascii wide nocase
        $run1 = "WScript.Shell" ascii wide nocase
        $run2 = "Shell.Application" ascii wide nocase
        $run3 = /\bShell\s*\(/ ascii wide nocase
        $run4 = "MSXML2.XMLHTTP" ascii wide nocase
        $vba = "Attribute VB_Name" ascii wide
    condition:
        $vba and any of ($start*) and any of ($run*)
}

rule roblox_back_door {
    meta:
        description = "A script for Roblox that lets somebody else run code in the game"
        score = 60
    strings:
        $a = /require\s*\(\s*(tonumber\s*\(\s*)?["']?\d{9,16}["']?\s*\)?\s*\)/
        $b = "getfenv" ascii
        $c = /loadstring\s*\(\s*game\s*:\s*HttpGet/ ascii nocase
        $d = "string.reverse" ascii
        $e = "HttpService" ascii
        $f = /\\\d{2,3}\\\d{2,3}\\\d{2,3}\\\d{2,3}\\\d{2,3}/
    condition:
        filesize < 5MB and ($c or ($a and $b and any of ($d, $e, $f)))
}
