[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('plan', 'status', 'verify-assets', 'verify-actions', 'update-actions-v2')]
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
    [switch]$Remote,
    [ValidateSet('preview', 'apply', 'publish')][string]$ActionMode = 'preview',
    [string]$ExpectedPlan = '',
    [string]$ResumeFrom = ''
)
$ErrorActionPreference = 'Stop'
if ($PSBoundParameters.ContainsKey('ResumeFrom') -and
    ($Mode -ne 'update-actions-v2' -or [string]::IsNullOrWhiteSpace($ResumeFrom))) {
    throw 'ResumeFrom requires update-actions-v2 and a nonempty receipt path.'
}
if ($PSBoundParameters.ContainsKey('ExpectedPlan') -and
    ($Mode -ne 'update-actions-v2' -or $ExpectedPlan -cnotmatch '^[a-f0-9]{64}\z')) {
    throw 'ExpectedPlan requires update-actions-v2 and the digest from a successful preview.'
}
$taskArguments = @('-X', 'utf8', (Join-Path $PSScriptRoot 'host/scripts/rust_release.py'), $Mode)
if ($Mode -eq 'plan') {
    $taskArguments += @('--scope', $Scope, '--source-ref', $SourceRef)
    if ($Version) { $taskArguments += @('--version', $Version) }
    if ($NotesFile) { $taskArguments += @('--notes-file', $NotesFile) }
    if ($OutputDirectory) { $taskArguments += @('--output-directory', $OutputDirectory) }
    foreach ($taskKey in $ActionKeys) { $taskArguments += @('--action', $taskKey) }
}
else {
    if (!$PlanPath) { throw '-PlanPath is required for status, verification and action updates.' }
    $taskArguments += @('--plan', $PlanPath)
    if ($Mode -eq 'update-actions-v2') {
        $taskArguments += @('--action-mode', $ActionMode)
        if ($ExpectedPlan) { $taskArguments += @('--expected-plan', $ExpectedPlan) }
        if ($ResumeFrom) { $taskArguments += @('--resume-from', $ResumeFrom) }
    }
    if ($AssetDirectory) { $taskArguments += @('--asset-directory', $AssetDirectory) }
    if ($EvidenceDirectory) { $taskArguments += @('--evidence-directory', $EvidenceDirectory) }
    if ($Remote) { $taskArguments += '--remote' }
}
& python @taskArguments
exit $LASTEXITCODE
