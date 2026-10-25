# Public Windows accessibility connector. It never submits, clicks or types keys.
param([string]$RequestJson)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding
$failure = 'composer_unavailable'
$reason = 'accessibility_unavailable'
$writeAttempted = $false

function Hash-Text([string]$Text) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text))) }
    finally { $hash.Dispose() }
}

function Find-Targets($Root) {
    $condition = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit)
    $matches = @()
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    foreach ($element in $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        if ($element.Current.IsOffscreen -or -not $element.Current.IsEnabled -or
            -not (($element.Current.ClassName -split '\s+') -contains 'ProseMirror')) { continue }
        $parent = $element
        for ($depth = 0; $depth -lt 16; $depth++) {
            $parent = $walker.GetParent($parent)
            if ($null -eq $parent) { break }
            if ($parent.Current.ControlType -eq [System.Windows.Automation.ControlType]::Document -and
                $parent.Current.Name -ceq 'Codex') {
                $matches += @{ Input = $element; Document = $parent }
                break
            }
        }
    }
    return $matches
}

function Get-Target($Root, [IntPtr]$CaptureWindow = [IntPtr]::Zero) {
    # AccessibleObjectFromWindow starts Chromium accessibility asynchronously.
    # A cold webview can initially expose no composer. Wait only for that case,
    # in the same foreground window; ambiguity and unsupported controls fail.
    $deadline = [DateTime]::UtcNow.AddMilliseconds(750)
    while ($true) {
        if ($CaptureWindow -ne [IntPtr]::Zero -and
            [WordRefinerDraftAccess]::GetForegroundWindow() -ne $CaptureWindow) {
            $script:reason = 'foreground_changed'; throw 'foreground_changed'
        }
        $targets = @(Find-Targets $Root)
        if ($targets.Count -eq 1) { return $targets[0] }
        $script:reason = 'composer_not_found'
        if ($targets.Count -ne 0 -or $CaptureWindow -eq [IntPtr]::Zero -or
            [DateTime]::UtcNow -ge $deadline) { throw 'ambiguous_composer' }
        Start-Sleep -Milliseconds 25
    }
}

function Add-ContextParts($Element, $InputId, [bool]$Composer, $Parts) {
    $id = $Element.GetRuntimeId() -join ','
    $kind = $Element.Current.ControlType
    if ($id -ceq $InputId -or $kind -eq [System.Windows.Automation.ControlType]::ToolTip -or
        $kind -eq [System.Windows.Automation.ControlType]::StatusBar) { return }
    # Send/Stop/Queue can change while the same conversation is working. These
    # controls are excluded only inside the composer, never in its header.
    if ($Composer -and $kind -eq [System.Windows.Automation.ControlType]::Button -and
        $Element.Current.Name -in @('Send', 'Send message', 'Send now', 'Submit', 'Submit message',
            'Queue', 'Queue message', 'Stop', 'Interrupt')) { return }
    $selection = $null
    $selected = ''
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection)) {
        $selected = $selection.Current.IsSelected.ToString()
    }
    $Parts.Add(($id + '|' + $kind.Id.ToString() + '|' + $Element.Current.AutomationId + '|' +
        $Element.Current.Name + '|' + $selected))
    foreach ($child in $Element.FindAll([System.Windows.Automation.TreeScope]::Children,
            [System.Windows.Automation.Condition]::TrueCondition)) {
        Add-ContextParts $child $InputId $Composer $Parts
    }
}

