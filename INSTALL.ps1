# RIPUH Windows bootstrap entrypoint.
#
# The PowerShell layer only locates/elevates the Rust installer. Host policy stays in Rust so
# local and future ripuhdev-driven Windows bootstrap use the same implementation.
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $RipuhArguments
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Candidates = @(
    (Join-Path $Root 'ripuh.exe'),
    (Join-Path $Root 'target\release\ripuh.exe'),
    (Join-Path $Root 'target\debug\ripuh.exe')
)
$Ripuh = $Candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $Ripuh) {
    throw 'No ripuh.exe was found. Build with `cargo build --release --bin ripuh --bin ripuh-host` or use a packaged Windows distribution.'
}

$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
$IsAdmin = $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

$Args = @('install') + $RipuhArguments
if ($IsAdmin) {
    & $Ripuh @Args
    exit $LASTEXITCODE
}

$Quoted = $Args | ForEach-Object { '"' + ($_ -replace '"', '\"') + '"' }
$Process = Start-Process -FilePath $Ripuh -Verb RunAs -Wait -PassThru -ArgumentList ($Quoted -join ' ')
exit $Process.ExitCode
