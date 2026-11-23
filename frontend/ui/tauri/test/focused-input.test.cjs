"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const path = require("node:path");
const { test } = require("node:test");
const powershell = path.join(process.env.SystemRoot ?? "", "System32/WindowsPowerShell/v1.0/powershell.exe");
const connector = path.join(__dirname, "../../../platforms/windows/focused-input.ps1");

function runConnector(request) {
  const result = spawnSync(powershell, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", connector], {
    input: JSON.stringify(request), encoding: "utf8", windowsHide: true, timeout: 10000,
  });
  assert.ifError(result.error);
  return result;
}

test("snapshots from a retired input connector cannot verify or write a draft", {
  skip: process.platform !== "win32",
}, () => {
  for (const operation of ["verify", "apply"]) {
    const result = runConnector({
      operation,
      snapshot: { profile: "focused_input", context_version: 2, window_handle: "0", process_id: 0 },
      text: "Synthetic replacement.",
    });
    assert.equal(result.status, 1, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), {
      status: "error", error: "stale_draft", reason: "destination_changed", submitted: false,
    });
  }
});

test("an editable selection with copy-only review cannot authorize a connector write", {
  skip: process.platform !== "win32",
}, () => {
  const result = runConnector({
    operation: "apply",
    snapshot: { profile: "focused_input", context_version: 3, writer: "preview" },
    text: "Proposed wording.",
  });
  assert.equal(result.status, 1, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), {
    status: "error", error: "stale_draft", reason: "unsupported_input", submitted: false,
  });
});