function Get-ContextHash($Target) {
    $script:reason = 'unsupported_context'
    # Public accessibility profile: the input is in a composer group. The chat
    # group has header controls, a named/scrollable conversation region, live
    # announcements, and the composer. Hash the header and composer, not the
    # streaming transcript or transient announcements. Refuse unknown layouts.
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $composer = $walker.GetParent($Target.Input)
    $main = $walker.GetParent($composer)
    if ($composer.Current.ControlType -ne [System.Windows.Automation.ControlType]::Group -or
        $main.Current.ControlType -ne [System.Windows.Automation.ControlType]::Group) { throw 'unsupported_context' }
    $headers = New-Object 'System.Collections.Generic.List[System.Windows.Automation.AutomationElement]'
    $history = $null
    $foundComposer = $false
    foreach ($child in $main.FindAll([System.Windows.Automation.TreeScope]::Children,
            [System.Windows.Automation.Condition]::TrueCondition)) {
        if ([System.Windows.Automation.Automation]::Compare($child, $composer)) { $foundComposer = $true; break }
        $scroll = $null
        if ($child.Current.ControlType -eq [System.Windows.Automation.ControlType]::Group -and
            ($child.Current.Name -in @('Conversation', 'Chat history', 'Messages', 'Conversation history', 'Chat transcript') -or
             $child.TryGetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern, [ref]$scroll))) {
            if ($null -ne $history -or $headers.Count -eq 0) { throw 'unsupported_context' }
            $history = $child
        } elseif ($null -eq $history) {
            $headers.Add($child)
        } else {
            $bounds = $child.Current.BoundingRectangle
            if ($child.Current.ControlType -notin @([System.Windows.Automation.ControlType]::StatusBar,
                    [System.Windows.Automation.ControlType]::ToolTip) -and
                -not ($child.Current.ControlType -eq [System.Windows.Automation.ControlType]::Text -and
                    $bounds.Width -le 1 -and $bounds.Height -le 1)) { throw 'unsupported_context' }
        }
    }
    if (-not $foundComposer -or $null -eq $history) { throw 'unsupported_context' }
    $parts = New-Object 'System.Collections.Generic.List[string]'
    $inputId = $Target.Input.GetRuntimeId() -join ','
    $parts.Add(($main.GetRuntimeId() -join ','))
    $parts.Add(($history.GetRuntimeId() -join ','))
    foreach ($header in $headers) { Add-ContextParts $header $inputId $false $parts }
    Add-ContextParts $composer $inputId $true $parts
    return Hash-Text ([string]::Join("`n", $parts))
}

function Get-State($Target) {
    $script:reason = 'unsupported_composer'
    $composerInput = $Target.Input
    $value = $composerInput.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $text = $composerInput.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
    if ($value.Current.IsReadOnly -or $text.DocumentRange.GetText(-1) -cne $value.Current.Value) {
        throw 'unsupported_composer'
    }
    return @{ text = $value.Current.Value; value = $value; text_pattern = $text;
        input_id = ($composerInput.GetRuntimeId() -join ','); document_id = ($Target.Document.GetRuntimeId() -join ',');
        context_hash = (Get-ContextHash $Target) }
}

function Assert-State($State, $Expected) {
    if ($Expected.context_version -ne 2 -or $State.input_id -cne $Expected.input_id -or
        $State.document_id -cne $Expected.document_id) { $script:reason = 'destination_changed'; throw 'destination_changed' }
    if ($State.text -cne $Expected.text) { $script:reason = 'text_changed'; throw 'text_changed' }
    if ($State.context_hash -cne $Expected.context_hash) { $script:reason = 'context_changed'; throw 'context_changed' }
}

function Assert-ReviewForeground([IntPtr]$Foreground, [IntPtr]$Target, $Companion) {
    if ($Foreground -eq $Target) { return }
    $script:reason = 'foreground_changed'
    if (-not $Companion -or $Foreground.ToInt64().ToString() -cne $Companion.window_handle) {
        throw 'foreground_changed'
    }
    [uint32]$owner = 0
    $null = [WordRefinerDraftAccess]::GetWindowThreadProcessId($Foreground, [ref]$owner)
    $script:reason = 'companion_changed'
    if ($owner -ne $Companion.process_id) { throw 'companion_changed' }
}

