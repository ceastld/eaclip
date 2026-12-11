[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('plan', 'status', 'verify-assets', 'verify-actions')]
    [string]$Mode = 'plan',
    [ValidateSet('full', 'actions', 'dependencies')][string]$Scope = 'full',
    [string]$SourceRef = 'HEAD',
    [string]$Version = '',
    [string]$NotesFile = '',
    [string]$OutputDirectory = '',
    [string]$PlanPath = '',
    [string]$AssetDirectory = '',
    [string]$EvidenceDirectory = '',
    [string[]]$ActionKeys = @(),
    [switch]$Remote
)
$ErrorActionPreference = 'Stop'
$taskArguments = @('-X', 'utf8', (Join-Path $PSScriptRoot 'host/scripts/rust_release.py'), $Mode)
if ($Mode -eq 'plan') {
    $taskArguments += @('--scope', $Scope, '--source-ref', $SourceRef)
    if ($Version) { $taskArguments += @('--version', $Version) }
    if ($NotesFile) { $taskArguments += @('--notes-file', $NotesFile) }
    if ($OutputDirectory) { $taskArguments += @('--output-directory', $OutputDirectory) }
    foreach ($taskKey in $ActionKeys) { $taskArguments += @('--action', $taskKey) }
}
else {
    if (!$PlanPath) { throw '-PlanPath is required for status and verification.' }
    $taskArguments += @('--plan', $PlanPath)
    if ($AssetDirectory) { $taskArguments += @('--asset-directory', $AssetDirectory) }
    if ($EvidenceDirectory) { $taskArguments += @('--evidence-directory', $EvidenceDirectory) }
    if ($Remote) { $taskArguments += '--remote' }
}
& python @taskArguments
exit $LASTEXITCODE
