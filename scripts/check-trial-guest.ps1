# Run inside a disposable, offline Windows Sandbox only.
$ErrorActionPreference = 'Stop'
if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'Requires Windows Sandbox' }
$source = Join-Path $env:TEMP 'trial'
Copy-Item -LiteralPath 'C:\Input' -Destination $source -Recurse
$output = 'C:\Results'
$setup = Join-Path $source 'AgentDesk-0.6.4-x64-Setup.exe'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'AgentDesk.lnk'
$install = Join-Path $env:LOCALAPPDATA 'Programs\AgentDesk'
$profile = Join-Path $env:LOCALAPPDATA 'AgentDesk'
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'AgentDesk.lnk'
$exe = Join-Path $install 'agentdesk.exe'
$identity = 'HKCU:\Software\Classes\AppUserModelId\dev.agentdesk.desktop'
$links = 'HKCU:\Software\Classes\dev.agentdesk.desktop'
$log = Join-Path $output 'trial.log'
function Assert-Trial($condition, $message) {
    if (!$condition) { throw $message }
    Add-Content -LiteralPath $log -Value "PASS $message"
}
function Invoke-TrialProcess($file, $arguments) {
    $proc = Start-Process -FilePath $file -ArgumentList $arguments -WindowStyle Hidden -PassThru
    if (!$proc.WaitForExit(240000)) { throw "timeout $file" }
    return $proc.ExitCode
}
Set-Content -LiteralPath $log -Value ([Environment]::OSVersion.VersionString)
try {
    Assert-Trial (!(Test-Path $install) -and !(Test-Path $profile) -and !(Test-Path $link) -and !(Test-Path $desktop)) 'fresh per-user folders'
    Add-Content -LiteralPath $log -Value "Setup EXE SHA256 $((Get-FileHash $setup).Hash)"
    $status = Invoke-TrialProcess $setup '/quiet'
    Assert-Trial ($status -eq 0) "install exit $status"
    try {
        $status = Invoke-TrialProcess $setup '/quiet'
        Assert-Trial ($status -eq 0) "same-version reinstall exit $status"
        Assert-Trial ((Get-FileHash $exe).Hash -eq (Get-Content "$source\binary.sha256")) 'installed app SHA256'
        Assert-Trial ((Test-Path "$install\README.txt") -and (Test-Path "$install\NOTICES.txt")) 'readme and notices'
        Assert-Trial ((Get-ItemProperty $identity).DisplayName -eq 'AgentDesk') 'notification sender registered'
        $command = (Get-ItemProperty "$links\shell\open\command").'(default)'
        Assert-Trial ($command -eq "`"$exe`" --clicked `"%1`"") 'a click on a notification starts the app'
        $shell = New-Object -ComObject WScript.Shell
        foreach ($path in @($link, $desktop)) {
            Assert-Trial (Test-Path -LiteralPath $path) "shortcut created $path"
            $shortcut = $shell.CreateShortcut($path)
            Assert-Trial ($shortcut.TargetPath -eq $exe) "shortcut target $path"
        }
        $status = Invoke-TrialProcess $exe '--smoke-test --data-dir C:\missing-agentdesk-data'
        Assert-Trial (($status -ne 0) -and !(Test-Path $profile)) 'invalid data directory fails without fallback'
        $status = Invoke-TrialProcess $exe '--smoke-test'
        Assert-Trial ($status -eq 0) "offline embedded dashboard exit $status"
        Assert-Trial (Test-Path "$profile\webview\EBWebView\Local State") 'default WebView2 profile'
        $custom = (New-Item -ItemType Directory -Path "C:\Trial data").FullName
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--force-device-scale-factor=1.25'
        $status = Invoke-TrialProcess $exe "--smoke-test --data-dir ""$custom"""
        Assert-Trial (($status -eq 0) -and (Test-Path "$custom\webview\EBWebView\Local State")) 'custom profile and WebView scale 1.25'
        $cli = "$source\agentdesk-ledger.exe"
        $result = & $cli --data-dir $profile --synthetic "$source\dashboard" | ConvertFrom-Json
        Assert-Trial (($LASTEXITCODE -eq 0) -and ($result.confirmed.total -eq 1088049)) 'scanner sample'
        Assert-Trial (Test-Path "$profile\data\usage.sqlite3") 'SQLite exists'
        & $cli --data-dir $profile --clear-cache | Out-Null
        Assert-Trial (($LASTEXITCODE -eq 0) -and !(Test-Path "$profile\data\usage.sqlite3")) 'scanner clear'
    } finally {
        $apps = @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' |
            Where-Object { $_.DisplayName -eq 'AgentDesk' -and $_.DisplayVersion -eq '0.6.4' })
        Assert-Trial ($apps.Count -eq 1) 'single installed version'
        $product = ([guid]$apps[0].PSChildName).ToString('B')
        $status = Invoke-TrialProcess 'msiexec.exe' "/x $product /qn /norestart /L*v $source\remove.log"
        Copy-Item -LiteralPath "$source\remove.log" -Destination $output
        Assert-Trial ($status -eq 0) "uninstall exit $status"
        Assert-Trial (!(Test-Path $install) -and !(Test-Path $link) -and !(Test-Path $desktop)) 'app folder and both shortcuts removed'
        Assert-Trial (!(Test-Path $identity) -and !(Test-Path $links)) 'notification sender and its links removed'
        Assert-Trial (Test-Path "$profile\webview\EBWebView\Local State") 'user profile retained'
    }
    Add-Content -LiteralPath $log -Value 'trial-ok'
} catch {
    Add-Content -LiteralPath $log -Value "$_ $($_.ScriptStackTrace)"
    exit 1
}