test("selection, verified checkpoints, and edits affecting their scope use the intended Windows text range", {
  skip: process.platform !== "win32",
}, () => {
  const program = `
$ErrorActionPreference = 'Stop'
$source = [System.Management.Automation.Language.Parser]::ParseFile($env:SYNOMI_TEST_CONNECTOR, [ref]$null, [ref]$null)
foreach ($node in $source.EndBlock.Statements) {
    if ($node -is [System.Management.Automation.Language.FunctionDefinitionAst]) {
        . ([scriptblock]::Create($node.Extent.Text))
    }
}
function Assert-Range($actual, $start, $end) {
    if ($actual.start -ne $start -or $actual.end -ne $end) { throw 'Unexpected text range' }
}
function Assert-Rejected([scriptblock]$operation, [string]$reason) {
    try { & $operation } catch { if ($_.Exception.Message -ceq $reason) { return }; throw }
    throw 'A stale review could still apply'
}
$crlf = [string][char]13 + [char]10
$text = 'First paragraph.' + $crlf + 'Bad grammar.' + $crlf + 'Later paragraph.'
$start = $text.IndexOf('Bad')
$end = $text.IndexOf($crlf, $start)
$before = $start - 2
$anchor = @{ position = $before; prefix_hash = (Hash-InputContext $text.Substring(0, $before)) }
$caret = @{ start = $end; end = $end }
Assert-Range (Get-RefinementRange $text $null $null) 0 $text.Length
Assert-Range (Get-RefinementRange $text $caret $null) $start $end
Assert-Range (Get-RefinementRange $text $caret $anchor) $before $end
Assert-Range (Get-RefinementRange $text @{ start = $start; end = $end } $anchor) $start $end
Assert-Range (Get-RefinementRange ($text.Replace('First', 'Other')) $caret $anchor) $start $end
Assert-Range (Get-RefinementRange $text @{ start = 0; end = 0 } $anchor) 0 $before
Assert-Range (Get-RefinementRange $text @{ start = $before; end = $before } $anchor) $before $before
if (Test-TextBoundary $text ($before + 1)) { throw 'Split CRLF' }
if (Test-TextBoundary ([char]::ConvertFromUtf32(0x1F642)) 1) { throw 'Split surrogate pair' }

$fields = @{ input_path = @('root', 'control'); context_hash = 'context'; method = 'value' }
$left = Get-InputKey @{ process_id = 1; process_started = 'start'; window_handle = '10' } $fields
$right = Get-InputKey @{ process_id = 1; process_started = 'start'; window_handle = '20' } $fields
if ($left -ceq $right) { throw 'Checkpoints from different windows collide' }

$draft = 'Repeat. Repeat.'
$expected = @{ full_hash = (Hash-InputContext $draft); text = 'Repeat.'; range = @{ start = 0; end = 7 };
    selection = @{ start = 0; end = 7; source = 'native' } }
$native = [pscustomobject]@{ Value = $draft }
$native | Add-Member -MemberType ScriptMethod -Name GetSelection -Value { @(8, 15) }
Assert-RefinementSnapshot $null @{ text = $draft; native = $native } $expected $false
Assert-Rejected { Assert-RefinementSnapshot $null @{ text = 'Repeat. Edited.'; native = $native } $expected $false } 'text_changed'
Assert-Rejected { Assert-RefinementSnapshot $null @{ text = $draft; native = $native } $expected $true } 'selection_changed'
$expected.selection = [pscustomobject]@{}
Assert-RefinementSnapshot $null @{ text = $draft } $expected $true

$fenced = 'Intro.' + $crlf + '~~~' + $crlf + 'protect this line' + $crlf + '~~~' + $crlf + 'Continue here.'
$opening = $fenced.IndexOf('~~~')
$code = $fenced.IndexOf('protect')
$prose = $fenced.IndexOf('Continue')
Assert-Rejected { Assert-ProtectedRangeBoundary $fenced @{ start = $code; end = $code + 7 } } 'partial_protected_content'
Assert-ProtectedRangeBoundary $fenced @{ start = $opening; end = $prose }
Assert-ProtectedRangeBoundary $fenced @{ start = $prose; end = $fenced.Length }
$literalText = 'Link https://example.test/manual in README.md.'
$url = $literalText.IndexOf('https:')
Assert-Rejected { Assert-ProtectedRangeBoundary $literalText @{ start = $url + 2; end = $literalText.Length } } 'partial_protected_content'
$path = $literalText.IndexOf('README')
Assert-Rejected { Assert-ProtectedRangeBoundary $literalText @{ start = 0; end = $path + 3 } } 'partial_protected_content'

$nativeSource = $source.Find({ param($node)
    $node -is [System.Management.Automation.Language.StringConstantExpressionAst] -and
        $node.Value.Contains('public static class WordRefinerFocusedAccess')
}, $true)
Add-Type -TypeDefinition $nativeSource.Value
Add-Type -AssemblyName System.Windows.Forms
$box = New-Object Windows.Forms.TextBox
try {
    $box.Multiline = $true
    $box.Text = $text
    $nativeControl = [WordRefinerFocusedAccess]::NativeWriter($box.Handle.ToInt32())
    $box.Select($start, $end - $start)
    $selection = $nativeControl.GetSelection()
    if ($selection[0] -ne $start -or $selection[1] -ne $end) { throw 'Unreadable Edit selection' }
    $foreground = [WordRefinerFocusedAccess]::GetForegroundWindow()
    $nativeControl.ReplaceRange($start, $end, $text, 'Improved grammar.', $foreground)
    if ($box.Text -cne $text.Replace('Bad grammar.', 'Improved grammar.')) { throw 'Native replacement changed surrounding text' }
    if (-not $box.CanUndo) { throw 'Native replacement did not preserve undo' }
    $box.Undo()
    if ($box.Text -cne $text) { throw 'Undo did not restore the original value' }
} finally { $box.Dispose() }
`;
  const result = spawnSync(powershell, ["-NoProfile", "-NonInteractive", "-Command", program], {
    encoding: "utf8", env: { ...process.env, SYNOMI_TEST_CONNECTOR: connector }, windowsHide: true, timeout: 10000,
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
});
