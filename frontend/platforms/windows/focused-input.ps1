# Focused Windows input connector. Drafts stay on private stdin/stdout. No keys,
# clipboard access, Send actions, or window-title matching are used to write.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding
$failure = 'composer_unavailable'
$reason = 'accessibility_unavailable'
$writeAttempted = $false

function Hash-InputContext([string]$Text) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text))) }
    finally { $hash.Dispose() }
}

function Assert-InputWindow($Expected) {
    $script:reason = 'window_changed'
    $handle = [IntPtr]([long]$Expected.window_handle)
    [uint32]$owner = 0
    $null = [WordRefinerFocusedAccess]::GetWindowThreadProcessId($handle, [ref]$owner)
    $process = Get-Process -Id $Expected.process_id
    if (-not [WordRefinerFocusedAccess]::IsWindow($handle) -or $owner -ne $process.Id -or
        $process.StartTime.ToUniversalTime().Ticks.ToString() -cne $Expected.process_started) { throw 'window_changed' }
    return $handle
}

function Get-InputForeground([IntPtr]$Target, $Companion) {
    $foreground = [WordRefinerFocusedAccess]::GetForegroundWindow()
    if ($foreground -eq $Target) { return 'target' }
    if ($Companion -and $foreground.ToInt64().ToString() -ceq $Companion.window_handle) {
        [uint32]$owner = 0
        $null = [WordRefinerFocusedAccess]::GetWindowThreadProcessId($foreground, [ref]$owner)
        $script:reason = 'companion_changed'
        if ($owner -ne $Companion.process_id) { throw 'companion_changed' }
        return 'companion'
    }
    return 'away'
}

function Assert-InputForeground([IntPtr]$Target, $Companion) {
    if ((Get-InputForeground $Target $Companion) -ceq 'away') {
        $script:reason = 'foreground_changed'; throw 'foreground_changed'
    }
}

function Get-InputPath($Element, $Root) {
    $script:reason = 'destination_changed'
    $path = New-Object 'System.Collections.Generic.List[object]'
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    for ($depth = 0; $depth -lt 40 -and $null -ne $Element; $depth++) {
        $path.Insert(0, $Element)
        if ([System.Windows.Automation.Automation]::Compare($Element, $Root)) { return ,$path }
        $Element = $walker.GetParent($Element)
    }
    throw 'destination_changed'
}

function Resolve-InputPath($Root, $Expected) {
    $script:reason = 'destination_changed'
    $ids = @($Expected.input_path)
    if ($ids.Count -lt 1 -or $ids.Count -gt 40 -or
        ($Root.GetRuntimeId() -join ',') -cne $ids[0]) { throw 'destination_changed' }
    $element = $Root
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    for ($index = 1; $index -lt $ids.Count; $index++) {
        $match = $null
        $count = 0
        $child = $walker.GetFirstChild($element)
        while ($null -ne $child) {
            if (++$count -gt 2048 -or [DateTime]::UtcNow -ge $deadline) { throw 'destination_changed' }
            if (($child.GetRuntimeId() -join ',') -ceq $ids[$index]) {
                if ($null -ne $match) { throw 'destination_changed' }
                $match = $child
            }
            $child = $walker.GetNextSibling($child)
        }
        if ($null -eq $match) { throw 'destination_changed' }
        $element = $match
    }
    return $element
}

