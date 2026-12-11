#!/usr/bin/env pwsh
# Native GPUI ClipHost, with an explicit fixture mode for design alignment.
param(
    [Parameter(Position = 0)]
    [ValidateSet('start', 'restart', 'check', 'test', 'inspect')]
    [string] $Action = 'start',

    [ValidateSet('dark', 'light')]
    [string] $Theme = 'dark',

    [ValidateScript({ $_ -gt 0 -and [double]::IsFinite($_) })]
    [double] $Width,

    [ValidateScript({ $_ -gt 0 -and [double]::IsFinite($_) })]
    [double] $Height,

    [switch] $Stress,
    [switch] $NoFocus,
    [switch] $Release,
    [switch] $Fixture,
    [string] $DataRoot,
    [int] $Port = 28965,
    [switch] $TestInstance
)

$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'scripts\dev-cliphost-gpui.ps1') @PSBoundParameters
exit $LASTEXITCODE
