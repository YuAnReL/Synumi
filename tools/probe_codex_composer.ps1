[CmdletBinding()]
param(
    [ValidateSet('Inspect', 'RoundTrip')]
    [string]$Mode = 'Inspect',
    [string]$WindowTitleContains = 'word-refiner',
    [int]$TargetProcessId = 0
)

# Research tool: inspect public accessibility controls, never submit or press keys.
# RoundTrip accepts a known synthetic test sentence and restores exact spacing.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding
$stage = 'initialization'
$original = 'Word Refiner probe: can you helps me?'
$replacement = @'
Word Refiner probe: can you help me?
Second line: café 😀
Keep `x = 1`, C:\demo\file.py and https://example.invalid/path.
'@
$replacement = $replacement.Replace("`r`n", "`n")
$applied = $false
$restored = $false
$valuePattern = $null
$target = $null
$report = [ordered]@{
    mode = $Mode
    submitted = $false
    identifying = 'unverified'
    reading = 'unverified'
    replacement = 'unverified'
    restoration = 'unverified'
    submission_hold = 'unverified'
    native_acceptance = 'unverified'
}

function Get-CodexComposer {
    param($Root)
    $condition = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit
    )
    $matches = @()
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    foreach ($element in $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        if (-not (($element.Current.ClassName -split '\s+') -contains 'ProseMirror') -or
            $element.Current.IsOffscreen) {
            continue
        }
        $parent = $element
        for ($depth = 0; $depth -lt 16; $depth++) {
            $parent = $walker.GetParent($parent)
            if ($null -eq $parent) { break }
            if ($parent.Current.ControlType -eq [System.Windows.Automation.ControlType]::Document -and
                $parent.Current.Name -eq 'Codex') {
                $matches += $element
                break
            }
        }
    }
    return $matches
}

function Assert-SameComposer {
    param($Root, $ExpectedTarget, $ExpectedValue)
    $current = @(Get-CodexComposer $Root)
    if ($current.Count -ne 1 -or
        -not [System.Windows.Automation.Automation]::Compare($current[0], $ExpectedTarget)) {
        throw 'Composer identity changed; refusing replacement.'
    }
    $pattern = $current[0].GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    if ($pattern.Current.Value -cne $ExpectedValue) {
        throw 'Draft changed; refusing replacement.'
    }
}

