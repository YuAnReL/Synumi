param([string]$ControlDirectory)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class OwnedFormAccess {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
}
'@
$form = New-Object System.Windows.Forms.Form
$form.Text = 'Owned native input fixture'
$form.Width = 640; $form.Height = 420
$boxes = @{}
$top = 20
foreach ($name in @('single', 'multi', 'readonly', 'password')) {
    $box = New-Object System.Windows.Forms.TextBox
    $box.AccessibleName = $name; $box.Name = $name
    $box.Left = 20; $box.Top = $top; $box.Width = 560
    $box.Text = 'Can you helps me?'
    if ($name -eq 'multi') { $box.Multiline = $true; $box.Height = 70 }
    if ($name -eq 'readonly') { $box.ReadOnly = $true }
    if ($name -eq 'password') { $box.UseSystemPasswordChar = $true }
    $form.Controls.Add($box); $boxes[$name] = $box
    $top += $box.Height + 20
}
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 20
$script:nextId = 1
$timer.Add_Tick({
    $file = Join-Path $ControlDirectory "command-$($script:nextId).json"
    if (-not [IO.File]::Exists($file)) { return }
    try { $command = [IO.File]::ReadAllText($file) | ConvertFrom-Json } catch { return }
    if ($command.id -cne $script:nextId.ToString()) { return }
    $script:nextId++
    $box = $boxes[$command.field]
    if ($command.operation -eq 'set') { $box.Text = $command.text }
    elseif ($command.operation -eq 'focus') {
        $form.Show(); $form.BringToFront()
        $null = [OwnedFormAccess]::SetForegroundWindow($form.Handle)
        $form.Activate(); $null = $box.Focus()
    }
    elseif ($command.operation -eq 'close') { $timer.Stop(); $form.Close(); return }
    $answer = @{ id = $command.id; text = $box.Text; focused = $box.Focused;
        foreground = ([OwnedFormAccess]::GetForegroundWindow() -eq $form.Handle);
        last_line = $box.GetLineFromCharIndex([Math]::Max(0, $box.Text.Length - 1)) }
    [IO.File]::WriteAllText((Join-Path $ControlDirectory "answer-$($command.id).json"), ($answer | ConvertTo-Json -Compress))
})
$form.Add_Shown({
    [IO.File]::WriteAllText((Join-Path $ControlDirectory 'ready.json'), (@{
        process_id = $PID; window_handle = $form.Handle.ToInt64().ToString()
    } | ConvertTo-Json -Compress))
    $timer.Start()
})
try { [System.Windows.Forms.Application]::Run($form) }
finally { $timer.Dispose(); $form.Dispose() }
