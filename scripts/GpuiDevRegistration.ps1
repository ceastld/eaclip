# Shared by the development entry point and its disposable registration checks.
# Loading this file only defines functions; it never touches the installed host.

function Set-GpuiDevHostRegistration {
    param(
        [Parameter(Mandatory)][string] $RegistrationPath,
        [Parameter(Mandatory)][string] $Executable,
        [string] $DataRoot
    )

    if (![IO.Path]::IsPathFullyQualified($RegistrationPath) -or
        ![IO.Path]::IsPathFullyQualified($Executable)) {
        throw 'Development registration and executable paths must be absolute.'
    }
    $taskExe = [IO.Path]::GetFullPath($Executable)
    if ([IO.Path]::GetFileName($taskExe) -ine 'cliphost-gpui.exe' -or
        !(Test-Path -LiteralPath $taskExe -PathType Leaf)) {
        throw 'Development registration requires the existing cliphost-gpui.exe build artifact.'
    }
    $taskRegistration = [IO.Path]::GetFullPath($RegistrationPath)
    $taskParent = [IO.Path]::GetDirectoryName($taskRegistration)
    foreach ($taskCandidate in @($taskExe, $taskParent, $taskRegistration)) {
        if ((Test-Path -LiteralPath $taskCandidate) -and
            ([int](Get-Item -LiteralPath $taskCandidate).Attributes -band 0x441400)) {
            throw 'Development registration cannot use a link or cloud placeholder.'
        }
    }
    $taskRecord = [ordered]@{
        executable = $taskExe
        schemaVersion = 1
        profile = 'debug'
        apiPort = 28965
    }
    if ($DataRoot) {
        if (![IO.Path]::IsPathFullyQualified($DataRoot)) { throw 'The registered data root must be absolute.' }
        $taskRecord.dataRoot = [IO.Path]::GetFullPath($DataRoot)
    }
    $null = New-Item -ItemType Directory -Path $taskParent -Force
    # Same-directory rename publishes one complete JSON document. Never truncate
    # a working registration before all validation and the replacement succeed.
    $taskPending = Join-Path $taskParent ('.dev-host-' + [guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllText($taskPending, ($taskRecord | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
        [IO.File]::Move($taskPending, $taskRegistration, $true)
    } finally {
        if (Test-Path -LiteralPath $taskPending) { Remove-Item -LiteralPath $taskPending -Force }
    }
}
