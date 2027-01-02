param([Parameter(Mandatory=$true)][string]$Ownership,[Parameter(Mandatory=$true)][string]$HelperRoot)
# One reviewed, non-instrumented acceptance run. Only fixed flags and
# classifications leave the process. Never emit exceptions, DOM values or paths.
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=New-Object Text.UTF8Encoding
$McpClock=[Diagnostics.Stopwatch]::StartNew()
$McpChecks=[ordered]@{
  connected=$false; result=$false; isolated=$false; resource=$false; draftDenied=$false; callDenied=$false
  returned=$false; approved=$false; confirmed=$false; closed=$false; chat=$false; draftAdded=$false
  draftOnly=$false; disconnected=$false; cleanup=$false
}
$McpVerified=[ordered]@{appPid=0;checks=$McpChecks}
# Mutate one shared value so a throw in a nested helper preserves its phase.
# Only literal phase names and the fixed post-action suffix are permitted.
$McpProgress=@{Phase='prepare'}
$McpProfiles=New-Object System.Collections.ArrayList
$McpReleased=New-Object System.Collections.ArrayList

function Read-McpHelper([string]$Name) {
  if ($Name -cnotin 'native-mcp-app.ps1','mcp-owner.ps1','mcp-uia.ps1','mcp-msaa.ps1','mcp-steps.ps1','mcp-strings.json') {
    throw 'ownership'
  }
  $file=Join-Path $HelperRoot $Name
  $entry=Get-Item -LiteralPath $file -Force
  if ($entry.PSIsContainer -or $entry.Length -gt 131072 -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'ownership'
  }
  # Hash and interpret the same bytes, never a second read of the path.
  $bytes=[IO.File]::ReadAllBytes($file)
  $sha=[Security.Cryptography.SHA256]::Create()
  try {$digest=[BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','').ToLowerInvariant()}
  finally {$sha.Dispose()}
  if ($McpReview.helperSha256.$Name -isnot [string] -or $digest -cne $McpReview.helperSha256.$Name) {throw 'ownership'}
  return [Text.UTF8Encoding]::new($false,$true).GetString($bytes)
}

function Read-McpReceipt([string]$Name) {
  $file=Join-Path $McpDirectory $Name
  $entry=Get-Item -LiteralPath $file -Force
  if ($entry.PSIsContainer -or $entry.Length -gt 262144 -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'ownership'
  }
  return (Get-Content -LiteralPath $file -Encoding UTF8 -Raw | ConvertFrom-Json)
}

function Get-McpFixture([string]$Name) {
  # The WSL root is derived from the reviewed helper location. A resource
  # inside an app cannot provide either the machine or the file name.
  if ($Name -cnotin 'mcp_window.py','mcp-confirmed-once','sent','synthetic','script.json','words.py') {throw 'ownership'}
  $base=Join-Path $McpWslShare ($McpOwner.Project.Substring(1).Replace('/','\'))
  if ($Name -cnotin 'mcp_window.py','mcp-confirmed-once') {$base=Split-Path -Parent $base}
  $dir=Get-Item -LiteralPath $base -Force
  if (!$dir.PSIsContainer -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'ownership'}
  return (Join-Path $base $Name)
}

function Assert-McpFixture {
  $path=Get-McpFixture 'mcp_window.py'
  $entry=Get-Item -LiteralPath $path -Force
  if ($entry.PSIsContainer -or $entry.Length -gt 65536 -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'ownership'
  }
  if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne
      'be891c61a02148baf1f93050d40bca60e8be4c4b1412dc538a22c92e169e3608') {throw 'ownership'}
}

function Test-McpMarker([string]$Name,[string]$Expected) {
  if ($Name -cnotin 'mcp-confirmed-once','sent') {throw 'script'}
  $path=Get-McpFixture $Name
  if (!(Test-Path -LiteralPath $path)) {return ($Expected -ceq '')}
  $entry=Get-Item -LiteralPath $path -Force
  if (!$Expected -or $entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'marker'}
  if ($entry.Length -eq 0) {return $false}
  if ($entry.Length -ne $Expected.Length -or [IO.File]::ReadAllText($path) -cne $Expected) {throw 'marker'}
  return $true
}

function Get-McpBrowser {
  Assert-McpOwner $McpOwner
  $filter="ParentProcessId = "+$McpOwner.Pid+" AND Name = 'msedgewebview2.exe'"
  $temp=[IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
  $pattern='\A'+[regex]::Escape($temp)+'\\(Devbox-MCP-[A-Za-z0-9]{20})(?:\\EBWebView)?\\?\z'
  $browser=$null
  foreach ($proc in @(Get-CimInstance -ClassName Win32_Process -Filter $filter -OperationTimeoutSec 4)) {
    if ($proc.ParentProcessId -ne $McpOwner.Pid -or !$proc.CommandLine -or !$proc.CreationDate) {continue}
    $arg=[regex]::Match($proc.CommandLine,'(?:^|\s)--user-data-dir=(?:"(?<dir>[^"]+)"|(?<dir>[^\s"]+))')
    if (!$arg.Success) {continue}
    $dir=[regex]::Match($arg.Groups['dir'].Value,$pattern,'IgnoreCase')
    if (!$dir.Success) {continue}
    if ($browser -or $proc.CreationDate.ToUniversalTime() -lt [DateTime]::Parse($McpOwner.StartedUtc).ToUniversalTime()) {
      throw 'profile'
    }
    $path=Join-Path $temp $dir.Groups[1].Value
    $entry=Get-Item -LiteralPath $path -Force
    if (!$entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'profile'}
    $browser=[PSCustomObject]@{Id=$proc.ProcessId; Started=$proc.CreationDate; Folder=$path}
  }
  return $browser
}

function Save-McpDiagnostic ([string]$Action,[int]$Index,$Details) {
  # A private note for reviewing an interruption. Never a grant, success
  # marker, cleanup decision, or instruction to remove a folder.
  if ($Action -cnotin 'attempt','browser' -or $Index -lt 1 -or $Index -gt 3) {throw 'script'}
  Assert-McpPath $McpDirectory $true
  $record=[ordered]@{AppPid=$McpOwner.Pid; StartedUtc=$McpOwner.StartedUtc; Index=$Index; Details=$Details}
  $file=Join-Path $McpDirectory ('mcp-view-'+$Index+'-'+$Action+'.json')
  $bytes=[Text.Encoding]::ASCII.GetBytes(($record|ConvertTo-Json -Depth 3 -Compress))
  Assert-McpOwner $McpOwner
  $stream=[IO.File]::Open($file,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
  try {$stream.Write($bytes,0,$bytes.Length)} finally {$stream.Dispose()}
}

function Record-McpBrowser {
  $browser=Get-McpBrowser
  if (!$browser) {return $false}
  foreach ($prior in $McpProfiles) {
    if ($prior.Folder -ieq $browser.Folder -or ($prior.Id -eq $browser.Id -and $prior.Started -eq $browser.Started)) {throw 'profile'}
  }
  $leaf=[IO.Path]::GetFileName($browser.Folder)
  if ($leaf -cnotmatch '\ADevbox-MCP-[A-Za-z0-9]{20}\z') {throw 'profile'}
  Save-McpDiagnostic 'browser' ($McpProfiles.Count+1) @{
    BrowserId=$browser.Id; StartedFileTime=$browser.Started.ToFileTimeUtc().ToString(); ProfileLeaf=$leaf
  }
  [void]$McpProfiles.Add($browser)
  return $true
}

function Test-McpCleanup {
  if (Get-McpAppHandle $McpOwner -IncludeHidden) {return $false}
  if (Get-McpBrowser) {return $false}
  foreach ($item in $McpProfiles) {
    if (Test-Path -LiteralPath $item.Folder) {return $false}
    $same=Get-CimInstance -ClassName Win32_Process -Filter ('ProcessId = '+$item.Id) -OperationTimeoutSec 4
    if ($same -and (!$same.CreationDate -or $same.CreationDate -eq $item.Started)) {return $false}
  }
  return $true
}

try {
  $McpDirectory=Split-Path -Parent $Ownership
  $common=Split-Path -Parent $HelperRoot
  if ((Split-Path -Leaf $Ownership) -cnotmatch '\Aownership-owned-[a-f0-9]{12}\.json\z' -or
      (Split-Path -Leaf $McpDirectory) -cnotmatch '\A[a-f0-9]{8}-[a-f0-9]{8}\z' -or
      (Split-Path -Leaf (Split-Path -Parent $McpDirectory)) -cne 'runs' -or
      $HelperRoot -cne (Join-Path $common 'harness') -or
      $HelperRoot -cnotmatch '\\devbox-verification\\s7\\harness\z' -or
      [IO.Path]::GetFullPath($HelperRoot) -cne $HelperRoot -or [IO.Path]::GetFullPath($Ownership) -cne $Ownership -or
      !$McpDirectory.StartsWith($common+'\',[StringComparison]::Ordinal)) {throw 'ownership'}
  $McpReview=Read-McpReceipt 'review-approval-used.json'
  $launch=Read-McpReceipt 'native-launch-candidate.json'
  if ($launch.pid -isnot [int] -and $launch.pid -isnot [long]) {throw 'ownership'}
  $McpVerified.appPid=[int]$launch.pid
  $distro=$McpReview.binding.distro
  if ($distro -isnot [string] -or $distro -cnotmatch '\A[A-Za-z0-9][A-Za-z0-9._-]{0,79}\z' -or
      $McpReview.status -cne 'APPROVE' -or $McpReview.binding.flow -cne 'fresh' -or
      ($McpReview.binding.cases -join ',') -cne 'A1,A2,MCPAPP,A6,A7,M4') {throw 'ownership'}
  $share=[regex]::Match($HelperRoot,'\A(\\\\(?:wsl\.localhost|wsl\$)\\'+[regex]::Escape($distro)+')\\')
  if (!$share.Success) {throw 'ownership'}
  $McpWslShare=$share.Groups[1].Value
  $null=Read-McpHelper 'native-mcp-app.ps1'
  $McpNames=Read-McpHelper 'mcp-strings.json' | ConvertFrom-Json
  foreach ($source in @('mcp-owner.ps1','mcp-uia.ps1','mcp-msaa.ps1','mcp-steps.ps1')) {
    . ([ScriptBlock]::Create((Read-McpHelper $source)))
  }
  $McpOwner=Start-McpOwner -Ownership $Ownership -HelperRoot $HelperRoot
  if ($McpOwner.Pid -ne $McpVerified.appPid) {throw 'ownership'}
  $McpProgress.Phase='uia'
  Assert-McpOwner $McpOwner
  try {Initialize-McpUia} catch {throw 'unavailable'}
  Assert-McpOwner $McpOwner
  $McpProgress.Phase='settle'
  # A short observation period, never a retry of a refused idle check.
  for ($poll=0; $poll -lt 10; $poll++) {
    Assert-McpBudget
    Start-Sleep -Milliseconds 100
    Assert-McpOwner $McpOwner
  }
  $null=Invoke-McpSequence
  if ($McpChecks.Values -contains $false) {throw 'script'}
} catch {
  $reason=$_.Exception.Message
  if ($reason -clike 'owner-*') {$reason='ownership'}
  if ($reason -cnotin 'ownership','desktop-input','window','unavailable','timeout','ambiguous','input',
                      'selection','unexpected','approval','marker','profile','script') {$reason='script'}
  $next=$McpChecks.Keys | Where-Object {!$McpChecks[$_]} | Select-Object -First 1
  $McpVerified.failure=@{step=$next;phase=$McpProgress.Phase;reason=$reason}
}
$McpVerified | ConvertTo-Json -Depth 4 -Compress
