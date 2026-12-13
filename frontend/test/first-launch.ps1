param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$TestDirectory
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
if (Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($exe)) -ErrorAction SilentlyContinue) {
    throw 'Close the running Synumi instance before testing startup.'
}

$profile = Join-Path (Resolve-Path -LiteralPath $TestDirectory).Path ("first-launch-" + [guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($profile)
$marker = Join-Path $profile 'welcome-shown'
'{"launcher_shortcut":"Ctrl+Alt+Shift+F11"}' | Set-Content -LiteralPath (Join-Path $profile 'preferences.json')
$testEnvironment = @{
    WORD_REFINER_TAURI_DATA = $profile
    WORD_REFINER_TAURI_SETTINGS = $null
    WEBVIEW2_USER_DATA_FOLDER = Join-Path $profile 'webview'
}

function Start-Synumi([string]$Argument) {
    $launch = @{
        FilePath = $exe
        WorkingDirectory = Split-Path -Parent $exe
        Environment = $testEnvironment
        PassThru = $true
    }
    if ($Argument) { $launch.ArgumentList = $Argument }
    Start-Process @launch
}

function Stop-Synumi($Process) {
    if (!$Process.HasExited) {
        Stop-Process -InputObject $Process
        if (!$Process.WaitForExit(5000)) { throw 'Synumi did not exit.' }
    }
}

function Assert-Window($Process, [string]$Title) {
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        $Process.Refresh()
        if ($Process.HasExited) { throw 'Synumi exited unexpectedly.' }
        if ($Process.MainWindowTitle -eq $Title) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Expected window '$Title', got '$($Process.MainWindowTitle)'."
}

function Assert-Silent($Process) {
    Start-Sleep -Seconds 2
    $Process.Refresh()
    $title = $Process.MainWindowTitle
    # The single-instance plugin owns a helper window with the application identifier.
    if ($Process.HasExited -or ($title -and $title -notlike '*-siw')) {
        throw "Expected Synumi to run in the tray, got '$($Process.MainWindowTitle)'."
    }
}

$instance = Start-Synumi '--startup'
try {
    Assert-Silent $instance
    if (Test-Path -LiteralPath $marker) { throw 'Sign-in launch consumed the guide.' }
} finally { Stop-Synumi $instance }

foreach ($flag in @('--dashboard', '--settings')) {
    $instance = Start-Synumi $flag
    try {
        Assert-Window $instance 'Synumi Dashboard'
        if (Test-Path -LiteralPath $marker) { throw 'Dashboard launch consumed the guide.' }
    } finally { Stop-Synumi $instance }
}

$instance = Start-Synumi '--debug-guide'
try {
    Assert-Window $instance 'Synumi'
} finally { Stop-Synumi $instance }
if (Test-Path -LiteralPath $marker) { throw 'Debug launch consumed the first-run guide.' }

$instance = Start-Synumi
try {
    Assert-Window $instance 'Synumi'
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    while (!(Test-Path -LiteralPath $marker) -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 100
    }
    if (!(Test-Path -LiteralPath $marker)) { throw 'First normal launch did not record the guide.' }
} finally { Stop-Synumi $instance }

$instance = Start-Synumi '--debug-guide'
try {
    Assert-Window $instance 'Synumi'
} finally { Stop-Synumi $instance }

$instance = Start-Synumi
try {
    Assert-Silent $instance
    $duplicate = Start-Synumi
    try {
        if (!$duplicate.WaitForExit(5000)) { throw 'Second instance did not exit.' }
        Assert-Silent $instance
    } finally { Stop-Synumi $duplicate }

    $duplicate = Start-Synumi '--debug-guide'
    try {
        if (!$duplicate.WaitForExit(5000)) { throw 'Second debug instance did not exit.' }
        Assert-Window $instance 'Synumi'
    } finally { Stop-Synumi $duplicate }
} finally { Stop-Synumi $instance }

Write-Output 'Verified Dashboard launch, the guide on first launch, debug mode, and reopening the guide in a running instance.'
