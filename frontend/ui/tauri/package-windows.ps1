[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$PythonArchive,
    [Parameter(Mandatory)][string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$exe = (Resolve-Path -LiteralPath $Executable).Path
$python = (Resolve-Path -LiteralPath $PythonArchive).Path
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$zip = "$output.zip"

if ((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $zip)) {
    throw 'Choose a new output directory and ZIP name.'
}

# Python 3.13.17 Windows embeddable x64 package from python.org.
$expectedHash = '9E35319BFFEDAB8B36AD44D8F377CB4F1733BCEC257A0B6D04D94F01486DDB38'
if ((Get-FileHash -LiteralPath $python -Algorithm SHA256).Hash -ne $expectedHash) {
    throw 'The Python archive does not match the published x64 release checksum.'
}

$pe = [IO.BinaryReader]::new([IO.File]::OpenRead($exe))
try {
    if ($pe.ReadUInt16() -ne 0x5a4d) { throw 'Expected a Windows executable.' }
    $pe.BaseStream.Position = 0x3c
    $pe.BaseStream.Position = $pe.ReadUInt32()
    if ($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne 0x8664) {
        throw 'Expected an x64 Windows build.'
    }
} finally {
    $pe.Dispose()
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$runtime = Join-Path $output 'runtime/python'
[void][IO.Directory]::CreateDirectory($output)
[IO.Compression.ZipFile]::ExtractToDirectory($python, $runtime)
# The embedded runtime ignores system Python packages and uses these relative paths.
@('python313.zip', '.', '..\..') | Set-Content -LiteralPath (Join-Path $runtime 'python313._pth') -Encoding Ascii

$files = @(
    'backend/__init__.py',
    'backend/api/model_settings.py',
    'backend/api/refine_draft.py',
    'frontend/platforms/windows/composer.ps1',
    'frontend/platforms/windows/focused-input.ps1'
)
foreach ($module in 'backend/providers', 'backend/refinement') {
    $files += Get-ChildItem -LiteralPath (Join-Path $repo $module) -Filter '*.py' -File | ForEach-Object { "$module/$($_.Name)" }
}
foreach ($file in $files) {
    $dest = Join-Path $output $file
    [void][IO.Directory]::CreateDirectory((Split-Path $dest -Parent))
    Copy-Item -LiteralPath (Join-Path $repo $file) -Destination $dest
}
& (Join-Path $runtime 'python.exe') -B -m backend.api.refine_draft --help | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw 'The embedded Python worker could not load.'
}
Copy-Item -LiteralPath $exe -Destination (Join-Path $output 'word-refiner-tauri.exe')

@'
@echo off
cd /d "%~dp0"
start "" "%~dp0word-refiner-tauri.exe" --settings
'@ | Set-Content -LiteralPath (Join-Path $output 'Settings.cmd') -Encoding Ascii

@'
Synumi for Windows
Extract the entire ZIP, then open word-refiner-tauri.exe to see the shortcut guide.
Open Settings from the tray menu or use Settings.cmd to configure Synumi.
The built-in model worker is ready to use. Select a provider and configure its account or key in Settings.
The Windows WebView2 Runtime is shared with other apps. If your PC does not have it, use Microsoft's Evergreen Runtime:
https://developer.microsoft.com/microsoft-edge/webview2/#download-section
'@ | Set-Content -LiteralPath (Join-Path $output 'Read me.txt') -Encoding Ascii

[IO.Compression.ZipFile]::CreateFromDirectory($output, $zip, [IO.Compression.CompressionLevel]::Optimal, $false)
Get-Item -LiteralPath $zip
