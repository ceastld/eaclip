#!/usr/bin/env pwsh
param(
    [Parameter(Position = 0)]
    [string] $Action = 'start',
    [int] $Port = 28965
)
& (Join-Path $PSScriptRoot 'scripts\dev-cliphost-tauri.ps1') $Action -Port $Port
