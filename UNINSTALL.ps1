# Windows W1 control-plane removal. Full Windows uninstall parity is completed in W9.
[CmdletBinding()]
param([switch] $Purge)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Ripuh = Join-Path $Root 'ripuh.exe'
if (-not (Test-Path -LiteralPath $Ripuh -PathType Leaf)) {
    $Ripuh = 'C:\Program Files\Ripuh\ripuh.exe'
}

$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
$IsAdmin = $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $IsAdmin) {
    $Args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $MyInvocation.MyCommand.Path + '"'))
    if ($Purge) { $Args += '-Purge' }
    $Process = Start-Process powershell.exe -Verb RunAs -Wait -PassThru -ArgumentList ($Args -join ' ')
    exit $Process.ExitCode
}

$RipuhArgs = @('uninstall')
if ($Purge) { $RipuhArgs += '--purge' }
& $Ripuh @RipuhArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# The running executable cannot delete itself on Windows. The wrapper owns the final removal.
$ProgramRoot = 'C:\Program Files\Ripuh'
if (Test-Path -LiteralPath $ProgramRoot) {
    Remove-Item -LiteralPath $ProgramRoot -Recurse -Force
}
