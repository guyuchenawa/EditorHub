<#
.SYNOPSIS
  Idempotently ensures the shared local Agent Hub MCP (cursor-bridge) is running on http://127.0.0.1:3847.
  If already running, reuses the existing persistent daemon and reports online peers.
#>
param(
    [string]$HubUrl = "http://127.0.0.1:3847",
    [string]$BridgeExe = "$env:USERPROFILE\.gemini\config\plugins\cursor-bridge\bin\cursor-bridge.exe"
)

$ErrorActionPreference = "Stop"

function Test-HubAlive {
    try {
        $resp = Invoke-RestMethod -Uri "$HubUrl/api/status" -TimeoutSec 2
        return $resp
    } catch {
        return $null
    }
}

$status = Test-HubAlive
if ($null -ne $status) {
    $peers = ($status.peers | ForEach-Object { "$($_.client)(online=$($_.online))" }) -join ", "
    Write-Host "[OK] Shared Agent Hub already running at $HubUrl"
    Write-Host "     DataDir : $($status.dataDir)"
    Write-Host "     Peers   : $peers"
    exit 0
}

if (-not (Test-Path $BridgeExe)) {
    throw "cursor-bridge executable not found at: $BridgeExe"
}

Write-Host "[START] Launching shared Agent Hub daemon: $BridgeExe"
Start-Process -FilePath $BridgeExe -ArgumentList "serve" -WindowStyle Hidden | Out-Null

for ($i = 0; $i -lt 10; $i++) {
    Start-Sleep -Milliseconds 500
    $status = Test-HubAlive
    if ($null -ne $status) {
        Write-Host "[OK] Shared Agent Hub started at $HubUrl (DataDir: $($status.dataDir))"
        exit 0
    }
}

throw "Agent Hub failed to respond at $HubUrl within 5 seconds."
