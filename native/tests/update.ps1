# Updates an installed rehearsal build from a local server:
# tests/update.ps1 <rehearsal exe> <release exe> <version>
param([string]$OldExe, [string]$NewExe, [string]$Version)
$ErrorActionPreference = 'Stop'

$nsis = 'C:\Program Files (x86)\NSIS\makensis.exe'
$work = Join-Path $env:TEMP ("loquara-ci-update-" + [Guid]::NewGuid())
[void](New-Item -ItemType Directory $work)
$folder = "$env:LOCALAPPDATA\Programs\Loquara"
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.loquara.native'
$icon = (Resolve-Path 'packaging\loquara.ico').Path
$license = (Resolve-Path '..\LICENSE').Path
$nsiTemplate = Get-Content 'packaging\windows.nsi' -Raw

function Build-Setup([string]$outFile, [string]$exePath, [string]$ver) {
    $nsiPath = Join-Path $work "setup-$ver.nsi"
    $text = $nsiTemplate
    $text = $text.Replace('OutFile "..\Loquara-Windows-x64-setup.exe"', "OutFile `"$outFile`"")
    $text = $text.Replace('!define MUI_ICON "loquara.ico"', "!define MUI_ICON `"$icon`"")
    $text = $text.Replace('!define MUI_UNICON "loquara.ico"', "!define MUI_UNICON `"$icon`"")
    $text = $text.Replace('File "/oname=Loquara.exe" "..\target\release\loquara.exe"', "File `"/oname=Loquara.exe`" `"$exePath`"")
    $text = $text.Replace('File "/oname=LICENSE.txt" "..\..\LICENSE"', "File `"/oname=LICENSE.txt`" `"$license`"")
    Set-Content -Path $nsiPath -Value $text -Encoding UTF8
    & $nsis "-DVERSION=$ver" $nsiPath
    if ($LASTEXITCODE) { throw "makensis failed for $ver" }
}

$server = $null
$serverOut = Join-Path $work 'server.out'
try {
    $oldSetup = Join-Path $work 'old-setup.exe'
    $newSetup = Join-Path $work 'new-setup.exe'
    Build-Setup $oldSetup (Resolve-Path $OldExe).Path $Version
    Build-Setup $newSetup (Resolve-Path $NewExe).Path '99.0.0'

    Start-Process $oldSetup /S -Wait
    if ((Get-ItemPropertyValue $uninstallKey DisplayVersion) -ne $Version) {
        throw "old version not installed"
    }

    $server = Start-Process node -ArgumentList @('tests/update-server.mjs', $newSetup, 'v99.0.0', 'Loquara-Windows-x64-setup.exe') `
        -RedirectStandardOutput $serverOut -NoNewWindow -PassThru
    $url = $null
    for ($i = 0; $i -lt 50; $i++) {
        if (Test-Path $serverOut) {
            $line = (Get-Content $serverOut -ErrorAction SilentlyContinue | Select-Object -First 1)
            if ($line -match '^http://127\.0\.0\.1:\d+$') { $url = $line.Trim(); break }
        }
        Start-Sleep -Milliseconds 100
    }
    if (-not $url) { throw "update server did not start" }

    $env:LOQUARA_UPDATE_URL = $url
    $env:LOQUARA_UPDATE_ACCEPT = '1'
    Start-Process "$folder\Loquara.exe" --hidden
    Remove-Item Env:LOQUARA_UPDATE_URL, Env:LOQUARA_UPDATE_ACCEPT

    $updated = $false
    for ($i = 0; $i -lt 60; $i++) {
        $ver = (Get-ItemPropertyValue $uninstallKey DisplayVersion -ErrorAction SilentlyContinue)
        if ($ver -eq '99.0.0') { $updated = $true; break }
        Start-Sleep -Seconds 1
    }
    if (-not $updated) { throw "app did not update to 99.0.0" }
    Start-Sleep -Seconds 2
    if (-not (Get-Process -Name Loquara -ErrorAction SilentlyContinue)) {
        throw "updated app did not restart"
    }
    Write-Host "Updated successfully from $Version to 99.0.0"
}
finally {
    Get-Process -Name Loquara -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    if (Test-Path "$folder\Uninstall.exe") {
        Start-Process "$folder\Uninstall.exe" "/S _?=$folder" -Wait
    }
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
