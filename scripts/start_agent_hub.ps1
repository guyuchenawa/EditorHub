<#
.SYNOPSIS
  Idempotently starts the shared gilbarbara/agent-hub-mcp HTTP/SSE server on http://127.0.0.1:3737/mcp
  backed by persistent shared FileStorage at C:\Users\Administrator\.agent-hub (AGENT_HUB_DATA_DIR).
  If already running, reuses the existing instance cleanly.
#>
param(
    [int]$Port = 3737,
    [string]$DataDir = "$env:USERPROFILE\.agent-hub"
)

$ErrorActionPreference = "Stop"
$pingUrl = "http://127.0.0.1:$Port/ping"
$mcpUrl = "http://127.0.0.1:$Port/mcp"
$httpEntry = "$env:APPDATA\npm\node_modules\agent-hub-mcp\dist\index-http.js"

function Test-AgentHubAlive {
    try {
        $resp = Invoke-RestMethod -Uri $pingUrl -TimeoutSec 2
        if ($resp.status -eq "ok") { return $resp }
        return $null
    } catch {
        return $null
    }
}

$alive = Test-AgentHubAlive
if ($null -ne $alive) {
    Write-Host "[OK] gilbarbara/agent-hub-mcp HTTP server already running at $mcpUrl"
    Write-Host "     DataDir : $DataDir"
    exit 0
}

if (-not (Test-Path $httpEntry)) {
    Write-Host "[INSTALL] Installing gilbarbara/agent-hub-mcp globally via npm..."
    npm install -g agent-hub-mcp@latest
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $httpEntry)) {
        throw "Failed to install agent-hub-mcp (missing $httpEntry)"
    }
}

New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
$workRoot = [System.IO.Path]::GetPathRoot((Resolve-Path $PSScriptRoot).Path)
if ([string]::IsNullOrWhiteSpace($workRoot)) { $workRoot = "D:\" }
Write-Host "[START] Launching gilbarbara/agent-hub-mcp HTTP server on port $Port (DataDir: $DataDir, Cwd: $workRoot)..."
$env:PORT = "$Port"
$env:AGENT_HUB_DATA_DIR = $DataDir
Start-Process -FilePath "node" -ArgumentList "`"$httpEntry`"" -WorkingDirectory $workRoot -WindowStyle Hidden | Out-Null

for ($i = 0; $i -lt 15; $i++) {
    Start-Sleep -Milliseconds 400
    $alive = Test-AgentHubAlive
    if ($null -ne $alive) {
        Write-Host "[OK] gilbarbara/agent-hub-mcp HTTP server ready at $mcpUrl (DataDir: $DataDir)"
        exit 0
    }
}

throw "agent-hub-mcp HTTP server failed to respond at $pingUrl within 6 seconds."