function Get-InputValue($InputElement) {
    # Check protection BEFORE asking any value/text pattern for its content.
    $script:reason = 'protected_input'
    $native = [WordRefinerFocusedAccess]::NativeWriter($InputElement.Current.NativeWindowHandle)
    if ($InputElement.Current.IsPassword -or ($native -and $native.IsPassword)) { throw 'protected_input' }
    $script:reason = 'unsupported_input'
    if (-not $InputElement.Current.IsEnabled -or $InputElement.Current.IsOffscreen -or
        (-not $InputElement.Current.IsKeyboardFocusable -and -not $native) -or
        ($InputElement.Current.ControlType -notin @([System.Windows.Automation.ControlType]::Edit,
            [System.Windows.Automation.ControlType]::Document) -and -not $native)) { throw 'unsupported_input' }
    $script:reason = 'read_only_input'
    if ($native -and $native.IsReadOnly) { throw 'read_only_input' }
    Assert-TextChildren $InputElement
    $value = $null
    if ($InputElement.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
        $script:reason = 'read_only_input'
        if ($value.Current.IsReadOnly) { throw 'read_only_input' }
        $content = Read-InputText $InputElement $value
        return @{ text = $content; writer = $value; method = 'value' }
    }
    if ($native) {
        $script:reason = 'incomplete_input'
        $content = Read-InputText $InputElement $native
        return @{ text = $content; writer = $native; method = 'win32' }
    }
    # Some native rich-edit controls expose a writable legacy value instead.
    # Do not try a second writer after a write fails, or synthesize paste/keys.
    $legacy = $null
    if ($InputElement.TryGetCurrentPattern([System.Windows.Automation.LegacyIAccessiblePattern]::Pattern, [ref]$legacy) -and
        $legacy.Current.Role -eq 42) {
        $script:reason = 'protected_input'
        if (($legacy.Current.State -band 536870912) -ne 0) { throw 'protected_input' }
        $script:reason = 'read_only_input'
        if (($legacy.Current.State -band 64) -ne 0) { throw 'read_only_input' }
        $content = Read-InputText $InputElement $legacy
        return @{ text = $content; writer = $legacy; method = 'legacy' }
    }
    $script:reason = 'unsupported_input'; throw 'unsupported_input'
}

function Assert-TextChildren($Element) {
    # A whole-value replacement cannot preserve embedded attachments, links or
    # interactive widgets. Keep those editors for an application-specific profile.
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $pending = New-Object 'System.Collections.Generic.Stack[object]'
    $pending.Push($Element)
    $count = 0
    $deadline = [DateTime]::UtcNow.AddSeconds(1)
    while ($pending.Count -gt 0) {
        $child = $walker.GetFirstChild($pending.Pop())
        while ($null -ne $child) {
            $script:reason = 'unsupported_input'
            if (++$count -gt 512 -or [DateTime]::UtcNow -ge $deadline -or
                $child.Current.ControlType -notin @([System.Windows.Automation.ControlType]::Text,
                    [System.Windows.Automation.ControlType]::Group, [System.Windows.Automation.ControlType]::Pane)) {
                throw 'unsupported_input'
            }
            $pending.Push($child)
            $child = $walker.GetNextSibling($child)
        }
    }
}

function Read-InputText($Element, $Writer) {
    $content = $Writer.Current.Value
    $textPattern = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$textPattern)) {
        $complete = $textPattern.DocumentRange.GetText(131073)
        $script:reason = 'incomplete_input'
        # Observed Chromium Value truncation is accepted only when the complete
        # Text range agrees with that exact 10,000-character prefix. Other
        # disagreements are refused. The full range is used on every recheck.
        if ($complete -cne $content -and -not ($content.Length -eq 10000 -and $complete.Length -gt 10000 -and
                $complete.StartsWith($content, [StringComparison]::Ordinal))) { throw 'incomplete_input' }
        $content = $complete
    }
    $script:reason = 'draft_too_large'
    if ($content.Length -gt 131072 -or [Text.Encoding]::UTF8.GetByteCount($content) -gt 131072) { throw 'draft_too_large' }
    # UIA can represent an empty/embedded control with an object replacement
    # character. Such a representation cannot authorize a plain-text rewrite.
    if ($content.IndexOf([char]65532) -ge 0) {
        $script:reason = if (-not $content.Replace([string][char]65532, '').Trim()) { 'empty_draft' } else { 'unsupported_input' }
        throw 'embedded_object'
    }
    return $content
}

function Add-ContextPart($Parts, $Budget, $Part) {
    $script:reason = 'context_too_large'
    if (++$Budget.count -gt 1024 -or [DateTime]::UtcNow -ge $Budget.deadline) { throw 'context_too_large' }
    $encoded = ConvertTo-Json -InputObject $Part -Depth 3 -Compress
    $Budget.characters += $encoded.Length
    if ($Budget.characters -gt 262144) { throw 'context_too_large' }
    $Parts.Add($encoded)
}

