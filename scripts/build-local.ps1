<#
.SYNOPSIS
Build or test StepThumbs without retaining Cargo intermediates.
.EXAMPLE
.\scripts\build-local.ps1
Builds the release binaries and keeps them at the local viewer launch path.
.EXAMPLE
.\scripts\build-local.ps1 Test -Package stepthumbnail-common
Runs the common crate tests in a temporary Cargo target directory.
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('Build', 'Test', 'Check')]
    [string] $Mode = 'Build',
    [string[]] $Package,
    [string] $OutputDirectory,
    [switch] $Offline
)

$ErrorActionPreference = 'Stop'
if ($Mode -eq 'Build' -and $Package) {
    throw 'Build publishes all three binaries. Use -Package with Test or Check.'
}
$repo = Split-Path -Parent $PSScriptRoot
$localBuild = Join-Path $env:LOCALAPPDATA 'StepThumbnail/build'
$output = if ($OutputDirectory) {
    [IO.Path]::GetFullPath($OutputDirectory)
} else {
    Join-Path $localBuild 'look-target/release'
}

$temp = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path.TrimEnd('\')
$scratch = Join-Path $temp ('StepThumbsBuild-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratch | Out-Null
$savedEnvironment = @{}
foreach ($key in 'CARGO_HOME', 'RUSTUP_HOME', 'CARGO_TARGET_DIR', 'CARGO_INCREMENTAL', 'Path') {
    $savedEnvironment[$key] = [Environment]::GetEnvironmentVariable($key)
}

Push-Location -LiteralPath $repo
try {
    $privateCargo = Join-Path $localBuild 'cargo/bin/cargo.exe'
    if (Test-Path -LiteralPath $privateCargo -PathType Leaf) {
        $env:CARGO_HOME = Join-Path $localBuild 'cargo'
        $env:RUSTUP_HOME = Join-Path $localBuild 'rustup'
        $env:Path = "$(Join-Path $env:CARGO_HOME 'bin');$env:Path"
        $cargo = $privateCargo
        $arguments = @('+stable')
    } else {
        $cargo = (Get-Command cargo.exe).Source
        $arguments = @()
    }

    $env:CARGO_TARGET_DIR = $scratch
    $env:CARGO_INCREMENTAL = '0'
    $arguments += @($Mode.ToLowerInvariant(), '--locked', '--target-dir', $scratch)
    if ($Mode -eq 'Build') { $arguments += '--release' }
    if ($Offline) { $arguments += '--offline' }
    foreach ($crate in $Package) { $arguments += @('-p', $crate) }

    & $cargo @arguments
    if ($LASTEXITCODE -ne 0) { throw "Cargo $Mode failed with exit code $LASTEXITCODE." }

    if ($Mode -eq 'Build') {
        $release = Join-Path $scratch 'release'
        $names = 'StepThumbs.exe', 'StepThumbsEngine.exe', 'StepThumbsShell.dll'
        $binaries = foreach ($name in $names) {
            Get-Item -LiteralPath (Join-Path $release $name)
        }
        New-Item -ItemType Directory -Path $output -Force | Out-Null
        $running = Get-Process -Name StepThumbs, StepThumbsEngine -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and (Split-Path -Parent $_.Path) -eq $output }
        if ($running) { throw "Close the viewer running from $output before replacing that build." }
        foreach ($binary in $binaries) {
            Copy-Item -LiteralPath $binary.FullName -Destination $output -Force
        }
        Write-Output "Release binaries: $output"
    }
} finally {
    Pop-Location
    foreach ($key in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($key, $savedEnvironment[$key])
    }
    $folder = Get-Item -LiteralPath $scratch -Force
    if ($folder.FullName -ne $scratch -or
        -not $folder.FullName.StartsWith($temp + '\StepThumbsBuild-', [StringComparison]::OrdinalIgnoreCase) -or
        ($folder.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected temporary build directory: $($folder.FullName)"
    }
    Remove-Item -LiteralPath $folder.FullName -Recurse -Force
}
