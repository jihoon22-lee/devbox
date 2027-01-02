# Ordered proof of browser isolation, consent, tool input/output and a local draft.
# All labels refer to the pinned example. No strings from the view become commands.
function Assert-McpNoView {
  if ((Get-McpAppHandle $McpOwner -IncludeHidden) -ne 0) {throw 'window'}
}

function Assert-McpReview {
  # The main app must have hidden the isolated host before an approval.
  if ((Get-McpAppHandle $McpOwner) -ne 0 -or
      (Get-McpAppHandle $McpOwner -IncludeHidden) -ne $McpActiveView) {throw 'window'}
  if (!(Find-McpNode Text 'Devbox demo' $false $McpNames.Server) -or
      !(Find-McpNode Text 'show_demo' $false $McpNames.Server $true)) {throw 'approval'}
}

function Assert-McpInitial {
  if (!(Test-McpMarker 'mcp-confirmed-once' '') -or !(Test-McpMarker 'sent' '')) {throw 'marker'}
}

function Assert-McpFollow {
  Assert-McpReview
  Assert-McpInitial
  if (!(Find-McpNode Text 'confirm_demo' $false $McpNames.ConfirmTool) -or
      !(Find-McpNode Text '{"value":17}' $false $McpNames.ConfirmTool)) {throw 'approval'}
  Assert-McpFixture
}

function Connect-McpExample {
  $McpProgress.Phase='tools'
  Assert-McpNoView
  Invoke-McpControl $McpNames.Tools $McpNames.Sections
  $McpProgress.Phase='tools-panel'
  Wait-McpCondition {
    (Find-McpNode Button $McpNames.Connect) -or (Find-McpNode Button $McpNames.Inspector)
  }
  if (!(Find-McpNode Button $McpNames.Connect)) {
    $McpProgress.Phase='inspector'
    Invoke-McpControl $McpNames.Inspector
  }
  $work=$McpOwner.Project
  $file=$work+'/mcp_window.py'
  $exercise=Get-McpExercise
  $McpProgress.Phase='command'
  Set-McpField $McpNames.Command 'python3'
  $McpProgress.Phase='arguments'
  Set-McpField $McpNames.Arguments (@('-I',$file,'--exercise',$exercise.Wsl) -join [char]10)
  $McpProgress.Phase='folder'
  Set-McpField $McpNames.Folder $work
  $McpProgress.Phase='connect'
  Invoke-McpControl $McpNames.Connect
  $McpProgress.Phase='approve-command'
  Invoke-McpControl $McpNames.Run $McpNames.CheckCommand {
    Assert-McpNoView
    Assert-McpFixture
    $context=$McpNames.CheckCommand
    if ((Get-McpExercise).Wsl -cne $exercise.Wsl) {throw 'ownership'}
    $argv='python3 -I '+$file+' --exercise '+$exercise.Wsl
    foreach ($expected in @($argv,($McpNames.WorkAt+': '+$work),$McpNames.Source,$McpNames.Empty)) {
      if (!(Find-McpNode Text $expected $false $context)) {throw 'approval'}
    }
  }
  $McpProgress.Phase='wait-tool'
  $null=Wait-McpNode Option 'show_demo Local fixture'
}

function Get-McpExample {
  $McpProgress.Phase='select-tool'
  Select-McpItem 'show_demo Local fixture'
  $McpProgress.Phase='tool-input'
  $params=Wait-McpNode Edit $McpNames.Input
  if ((Get-McpValue $params) -cne '{}') {throw 'input'}
  $McpProgress.Phase='call-tool'
  Invoke-McpControl $McpNames.Call '' {
    Assert-McpNoView
    if ((Get-McpValue (Find-McpNode Edit $McpNames.Input)) -cne '{}') {throw 'input'}
    $item=Find-McpNode Option 'show_demo Local fixture'
    $selected=Get-McpPattern $item ([System.Windows.Automation.SelectionItemPattern]::Pattern)
    if (!$selected -or !$selected.Current.IsSelected) {throw 'selection'}
  }
  $McpProgress.Phase='wait-result'
  Wait-McpText 'Demo result' $false '' $true
  $null=Wait-McpNode Button $McpNames.View
}

