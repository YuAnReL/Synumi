# Run the isolated fixtures from the repository root with:
# pwsh -NoProfile -STA -File prototypes/windows-tsf/run.ps1
# For the external check, keep editor.html focused in Edge and add -External -RequireEdge.
param([switch]$External, [switch]$RequireEdge)

$ErrorActionPreference = 'Stop'
Add-Type -Path (Join-Path $PSScriptRoot TsfProbe.cs)

if ($External) {
    if ($RequireEdge -and -not [TsfProbe]::EdgeFixtureIsFocused()) { throw 'Edge fixture must have editor focus' }
    if ([TsfProbe]::HasFocusedDocument()) { throw 'External process received a TSF context' }
    if ($RequireEdge -and -not [TsfProbe]::EdgeFixtureIsFocused()) { throw 'Edge fixture lost focus during check' }
    Write-Output 'PASS isolated process receives no focused TSF context'
    return
}

Add-Type -AssemblyName PresentationFramework
$flags = [Reflection.BindingFlags]'Static, Instance, NonPublic, Public, DeclaredOnly'
$wpf = [Windows.Controls.TextBox].Assembly
$editorType = $wpf.GetType('System.Windows.Documents.TextEditor')
$storeType = $wpf.GetType('System.Windows.Documents.TextStore')
$hostType = $wpf.GetType('System.Windows.Documents.TextServicesHost')
$servicesHost = $hostType.GetProperty('Current', $flags).GetValue($null)

function Assert-Same($Actual, $Expected, [string]$Check) {
    if ($Actual -cne $Expected) { throw "$Check returned [$Actual], expected [$Expected]" }
}

function Connect-Probe($Control, [ref]$Result) {
    $editor = $editorType.GetMethod('_GetTextEditor', $flags).Invoke($null, @($Control))
    $store = $storeType.GetConstructor($flags, $null, @($editorType), $null).Invoke(@($editor))
    $editorType.GetField('_textstore', $flags).SetValue($editor, $store)
    $storeType.GetMethod('OnAttach', $flags).Invoke($store, $null)
    $manager = $hostType.GetProperty('ThreadManager', $flags).GetValue($servicesHost)
    $client = $hostType.GetField('_clientId', $flags).GetValue($servicesHost)
    $document = $storeType.GetProperty('DocumentManager', $flags).GetValue($store)
    Write-Verbose "fixture manager=$($null -ne $manager) document=$($null -ne $document) client=$client"
    $Result.Value = [TsfProbe]::new($manager, $document, $client)
}

$plain = [Windows.Controls.TextBox]::new()
$plain.AcceptsReturn = $true
$plain.Text = 'Opening draft.'
$plain.Select(0, $plain.Text.Length)
$probe = $null
Connect-Probe $plain ([ref]$probe)
Assert-Same ($probe.Capture()) 'Opening draft.' 'initial selection'
Assert-Same ($probe.Apply('Opening draft.', 'Opening revised.')) $true 'first apply'
Assert-Same $plain.Text 'Opening revised.' 'first readback'
$plain.AppendText("`r`nNext draft.")
$plain.CaretIndex = $plain.Text.Length
Assert-Same ($probe.Capture()) "`r`nNext draft." 'incremental capture'
$plain.Select(0, 0)
$plain.SelectedText = 'Intro. '
$plain.CaretIndex = $plain.Text.Length
Assert-Same ($probe.Capture()) "`r`nNext draft." 'checkpoint after earlier insertion'
$plain.AppendText(' More.')
$plain.CaretIndex = $plain.Text.Length
Assert-Same ($probe.Apply("`r`nNext draft.", "`r`nNext revised.")) $false 'stale review'
Assert-Same $plain.Text "Intro. Opening revised.`r`nNext draft. More." 'stale readback'
Assert-Same ($probe.Apply("`r`nNext draft. More.", "`r`nNext revised.")) $true 'second apply'
Assert-Same $plain.Text "Intro. Opening revised.`r`nNext revised." 'second readback'
Write-Output 'PASS WPF TextBox selection, incremental capture, shifted anchor, stale apply rejection, local replacement'

Assert-Same ([TsfProbe]::HasFocusedDocumentOnSeparateSta()) $false 'separate thread inside fixture process'
Write-Output 'PASS separate thread cannot see the fixture TSF context'
& (Get-Process -Id $PID).Path -NoProfile -STA -File $PSCommandPath -External
if ($LASTEXITCODE -ne 0) { throw 'Separate-process test failed' }

$rich = [Windows.Controls.RichTextBox]::new()
$paragraph = [Windows.Documents.Paragraph]::new()
$prefix = [Windows.Documents.Run]::new('Existing bold. ')
$prefix.FontWeight = [Windows.FontWeights]::Bold
$draft = [Windows.Documents.Run]::new('Draft sentence.')
$paragraph.Inlines.Add($prefix)
$paragraph.Inlines.Add($draft)
$rich.Document.Blocks.Clear()
$rich.Document.Blocks.Add($paragraph)
$rich.Selection.Select($draft.ContentStart, $draft.ContentEnd)
Connect-Probe $rich ([ref]$probe)
Assert-Same ($probe.Capture()) 'Draft sentence.' 'rich selection'
Assert-Same ($probe.Apply('Draft sentence.', 'Revised sentence.')) $true 'rich apply'
Assert-Same $prefix.Text 'Existing bold. ' 'text outside rich rewrite'
Assert-Same $prefix.FontWeight ([Windows.FontWeights]::Bold) 'style outside rich rewrite'
$paragraphText = [Windows.Documents.TextRange]::new($paragraph.ContentStart, $paragraph.ContentEnd)
Assert-Same $paragraphText.Text 'Existing bold. Revised sentence.' 'rich readback'
Write-Output 'PASS WPF RichTextBox local replacement and preservation of adjacent bold text'

$newParagraph = [Windows.Documents.Paragraph]::new()
$newText = [Windows.Documents.Run]::new('A new paragraph.')
$newParagraph.Inlines.Add($newText)
$rich.Document.Blocks.Add($newParagraph)
$rich.CaretPosition = $newText.ContentEnd
Assert-Same ($probe.Capture()) "`nA new paragraph." 'rich incremental capture across paragraph boundary'
Assert-Same ($probe.Apply("`nA new paragraph.", "`nA revised paragraph.")) $true 'rich multi-paragraph apply'
$documentText = [Windows.Documents.TextRange]::new($rich.Document.ContentStart, $rich.Document.ContentEnd)
Assert-Same $rich.Document.Blocks.Count 2 'rich paragraph count'
Assert-Same $documentText.Text "Existing bold. Revised sentence.`r`nA revised paragraph.`r`n" 'rich document readback'
Assert-Same $prefix.FontWeight ([Windows.FontWeights]::Bold) 'style after cross-paragraph apply'
Write-Output 'PASS WPF RichTextBox incremental capture and replacement across a paragraph boundary'
