<#
.SYNOPSIS
  Upsert an AI agent session row into a JSON file watched by CoreDeck.
.EXAMPLE
  .\report-session.ps1 -File .\sessions.json -Id claude-feat -Tool claude -Title "Refactor renderer" -Status WORKING -Note "Running unit tests"
#>
param(
    [Parameter(Mandatory)][string]$File,
    [Parameter(Mandatory)][string]$Id,
    [string]$Tool = "agent",
    [Parameter(Mandatory)][string]$Title,
    [ValidateSet("WORKING","RUNNING","WAITING","PAUSED","DONE","MERGED","CLOSED")]
    [string]$Status = "WORKING",
    [string]$Note = "",
    [string]$Pr = ""
)

$ErrorActionPreference = "Stop"
$dir = Split-Path -Parent $File
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }

$rows = @()
if (Test-Path $File) {
    $raw = Get-Content -LiteralPath $File -Raw -Encoding UTF8
    if ($raw -and $raw.Trim()) {
        $parsed = $raw | ConvertFrom-Json
        if ($parsed -is [System.Array]) { $rows = @($parsed) } elseif ($parsed) { $rows = @($parsed) }
    }
}

$nowIso = (Get-Date).ToUniversalTime().ToString("o")
$existing = $rows | Where-Object { $_.id -eq $Id } | Select-Object -First 1
$started = if ($existing -and $existing.started) { $existing.started } else { $nowIso }
$rows = @($rows | Where-Object { $_.id -ne $Id })

$entry = [ordered]@{
    id      = $Id
    tool    = $Tool.ToLowerInvariant()
    title   = $Title
    status  = $Status.ToUpperInvariant()
    note    = $Note
    started = $started
    updated = $nowIso
}
if ($Pr) { $entry.pr = $Pr }

$rows += [pscustomobject]$entry
$json = ConvertTo-Json -InputObject @($rows) -Depth 4
[System.IO.File]::WriteAllText($File, $json, [System.Text.UTF8Encoding]::new($false))
