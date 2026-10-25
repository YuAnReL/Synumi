param([string]$SourcePath)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding
$stage = 'assembly_loading'
try {
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -AssemblyName System.Drawing
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    Add-Type -AssemblyName WindowsBase
    $stage = 'references'
    $references = @('System.dll', 'System.Core.dll',
        [System.Windows.Forms.Form].Assembly.Location,
        [System.Drawing.Point].Assembly.Location,
        [System.Windows.Automation.AutomationElement].Assembly.Location,
        [System.Windows.Automation.AutomationPattern].Assembly.Location,
        [System.Windows.DependencyObject].Assembly.Location)
    $source = [IO.File]::ReadAllText($SourcePath, [Text.Encoding]::UTF8)
    $stage = 'compilation'
    Add-Type -TypeDefinition $source -ReferencedAssemblies $references
    $stage = 'native_experiment'
    $report = [WordRefinerSubmissionExperiment]::Run()
    $report | ConvertTo-Json -Depth 4 -Compress
    if ($report['status'] -ne 'passed') { exit 1 }
} catch {
    @{ status = 'host_error'; stopped_at = $stage; error_type = $_.Exception.GetType().Name;
       codex_submitted = $false } | ConvertTo-Json -Compress
    exit 1
}
