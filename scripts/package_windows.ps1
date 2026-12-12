<#
.SYNOPSIS
  Packages EditorHub for Windows (x86_64) into per-version folders with automatic backups:
    1. Standalone portable folder: dist/v<Version>/EditorHub/EditorHub.exe (+ 5 FFmpeg DLLs + plugins/ + assets/luts/ + presets/encoder/)
    2. Portable ZIP archive: dist/v<Version>/EditorHub-<Version>-win64-portable.zip
    3. Single-file Windows Setup EXE: dist/v<Version>/EditorHub-<Version>-win64-Setup.exe (native Win32 GUI setup wizard)
    4. Checksums manifest: dist/v<Version>/SHA256SUMS.txt
    5. Timestamped archive backup: dist/backups/v<Version>/<yyyyMMdd-HHmmss>/
#>
param(
    [switch]$SkipBuild,
    [string]$Version = "1.0.1"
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
    $versionDir = Join-Path $distRoot "v$Version"
    $backupRoot = Join-Path $distRoot "backups\v$Version"
    $stageDir = Join-Path $versionDir "EditorHub"
    $stagePlugins = Join-Path $stageDir "plugins"
    $stageEffects = Join-Path $stagePlugins "effects"

    # Auto-backup existing release archives for this version before rebuilding
    if (Test-Path $versionDir) {
        $prevArtifacts = Get-ChildItem -File $versionDir -ErrorAction SilentlyContinue | Where-Object {
            $_.Name -like "*.exe" -or $_.Name -like "*.zip" -or $_.Name -eq "SHA256SUMS.txt"
        }
        if ($prevArtifacts) {
            $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
            $prevBackupDir = Join-Path $backupRoot "prev-$stamp"
            New-Item -ItemType Directory -Force -Path $prevBackupDir | Out-Null
            foreach ($pa in $prevArtifacts) {
                Copy-Item -Force $pa.FullName (Join-Path $prevBackupDir $pa.Name)
            }
            Write-Host "      Backed up previous v$Version artifacts to $prevBackupDir"
        }
    }

    Write-Host "[2/4] Staging standalone portable folder: $stageDir"
    New-Item -ItemType Directory -Force -Path $versionDir | Out-Null
    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path $stageEffects | Out-Null

    $srcExe = Join-Path $repoRoot "target\release\nle-app.exe"
    if (-not (Test-Path $srcExe)) { throw "Missing release binary: $srcExe" }
    Copy-Item -Force $srcExe (Join-Path $stageDir "EditorHub.exe")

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
    # Copy curated 3D .cube LUT presets when present
    if (Test-Path (Join-Path $repoRoot "assets\luts")) {
        $cubeFiles = Get-ChildItem (Join-Path $repoRoot "assets\luts") -Filter "*.cube" -File -ErrorAction SilentlyContinue
        if ($cubeFiles) {
            $stageLuts = Join-Path $stageDir "assets\luts"
            New-Item -ItemType Directory -Force -Path $stageLuts | Out-Null
            foreach ($cf in $cubeFiles) {
                Copy-Item -Force $cf.FullName (Join-Path $stageLuts $cf.Name)
            }
        }
    }
    # Copy declarative Media Encoder presets
    if (Test-Path (Join-Path $repoRoot "presets\encoder")) {
        $encPresets = Get-ChildItem (Join-Path $repoRoot "presets\encoder") -Filter "*.json" -File -ErrorAction SilentlyContinue
        if ($encPresets) {
            $stagePresets = Join-Path $stageDir "presets\encoder"
            New-Item -ItemType Directory -Force -Path $stagePresets | Out-Null
            foreach ($pf in $encPresets) {
                Copy-Item -Force $pf.FullName (Join-Path $stagePresets $pf.Name)
            }
        }
    }

    # Package hygiene audit: forbid debug symbols, logs, temp media, or project secrets
    $forbidden = Get-ChildItem -Recurse -File $stageDir | Where-Object {
        $_.Extension -in @(".pdb", ".log", ".tmp", ".proj", ".mp4", ".mkv", ".wav", ".gguf", ".onnx")
    }
    if ($forbidden) {
        throw "Package hygiene check failed; forbidden files staged: $($forbidden.Name -join ', ')"
    }

    # Verify standalone portability from a clean PATH & foreign working directory
    Write-Host "[3/4] Running isolated standalone smoke test..."
    $savedPath = $env:PATH
    try {
        $env:PATH = "C:\Windows\System32;C:\Windows"
        $p = Start-Process -FilePath (Join-Path $stageDir "EditorHub.exe") `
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
    $sfxTmp = Join-Path $versionDir "_sfx_tmp"
    if (Test-Path $sfxTmp) { Remove-Item -Recurse -Force $sfxTmp }
    New-Item -ItemType Directory -Force -Path $sfxTmp | Out-Null

    $archivePath = Join-Path $sfxTmp "payload.zip"
    tar.exe -a -cf $archivePath -C $stageDir .
    if ($LASTEXITCODE -ne 0) { throw "tar.exe failed to create payload.zip" }

    $stubExe = Join-Path $sfxTmp "sfx_stub.exe"
    $sfxSrc = Join-Path $repoRoot "scripts\sfx_installer.cpp"
    g++ -std=c++20 -Wall -Wextra -O2 -s -mwindows -municode -static-libgcc -static-libstdc++ -static `
        $sfxSrc -o $stubExe -lshell32 -luser32 -lgdi32 -lcomctl32 -lole32 -ladvapi32
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $stubExe)) {
        throw "Failed to compile C++20 SFX stub"
    }
    $selfTest = Start-Process -FilePath $stubExe -ArgumentList "--self-test" -Wait -PassThru
    if ($selfTest.ExitCode -ne 0) {
        throw "SFX installer checkbox/script self-test failed with exit code $($selfTest.ExitCode)"
    }
    Write-Host "      SFX installer checkbox & script self-test PASSED."

    $setupExe = Join-Path $versionDir "EditorHub-$Version-win64-Setup.exe"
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

    # Also create portable ZIP archive
    $portableZip = Join-Path $versionDir "EditorHub-$Version-win64-portable.zip"
    if (Test-Path $portableZip) { Remove-Item -Force $portableZip }
    tar.exe -a -cf $portableZip -C $versionDir "EditorHub"
    if ($LASTEXITCODE -ne 0) { throw "tar.exe failed to create $portableZip" }

    # End-to-end test the single-file Setup EXE into a temp directory
    $verifyDir = Join-Path $env:TEMP "EditorHub_SetupVerify"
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
        $smoke2 = Start-Process -FilePath (Join-Path $verifyDir "EditorHub.exe") `
            -ArgumentList "--headless-smoke" `
            -WorkingDirectory $env:TEMP `
            -Wait -PassThru -NoNewWindow
        if ($smoke2.ExitCode -ne 0) {
            throw "Extracted Setup EXE smoke test failed with exit code $($smoke2.ExitCode)"
        }

        # Verify in-place upgrade preserves user data (.autosave) and succeeds cleanly
        $keepDir = Join-Path $verifyDir ".autosave"
        New-Item -ItemType Directory -Force -Path $keepDir | Out-Null
        $keepFile = Join-Path $keepDir "user_keep.txt"
        [System.IO.File]::WriteAllText($keepFile, "keep")
        $upg = Start-Process -FilePath $setupExe `
            -ArgumentList "--install-dir `"$verifyDir`" --no-shortcut --no-launch" `
            -Wait -PassThru
        if ($upg.ExitCode -ne 0) {
            throw "Setup EXE in-place upgrade test failed with exit code $($upg.ExitCode)"
        }
        if (-not (Test-Path $keepFile)) {
            throw "In-place upgrade removed existing user data: $keepFile"
        }
        $smoke3 = Start-Process -FilePath (Join-Path $verifyDir "EditorHub.exe") `
            -ArgumentList "--headless-smoke" `
            -WorkingDirectory $env:TEMP `
            -Wait -PassThru -NoNewWindow
        if ($smoke3.ExitCode -ne 0) {
            throw "Upgraded Setup EXE smoke test failed with exit code $($smoke3.ExitCode)"
        }
    } finally {
        $env:PATH = $savedPath2
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $verifyDir
    }
    Write-Host "      Single-file Setup EXE end-to-end extraction & smoke test PASSED."

    # Size & checksum summary + SHA256SUMS.txt
    $unpackedBytes = (Get-ChildItem -Recurse -File $stageDir | Measure-Object -Property Length -Sum).Sum
    if ($unpackedBytes -ge (400L * 1024L * 1024L)) {
        throw "Unpacked portable footprint ($unpackedBytes bytes) exceeds 400 MB budget!"
    }
    $exeBytes = (Get-Item (Join-Path $stageDir "EditorHub.exe")).Length
    $setupBytes = (Get-Item $setupExe).Length
    $zipBytes = (Get-Item $portableZip).Length
    $setupHash = (Get-FileHash $setupExe -Algorithm SHA256).Hash.ToLower()
    $zipHash = (Get-FileHash $portableZip -Algorithm SHA256).Hash.ToLower()

    $sumsPath = Join-Path $versionDir "SHA256SUMS.txt"
    $sumsLines = @(
        "# EditorHub v$Version (Windows x64) SHA-256 Checksums"
        "# Unpacked Portable Footprint: $unpackedBytes bytes ($([math]::Round($unpackedBytes / 1MB, 2)) MiB, budget < 400 MiB)"
        "# $(Split-Path -Leaf $setupExe): $setupBytes bytes ($([math]::Round($setupBytes / 1MB, 2)) MiB)"
        "# $(Split-Path -Leaf $portableZip): $zipBytes bytes ($([math]::Round($zipBytes / 1MB, 2)) MiB)"
        "$setupHash  $(Split-Path -Leaf $setupExe)"
        "$zipHash  $(Split-Path -Leaf $portableZip)"
    )
    [System.IO.File]::WriteAllText($sumsPath, ($sumsLines -join "`n") + "`n", (New-Object System.Text.UTF8Encoding($false)))

    # Archive clean cold backup snapshot for this build
    $buildStamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $buildBackupDir = Join-Path $backupRoot $buildStamp
    New-Item -ItemType Directory -Force -Path $buildBackupDir | Out-Null
    Copy-Item -Force $setupExe, $portableZip, $sumsPath $buildBackupDir

    Write-Host ""
    Write-Host "=== WINDOWS PACKAGE READY (v$Version) ==="
    Write-Host "Version Dir   : $versionDir"
    Write-Host "Portable EXE  : $(Join-Path $stageDir 'EditorHub.exe') ($([math]::Round($exeBytes / 1MB, 2)) MiB)"
    Write-Host "Portable Dir  : $stageDir ($([math]::Round($unpackedBytes / 1MB, 2)) MiB total, budget < 400 MiB)"
    Write-Host "Portable ZIP  : $portableZip ($([math]::Round($zipBytes / 1MB, 2)) MiB) | SHA256: $zipHash"
    Write-Host "Single Setup  : $setupExe ($([math]::Round($setupBytes / 1MB, 2)) MiB) | SHA256: $setupHash"
    Write-Host "Checksums     : $sumsPath"
    Write-Host "Backup Dir    : $buildBackupDir"
} finally {
    Pop-Location
}
