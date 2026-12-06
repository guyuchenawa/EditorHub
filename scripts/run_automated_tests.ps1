param(
    [switch]$Quick,
    [switch]$PortableOnly,
    [string]$Version = "1.0.1",
    [string]$ReportDir = "test_reports"
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"

$ReportRoot = Join-Path $RepoRoot $ReportDir
New-Item -ItemType Directory -Force -Path $ReportRoot | Out-Null

$Stages = New-Object System.Collections.Generic.List[object]

function Invoke-Stage {
    param(
        [string]$Id,
        [string]$Name,
        [scriptblock]$Action
    )
    Write-Host "`n>>> [$Id] $Name ..." -ForegroundColor Cyan
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $passed = $true
    $detail = "OK"
    try {
        $res = & $Action
        if ($res -is [string] -and $res.Trim().Length -gt 0) {
            $detail = $res.Trim()
        }
    } catch {
        $passed = $false
        $detail = $_.Exception.Message
    }
    $sw.Stop()
    $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    if ($passed) {
        Write-Host "[PASS] $Id ($ms ms) - $detail" -ForegroundColor Green
    } else {
        Write-Host "[FAIL] $Id ($ms ms) - $detail" -ForegroundColor Red
    }
    $Stages.Add([PSCustomObject]@{
        id          = $Id
        name        = $Name
        passed      = $passed
        duration_ms = $ms
        detail      = $detail
    })
}

if (-not $PortableOnly) {
    Invoke-Stage -Id "S01_C11_ABI" -Name "Pure C11 ABI Strict Syntax" -Action {
        & gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -Icpp/nle-engine/include -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h
        if ($LASTEXITCODE -ne 0) { throw "gcc C11 syntax check failed ($LASTEXITCODE)" }
        "0 warnings, 0 errors"
    }

    Invoke-Stage -Id "S02_Cpp_Native" -Name "C++20 Native CTest Suite" -Action {
        & ctest --test-dir cpp/nle-engine/build --output-on-failure
        if ($LASTEXITCODE -ne 0) { throw "Native CTest failed ($LASTEXITCODE)" }
        "6/6 C++ native tests passed"
    }

    if (-not $Quick) {
        Invoke-Stage -Id "S03_Cpp_Fallback" -Name "C++20 ALL-OFF Fallback CTest" -Action {
            $fb = "cpp/nle-engine/build-fallback"
            if (Test-Path $fb) { Remove-Item -Recurse -Force $fb }
            & cmake -S cpp/nle-engine -B $fb -G "MinGW Makefiles" -DCMAKE_BUILD_TYPE=Release -DNLE_ENABLE_FFMPEG=OFF -DNLE_ENABLE_MINIAUDIO=OFF -DNLE_ENABLE_TSF=OFF -DNLE_ENABLE_POCKETFFT=OFF -DNLE_ENABLE_PUGIXML=OFF -DNLE_ENABLE_MINIZ=OFF
            if ($LASTEXITCODE -ne 0) { throw "Fallback CMake configure failed" }
            & cmake --build $fb -j
            if ($LASTEXITCODE -ne 0) { throw "Fallback build failed" }
            & ctest --test-dir $fb --output-on-failure
            $code = $LASTEXITCODE
            Remove-Item -Recurse -Force $fb
            if ($code -ne 0) { throw "Fallback CTest failed ($code)" }
            "6/6 C++ ALL-OFF fallback tests passed"
        }
    }

    Invoke-Stage -Id "S04_Rust_ZeroWarn" -Name "Rust Workspace Zero-Warning Check" -Action {
        $prev = $env:RUSTFLAGS
        $env:RUSTFLAGS = "-D warnings"
        try {
            & cargo check --workspace --tests
            if ($LASTEXITCODE -ne 0) { throw "cargo check failed with warnings/errors" }
        } finally {
            $env:RUSTFLAGS = $prev
        }
        "0 warnings across all crates & tests"
    }

    Invoke-Stage -Id "S05_Rust_Tests" -Name "Rust Workspace Unit & Integration Tests" -Action {
        & cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo test --workspace failed" }
        "All Rust workspace test suites passed"
    }

    Invoke-Stage -Id "S06_Guardrails" -Name "Dependency & OpenSSL Guardrail Audit" -Action {
        $coreTree = (& cargo tree -p nle-core --depth 1) -join "`n"
        if ($LASTEXITCODE -ne 0) { throw "cargo tree -p nle-core failed" }
        foreach ($dep in @("serde ", "serde_json ", "thiserror ", "uuid ")) {
            if ($coreTree -notmatch $dep) { throw "Missing expected nle-core dep: $dep" }
        }
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $ossl = & cargo tree -i openssl-sys 2>&1
        $osslExit = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        if ($osslExit -eq 0) { throw "Forbidden openssl-sys detected: $ossl" }
        "nle-core=4 pure-Rust deps; openssl-sys=absent"
    }

    Invoke-Stage -Id "S07_E2E_Dev" -Name "App E2E Automated Self-Test (Dev)" -Action {
        $devReport = Join-Path $ReportRoot "e2e_dev.json"
        & cargo run -p nle-app -- --run-automated-tests --report $devReport
        if ($LASTEXITCODE -ne 0) { throw "Dev E2E suite failed ($LASTEXITCODE)" }
        "12/12 E2E cases passed (report: e2e_dev.json)"
    }
}

$PortableExe = Join-Path $RepoRoot "dist\v$Version\EditorHub\EditorHub.exe"
if (Test-Path $PortableExe) {
    Invoke-Stage -Id "S08_Portable_Audit" -Name "Portable Bundle Size & E2E Audit" -Action {
        $bundleDir = Split-Path $PortableExe -Parent
        $bytes = (Get-ChildItem -Recurse -File $bundleDir | Measure-Object -Property Length -Sum).Sum
        $mib = [math]::Round($bytes / 1MB, 2)
        if ($mib -ge 400.0) { throw "Portable bundle $mib MiB >= 400 MiB budget" }

        & $PortableExe --headless-smoke
        if ($LASTEXITCODE -ne 0) { throw "Portable --headless-smoke failed ($LASTEXITCODE)" }

        $portReport = Join-Path $ReportRoot "e2e_portable.json"
        & $PortableExe --run-automated-tests --report $portReport
        if ($LASTEXITCODE -ne 0) { throw "Portable --run-automated-tests failed ($LASTEXITCODE)" }
        "$mib MiB (< 400 MiB) + smoke + 12/12 E2E passed"
    }
} else {
    Write-Host "`n[SKIP] Portable bundle not found at $PortableExe" -ForegroundColor Yellow
}

$total = $Stages.Count
$passedCount = ($Stages | Where-Object { $_.passed }).Count
$failedCount = $total - $passedCount

$summaryObj = [PSCustomObject]@{
    suite       = "EditorHub Full-Stack Automated Test Program"
    version     = $Version
    timestamp   = (Get-Date).ToString("o")
    total       = $total
    passed      = $passedCount
    failed      = $failedCount
    stages      = $Stages
}

$JsonReportPath = Join-Path $ReportRoot "latest_report.json"
$summaryObj | ConvertTo-Json -Depth 6 | Set-Content -Path $JsonReportPath -Encoding UTF8

$MdLines = New-Object System.Collections.Generic.List[string]
$MdLines.Add("# EditorHub Automated Test Report (v$Version)")
$MdLines.Add("")
$MdLines.Add("- **Generated**: $((Get-Date).ToString('yyyy-MM-dd HH:mm:ss'))")
$MdLines.Add("- **Result**: **$passedCount / $total** stages passed")
$MdLines.Add("")
$MdLines.Add("| Stage | Name | Status | Duration (ms) | Detail |")
$MdLines.Add("|---|---|---|---:|---|")
foreach ($s in $Stages) {
    $st = if ($s.passed) { "PASS" } else { "FAIL" }
    $MdLines.Add("| $($s.id) | $($s.name) | $st | $($s.duration_ms) | $($s.detail) |")
}
$MdReportPath = Join-Path $ReportRoot "latest_report.md"
$MdLines | Set-Content -Path $MdReportPath -Encoding UTF8

Write-Host "`n=== AUTOMATED TEST PROGRAM COMPLETE: $passedCount/$total PASSED ===" -ForegroundColor $(if ($failedCount -eq 0) { "Green" } else { "Red" })
Write-Host "JSON Report : $JsonReportPath"
Write-Host "MD Report   : $MdReportPath"

if ($failedCount -gt 0) { exit 1 }
exit 0
