<#
.SYNOPSIS
  Atomically updates root HANDOFF_STATE.json with current git branch/HEAD + ISO-8601 UTC heartbeat,
  and broadcasts the snapshot to gilbarbara/agent-hub-mcp (http://127.0.0.1:3737/mcp) if running.
#>
param(
    [string]$ActiveLead = "antigravity-lead",
    [ValidateSet("RUNNING", "HANDOFF_REQUESTED", "TAKEN_OVER", "COMPLETED", "ESCALATED")]
    [string]$Status = "RUNNING",
    [string]$CurrentSpec = "PROGRESS.md",
    [string]$CurrentStep = "Idle checkpoint",
    [int]$LeaseTimeoutMinutes = 10,
    [string]$HandoffReason = "",
    [string]$NextExactAction = "Continue next unfinished item in PROGRESS.md",
    [string]$HubUrl = "http://127.0.0.1:3737/mcp",
    [switch]$SkipBroadcast
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $branch = (git rev-parse --abbrev-ref HEAD).Trim()
    $commit = (git rev-parse HEAD).Trim()
    $utcNow = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ")
    $reasonVal = if ([string]::IsNullOrWhiteSpace($HandoffReason)) { $null } else { $HandoffReason }

    $state = [ordered]@{
        active_lead            = $ActiveLead
        status                 = $Status
        current_spec           = $CurrentSpec
        current_step           = $CurrentStep
        last_checkpoint_branch = $branch
        last_checkpoint_commit = $commit
        last_heartbeat_utc     = $utcNow
        lease_timeout_minutes  = $LeaseTimeoutMinutes
        handoff_reason         = $reasonVal
        next_exact_action      = $NextExactAction
    }

    $json = $state | ConvertTo-Json -Depth 5
    $outPath = Join-Path $repoRoot "HANDOFF_STATE.json"
    [System.IO.File]::WriteAllText($outPath, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "[OK] Updated $outPath (lead=$ActiveLead, status=$Status, commit=$($commit.Substring(0,7)), utc=$utcNow)"

    if (-not $SkipBroadcast) {
        $broadcastScript = @'
const fs = require('fs');
const [hubUrl, fromAgent, status, jsonPath] = process.argv.slice(2);
const payloadJson = fs.readFileSync(jsonPath, 'utf8').trim();
let sid = null, id = 1;
async function call(m, p) {
  const h = { 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream' };
  if (sid) h['mcp-session-id'] = sid;
  const r = await fetch(hubUrl, { method: 'POST', headers: h, body: JSON.stringify({ jsonrpc: '2.0', id: id++, method: m, params: p }) });
  sid = r.headers.get('mcp-session-id') || sid;
  const t = (await r.text()).trim();
  const js = t.startsWith('{') ? t : t.split(/\r?\n/).filter(l => l.startsWith('data:')).pop().slice(5).trim();
  return JSON.parse(js);
}
(async () => {
  await call('initialize', { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: fromAgent, version: '1.0.1' } });
  const msgType = status === 'HANDOFF_REQUESTED' ? 'task' : 'context';
  const priority = status === 'HANDOFF_REQUESTED' ? 'urgent' : 'normal';
  const res = await call('tools/call', {
    name: 'send_message',
    arguments: {
      from: fromAgent,
      to: 'all',
      type: msgType,
      priority,
      content: 'HANDOFF_STATE_SYNC\n```json\n' + payloadJson + '\n```',
      metadata: { event: 'handoff_state_sync', status }
    }
  });
  console.log('[HUB] Broadcast ok:', res.result?.content?.[0]?.text ?? 'sent');
})().catch(err => {
  console.log('[HUB] Broadcast skipped (HTTP server offline):', err.message);
});
'@
        $tmpScript = Join-Path $env:TEMP "editorhub_handoff_sync.cjs"
        [System.IO.File]::WriteAllText($tmpScript, $broadcastScript, (New-Object System.Text.UTF8Encoding($false)))
        node $tmpScript $HubUrl $ActiveLead $Status $outPath
        Remove-Item -Force -ErrorAction SilentlyContinue $tmpScript
    }
} finally {
    Pop-Location
}
