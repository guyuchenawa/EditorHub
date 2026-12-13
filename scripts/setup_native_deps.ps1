[CmdletBinding()]
param(
    [switch]$Force,
    [switch]$SkipOnError,
    [switch]$SkipFfmpeg,
    [switch]$SkipMiniaudio,
    [switch]$SkipThirdPartyHeaders
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$FfmpegDir = Join-Path $RepoRoot '.ffmpeg'
$MiniaudioDir = Join-Path $RepoRoot 'cpp\nle-engine\third_party\miniaudio'
$MiniaudioHeader = Join-Path $MiniaudioDir 'miniaudio.h'
$ThirdPartyRoot = Join-Path $RepoRoot 'cpp\nle-engine\third_party'

function Write-Info([string]$Msg) {
    Write-Host "[setup_native_deps] $Msg"
}

function Fail-Or-Warn([string]$Msg) {
    if ($SkipOnError) {
        Write-Warning "[setup_native_deps] $Msg (continuing because -SkipOnError is set)"
        return
    }
    throw $Msg
}

function Invoke-CurlDownload([string]$Url, [string]$OutFile) {
    Write-Info "Downloading $Url -> $OutFile"
    & curl.exe -fL --retry 3 --retry-delay 2 --connect-timeout 20 -o $OutFile $Url
    if ($LASTEXITCODE -ne 0) {
        Write-Info "curl.exe exited with $LASTEXITCODE; retrying via PowerShell Invoke-WebRequest..."
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            Invoke-WebRequest -Uri $Url -OutFile $OutFile -UseBasicParsing -TimeoutSec 45
        } catch {
            throw "Download failed (curl=$LASTEXITCODE, iwr=$($_.Exception.Message)) for $Url"
        }
    }
    if (-not (Test-Path $OutFile) -or (Get-Item $OutFile).Length -eq 0) {
        throw "Downloaded file is missing or empty: $OutFile"
    }
}

function Resolve-FfmpegUrl {
    # Prefer FFmpeg 7.1 LGPL shared build from BtbN/FFmpeg-Builds (fits < 110 MB DLL budget)
    $candidates = @(
        'https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-07-31-14-10/ffmpeg-n7.1.5-12-g1fdbca85aa-win64-lgpl-shared-7.1.zip',
        'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n7.1-latest-win64-lgpl-shared-7.1.zip',
        'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n8.1-latest-win64-lgpl-shared-8.1.zip'
    )

    try {
        $apiHeaders = @{ 'User-Agent' = 'nle-editor-setup' }
        $release = Invoke-RestMethod -Uri 'https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/tags/latest' -Headers $apiHeaders -TimeoutSec 15
        if ($release -and $release.assets) {
            $asset71 = $release.assets | Where-Object { $_.name -match '^ffmpeg-n7\.1.*win64-lgpl-shared.*\.zip$' } | Select-Object -First 1
            if ($asset71) {
                return $asset71.browser_download_url
            }
        }
        $releases = Invoke-RestMethod -Uri 'https://api.github.com/repos/BtbN/FFmpeg-Builds/releases?per_page=50' -Headers $apiHeaders -TimeoutSec 15
        foreach ($rel in $releases) {
            if ($rel.assets) {
                $asset71 = $rel.assets | Where-Object { $_.name -match '^ffmpeg-n7\.1.*win64-lgpl-shared.*\.zip$' } | Select-Object -First 1
                if ($asset71) {
                    return $asset71.browser_download_url
                }
            }
        }
    } catch {
        Write-Info "GitHub API lookup skipped ($($_.Exception.Message)); using direct BtbN release URL."
    }

    foreach ($url in $candidates) {
        & curl.exe -fsIL --connect-timeout 10 $url *> $null
        if ($LASTEXITCODE -eq 0) {
            return $url
        }
    }
    return $candidates[0]
}

$hadError = $false