try {
    $json = if ($PSBoundParameters.ContainsKey('RequestJson')) { $RequestJson } else { [Console]::In.ReadToEnd() }
    $request = $json | ConvertFrom-Json
    if ($request.operation -notin @('capture', 'verify', 'apply', 'wait_foreground')) { throw 'invalid_request' }
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WordRefinerDraftAccess {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(
        IntPtr hwnd, uint objectId, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out object accessible);
}
'@
    if ($request.operation -eq 'wait_foreground') {
        # A bounded, read-only foreground wait avoids repeatedly starting UI
        # Automation while the user works elsewhere. No draft enters this call.
        $failure = 'stale_draft'
        $reason = 'window_changed'
        $windowHandle = [IntPtr]([long]$request.snapshot.window_handle)
        $window = Get-Process -Id $request.snapshot.process_id
        if ($window.ProcessName -cne 'Code') { throw 'window_changed' }
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while ($true) {
            [uint32]$owner = 0
            $null = [WordRefinerDraftAccess]::GetWindowThreadProcessId($windowHandle, [ref]$owner)
            if (-not [WordRefinerDraftAccess]::IsWindow($windowHandle) -or $owner -ne $window.Id) { throw 'window_changed' }
            $foreground = [WordRefinerDraftAccess]::GetForegroundWindow()
            $focus = 'away'
            if ($foreground -eq $windowHandle) { $focus = 'target' }
            elseif ($request.companion -and $foreground.ToInt64().ToString() -ceq $request.companion.window_handle) {
                [uint32]$companionOwner = 0
                $null = [WordRefinerDraftAccess]::GetWindowThreadProcessId($foreground, [ref]$companionOwner)
                if ($companionOwner -ne $request.companion.process_id) {
                    $reason = 'companion_changed'; throw 'companion_changed'
                }
                $focus = 'companion'
            }
            if ($focus -cne $request.previous -or [DateTime]::UtcNow -ge $deadline) {
                @{ status = 'ok'; foreground = $focus } | ConvertTo-Json -Compress
                exit 0
            }
            Start-Sleep -Milliseconds 50
        }
    }
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    $foreground = [WordRefinerDraftAccess]::GetForegroundWindow()
    if ($request.operation -eq 'capture') {
        $reason = 'vscode_not_foreground'
        $windowHandle = $foreground
        [uint32]$targetOwner = 0
        $null = [WordRefinerDraftAccess]::GetWindowThreadProcessId($windowHandle, [ref]$targetOwner)
        $window = Get-Process -Id $targetOwner
        if ($window.ProcessName -cne 'Code') { throw 'focus_codex_input' }
    } else {
        $failure = 'stale_draft'
        $reason = 'window_changed'
        $windowHandle = [IntPtr]([long]$request.snapshot.window_handle)
        $window = Get-Process -Id $request.snapshot.process_id
        [uint32]$targetOwner = 0
        $null = [WordRefinerDraftAccess]::GetWindowThreadProcessId($windowHandle, [ref]$targetOwner)
        if ($window.ProcessName -cne 'Code' -or -not [WordRefinerDraftAccess]::IsWindow($windowHandle) -or
            $targetOwner -ne $window.Id) { throw 'window_changed' }
        # A floating review card may own focus. Only the specific companion
        # window owned by its main process is allowed; other windows cannot apply.
        Assert-ReviewForeground $foreground $windowHandle $request.companion
    }
    $iid = [Guid]'618736E0-3C3D-11CF-810C-00AA00389B71'
    $accessible = $null
    $null = [WordRefinerDraftAccess]::AccessibleObjectFromWindow($windowHandle,
        [uint32]4294967292, [ref]$iid, [ref]$accessible)
    $reason = 'accessibility_unavailable'
    $failure = 'composer_unavailable'
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($windowHandle)
    if ($request.operation -eq 'capture' -and $request.window_filter -and $root.Current.Name.IndexOf(
            $request.window_filter, [StringComparison]::OrdinalIgnoreCase) -lt 0) { throw 'wrong_window' }
    $target = if ($request.operation -eq 'capture') { Get-Target $root $windowHandle } else { Get-Target $root }
    if ($request.operation -eq 'capture' -and -not $target.Input.Current.HasKeyboardFocus) {
        $reason = 'input_not_focused'; throw 'focus_codex_input'
    }
    $state = Get-State $target
    if ($request.operation -eq 'capture') {
        $reason = 'input_not_focused'
        if (-not $target.Input.Current.HasKeyboardFocus) { throw 'focus_codex_input' }
        $reason = 'foreground_changed'
        if ([WordRefinerDraftAccess]::GetForegroundWindow() -ne $windowHandle) { throw 'foreground_changed' }
        $reason = 'empty_draft'
        if (-not $state.text.Trim()) { throw 'empty_draft' }
        $reason = 'draft_too_large'
        if ([Text.Encoding]::UTF8.GetByteCount($state.text) -gt 131072) { throw 'draft_too_large' }
        $reason = 'bounds_unavailable'
        $bounds = $target.Input.Current.BoundingRectangle
        if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0) { throw 'bounds_unavailable' }
        @{ status = 'ok'; snapshot = @{ text = $state.text; process_id = $window.Id;
            window_handle = $windowHandle.ToInt64().ToString(); input_id = $state.input_id; context_version = 2;
            document_id = $state.document_id; context_hash = $state.context_hash;
            bounds = @{ x = $bounds.X; y = $bounds.Y; width = $bounds.Width; height = $bounds.Height } } } | ConvertTo-Json -Depth 4 -Compress
    } else {
        $expected = $request.snapshot
        $failure = 'stale_draft'
        Assert-State $state $expected
        if ($request.operation -eq 'verify') {
            # Clicking the review editor may move focus between the two trusted
            # windows during a read. Revalidate membership, not exact equality
            # with the starting foreground. Apply retains its stricter guard.
            Assert-ReviewForeground ([WordRefinerDraftAccess]::GetForegroundWindow()) $windowHandle $request.companion
        }
        if ($request.operation -eq 'apply') {
            if ($request.text -isnot [string] -or -not $request.text.Trim() -or
                [Text.Encoding]::UTF8.GetByteCount($request.text) -gt 131072) { throw 'invalid_replacement' }
            # UI Automation can update the bound input while the trusted card
            # owns focus. Foreground activation is optional, not proof of target
            # identity. Recheck directly before mutation; no atomic compare/set.
            if ($state.value.Current.Value -cne $expected.text) { $reason = 'text_changed'; throw 'draft_changed' }
            if ([WordRefinerDraftAccess]::GetForegroundWindow() -ne $foreground) {
                $reason = 'foreground_changed'; throw 'foreground_changed'
            }
            if ($request.text -cne $expected.text) {
                $reason = 'write_failed'; $writeAttempted = $true; $state.value.SetValue($request.text)
            }
            $reason = 'readback_failed'
            # Chromium may publish its accessibility update after SetValue
            # returns. Read back for a bounded interval; never repeat the write.
            $confirmed = $false
            for ($attempt = 0; $attempt -lt 40; $attempt++) {
                if ($state.value.Current.Value -ceq $request.text -and
                    $state.text_pattern.DocumentRange.GetText(-1) -ceq $request.text) { $confirmed = $true; break }
                Start-Sleep -Milliseconds 25
            }
            if (-not $confirmed) { throw 'readback_failed' }
            # Never steal focus from an unrelated window that became active
            # after approval. Activation/focus restoration is best effort.
            $currentForeground = [WordRefinerDraftAccess]::GetForegroundWindow()
            if ($currentForeground -eq $foreground -or $currentForeground -eq $windowHandle) {
                $null = [WordRefinerDraftAccess]::SetForegroundWindow($windowHandle)
                try { $target.Input.SetFocus() } catch { <# Verified text; no Send or keyboard injection. #> }
            }
        }
        @{ status = 'ok'; applied = ($request.operation -eq 'apply'); submitted = $false } | ConvertTo-Json -Compress
    }
} catch {
    # Error messages from providers can contain draft text. Return codes only.
    if ($writeAttempted) { $failure = 'application_unknown' }
    @{ status = 'error'; error = $failure; reason = $reason; submitted = $false } | ConvertTo-Json -Compress
    exit 1
}