try {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WordRefinerAccessibilityProbe {
    [DllImport("oleacc.dll")]
    public static extern int AccessibleObjectFromWindow(
        IntPtr hwnd, uint objectId, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out object accessible);
}
'@
    $stage = 'window_selection'
    $windows = @(Get-Process Code -ErrorAction SilentlyContinue | Where-Object {
        $_.MainWindowHandle -ne 0 -and
        (($TargetProcessId -gt 0 -and $_.Id -eq $TargetProcessId) -or
         ($TargetProcessId -eq 0 -and $_.MainWindowTitle.IndexOf(
             $WindowTitleContains, [StringComparison]::OrdinalIgnoreCase) -ge 0))
    })
    if ($windows.Count -ne 1) { throw 'Expected exactly one matching VS Code window.' }
    $window = $windows[0]
    $report.code_version = $window.FileVersion
    $report.process_id = $window.Id

    # A standard MSAA query made Chromium's accessibility tree available here.
    # Keep the COM object alive during inspection; no COM interface cast is needed.
    $stage = 'accessibility_activation'
    $iid = [Guid]'618736E0-3C3D-11CF-810C-00AA00389B71'
    $accessible = $null
    $report.msaa_hresult = [WordRefinerAccessibilityProbe]::AccessibleObjectFromWindow(
        $window.MainWindowHandle, [uint32]4294967292, [ref]$iid, [ref]$accessible)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window.MainWindowHandle)

    $stage = 'composer_selection'
    $composers = @(Get-CodexComposer $root)
    $report.matching_composers = $composers.Count
    $report.candidates = @($composers | ForEach-Object {
        $candidateValue = $_.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
        @{ name_length = $_.Current.Name.Length
           focused = $_.Current.HasKeyboardFocus
           value_length = $candidateValue.Length
           recognized_fixture = ($candidateValue.Trim() -ieq $original -or
                                 $candidateValue.Trim() -ieq 'can you helps me?')
           runtime_id = @($_.GetRuntimeId()) }
    })
    if ($composers.Count -ne 1) { throw 'Expected exactly one visible Codex composer.' }
    $target = $composers[0]
    $report.identifying = 'passed'
    $report.runtime_id = @($target.GetRuntimeId())
    $bounds = $target.Current.BoundingRectangle
    $report.bounds = @($bounds.X, $bounds.Y, $bounds.Width, $bounds.Height)
    $report.focused = $target.Current.HasKeyboardFocus

    $stage = 'reading'
    $valuePattern = $target.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $textPattern = $target.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
    $draft = $valuePattern.Current.Value
    $report.reading = 'passed'
    $report.value_length = $draft.Length
    $report.text_equals_value = ($textPattern.DocumentRange.GetText(-1) -ceq $draft)
    $report.value_writable = (-not $valuePattern.Current.IsReadOnly)
    $report.recognized_synthetic_fixture = (
        $draft.Trim() -ieq $original -or $draft.Trim() -ieq 'can you helps me?'
    )
    $buttonCondition = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Button
    )
    $knownLabels = @('Send', 'Send message', 'Send now', 'Submit', 'Submit message',
                     'Queue', 'Queue message', 'Stop', 'Interrupt')
    $report.nearby_buttons = @($root.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants, $buttonCondition
    ) | Where-Object {
        $rectangle = $_.Current.BoundingRectangle
        -not $_.Current.IsOffscreen -and
        $rectangle.X -ge $bounds.X -and $rectangle.Right -le $bounds.Right + 10 -and
        $rectangle.Y -ge $bounds.Y - 20 -and $rectangle.Y -le $bounds.Bottom + 140
    } | ForEach-Object {
        $rectangle = $_.Current.BoundingRectangle
        @{ label = $(if ($knownLabels -contains $_.Current.Name) { $_.Current.Name } else { 'unrecognized' })
           enabled = $_.Current.IsEnabled
           bounds = @($rectangle.X, $rectangle.Y, $rectangle.Width, $rectangle.Height)
           invoke_supported = $_.GetSupportedPatterns().Contains([System.Windows.Automation.InvokePattern]::Pattern) }
    })

    if ($Mode -eq 'RoundTrip') {
        $stage = 'fixture_validation'
        if (-not $report.recognized_synthetic_fixture) {
            throw 'Place the documented synthetic fixture in the input first.'
        }
        # Accept only these known test sentences; restore the exact captured spacing.
        $original = $draft
        if ($valuePattern.Current.IsReadOnly -or -not $target.Current.IsEnabled) {
            throw 'The composer does not expose an enabled writable value.'
        }
        Assert-SameComposer $root $target $original
        $stage = 'replacement'
        # Mark the attempt before calling the provider: a failed call may still mutate.
        $applied = $true
        $valuePattern.SetValue($replacement)
        Start-Sleep -Milliseconds 100
        Assert-SameComposer $root $target $replacement
        $report.replacement_value_exact = ($valuePattern.Current.Value -ceq $replacement)
        $report.replacement_text_exact = ($textPattern.DocumentRange.GetText(-1) -ceq $replacement)
        if (-not $report.replacement_text_exact) { throw 'Text readback did not match the replacement.' }
        $report.replacement = 'passed'
        $report.replacement_length = $replacement.Length
        $stage = 'restoration'
        Assert-SameComposer $root $target $replacement
        $valuePattern.SetValue($original)
        Start-Sleep -Milliseconds 100
        Assert-SameComposer $root $target $original
        $restored = $true
        $report.restoration = 'passed'
    }
    $report.status = 'completed'
} catch {
    $report.status = 'stopped'
    $report.stopped_at = $stage
    $report.error_type = $_.Exception.GetType().Name
    # Do not output exception messages: provider errors may contain user text.
} finally {
    if ($applied -and -not $restored -and $null -ne $valuePattern) {
        try {
            # Restore only our own known replacement. Never overwrite a newer edit.
            Assert-SameComposer $root $target $replacement
            $valuePattern.SetValue($original)
            Start-Sleep -Milliseconds 100
            Assert-SameComposer $root $target $original
            $report.restoration = 'passed'
        } catch {
            $report.restoration = 'unverified'
        }
    }
}

$report | ConvertTo-Json -Depth 5 -Compress
if ($report.status -ne 'completed') { exit 1 }
