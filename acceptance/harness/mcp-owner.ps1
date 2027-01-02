# Loaded as definitions by the pinned native helper. No installation, launch,
# desktop mutation or UI Automation here. Never print the evidence or a path.
function Assert-McpPath($Path, [bool]$Directory) {
  $entry=Get-Item -LiteralPath $Path -Force -ErrorAction Stop
  if ($entry.PSIsContainer -ne $Directory -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'owner-path'
  }
}

function Read-McpJson($Path) {
  Assert-McpPath $Path $false
  if ((Get-Item -LiteralPath $Path -Force -ErrorAction Stop).Length -gt 4194304) { throw 'owner-json' }
  $text=[IO.File]::ReadAllText($Path)
  if ($text.Length -gt 4194304 -or $text -notmatch '\A\s*\{') { throw 'owner-json' }
  $row=ConvertFrom-Json -InputObject $text -ErrorAction Stop
  if ($row -isnot [PSCustomObject]) { throw 'owner-json' }
  return $row
}

# PowerShell comparison operators filter arrays and can coerce numbers
# and booleans to strings. Reject those shapes before comparing fields.
function Assert-McpTextFields($Value, [string[]]$Fields) {
  if ($Value -isnot [PSCustomObject]) { throw 'owner-fields' }
  foreach ($name in $Fields) {
    if ($Value.$name -isnot [string] -or !$Value.$name) { throw 'owner-fields' }
  }
}

function Assert-McpHash($Path, $Expected) {
  if ($Expected -isnot [string] -or $Expected -notmatch '\A[a-f0-9]{64}\z') { throw 'owner-hash' }
  Assert-McpPath $Path $false
  if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256 -ErrorAction Stop).Hash -ine $Expected) {
    throw 'owner-hash'
  }
}

function Assert-McpMarker($Path, $Manifest) {
  Assert-McpPath $Path $true
  $tag=Read-McpJson (Join-Path $Path '.s7-accept-owner.json')
  if ($tag.token -isnot [string] -or $tag.token -cne $Manifest.token -or
      $tag.sourceSha -isnot [string] -or $tag.sourceSha -cne $Manifest.sourceSha) { throw 'owner-marker' }
}

function Assert-McpCases($Cases) {
  if ($Cases -isnot [array] -or $Cases.Count -ne 6) { throw 'owner-cases' }
  $names='A1,A2,MCPAPP,A6,A7,M4'.Split(',')
  for ($i=0; $i -lt $names.Count; $i++) {
    if ($Cases[$i] -isnot [string] -or ![string]::Equals($Cases[$i],$names[$i],[StringComparison]::Ordinal)) {
      throw 'owner-cases'
    }
  }
}

