<#
.SYNOPSIS
  Packages Antigravity NLE for Windows (x86_64):
    1. Standalone portable folder: dist/AntigravityNLE/AntigravityNLE.exe (+ 5 FFmpeg DLLs + plugins/)
    2. Single-file Windows Setup EXE: dist/AntigravityNLE-0.1.0-win64-Setup.exe (via Windows IExpress)
#>
param(
    [switch]$SkipBuild,
    [string]$Version = "0.1.0"
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"

Push-Location $repoRoot
try {
    if (-not $SkipBuild) {
        Write-Host "[1/4] Building Release binary (nle-app, Windows GUI subsystem)..."
        cargo build --release -p nle-app
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
    }

    $distRoot = Join-Path $repoRoot "dist"
    $stageDir = Join-Path $distRoot "AntigravityNLE"
    $stagePlugins = Join-Path $stageDir "plugins"
    $stageEffects = Join-Path $stagePlugins "effects"

    Write-Host "[2/4] Staging standalone portable folder: $stageDir"
    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path $stageEffects | Out-Null

    $srcExe = Join-Path $repoRoot "target\release\nle-app.exe"
    if (-not (Test-Path $srcExe)) { throw "Missing release binary: $srcExe" }
    Copy-Item -Force $srcExe (Join-Path $stageDir "AntigravityNLE.exe")

    # Copy the 5 required FFmpeg runtime DLLs
    $dllSearchDir = Join-Path $repoRoot "target\release"
    if (-not (Test-Path (Join-Path $dllSearchDir "avcodec-61.dll"))) {
        $dllSearchDir = Join-Path $repoRoot ".ffmpeg\bin"
    }
    $requiredPrefixes = @("avcodec-", "avformat-", "avutil-", "swscale-", "swresample-")
    $copiedDlls = @()
    foreach ($prefix in $requiredPrefixes) {
        $match = Get-ChildItem $dllSearchDir -Filter "$prefix*.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $match) { throw "Required FFmpeg DLL matching '$prefix*.dll' not found in $dllSearchDir" }
        Copy-Item -Force $match.FullName (Join-Path $stageDir $match.Name)
        $copiedDlls += $match.Name
    }

    # Copy declarative AI manifests & sandboxed script effects
    Get-ChildItem (Join-Path $repoRoot "plugins") -Filter "*.json" -File | ForEach-Object {
        Copy-Item -Force $_.FullName (Join-Path $stagePlugins $_.Name)
    }
    if (Test-Path (Join-Path $repoRoot "plugins\effects")) {
        Get-ChildItem (Join-Path $repoRoot "plugins\effects") -Filter "*.json" -File | ForEach-Object {
            Copy-Item -Force $_.FullName (Join-Path $stageEffects $_.Name)
        }
    }

    # Verify standalone portability from a clean PATH & foreign working directory
    Write-Host "[3/4] Running isolated standalone smoke test..."
    $savedPath = $env:PATH
    try {
        $env:PATH = "C:\Windows\System32;C:\Windows"
        $p = Start-Process -FilePath (Join-Path $stageDir "AntigravityNLE.exe") `
            -ArgumentList "--headless-smoke" `
            -WorkingDirectory $env:TEMP `
            -Wait -PassThru -NoNewWindow
        if ($p.ExitCode -ne 0) {
            throw "Standalone smoke test failed with exit code $($p.ExitCode)"
        }
    } finally {
        $env:PATH = $savedPath
    }
    Write-Host "      Standalone smoke test PASSED (isolated PATH + TEMP cwd, exit code 0)."

    # Build single-file Setup EXE via native C++20 SFX stub + appended payload.zip
    Write-Host "[4/4] Building single-file Windows Setup EXE..."
    $sfxTmp = Join-Path $distRoot "_sfx_tmp"
    if (Test-Path $sfxTmp) { Remove-Item -Recurse -Force $sfxTmp }
    New-Item -ItemType Directory -Force -Path $sfxTmp | Out-Null

    $archivePath = Join-Path $sfxTmp "payload.zip"
    tar.exe -a -cf $archivePath -C $stageDir .
    if ($LASTEXITCODE -ne 0) { throw "tar.exe failed to create payload.zip" }

    $stubExe = Join-Path $sfxTmp "sfx_stub.exe"
    $sfxSrc = Join-Path $repoRoot "scripts\sfx_installer.cpp"
    g++ -std=c++20 -O2 -s -mwindows -municode -static-libgcc -static-libstdc++ -static `
        $sfxSrc -o $stubExe -lshell32 -luser32
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $stubExe)) {
        throw "Failed to compile C++20 SFX stub"
    }

    $setupExe = Join-Path $distRoot "AntigravityNLE-$Version-win64-Setup.exe"
    if (Test-Path $setupExe) { Remove-Item -Force $setupExe }

    # Concatenate [sfx_stub.exe][payload.zip][uint64 payload_size]["NLESFX01"]
    $outStream = [System.IO.File]::Create($setupExe)
    try {
        foreach ($part in @($stubExe, $archivePath)) {
            $inStream = [System.IO.File]::OpenRead($part)
            try {
                $inStream.CopyTo($outStream)
            } finally {
                $inStream.Dispose()
            }
        }
        $payloadLen = [uint64](Get-Item $archivePath).Length
        $lenBytes = [System.BitConverter]::GetBytes($payloadLen)
        $magicBytes = [System.Text.Encoding]::ASCII.GetBytes("NLESFX01")
        $outStream.Write($lenBytes, 0, $lenBytes.Length)
        $outStream.Write($magicBytes, 0, $magicBytes.Length)
    } finally {
        $outStream.Dispose()
    }

    Remove-Item -Recurse -Force $sfxTmp

    # End-to-end test the single-file Setup EXE into a temp directory
    $verifyDir = Join-Path $env:TEMP "AntigravityNLE_SetupVerify"
    if (Test-Path $verifyDir) { Remove-Item -Recurse -Force $verifyDir }
    $inst = Start-Process -FilePath $setupExe `
        -ArgumentList "--install-dir `"$verifyDir`" --no-shortcut --no-launch" `
        -Wait -PassThru
    if ($inst.ExitCode -ne 0) {
        throw "Setup EXE extraction test failed with exit code $($inst.ExitCode)"
    }
    $savedPath2 = $env:PATH
    try {
        $env:PATH = "C:\Windows\System32;C:\Windows"
        $smoke2 = Start-Process -FilePath (Join-Path $verifyDir "AntigravityNLE.exe") `
            -ArgumentList "--headless-smoke" `
            -WorkingDirectory $env:TEMP `
            -Wait -PassThru -NoNewWindow
        if ($smoke2.ExitCode -ne 0) {
            throw "Extracted Setup EXE smoke test failed with exit code $($smoke2.ExitCode)"
        }
    } finally {
        $env:PATH = $savedPath2
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $verifyDir
    }
    Write-Host "      Single-file Setup EXE end-to-end extraction & smoke test PASSED."

    # Size summary
    $unpackedBytes = (Get-ChildItem -Recurse -File $stageDir | Measure-Object -Property Length -Sum).Sum
    $exeBytes = (Get-Item (Join-Path $stageDir "AntigravityNLE.exe")).Length
    $setupBytes = (Get-Item $setupExe).Length
    Write-Host ""
    Write-Host "=== WINDOWS PACKAGE READY ==="
    Write-Host "Portable EXE  : $(Join-Path $stageDir 'AntigravityNLE.exe') ($([math]::Round($exeBytes / 1MB, 2)) MiB)"
    Write-Host "Portable Dir  : $stageDir ($([math]::Round($unpackedBytes / 1MB, 2)) MiB total, budget < 400 MiB)"
    Write-Host "Single Setup  : $setupExe ($([math]::Round($setupBytes / 1MB, 2)) MiB single-file installer)"
} finally {
    Pop-Location
}
