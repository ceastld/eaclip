#requires -Version 5.1
# Exercises storage only. No host process, registry or actual user data.
. (Join-Path $PSScriptRoot 'Start-ClipHostDiagnostics.ps1')
$root = Join-Path ([IO.Path]::GetTempPath()) ('eaclip-diagnostic-test-' + [Guid]::NewGuid().ToString('N'))
$old = Join-Path $root 'BetterClipTauri'
$current = Join-Path $root 'EaClip'
$reports = Join-Path $current 'diagnostics'
$folder = Join-Path $reports 'report-test'
$zip = $folder + '.zip'
$files = @('report.json','README.txt','stdout.log','stderr.log','startup-123-4.jsonl','notes.txt')
[IO.Directory]::CreateDirectory($old) | Out-Null
try {
    if ((Get-EaClipDiagnosticsRoot $root) -ne $reports) { throw 'Wrong fresh path.' }
    [IO.File]::WriteAllText((Join-Path $old 'userdata.db'), 'fixture')
    if ((Get-EaClipDiagnosticsRoot $root) -ne (Join-Path $root 'ClipHostRust\diagnostics')) {
        throw 'Diagnostic startup blocked the default folder upgrade.'
    }
    [IO.Directory]::CreateDirectory($folder) | Out-Null
    if ((Get-EaClipDiagnosticsRoot $root) -ne $reports) { throw 'Wrong upgraded path.' }
    foreach ($name in $files) { [IO.File]::WriteAllText((Join-Path $folder $name), 'before') }
    New-DiagnosticZip $folder $zip
    [IO.File]::WriteAllText((Join-Path $folder 'stdout.log'), 'after!')
    $live = [IO.File]::OpenWrite((Join-Path $folder 'stderr.log'))
    try { Remove-PackedDiagnosticCopies $folder } finally { $live.Dispose() }
    foreach ($name in $files) {
        $keep = $name -in @('stdout.log','stderr.log','notes.txt')
        if ([IO.File]::Exists((Join-Path $folder $name)) -ne $keep) { throw "Wrong cleanup result for $name" }
    }
    if (![IO.File]::Exists($zip)) { throw 'Missing report archive.' }
    [IO.File]::Delete((Join-Path $folder 'notes.txt'))
    New-DiagnosticZip $folder $zip
    Remove-PackedDiagnosticCopies $folder
    if ([IO.Directory]::Exists($folder)) { throw 'Empty diagnostic directory left behind.' }
    Write-Output 'Diagnostic storage tests passed.'
} finally {
    if ([IO.Directory]::Exists($folder)) {
        foreach ($name in $files) { [IO.File]::Delete((Join-Path $folder $name)) }
    }
    if ([IO.File]::Exists($zip)) { [IO.File]::Delete($zip) }
    [IO.File]::Delete((Join-Path $old 'userdata.db'))
    foreach ($dir in @($folder,$reports,$current,$old,$root)) {
        if ([IO.Directory]::Exists($dir)) { [IO.Directory]::Delete($dir, $false) }
    }
}