# 1. Install FFmpeg win64-lgpl-shared into <repo>/.ffmpeg
if (-not $SkipFfmpeg) {
    $hasHeader = Test-Path (Join-Path $FfmpegDir 'include\libavcodec\avcodec.h')
    $hasImplib = Test-Path (Join-Path $FfmpegDir 'lib\libavcodec.dll.a')
    if ($Force -or -not ($hasHeader -and $hasImplib)) {
        $tmpRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("nle_ffmpeg_" + [System.Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force -Path $tmpRoot | Out-Null
        try {
            $zipPath = Join-Path $tmpRoot 'ffmpeg-win64-lgpl-shared.zip'
            $extractDir = Join-Path $tmpRoot 'extracted'
            New-Item -ItemType Directory -Force -Path $extractDir | Out-Null

            $url = Resolve-FfmpegUrl
            Invoke-CurlDownload -Url $url -OutFile $zipPath

            Write-Info "Extracting FFmpeg archive..."
            if (Get-Command tar.exe -ErrorAction SilentlyContinue) {
                & tar.exe -xf $zipPath -C $extractDir
                if ($LASTEXITCODE -ne 0) {
                    throw "tar.exe failed to extract $zipPath (exit code $LASTEXITCODE)"
                }
            } else {
                Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force
            }

            # Flatten BtbN top-level subfolder so include/, lib/, bin/ sit directly at .ffmpeg/
            $avcodecHeader = Get-ChildItem -Path $extractDir -Recurse -Filter 'avcodec.h' | Where-Object { $_.FullName -match 'include[\\/]libavcodec[\\/]avcodec\.h$' } | Select-Object -First 1
            if (-not $avcodecHeader) {
                throw "Extracted archive does not contain include/libavcodec/avcodec.h"
            }
            $sourceRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $avcodecHeader.FullName))

            if (Test-Path $FfmpegDir) {
                Remove-Item -Path $FfmpegDir -Recurse -Force
            }
            New-Item -ItemType Directory -Force -Path $FfmpegDir | Out-Null

            foreach ($sub in @('include', 'lib', 'bin')) {
                $srcSub = Join-Path $sourceRoot $sub
                if (-not (Test-Path $srcSub)) {
                    throw "Missing expected directory '$sub' in extracted FFmpeg package ($sourceRoot)"
                }
                Move-Item -Path $srcSub -Destination (Join-Path $FfmpegDir $sub)
            }
            foreach ($doc in @('LICENSE.txt', 'README.txt')) {
                $docPath = Join-Path $sourceRoot $doc
                if (Test-Path $docPath) {
                    Copy-Item -Path $docPath -Destination (Join-Path $FfmpegDir $doc) -Force
                }
            }
            Write-Info "FFmpeg installed and flattened at $FfmpegDir"
        } catch {
            $hadError = $true
            Fail-Or-Warn "FFmpeg installation failed: $($_.Exception.Message)"
        } finally {
            if (Test-Path $tmpRoot) {
                Remove-Item -Path $tmpRoot -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    } else {
        Write-Info "FFmpeg already present at $FfmpegDir (use -Force to reinstall)."
    }
}

# 2. Install single-header miniaudio.h into cpp/nle-engine/third_party/miniaudio/miniaudio.h
if (-not $SkipMiniaudio) {
    $hasMiniaudio = (Test-Path $MiniaudioHeader) -and ((Get-Item $MiniaudioHeader).Length -gt 100000)
    if ($Force -or -not $hasMiniaudio) {
        New-Item -ItemType Directory -Force -Path $MiniaudioDir | Out-Null
        $tmpMiniaudio = "$MiniaudioHeader.tmp"
        try {
            $miniaudioUrls = @(
                'https://raw.githubusercontent.com/mackron/miniaudio/0.11.21/miniaudio.h',
                'https://raw.githubusercontent.com/mackron/miniaudio/master/miniaudio.h'
            )
            $downloaded = $false
            foreach ($mUrl in $miniaudioUrls) {
                try {
                    Invoke-CurlDownload -Url $mUrl -OutFile $tmpMiniaudio
                    if ((Get-Item $tmpMiniaudio).Length -le 100000) {
                        throw "Downloaded miniaudio.h is smaller than expected minimum size"
                    }
                    $headerPreview = Get-Content -Path $tmpMiniaudio -TotalCount 40 -ErrorAction Stop | Out-String
                    if ($headerPreview -notmatch 'miniaudio') {
                        throw "Downloaded miniaudio.h failed validation check"
                    }
                    $downloaded = $true
                    break
                } catch {
                    Write-Info "Fallback from $mUrl ($($_.Exception.Message))"
                }
            }
            if (-not $downloaded) {
                throw "Failed to download miniaudio.h from all candidate URLs"
            }
            Move-Item -Path $tmpMiniaudio -Destination $MiniaudioHeader -Force
            Write-Info "miniaudio.h installed at $MiniaudioHeader ($((Get-Item $MiniaudioHeader).Length) bytes)"
        } catch {
            $hadError = $true
            if (Test-Path $tmpMiniaudio) {
                Remove-Item -Path $tmpMiniaudio -Force -ErrorAction SilentlyContinue
            }
            Fail-Or-Warn "miniaudio.h installation failed: $($_.Exception.Message)"
        }
    } else {
        Write-Info "miniaudio.h already present at $MiniaudioHeader (use -Force to reinstall)."
    }
}

# 2b. Install MinGW-w64-compatible single-header libraries (TinySoundFont, stb_image_write, PocketFFT)
if (-not $SkipThirdPartyHeaders) {
    $singleHeaders = @(
        @{
            Name = 'TinySoundFont (tsf.h)'
            RelPath = 'tsf\tsf.h'
            MinBytes = 20000
            MatchPattern = 'TSF_IMPLEMENTATION|tsf_load'
            Urls = @(
                'https://raw.githubusercontent.com/schellingb/TinySoundFont/master/tsf.h'
            )
        },
        @{
            Name = 'stb_image_write.h'
            RelPath = 'stb\stb_image_write.h'
            MinBytes = 20000
            MatchPattern = 'STB_IMAGE_WRITE_IMPLEMENTATION|stbi_write_png'
            Urls = @(
                'https://raw.githubusercontent.com/nothings/stb/master/stb_image_write.h'
            )
        },
        @{
            Name = 'stb_image.h'
            RelPath = 'stb\stb_image.h'
            MinBytes = 50000
            MatchPattern = 'STB_IMAGE_IMPLEMENTATION|stbi_load'
            Urls = @(
                'https://raw.githubusercontent.com/nothings/stb/master/stb_image.h'
            )
        },
        @{
            Name = 'PocketFFT (pocketfft_hdronly.h)'
            RelPath = 'pocketfft\pocketfft_hdronly.h'
            MinBytes = 20000
            MatchPattern = 'pocketfft'
            Urls = @(
                'https://raw.githubusercontent.com/mreineck/pocketfft/cpp/pocketfft_hdronly.h',
                'https://gitlab.mpcdf.mpg.de/mtr/pocketfft/-/raw/cpp/pocketfft_hdronly.h'
            )
        },
        @{
            Name = 'pugixml (pugiconfig.hpp)'
            RelPath = 'pugixml\pugiconfig.hpp'
            MinBytes = 500
            MatchPattern = 'HEADER_PUGICONFIG_HPP|PUGIXML'
            Urls = @(
                'https://raw.githubusercontent.com/zeux/pugixml/v1.14/src/pugiconfig.hpp',
                'https://raw.githubusercontent.com/zeux/pugixml/master/src/pugiconfig.hpp'
            )
        },
        @{
            Name = 'pugixml (pugixml.hpp)'
            RelPath = 'pugixml\pugixml.hpp'
            MinBytes = 30000
            MatchPattern = 'HEADER_PUGIXML_HPP|xml_document'
            Urls = @(
                'https://raw.githubusercontent.com/zeux/pugixml/v1.14/src/pugixml.hpp',
                'https://raw.githubusercontent.com/zeux/pugixml/master/src/pugixml.hpp'
            )
        },
        @{
            Name = 'pugixml (pugixml.cpp)'
            RelPath = 'pugixml\pugixml.cpp'
            MinBytes = 100000
            MatchPattern = 'pugixml\.hpp|PUGIXML'
            Urls = @(
                'https://raw.githubusercontent.com/zeux/pugixml/v1.14/src/pugixml.cpp',
                'https://raw.githubusercontent.com/zeux/pugixml/master/src/pugixml.cpp'
            )
        }
    )

    foreach ($spec in $singleHeaders) {
        $dstPath = Join-Path $ThirdPartyRoot $spec.RelPath
        $dstDir = Split-Path -Parent $dstPath
        $hasFile = (Test-Path $dstPath) -and ((Get-Item $dstPath).Length -ge $spec.MinBytes)
        if ($Force -or -not $hasFile) {
            New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
            $tmpFile = "$dstPath.tmp"
            try {
                $downloaded = $false
                foreach ($u in $spec.Urls) {
                    try {
                        Invoke-CurlDownload -Url $u -OutFile $tmpFile
                        if ((Get-Item $tmpFile).Length -lt $spec.MinBytes) {
                            throw "Downloaded $($spec.Name) is smaller than $($spec.MinBytes) bytes"
                        }
                        $preview = Get-Content -Path $tmpFile -TotalCount 120 -ErrorAction Stop | Out-String
                        if ($preview -notmatch $spec.MatchPattern) {
                            throw "Downloaded $($spec.Name) failed validation check"
                        }
                        $downloaded = $true
                        break
                    } catch {
                        Write-Info "Fallback from $u ($($_.Exception.Message))"
                    }
                }
                if (-not $downloaded) {
                    throw "Failed to download $($spec.Name) from all candidate URLs"
                }
                Move-Item -Path $tmpFile -Destination $dstPath -Force
                Write-Info "$($spec.Name) installed at $dstPath ($((Get-Item $dstPath).Length) bytes)"
            } catch {
                $hadError = $true
                if (Test-Path $tmpFile) {
                    Remove-Item -Path $tmpFile -Force -ErrorAction SilentlyContinue
                }
                Fail-Or-Warn "$($spec.Name) installation failed: $($_.Exception.Message)"
            }
        } else {
            Write-Info "$($spec.Name) already present at $dstPath (use -Force to reinstall)."
        }
    }

    # Install amalgamated miniz (miniz.h + miniz.c) from official release zip
    $minizDir = Join-Path $ThirdPartyRoot 'miniz'
    $minizH = Join-Path $minizDir 'miniz.h'
    $minizC = Join-Path $minizDir 'miniz.c'
    $hasMiniz = (Test-Path $minizH) -and (Test-Path $minizC) -and ((Get-Item $minizC).Length -ge 100000)
    if ($Force -or -not $hasMiniz) {
        $tmpMiniz = Join-Path ([System.IO.Path]::GetTempPath()) ("nle_miniz_" + [System.Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force -Path $tmpMiniz | Out-Null
        New-Item -ItemType Directory -Force -Path $minizDir | Out-Null
        try {
            $zipPath = Join-Path $tmpMiniz 'miniz.zip'
            $extractDir = Join-Path $tmpMiniz 'ext'
            New-Item -ItemType Directory -Force -Path $extractDir | Out-Null
            $minizUrls = @(
                'https://github.com/richgel999/miniz/releases/download/3.0.2/miniz-3.0.2.zip',
                'https://github.com/richgel999/miniz/releases/download/3.0.1/miniz-3.0.1.zip'
            )
            $dl = $false
            foreach ($u in $minizUrls) {
                try {
                    Invoke-CurlDownload -Url $u -OutFile $zipPath
                    $dl = $true
                    break
                } catch {
                    Write-Info "Fallback from $u ($($_.Exception.Message))"
                }
            }
            if (-not $dl) { throw "Failed to download miniz release archive" }
            if (Get-Command tar.exe -ErrorAction SilentlyContinue) {
                & tar.exe -xf $zipPath -C $extractDir
                if ($LASTEXITCODE -ne 0) { throw "tar.exe failed extracting miniz.zip" }
            } else {
                Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force
            }
            $srcH = Get-ChildItem -Path $extractDir -Recurse -Filter 'miniz.h' | Select-Object -First 1
            $srcC = Get-ChildItem -Path $extractDir -Recurse -Filter 'miniz.c' | Select-Object -First 1
            if (-not $srcH -or -not $srcC) {
                throw "miniz archive missing amalgamated miniz.h / miniz.c"
            }
            Copy-Item -Path $srcH.FullName -Destination $minizH -Force
            Copy-Item -Path $srcC.FullName -Destination $minizC -Force
            Write-Info "miniz installed at $minizDir (miniz.h=$($srcH.Length) B, miniz.c=$($srcC.Length) B)"
        } catch {
            $hadError = $true
            Fail-Or-Warn "miniz installation failed: $($_.Exception.Message)"
        } finally {
            if (Test-Path $tmpMiniz) {
                Remove-Item -Path $tmpMiniz -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    } else {
        Write-Info "miniz already present at $minizDir (use -Force to reinstall)."
    }
}

# 3. Verify FFmpeg layout, import libraries, and runtime DLL dependency closure (< 110 MB)
if (-not $SkipFfmpeg -and (Test-Path $FfmpegDir)) {
    $reqHeader = Join-Path $FfmpegDir 'include\libavcodec\avcodec.h'
    $reqImportLibs = @(
        'libavcodec.dll.a',
        'libavformat.dll.a',
        'libavutil.dll.a',
        'libswscale.dll.a',
        'libswresample.dll.a'
    )
    if (-not (Test-Path $reqHeader)) {
        Fail-Or-Warn "Missing FFmpeg header: $reqHeader"
    } else {
        Write-Info "Verified header: $reqHeader"
    }

    foreach ($imp in $reqImportLibs) {
        $impPath = Join-Path (Join-Path $FfmpegDir 'lib') $imp
        if (-not (Test-Path $impPath)) {
            Fail-Or-Warn "Missing FFmpeg MinGW import library: $impPath"
        } else {
            Write-Info "Verified import lib: $imp"
        }
    }

    $binDir = Join-Path $FfmpegDir 'bin'
    $corePatterns = @('avcodec-*.dll', 'avformat-*.dll', 'avutil-*.dll', 'swscale-*.dll', 'swresample-*.dll')
    $queue = [System.Collections.Generic.Queue[string]]::new()
    $visited = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)

    foreach ($pat in $corePatterns) {
        $match = Get-ChildItem -Path $binDir -Filter $pat -File | Select-Object -First 1
        if (-not $match) {
            Fail-Or-Warn "Missing core FFmpeg DLL matching $pat in $binDir"
        } else {
            if ($visited.Add($match.Name)) {
                $queue.Enqueue($match.FullName)
            }
        }
    }

    $hasObjdump = [bool](Get-Command objdump -ErrorAction SilentlyContinue)
    while ($queue.Count -gt 0) {
        $dllPath = $queue.Dequeue()
        if ($hasObjdump) {
            $lines = & objdump -p $dllPath 2>$null | Select-String -Pattern 'DLL Name:\s+(\S+)'
            foreach ($m in $lines) {
                $depName = $m.Matches[0].Groups[1].Value
                $depInBin = Join-Path $binDir $depName
                if ((Test-Path $depInBin) -and $visited.Add($depName)) {
                    $queue.Enqueue($depInBin)
                }
            }
        }
    }

    [long]$totalBytes = 0
    Write-Info "Required runtime FFmpeg DLLs (objdump closure):"
    foreach ($dllName in ($visited | Sort-Object)) {
        $f = Get-Item (Join-Path $binDir $dllName)
        $totalBytes += $f.Length
        $mb = [math]::Round($f.Length / 1MB, 2)
        Write-Info ("  - {0}: {1:N0} bytes ({2} MB)" -f $dllName, $f.Length, $mb)
    }
    $totalMb = [math]::Round($totalBytes / 1MB, 2)
    Write-Info ("Total required FFmpeg runtime DLL footprint: {0:N0} bytes ({1} MB)" -f $totalBytes, $totalMb)
    if ($totalBytes -ge (110L * 1024L * 1024L)) {
        Fail-Or-Warn "FFmpeg runtime DLL size ($totalMb MB) exceeds 110 MB guardrail!"
    }
}

if ($hadError -and -not $SkipOnError) {
    exit 1
}
Write-Info "Done."