function Assert-McpApproval($review, $m, $HelperRoot, $Local) {
  $binding=$review.binding
  Assert-McpTextFields $review @('status')
  Assert-McpTextFields $binding @('flow','sourceBindingSha256','answersSha256','windowsLocal','distro')
  Assert-McpTextFields $binding.candidate @('sha','artifactSha256','artifacts','branch')
  $drvfs='/mnt/c/'+$Local.Substring(3).Replace('\','/')
  if ($review.status -cne 'APPROVE' -or @($review.PSObject.Properties).Count -ne 3 -or
      $review.helperSha256 -isnot [PSCustomObject] -or
      $binding.flow -cne 'fresh' -or $null -ne $binding.baseline -or $binding.PSObject.Properties['updateShape'] -or
      $binding.candidate.sha -cne $m.sourceSha -or $binding.candidate.artifactSha256 -cnotmatch '\A[0-9a-f]{64}\z' -or
      ($binding.candidate.runId -isnot [int] -and $binding.candidate.runId -isnot [long]) -or $binding.candidate.runId -le 0 -or
      $binding.windowsLocal -cne $drvfs -or $binding.answersSha256 -cnotmatch '\A[0-9a-f]{64}\z') {
    throw 'owner-approval'
  }
  Assert-McpCases $binding.cases
  Assert-McpHash (Join-Path $HelperRoot 'source-binding.json') $binding.sourceBindingSha256
  foreach ($name in @('native-mcp-app.ps1','mcp-owner.ps1','mcp-uia.ps1','mcp-msaa.ps1','mcp-steps.ps1','mcp-strings.json',
                       'mcp_app_probe.py','native-lifecycle.ps1','process-launch.ps1')) {
    Assert-McpHash (Join-Path $HelperRoot $name) $review.helperSha256.$name
  }
}

function Get-McpProject($m) {
  # Validate strings only. The WSL driver separately verifies the real folder,
  # marker, script bytes and mode immediately before authorizing the probe.
  $root='/tmp/devbox-s7-fixture-'+$m.token
  $project=$root+'/P-TOOLS'
  Assert-McpTextFields $m.projectIdByName @('P-TOOLS')
  $id=$m.projectIdByName.'P-TOOLS'
  if ($m.fixtureRootAbsentBefore -isnot [bool] -or !$m.fixtureRootAbsentBefore -or
      $m.fixtureRoot -isnot [string] -or ![string]::Equals($m.fixtureRoot,$root,[StringComparison]::Ordinal) -or
      $m.projectPaths -isnot [PSCustomObject] -or @($m.projectPaths.PSObject.Properties).Count -ne 1 -or
      @($m.projectIdByName.PSObject.Properties).Count -ne 1 -or $id -cnotmatch '\A[0-9a-f]{32}\z' -or
      $m.projectIds -isnot [array] -or $m.projectIds.Count -ne 1 -or $m.projectIds[0] -isnot [string] -or $m.projectIds[0] -cne $id -or
      $m.agentIds -isnot [array] -or $m.agentIds.Count -ne 0 -or
      $m.projectPaths.'P-TOOLS' -isnot [string] -or ![string]::Equals($m.projectPaths.'P-TOOLS',$project,[StringComparison]::Ordinal) -or
      $m.mcpWindowFile.path -isnot [string] -or ![string]::Equals($m.mcpWindowFile.path,($project+'/mcp_window.py'),[StringComparison]::Ordinal) -or
      ($m.mcpWindowFile.mode -isnot [int] -and $m.mcpWindowFile.mode -isnot [long]) -or $m.mcpWindowFile.mode -ne 384 -or
      $m.mcpWindowFile.sha256 -isnot [string] -or
      $m.mcpWindowFile.sha256 -cne 'be891c61a02148baf1f93050d40bca60e8be4c4b1412dc538a22c92e169e3608') {
    throw 'owner-project'
  }
  return $project
}

function Assert-McpInstallation($m, $native, $review, $Local, $RunToken, $RunDirectory) {
  $pre=$m.nativePreflight
  Assert-McpTextFields $pre @('channel','sourceSha','installPath','appLocalData','appRoamingData','windowsRoot')
  Assert-McpTextFields $native @('channel','sourceSha','token','state','installedSelfCheck','install','appLocalData',
                                'appRoamingData','windowsRoot','stage','exeSha256')
  $install=$Local+'\DevboxAccept-s7-'+$RunToken
  $data=$Local+'\io.github.jihoon22lee.devbox.accept'
  $roaming=[Environment]::GetFolderPath('ApplicationData')+'\io.github.jihoon22lee.devbox.accept'
  $root='C:\dev\devbox-s7-accept-'+$RunToken
  $stage=$Local+'\DevboxAccept-s7-stage-'+$RunToken
  if ($pre.channel -cne 'accept' -or $pre.sourceSha -cne $m.sourceSha -or
      $pre.acceptAbsent -isnot [bool] -or !$pre.acceptAbsent -or $pre.installPath -cne $install -or
      $pre.appLocalData -cne $data -or $pre.appRoamingData -cne $roaming -or
      $pre.windowsRoot -cne $root -or $m.windowsRoot -cne $root -or
      $native.channel -cne 'accept' -or $native.token -cne $m.token -or $native.sourceSha -cne $m.sourceSha -or
      $native.state -cne 'installed' -or $native.installedSelfCheck -cne 'PASS' -or
      $native.install -cne $install -or $native.appLocalData -cne $data -or $native.appRoamingData -cne $roaming -or
      $native.windowsRoot -cne $root -or $native.stage -cne $stage -or $native.PSObject.Properties['update'] -or
      $native.autoStarted -isnot [array] -or $native.autoStarted.Count -ne 0 -or
      $native.installs -isnot [array] -or $native.installs.Count -ne 1) { throw 'owner-install' }
  $receipt=$native.receipt
  $row=$native.installs[0]
  Assert-McpTextFields $receipt @('channel','repository','workflow','source_sha','version')
  Assert-McpTextFields $row @('side','sourceSha','version','installer','installerSha256','exeSha256')
  $entries=@($receipt.installers.PSObject.Properties)
  if ($receipt.repository -cne 'jihoon22-lee/devbox' -or $receipt.workflow -cne '.github/workflows/windows.yml' -or
      $receipt.channel -cne 'accept' -or $receipt.source_sha -cne $m.sourceSha -or
      $receipt.run_id -is [array] -or $row.installer -cnotmatch '\ADevbox Accept_[^/\\]+-setup\.exe\z' -or
      [string]$receipt.run_id -cne [string]$review.binding.candidate.runId -or $receipt.version -cne $m.phaseVersion -or
      $row.side -cne 'candidate' -or $row.sourceSha -cne $m.sourceSha -or $row.version -cne $m.phaseVersion -or
      $row.exeSha256 -ine $native.exeSha256 -or $entries.Count -ne 1 -or
      $entries[0].Name -cne $row.installer -or $entries[0].Value -isnot [string] -or $entries[0].Value -ine $row.installerSha256 -or
      $row.installerSha256 -notmatch '\A[a-f0-9]{64}\z') { throw 'owner-receipt' }
  foreach ($folder in @($install,$data,$roaming,$root,$stage)) { Assert-McpMarker $folder $m }
  $settings=Read-McpJson (Join-Path $data 'settings.json')
  if ($settings.distro -isnot [string] -or $settings.distro -cne $review.binding.distro) { throw 'owner-distro' }
  $exe=Join-Path $install 'Devbox.exe'
  Assert-McpHash $exe $native.exeSha256
  $identity=Read-McpJson (Join-Path $RunDirectory 'installed-identity-candidate.json')
  $instance=Read-McpJson (Join-Path $RunDirectory 'instance-proof-candidate.json')
  Assert-McpTextFields $identity @('selfCheck','exe','exeSha256','bundledVersion','bundledLinuxSha256')
  Assert-McpTextFields $instance @('version','status','instance','phase','sourceSha','binarySha256')
  if ($identity.selfCheck -cne 'PASS' -or $identity.exe -ine $exe -or $identity.exeSha256 -ine $native.exeSha256 -or
      $identity.bundledVersion -cne $m.phaseVersion -or $instance.version -cne $m.phaseVersion -or
      $instance.status -cne 'PASS' -or $instance.instance -cne 'accept' -or $instance.phase -cne 'candidate' -or
      $instance.sourceSha -cne $m.sourceSha -or $instance.runningBinaryPinned -isnot [bool] -or !$instance.runningBinaryPinned -or
      $instance.binarySha256 -notmatch '\A[a-f0-9]{64}\z' -or $instance.binarySha256 -ine $identity.bundledLinuxSha256) {
    throw 'owner-identity'
  }
  return $exe
}

function Read-McpLaunch($native, $Exe, $RunDirectory) {
  # Exactly the A1 self-check and one ordinary A2 launch. Reject even a
  # stopped extra launch, a launch with a port or an update fixture.
  if ($native.processes -isnot [array] -or $native.processes.Count -ne 2 -or
      $native.processes[0].purpose -cne 'self-check' -or $native.processes[0].executable -ine $Exe) {
    throw 'owner-launch'
  }
  $record=$native.processes[1]
  $launch=Read-McpJson (Join-Path $RunDirectory 'native-launch-candidate.json')
  $paint=Read-McpJson (Join-Path $RunDirectory 'sc2-candidate.json')
  Assert-McpTextFields $record @('stdout','stderr','executable','startedUtc','launchedUtc')
  if ($record.PSObject.Properties['purpose'] -or $record.PSObject.Properties['arguments'] -or
      ($record.pid -isnot [int] -and $record.pid -isnot [long]) -or $record.pid -le 0 -or $record.pid -gt [int]::MaxValue -or
      $record.executable -isnot [string] -or ![string]::Equals($record.executable,$Exe,[StringComparison]::OrdinalIgnoreCase) -or
      $record.startedUtc -isnot [string] -or $record.startedUtc -cnotmatch '\A[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}\.[0-9]{7}Z\z' -or
      ($record.cdpPort -isnot [int] -and $record.cdpPort -isnot [long]) -or $record.cdpPort -ne 0 -or
      ![string]::IsNullOrEmpty($record.updateFixture) -or
      $record.stdout -cnotmatch ('\A'+[regex]::Escape($RunDirectory)+'\\native-[0-9a-f]{32}\.stdout\.log\z') -or
      $record.stderr -cne $record.stdout.Replace('.stdout.log','.stderr.log') -or
      $paint.firstDataPainted -isnot [array] -or $paint.firstDataPainted.Count -ne 1 -or
      $paint.firstDataPainted[0].visible -cne 'true' -or $paint.firstDataPainted[0].run -cne [string]$record.pid) {
    throw 'owner-launch'
  }
  foreach ($key in @('pid','executable','startedUtc','stdout','stderr','cdpPort','updateFixture','launchedUtc')) {
    if (!$launch.PSObject.Properties[$key] -or !$record.PSObject.Properties[$key] -or
        ![object]::Equals($launch.$key,$record.$key)) { throw 'owner-launch' }
  }
  return $record
}

function Read-McpEvidence($Ownership, $HelperRoot) {
  $ErrorActionPreference='Stop'
  Set-StrictMode -Version 2.0
  if ($HelperRoot -cnotmatch '\A\\\\(?:wsl\.localhost|wsl\$)\\[^\\]+\\.+\\devbox-verification\\s7\\harness\z' -or
      [IO.Path]::GetFullPath($HelperRoot) -cne $HelperRoot -or [IO.Path]::GetFullPath($Ownership) -cne $Ownership) {
    throw 'owner-path'
  }
  $base=[IO.Path]::GetDirectoryName($HelperRoot)
  $directory=[IO.Path]::GetDirectoryName($Ownership)
  $runs=[IO.Path]::GetDirectoryName($directory)
  $runToken=[IO.Path]::GetFileName($directory)
  if (!$runs.StartsWith(($base+'\'),[StringComparison]::Ordinal) -or [IO.Path]::GetFileName($runs) -cne 'runs' -or
      $runToken -cnotmatch '\A[0-9a-f]{8}-[0-9a-f]{8}\z' -or
      [IO.Path]::GetFileName($Ownership) -cnotmatch '\Aownership-owned-[0-9a-f]{12}\.json\z') { throw 'owner-path' }
  foreach ($folder in @($base,$HelperRoot,$runs,$directory)) { Assert-McpPath $folder $true }
  $m=Read-McpJson $Ownership
  Assert-McpTextFields $m @('channel','mode','flow','phase','phaseSha','phaseVersion','sourceSha','token','nonce','windowsRoot')
  Assert-McpTextFields $m.answers @('source','recordedBy')
  if (($m.schema -isnot [int] -and $m.schema -isnot [long]) -or $m.schema -ne 2 -or
      $m.channel -cne 'accept' -or $m.mode -cne 'windows' -or $m.flow -cne 'fresh' -or
      $m.mcpApps -isnot [bool] -or !$m.mcpApps -or $m.answers.Q0 -isnot [bool] -or !$m.answers.Q0 -or
      $m.answers.source -cne 'user' -or $m.answers.recordedBy -cne 'controller' -or
      $m.upgrade -isnot [bool] -or $m.upgrade -or $null -ne $m.baselineSha -or
      $m.PSObject.Properties['pfCase'] -or $m.PSObject.Properties['draftProbe'] -or
      $m.phase -cne 'candidate' -or $m.phaseSha -cne $m.sourceSha -or $m.phaseVersion -isnot [string] -or !$m.phaseVersion -or
      $m.sourceSha -isnot [string] -or $m.sourceSha -cnotmatch '\A[0-9a-f]{40}\z' -or !$m.sourceSha.StartsWith($runToken.Substring(0,8)) -or
      $m.token -isnot [string] -or $m.token -cnotmatch '\Aowned-[0-9a-f]{12}\z' -or $m.nonce -cne $m.token.Substring(6) -or
      [IO.Path]::GetFileName($Ownership) -cne ('ownership-'+$m.token+'.json')) { throw 'owner-manifest' }
  Assert-McpCases $m.mcpCases
  $local=[Environment]::GetFolderPath('LocalApplicationData')
  if ($local -notmatch '\AC:\\Users\\[^\\]+\\AppData\\Local\z') { throw 'owner-path' }
  $review=Read-McpJson (Join-Path $directory 'review-approval-used.json')
  Assert-McpApproval $review $m $HelperRoot $local
  $project=Get-McpProject $m
  $native=Read-McpJson (Join-Path $directory ('native-'+$m.token+'.json'))
  $exe=Assert-McpInstallation $m $native $review $local $runToken $directory
  $record=Read-McpLaunch $native $exe $directory
  return [PSCustomObject]@{ Pid=[int]$record.pid; Main=[long]0; Project=$project; Input=[long]-1;
                           Executable=$exe; StartedUtc=$record.startedUtc }
}

function Assert-McpProcess($Owner, [switch]$Launch) {
  $ErrorActionPreference='Stop'
  try {
    if ($Owner.Pid -isnot [int] -or $Owner.Pid -le 0) { throw 'ownership' }
    $process=Get-Process -Id $Owner.Pid -ErrorAction Stop
    try {
      if ($process.Id -ne $Owner.Pid -or $process.HasExited -or
          ![string]::Equals($process.Path,$Owner.Executable,[StringComparison]::OrdinalIgnoreCase) -or
          $process.StartTime.ToUniversalTime().ToString('o') -cne $Owner.StartedUtc) { throw 'ownership' }
      if ($Launch) {
        # Keep the exact process referenced while checking its invocation.
        $null=$process.Handle
        Assert-McpPlainLaunch $Owner
        if ($process.HasExited) { throw 'ownership' }
      }
    } finally { $process.Dispose() }
  } catch { throw 'ownership' }
}

function Assert-McpPlainLaunch($Owner) {
  # Only after identifying the exact recorded process. The handle-list
  # launcher supplies a quoted executable and nothing else for a plain start.
  try {
    $filter='ProcessId='+$Owner.Pid
    $process=Get-CimInstance -ClassName Win32_Process -Filter $filter -Property ProcessId,CommandLine -OperationTimeoutSec 5 -ErrorAction Stop
    if (!$process -or $process.ProcessId -ne $Owner.Pid -or
        ![string]::Equals($process.CommandLine,('"'+$Owner.Executable+'"'),[StringComparison]::Ordinal)) {
      throw 'ownership'
    }
    foreach ($name in @('DEVBOX_UPDATE_FIXTURE','WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS','WEBVIEW2_USER_DATA_FOLDER',
                         'WEBVIEW2_BROWSER_EXECUTABLE_FOLDER','WEBVIEW2_CHANNEL_SEARCH_KIND','WEBVIEW2_RELEASE_CHANNELS',
                         'WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER','WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER','WEBVIEW2_RELEASE_CHANNEL_PREFERENCE')) {
      if ($null -ne [Environment]::GetEnvironmentVariable($name)) { throw 'ownership' }
    }
  } catch { throw 'ownership' }
}

function Initialize-McpReader {
  Add-Type -ErrorAction Stop -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class S7McpReader {
 const string AppClass = "Devbox.MCP.Isolated.Host";
 const string AppTitle = "Devbox \u00b7 MCP \uc571 \u00b7 \uaca9\ub9ac\ub41c \ud654\uba74";
 delegate bool EnumProc(IntPtr window,IntPtr data);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc,IntPtr data);
 [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
 [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window,StringBuilder name,int size);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window,StringBuilder text,int size);
 [DllImport("user32.dll",EntryPoint="GetWindowLongW",ExactSpelling=true)] static extern int GetWindowLong(IntPtr window,int index);
 [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window,uint command);
 [StructLayout(LayoutKind.Sequential)] struct LastInput { public uint size; public uint time; }
 [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInput info);
 [DllImport("kernel32.dll")] static extern uint GetTickCount();

 // A single idle epoch. A different input tick, even after a second long
 // idle period, ends permission for this run. Both counters wrap at 32 bits.
 public static long IdleTick() {
  var info=new LastInput();
  info.size=(uint)Marshal.SizeOf(typeof(LastInput));
  if (!GetLastInputInfo(ref info) || unchecked(GetTickCount()-info.time)<30000U) return -1;
  return (long)info.time;
 }
 static bool Belongs(IntPtr window,uint pid) {
  uint owner;
  return pid!=0 && IsWindow(window) && GetWindowThreadProcessId(window,out owner)!=0 && owner==pid;
 }
 static string ClassOf(IntPtr window) {
  var text=new StringBuilder(256);
  GetClassName(window,text,text.Capacity);
  return text.ToString();
 }
 static string TitleOf(IntPtr window) {
  var text=new StringBuilder(256);
  GetWindowText(window,text,text.Capacity);
  return text.ToString();
 }
 static bool IsMainWindow(IntPtr window,uint pid) {
  if (!Belongs(window,pid) || ClassOf(window)!="Tauri Window" || !IsWindowVisible(window) ||
      IsIconic(window) || GetWindow(window,4)!=IntPtr.Zero ||
      (GetWindowLong(window,-16)&0x00C00000)!=0x00C00000 ||
      (GetWindowLong(window,-20)&0x00000080)!=0) return false;
  var title=TitleOf(window);
  return (title=="Devbox" || title=="devbox") && Belongs(window,pid);
 }
 public static long MainHandle(uint pid) {
  IntPtr found=IntPtr.Zero;
  int matches=0;
  bool ok=EnumWindows(delegate(IntPtr window,IntPtr data) {
   if (IsMainWindow(window,pid)) { found=window; matches++; }
   return true;
  },IntPtr.Zero);
  return ok && matches==1 && IsMainWindow(found,pid) ? found.ToInt64() : -1;
 }
 // Missing and hidden are distinct from an ambiguous or unowned window.
 // Check the class, exact title, GW_OWNER and PID even for hidden frames.
 public static long AppHandle(uint pid,long mainHandle,bool includeHidden) {
  var main=new IntPtr(mainHandle);
  if (!IsMainWindow(main,pid)) return -1;
  IntPtr found=IntPtr.Zero;
  int matches=0;
  bool bad=false;
  bool ok=EnumWindows(delegate(IntPtr window,IntPtr data) {
   if (!Belongs(window,pid) || ClassOf(window)!=AppClass) return true;
   if (GetWindow(window,4)!=main || !String.Equals(TitleOf(window),AppTitle,StringComparison.Ordinal)) bad=true;
   found=window;
   matches++;
   return true;
  },IntPtr.Zero);
  if (!ok || bad || matches > 1) return -1;
  if (matches==0) return 0;
  if (!Belongs(found,pid) || ClassOf(found)!=AppClass || GetWindow(found,4)!=main ||
      !String.Equals(TitleOf(found),AppTitle,StringComparison.Ordinal)) return -1;
  if (!includeHidden && (!IsWindowVisible(found) || IsIconic(found))) return 0;
  return found.ToInt64();
 }
}
'@
}

function Get-McpInputTick {
  try { $tick=[S7McpReader]::IdleTick() } catch { throw 'desktop-input' }
  if ($tick -lt 0) { throw 'desktop-input' }
  return $tick
}

function Start-McpOwner([string]$Ownership, [string]$HelperRoot) {
  $ErrorActionPreference='Stop'
  try { $owner=Read-McpEvidence $Ownership $HelperRoot } catch { throw 'ownership' }
  Assert-McpProcess $owner -Launch
  try { Initialize-McpReader } catch { throw 'unavailable' }
  $McpProgress.Phase='initial-idle'
  $owner.Input=Get-McpInputTick
  $McpProgress.Phase='owner-check'
  Assert-McpProcess $owner
  try { $owner.Main=[S7McpReader]::MainHandle($owner.Pid) } catch { throw 'window' }
  Assert-McpOwner $owner
  return $owner
}

function Assert-McpOwner($Owner) {
  if ((Get-McpInputTick) -ne $Owner.Input) { throw 'desktop-input' }
  Assert-McpProcess $Owner
  try { $current=[S7McpReader]::MainHandle($Owner.Pid) } catch { throw 'window' }
  if ($current -le 0 -or $current -ne $Owner.Main) { throw 'window' }
  if ((Get-McpInputTick) -ne $Owner.Input) { throw 'desktop-input' }
}

function Get-McpAppHandle($Owner, [switch]$IncludeHidden) {
  Assert-McpOwner $Owner
  try {
    $handle=[S7McpReader]::AppHandle($Owner.Pid,$Owner.Main,[bool]$IncludeHidden)
  } catch { throw 'window' }
  Assert-McpOwner $Owner
  if ($handle -lt 0) { throw 'window' }
  return $handle
}
