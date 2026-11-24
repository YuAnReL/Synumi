[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$exe = (Resolve-Path -LiteralPath $Executable).Path
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$zip = "$output.zip"

if ((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $zip)) {
    throw 'Choose a new output directory and ZIP name.'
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
[void][IO.Directory]::CreateDirectory($output)
$connector = 'frontend/platforms/windows/focused-input.ps1'
$destination = Join-Path $output $connector
[void][IO.Directory]::CreateDirectory((Split-Path $destination -Parent))
Copy-Item -LiteralPath (Join-Path $repo $connector) -Destination $destination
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