function Add-InputContext($Element, [string]$InputId, $Parts, $Budget, [bool]$DocumentFallback = $false, [int]$Depth = 0) {
    $script:reason = 'context_too_large'
    if (++$Budget.visited -gt 1024 -or $Depth -gt 40 -or [DateTime]::UtcNow -ge $Budget.deadline) { throw 'context_too_large' }
    if (($Element.GetRuntimeId() -join ',') -ceq $InputId) { return }
    $kind = $Element.Current.ControlType
    if ($kind -in @([System.Windows.Automation.ControlType]::ToolTip,
            [System.Windows.Automation.ControlType]::StatusBar,
            [System.Windows.Automation.ControlType]::ProgressBar)) { return }
    # A field directly under a document has no accessible form/container. Bind
    # its direct semantic peers, without descending into unrelated page regions
    # or treating ordinary prose as a form option. Exact input ancestry remains
    # mandatory, including when a page supplies no semantic grouping.
    if ($DocumentFallback -and $Depth -gt 0) {
        if ($kind -in @([System.Windows.Automation.ControlType]::Group, [System.Windows.Automation.ControlType]::Pane,
                [System.Windows.Automation.ControlType]::Document)) { return }
        if ($kind -eq [System.Windows.Automation.ControlType]::Text -and
            [int]$Element.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::HeadingLevelProperty) -eq 0) { return }
    }
    # Context stays local as a digest. Never read other input values, including
    # password values. Bind nearby semantics, not CSS classes or peer runtime IDs:
    # replacing an unchanged label/button must not invalidate the target input.
    $native = [WordRefinerFocusedAccess]::NativeWriter($Element.Current.NativeWindowHandle)
    $protected = $Element.Current.IsPassword -or ($native -and $native.IsPassword)
    $name = if ($protected) { '[protected]' } else { $Element.Current.Name }
    $selected = $null
    $selection = ''
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selected)) {
        $selection = $selected.Current.IsSelected.ToString()
    }
    Add-ContextPart $Parts $Budget @($kind.Id, $Element.Current.AutomationId, $name, $selection)
    if ($kind -eq [System.Windows.Automation.ControlType]::Edit -or $protected -or $native) { return }
    foreach ($child in $Element.FindAll([System.Windows.Automation.TreeScope]::Children,
            [System.Windows.Automation.Condition]::TrueCondition)) {
        Add-InputContext $child $InputId $Parts $Budget $DocumentFallback ($Depth + 1)
    }
}

function Get-InputState($Element, $Root) {
    $value = Get-InputValue $Element
    $path = Get-InputPath $Element $Root
    $ids = @($path | ForEach-Object { $_.GetRuntimeId() -join ',' })
    $parts = New-Object 'System.Collections.Generic.List[string]'
    $budget = @{ count = 0; visited = 0; characters = 0; deadline = [DateTime]::UtcNow.AddSeconds(3) }
    # Exact ancestry is already checked by Resolve-InputPath. Browser wrappers
    # include volatile titles/classes; only semantic groups/documents supply names.
    $contextRoot = $Root
    $documentIndex = -1
    for ($index = 0; $index -lt $path.Count - 1; $index++) {
        if ($path[$index].Current.ControlType -eq [System.Windows.Automation.ControlType]::Document) {
            $documentIndex = $index; $contextRoot = $path[$index]
        }
    }
    $group = $null; $pane = $null
    for ($index = [Math]::Max(0, $documentIndex + 1); $index -lt $path.Count - 1; $index++) {
        if ($path[$index].Current.ControlType -eq [System.Windows.Automation.ControlType]::Group) { $group = $path[$index] }
        if ($path[$index].Current.ControlType -eq [System.Windows.Automation.ControlType]::Pane) { $pane = $path[$index] }
    }
    if ($null -ne $group) { $contextRoot = $group }
    elseif ($documentIndex -ge 0 -and $null -ne $pane) { $contextRoot = $pane }
    $scanned = 0
    foreach ($ancestor in $path) {
        if ([System.Windows.Automation.Automation]::Compare($ancestor, $Element)) { break }
        $kind = $ancestor.Current.ControlType
        if ($kind -in @([System.Windows.Automation.ControlType]::Document, [System.Windows.Automation.ControlType]::Group) -or
            ($documentIndex -lt 0 -and [System.Windows.Automation.Automation]::Compare($ancestor, $Root))) {
            Add-ContextPart $parts $budget @('ancestor', $kind.Id, $ancestor.Current.AutomationId, $ancestor.Current.Name)
        }
        if ($kind -eq [System.Windows.Automation.ControlType]::Document) {
            # Chromium exposes its URL on the read-only document Value pattern.
            # Bind what the provider exposes without reading an address bar,
            # browser profile, or any other editable field. Some providers retain
            # the initial URL during SPA navigation; semantic anchors still apply.
            $document = $null
            if ($ancestor.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$document) -and
                $document.Current.IsReadOnly) {
                Add-ContextPart $parts $budget @('document', $document.Current.Value)
            }
        }
        # Direct headings anchor the form/conversation without hashing unrelated
        # message bodies, sidebars or other descendant subtrees on the page.
        foreach ($heading in $ancestor.FindAll([System.Windows.Automation.TreeScope]::Children,
                [System.Windows.Automation.Condition]::TrueCondition)) {
            $script:reason = 'context_too_large'
            if (++$scanned -gt 2048 -or [DateTime]::UtcNow -ge $budget.deadline) { throw 'context_too_large' }
            $level = $heading.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::HeadingLevelProperty)
            if ([int]$level -gt 0) { Add-ContextPart $parts $budget @('heading', [int]$level, $heading.Current.Name) }
        }
    }
    Add-ContextPart $parts $budget @('input', $Element.Current.ControlType.Id, $Element.Current.AutomationId, $Element.Current.Name)
    Add-InputContext $contextRoot ($Element.GetRuntimeId() -join ',') $parts $budget (
        $contextRoot.Current.ControlType -eq [System.Windows.Automation.ControlType]::Document)
    return @{ text = $value.text; writer = $value.writer; method = $value.method; input_path = $ids;
        input_id = ($Element.GetRuntimeId() -join ','); context_hash = (Hash-InputContext ([string]::Join("`n", $parts))) }
}

