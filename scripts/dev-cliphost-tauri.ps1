#!/usr/bin/env pwsh
# ClipHost Tauri (coexist) — does not stop C# IntelliTools.ClipHost
param(
    [Parameter(Position = 0)]
    [ValidateSet('start', 'check', 'test', 'status')]
    [string] $Action = 'start',

    [int] $Port = 28965
)

$ErrorActionPreference = 'Stop'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$HostRoot = Join-Path $RepoRoot 'host'
$taskPinnedRustc = & rustup which --toolchain 1.91.0 rustc
if ($LASTEXITCODE -ne 0) { throw 'Install the project toolchain: rustup toolchain install 1.91.0 --profile minimal' }
$env:RUSTC = $taskPinnedRustc.Trim()

$env:INTELLITOOLS_CLIPHOST_TAURI_PORT = "$Port"
$env:BETTERCLIP_TAURI_DATA_ROOT = if ($env:BETTERCLIP_TAURI_DATA_ROOT) {
    $env:BETTERCLIP_TAURI_DATA_ROOT
} else {
    Join-Path $env:LOCALAPPDATA 'BetterClipTauri'
}

Write-Host "ClipHost Tauri data: $($env:BETTERCLIP_TAURI_DATA_ROOT)"
Write-Host "ClipHost Tauri port: $Port (C# ClipHost stays on 28865)"

Set-Location $HostRoot
switch ($Action) {
    'check' { & rustup run 1.91.0 cargo check -p cliphost-core -p cliphost-bridge -p cliphost-http -p cliphost-app }
    'test' {
        $env:CLIPHOST_TAURI_HEADLESS = '1'
        & rustup run 1.91.0 cargo test -p cliphost-core -p cliphost-bridge
    }
    'status' {
        try {
            $r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/api/health" -TimeoutSec 2
            $r | ConvertTo-Json -Compress
        } catch {
            Write-Host "Tauri host not listening on $Port"
        }
    }
    default {
        & rustup run 1.91.0 cargo run -p cliphost-app
    }
}