function Assert-McpViewIdentity([long]$Handle) {
  Assert-McpBudget
  if ($Handle -le 0 -or (Get-McpAppHandle $McpOwner) -ne $Handle) {throw 'window'}
  if ($McpProfiles.Count -eq 0) {throw 'profile'}
  $record=$McpProfiles[$McpProfiles.Count-1]
  $ready=Get-McpBrowser
  if (!$ready -or $ready.Id -ne $record.Id -or $ready.Started -ne $record.Started -or
      $ready.Folder -ine $record.Folder) {throw 'profile'}
  Assert-McpBudget
  if ((Get-McpAppHandle $McpOwner) -ne $Handle) {throw 'window'}
}

# Private run evidence, outside the project. No path or release file name
# comes from the document. Access the same marked WSL directory throughout.
function Get-McpExercise {
  if (!$McpDirectory.StartsWith($McpWslShare+'\',[StringComparison]::Ordinal)) {throw 'ownership'}
  $dir=Join-Path $McpDirectory 'mcp-exercise'
  $wsl=$dir.Substring($McpWslShare.Length).Replace('\','/')
  if ($wsl -cnotmatch '\A/(?:[A-Za-z0-9_.-]+/)+devbox-verification/s7/runs/[a-f0-9]{8}-[a-f0-9]{8}/mcp-exercise\z' -or
      $wsl.Split('/') -ccontains '..' -or $wsl.Split('/') -ccontains '.') {throw 'ownership'}
  if ($McpOwner.Project -cnotmatch '\A/tmp/devbox-s7-fixture-(owned-[a-f0-9]{12})/P-TOOLS\z') {throw 'ownership'}
  $expected=$Matches[1]
  Assert-McpPath $McpDirectory $true
  Assert-McpPath $dir $true
  $pin=Join-Path $dir 'owner'
  Assert-McpPath $pin $false
  if ((Get-Item -LiteralPath $pin -Force).Length -ne $expected.Length -or
      [IO.File]::ReadAllText($pin) -cne $expected) {throw 'ownership'}
  return [PSCustomObject]@{Root=$dir; Wsl=$wsl}
}

function Read-McpChallenge([string]$Directory,[string]$Stage,[string]$Suffix) {
  if ($Stage -cnotin 'read','draft-1','call-1','call-2','draft-3' -or $Suffix -cnotin 'wait','go','seen') {
    throw 'script'
  }
  $file=Join-Path $Directory ($Stage+'.'+$Suffix)
  if (!(Test-Path -LiteralPath $file -ErrorAction Stop)) {return $null}
  Assert-McpPath $file $false
  $size=(Get-Item -LiteralPath $file -Force).Length
  if ($size -eq 0) {return $null}
  if ($size -ne 32) {throw 'marker'}
  $text=[IO.File]::ReadAllText($file)
  if ($text -cnotmatch '\A[0-9a-f]{32}\z') {throw 'marker'}
  return $text
}

# A request is not a decision. The guest may only issue the predetermined
# request after its previous status is visible in this same owned view.
function Release-McpRequest ([string]$Stage) {
  $i=$McpReleased.Count
  $steps=@('read','draft-1','call-1','call-2','draft-3')
  $shown=@($McpNames.Ready,$McpNames.Resource,$McpNames.DraftDenied,$McpNames.Ready,$McpNames.Ready)
  if ($i -ge 5 -or $Stage -cne $steps[$i] -or $McpProfiles.Count -ne @(1,1,1,2,3)[$i]) {throw 'script'}
  Assert-McpViewIdentity $McpActiveView
  $directory=(Get-McpExercise).Root
  Wait-McpCondition { $null -ne (Read-McpChallenge $directory $Stage 'wait') }
  $code=Read-McpChallenge $directory $Stage 'wait'
  if (!$code -or $McpReleased -ccontains $code) {throw 'marker'}
  for ($j=0;$j -lt $i;$j++) {
    foreach ($suffix in 'wait','go','seen') {
      if ((Read-McpChallenge $directory $steps[$j] $suffix) -cne $McpReleased[$j]) {throw 'marker'}
    }
  }
  if ((Get-McpExercise).Root -cne $directory -or
      (Read-McpChallenge $directory $Stage 'wait') -cne $code -or
      (Test-Path -LiteralPath (Join-Path $directory ($Stage+'.seen')) -ErrorAction Stop)) {throw 'marker'}
  if (!(Find-McpNode Text $shown[$i] $true)) {throw 'unexpected'}
  Assert-McpViewIdentity $McpActiveView
  $dest=Join-Path $directory ($Stage+'.go')
  $bytes=[Text.Encoding]::ASCII.GetBytes($code)
  Assert-McpOwner $McpOwner
  $writer=[IO.File]::Open($dest,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
  try {$writer.Write($bytes,0,$bytes.Length)} finally {$writer.Dispose()}
  Confirm-McpAction {
    Wait-McpCondition { $null -ne (Read-McpChallenge $directory $Stage 'seen') }
    if ((Get-McpExercise).Root -cne $directory -or
        (Read-McpChallenge $directory $Stage 'seen') -cne $code -or
        (Read-McpChallenge $directory $Stage 'go') -cne $code) {throw 'marker'}
  }
  [void]$McpReleased.Add($code)
}

function Open-McpExample {
  $McpProgress.Phase='open-view'
  Assert-McpNoView
  Invoke-McpControl $McpNames.View '' {
    Assert-McpNoView
    Save-McpDiagnostic 'attempt' ($McpProfiles.Count+1) $null
  }
  $McpProgress.Phase='wait-view'
  # Keep the first visible owned handle while its browser starts. Never
  # repeat the action or substitute a different window during initialization.
  $opening=@{Handle=[long]0; Recorded=$false}
  Wait-McpCondition {
    $current=Get-McpAppHandle $McpOwner
    if ($opening.Handle -and $opening.Handle -ne $current) {throw 'window'}
    if (!$current) {return $false}
    $opening.Handle=$current
    if (!$opening.Recorded) {
      $opening.Recorded=Record-McpBrowser
      if (!$opening.Recorded) {return $false}
      if ((Get-McpAppHandle $McpOwner) -ne $current) {throw 'window'}
    }
    # Local to this observation. A reopened view cannot use the handle
    # returned by the previous Open while waiting for its own Ready text.
    $McpActiveView=$opening.Handle
    return ($null -ne (Find-McpNode Text $McpNames.Ready $true))
  }
  $McpProgress.Phase='check-browser'
  Assert-McpViewIdentity $opening.Handle
  return $opening.Handle
}

function Close-McpExample {
  $McpProgress.Phase='return-result'
  Invoke-McpControl $McpNames.Return
  $McpProgress.Phase='wait-close'
  Wait-McpCondition {Test-McpCleanup} 20
  Wait-McpText 'Demo result' $false '' $true
}

function Disconnect-McpExample {
  $McpProgress.Phase='disconnect'
  Assert-McpNoView
  Invoke-McpControl $McpNames.Disconnect
  $McpProgress.Phase='wait-disconnect'
  $null=Wait-McpNode Button $McpNames.Connect
  Wait-McpText 'Demo result' $false '' $true
  Wait-McpCondition {!(Find-McpNode Button $McpNames.View)}
}

function Assert-McpChatFixture {
  Assert-McpNoView
  $manifest=Read-McpJson $Ownership
  if (!(Test-McpMarker 'sent' '') -or !(Test-McpMarker 'mcp-confirmed-once' '17') -or
      (Get-McpProject $manifest) -cne $McpOwner.Project) {throw 'ownership'}
  foreach ($fileName in @('synthetic','script.json','words.py')) {
    $pin=$manifest.viewFiles.$fileName
    $expected=$McpNames.Pinned.$fileName
    if ($pin.path -isnot [string] -or $pin.path -cne ($manifest.fixtureRoot+'/'+$fileName) -or
        $pin.sha256 -isnot [string] -or $pin.sha256 -cne $expected) {throw 'ownership'}
    Assert-McpHash (Get-McpFixture $fileName) $expected
  }
}

function Start-McpChat {
  # The first connection is closed before anything can start a conversation.
  $McpProgress.Phase='agents'
  Assert-McpNoView
  Invoke-McpControl $McpNames.Agents $McpNames.Sections
  # Merely choosing a profile can probe its capabilities.
  $McpProgress.Phase='new-task'
  Assert-McpChatFixture
  Invoke-McpControl $McpNames.New $McpNames.List {Assert-McpChatFixture}
  $McpProgress.Phase='chat-profile'
  Select-McpCombo $McpNames.Tools 's7 chat' {Assert-McpChatFixture}
  $McpProgress.Phase='chat-location'
  Select-McpItem $McpNames.Project 'Radio'
  $McpProgress.Phase='chat-project'
  Select-McpCombo $McpNames.Project 'P-TOOLS'
  $McpProgress.Phase='chat-mode'
  Select-McpItem $McpNames.Chat 'Radio'
  Wait-McpText $McpNames.ProjectHere
  $McpProgress.Phase='chat-prompt'
  Set-McpField $McpNames.Prompt 's7-instruction'
  $McpProgress.Phase='start-chat'
  Invoke-McpControl $McpNames.Start $McpNames.NewTitle {
    Assert-McpChatFixture
    if ((Get-McpValue (Find-McpNode Combo $McpNames.Tools)) -cne 's7 chat' -or
        (Get-McpValue (Find-McpNode Combo $McpNames.Project)) -cne 'P-TOOLS' -or
        !(Test-McpRadio $McpNames.Chat) -or !(Test-McpRadio $McpNames.Project) -or
        (Get-McpValue (Find-McpNode Edit $McpNames.Prompt)) -cne 's7-instruction') {throw 'selection'}
  }
  $McpProgress.Phase='wait-chat-marker'
  Wait-McpCondition {Test-McpMarker 'sent' 'I'} 20
  $McpProgress.Phase='wait-chat-card'
  Wait-McpText 's7-never-run' $false $McpNames.Chat $true
}

function Add-McpDraft {
  $McpProgress.Phase='propose-draft'
  Release-McpRequest 'draft-3'
  Wait-McpText $McpNames.Proposed
  Assert-McpReview
  $recipient='s7-instruction'+$McpNames.Dot+'s7-chat'+$McpNames.Dot+$McpOwner.Project
  $McpProgress.Phase='draft-recipient'
  Select-McpCombo $McpNames.Recipient $recipient
  $McpProgress.Phase='review-draft'
  Invoke-McpControl $McpNames.Review
  Wait-McpText 'Devbox draft demo' $false $McpNames.McpMessage $true
  $McpProgress.Phase='approve-draft'
  Invoke-McpControl $McpNames.DraftApprove $McpNames.McpMessage {
    Assert-McpReview
    foreach ($text in @('s7-instruction','s7-chat',$McpOwner.Project,'Devbox draft demo',$McpNames.DraftLabel)) {
      if (!(Find-McpNode Text $text $false $McpNames.McpMessage $true)) {throw 'approval'}
    }
    if (!(Test-McpMarker 'sent' 'I')) {throw 'marker'}
  }
  $McpProgress.Phase='wait-draft'
  Wait-McpText $McpNames.DraftAccepted $true
}

function Test-McpDraft([string]$Text) {
  if (!$Text -or $Text.Length -gt 512 -or !$Text.TrimStart().StartsWith('{')) {return $false}
  try {$json=$Text | ConvertFrom-Json -ErrorAction Stop} catch {return $false}
  if ($json -isnot [PSCustomObject] -or @($json.PSObject.Properties).Count -ne 2 -or
      $json.source -isnot [string] -or $json.content -isnot [string]) {return $false}
  return ([string]::Equals($json.source,$McpNames.DraftLabel,[StringComparison]::Ordinal) -and
          [string]::Equals($json.content,'Devbox draft demo',[StringComparison]::Ordinal))
}

function Invoke-McpSequence {
  $McpProgress.Phase='initial-markers'
  Assert-McpInitial
  Connect-McpExample
  $McpChecks.connected=$true
  Get-McpExample
  $McpChecks.result=$true
  $McpActiveView=Open-McpExample
  $McpChecks.isolated=$true
  $McpProgress.Phase='read-resource'
  Release-McpRequest 'read'
  Wait-McpText $McpNames.Resource $true
  $McpChecks.resource=$true
  $McpProgress.Phase='propose-draft'
  Release-McpRequest 'draft-1'
  Wait-McpText $McpNames.Proposed
  $McpProgress.Phase='refuse-draft'
  Invoke-McpControl $McpNames.Refuse $McpNames.McpMessage {Assert-McpReview}
  Wait-McpText $McpNames.DraftDenied $true
  Assert-McpInitial
  $McpChecks.draftDenied=$true
  $McpProgress.Phase='request-call'
  Release-McpRequest 'call-1'
  $McpProgress.Phase='refuse-call'
  Invoke-McpControl $McpNames.Refuse $McpNames.ConfirmTool {Assert-McpFollow}
  Wait-McpText $McpNames.Denied $true
  Assert-McpInitial
  $McpChecks.callDenied=$true
  Close-McpExample
  $McpChecks.returned=$true
  $McpActiveView=Open-McpExample
  $McpProgress.Phase='request-call'
  Release-McpRequest 'call-2'
  $McpProgress.Phase='approve-call'
  Invoke-McpControl $McpNames.Permit $McpNames.ConfirmTool {Assert-McpFollow}
  $McpChecks.approved=$true
  $McpProgress.Phase='wait-confirmation'
  Wait-McpText $McpNames.Confirmed $true
  $McpProgress.Phase='confirm-marker'
  if (!(Test-McpMarker 'mcp-confirmed-once' '17')) {throw 'marker'}
  $McpChecks.confirmed=$true
  Close-McpExample
  Disconnect-McpExample
  $McpChecks.closed=$true

  Start-McpChat
  $McpChecks.chat=$true
  Connect-McpExample
  Get-McpExample
  $McpActiveView=Open-McpExample
  Add-McpDraft
  $McpChecks.draftAdded=$true
  Close-McpExample
  Disconnect-McpExample
  $McpProgress.Phase='agents'
  Invoke-McpControl $McpNames.Agents $McpNames.Sections
  $McpProgress.Phase='draft-tab'
  Select-McpItem 's7-instruction' 'Tab' $McpNames.Tabs
  Wait-McpCondition {
    $tab=Find-McpNode Tab 's7-instruction' $false $McpNames.Tabs
    $tab -and (Get-McpPattern $tab ([System.Windows.Automation.SelectionItemPattern]::Pattern)).Current.IsSelected
  }
  $McpProgress.Phase='draft-editor'
  $editor=Wait-McpNode Edit $McpNames.Composer
  if (!(Test-McpDraft (Get-McpValue $editor)) -or !(Test-McpMarker 'sent' 'I')) {throw 'input'}
  $McpChecks.draftOnly=$true
  $McpProgress.Phase='verify-disconnect'
  Assert-McpNoView
  if (!(Test-McpMarker 'mcp-confirmed-once' '17')) {throw 'marker'}
  $McpChecks.disconnected=$true
  $McpProgress.Phase='cleanup'
  if ($McpProfiles.Count -ne 3 -or $McpReleased.Count -ne 5 -or !(Test-McpCleanup)) {throw 'profile'}
  Assert-McpOwner $McpOwner
  $McpChecks.cleanup=$true
}