try {
    $json = [Console]::In.ReadToEnd()
    $request = $json | ConvertFrom-Json
    if ($request.operation -notin @('capture', 'verify', 'apply', 'wait_foreground')) { throw 'invalid_request' }
    if ($request.operation -ne 'capture' -and $request.snapshot.profile -cne 'focused_input') {
        # The Codex profile keeps its specialized attachment/conversation and
        # streaming-context validation. No generic retry after profile failure.
        & (Join-Path $PSScriptRoot 'composer.ps1') -RequestJson $json
        exit $LASTEXITCODE
    }
    Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class WordRefinerFocusedAccess {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsWindowUnicode(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int length);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] static extern int GetWindowLong(IntPtr hwnd, int index);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageTimeoutW")]
    static extern IntPtr SendText(IntPtr hwnd, uint message, IntPtr wparam, string text, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageTimeoutW")]
    static extern IntPtr ReadText(IntPtr hwnd, uint message, IntPtr wparam, StringBuilder text, uint flags, uint timeout, out UIntPtr result);
    [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(
        IntPtr hwnd, uint objectId, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out object accessible);
    public static NativeEditValue NativeWriter(int nativeHandle) {
        var hwnd = new IntPtr((long)(uint)nativeHandle);
        if (hwnd == IntPtr.Zero || !IsWindow(hwnd) || !IsWindowUnicode(hwnd)) return null;
        var name = new StringBuilder(256);
        if (GetClassName(hwnd, name, name.Capacity) == 0) return null;
        var value = name.ToString();
        if (!value.Equals("Edit", StringComparison.OrdinalIgnoreCase) &&
            !value.StartsWith("WindowsForms10.EDIT.", StringComparison.OrdinalIgnoreCase)) return null;
        return new NativeEditValue(hwnd, value);
    }
    public sealed class NativeEditValue {
        readonly IntPtr hwnd;
        readonly IntPtr root;
        readonly string className;
        readonly uint owner;
        public NativeEditValue(IntPtr handle, string name) {
            hwnd = handle; className = name; root = GetAncestor(handle, 2);
            uint process; GetWindowThreadProcessId(handle, out process); owner = process;
        }
        void CheckIdentity() {
            uint process; GetWindowThreadProcessId(hwnd, out process);
            var name = new StringBuilder(256); GetClassName(hwnd, name, name.Capacity);
            if (!IsWindow(hwnd) || process != owner || GetAncestor(hwnd, 2) != root || name.ToString() != className)
                throw new InvalidOperationException("native_destination_changed");
        }
        public NativeEditValue Current { get { return this; } }
        public bool IsPassword { get { return (GetWindowLong(hwnd, -16) & 0x20) != 0; } }
        public bool IsReadOnly { get { return (GetWindowLong(hwnd, -16) & 0x800) != 0; } }
        public bool IsMultiline { get { return (GetWindowLong(hwnd, -16) & 0x4) != 0; } }
        public string Value { get {
            CheckIdentity();
            if (IsPassword) throw new InvalidOperationException("protected_input");
            UIntPtr count;
            if (ReadText(hwnd, 0x000e, IntPtr.Zero, null, 2, 1000, out count) == IntPtr.Zero)
                throw new InvalidOperationException("native_read_failed");
            int length = (int)Math.Min(count.ToUInt64(), 131073UL);
            var text = new StringBuilder(length + 1);
            UIntPtr read;
            if (ReadText(hwnd, 0x000d, new IntPtr(text.Capacity), text, 2, 1000, out read) == IntPtr.Zero ||
                read.ToUInt64() != (ulong)length) throw new InvalidOperationException("native_read_failed");
            return text.ToString();
        } }
        public void SetValue(string text) {
            CheckIdentity();
            if (IsPassword || IsReadOnly) throw new InvalidOperationException("native_write_refused");
            UIntPtr result;
            if (SendText(hwnd, 0x000c, IntPtr.Zero, text, 2, 1000, out result) == IntPtr.Zero || result == UIntPtr.Zero)
                throw new InvalidOperationException("native_write_failed");
        }
    }
}
'@
    if ($request.operation -eq 'wait_foreground') {
        $failure = 'stale_draft'
        $handle = Assert-InputWindow $request.snapshot
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while ($true) {
            $null = Assert-InputWindow $request.snapshot
            $focus = Get-InputForeground $handle $request.companion
            if ($focus -cne $request.previous -or [DateTime]::UtcNow -ge $deadline) {
                @{ status = 'ok'; foreground = $focus } | ConvertTo-Json -Compress
                exit 0
            }
            Start-Sleep -Milliseconds 50
        }
    }
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    $foreground = [WordRefinerFocusedAccess]::GetForegroundWindow()
    if ($request.operation -eq 'capture') {
        $handle = $foreground
        $reason = 'own_window'
        if ($request.companion -and $handle.ToInt64().ToString() -ceq $request.companion.window_handle) { throw 'own_window' }
        $reason = 'window_changed'
        [uint32]$owner = 0
        $null = [WordRefinerFocusedAccess]::GetWindowThreadProcessId($handle, [ref]$owner)
        $process = Get-Process -Id $owner
    } else {
        $failure = 'stale_draft'
        if ($request.snapshot.context_version -ne 2) { $reason = 'destination_changed'; throw 'destination_changed' }
        $handle = Assert-InputWindow $request.snapshot
        Assert-InputForeground $handle $request.companion
    }
    $iid = [Guid]'618736E0-3C3D-11CF-810C-00AA00389B71'
    $accessible = $null
    $null = [WordRefinerFocusedAccess]::AccessibleObjectFromWindow($handle, [uint32]4294967292, [ref]$iid, [ref]$accessible)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
    if ($request.operation -eq 'capture') {
        $reason = 'window_changed'
        if ($request.window_filter -and $root.Current.Name.IndexOf($request.window_filter,
                [StringComparison]::OrdinalIgnoreCase) -lt 0) { throw 'wrong_window' }
        $reason = 'input_not_focused'
        $deadline = [DateTime]::UtcNow.AddMilliseconds(750)
        while ($true) {
            if ([WordRefinerFocusedAccess]::GetForegroundWindow() -ne $handle) { $reason = 'foreground_changed'; throw 'foreground_changed' }
            $element = [System.Windows.Automation.AutomationElement]::FocusedElement
            if ($null -ne $element -and $element.Current.HasKeyboardFocus -and
                ($element.Current.ControlType -in @([System.Windows.Automation.ControlType]::Edit,
                    [System.Windows.Automation.ControlType]::Document) -or
                    [WordRefinerFocusedAccess]::NativeWriter($element.Current.NativeWindowHandle))) { break }
            if ([DateTime]::UtcNow -ge $deadline) { throw 'input_not_focused' }
            Start-Sleep -Milliseconds 25
        }
        $path = Get-InputPath $element $root
        if ($process.ProcessName -ceq 'Code' -and @($path | Where-Object {
            $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Document -and $_.Current.Name -ceq 'Codex'
        }).Count -gt 0) {
            & (Join-Path $PSScriptRoot 'composer.ps1') -RequestJson $json
            exit $LASTEXITCODE
        }
    } else {
        $element = Resolve-InputPath $root $request.snapshot
    }
    $state = Get-InputState $element $root
    if ($request.operation -eq 'capture') {
        $reason = 'foreground_changed'
        if ([WordRefinerFocusedAccess]::GetForegroundWindow() -ne $handle) { throw 'foreground_changed' }
        $reason = 'input_not_focused'
        if (-not $element.Current.HasKeyboardFocus) { throw 'input_not_focused' }
        $reason = 'empty_draft'
        if (-not $state.text.Trim()) { throw 'empty_draft' }
        $reason = 'draft_too_large'
        if ([Text.Encoding]::UTF8.GetByteCount($state.text) -gt 131072) { throw 'draft_too_large' }
        $bounds = $element.Current.BoundingRectangle
        $reason = 'bounds_unavailable'
        if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0) { throw 'bounds_unavailable' }
        @{ status = 'ok'; snapshot = @{ profile = 'focused_input'; context_version = 2;
            process_id = $process.Id; process_started = $process.StartTime.ToUniversalTime().Ticks.ToString();
            window_handle = $handle.ToInt64().ToString(); input_path = $state.input_path; input_id = $state.input_id;
            writer = $state.method; context_hash = $state.context_hash; text = $state.text;
            bounds = @{ x = $bounds.X; y = $bounds.Y; width = $bounds.Width; height = $bounds.Height } } } | ConvertTo-Json -Depth 6 -Compress
        exit 0
    }
    $failure = 'stale_draft'
    $expected = $request.snapshot
    $reason = 'destination_changed'
    if ($state.input_id -cne $expected.input_id -or $state.method -cne $expected.writer) { throw 'destination_changed' }
    $reason = 'text_changed'
    if ($state.text -cne $expected.text) { throw 'text_changed' }
    $reason = 'context_changed'
    if ($state.context_hash -cne $expected.context_hash) { throw 'context_changed' }
    Assert-InputForeground $handle $request.companion
    if ([WordRefinerFocusedAccess]::GetForegroundWindow() -eq $handle -and
        ([System.Windows.Automation.AutomationElement]::FocusedElement.GetRuntimeId() -join ',') -cne $expected.input_id) {
        $reason = 'destination_changed'; throw 'destination_changed'
    }
    if ($request.operation -eq 'apply') {
        $reason = 'write_failed'
        if ($request.text -isnot [string] -or -not $request.text.Trim() -or
            [Text.Encoding]::UTF8.GetByteCount($request.text) -gt 131072) { throw 'invalid_replacement' }
        $replacement = $request.text
        if ($state.method -ceq 'win32' -and $state.writer.IsMultiline) {
            # Standard multiline Edit controls require CRLF to display separate
            # paragraphs; the review textarea supplies LF after manual edits.
            $replacement = [regex]::Replace($replacement, '(?<!\r)\n', "`r`n")
            if ([Text.Encoding]::UTF8.GetByteCount($replacement) -gt 131072) {
                $failure = 'composer_unavailable'; $reason = 'draft_too_large'; throw 'invalid_replacement'
            }
        }
        $reason = 'text_changed'
        $fresh = Get-InputValue $element
        if ($fresh.method -cne $expected.writer -or $fresh.text -cne $expected.text) {
            $reason = 'text_changed'; throw 'text_changed'
        }
        # The write must start in the SAME foreground as this Apply invocation.
        $reason = 'foreground_changed'
        if ([WordRefinerFocusedAccess]::GetForegroundWindow() -ne $foreground) { throw 'foreground_changed' }
        $null = Assert-InputWindow $expected
        if ($replacement -cne $expected.text) {
            $reason = 'write_failed'; $writeAttempted = $true
            $state.writer.SetValue($replacement)
        }
        $reason = 'readback_failed'
        $confirmed = $false
        for ($attempt = 0; $attempt -lt 40; $attempt++) {
            try {
                $readback = Get-InputValue $element
                if ($readback.method -ceq $expected.writer -and $readback.text -ceq $replacement) { $confirmed = $true; break }
            } catch { <# Accessibility can publish the two patterns asynchronously. #> }
            Start-Sleep -Milliseconds 25
        }
        $reason = 'readback_failed'
        if (-not $confirmed) { throw 'readback_failed' }
        $current = [WordRefinerFocusedAccess]::GetForegroundWindow()
        if ($current -eq $foreground -or $current -eq $handle) {
            $null = [WordRefinerFocusedAccess]::SetForegroundWindow($handle)
            try { $element.SetFocus() } catch { <# Verified text; never submit. #> }
        }
    }
    @{ status = 'ok'; applied = ($request.operation -eq 'apply'); submitted = $false } | ConvertTo-Json -Compress
} catch {
    if ($writeAttempted) { $failure = 'application_unknown' }
    @{ status = 'error'; error = $failure; reason = $reason; submitted = $false } | ConvertTo-Json -Compress
    exit 1
}
