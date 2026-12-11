# Regenerate HostBridge method constants from host-bridge.idl.yaml
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $here
try {
    if (Get-Command uv -ErrorAction SilentlyContinue) {
        uv run python codegen.py
    } else {
        python codegen.py
    }
    if ($LASTEXITCODE -ne 0) { throw "HostBridge code generation failed (exit $LASTEXITCODE)." }
} finally {
    Pop-Location
}
