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
  Assert-McpNoView
  Invoke-McpControl $McpNames.Tools $false $McpNames.Sections
  Wait-McpCondition {
    (Find-McpNode Button $McpNames.Connect) -or (Find-McpNode Button $McpNames.Inspector)
  }
  if (!(Find-McpNode Button $McpNames.Connect)) {Invoke-McpControl $McpNames.Inspector}
  $work=$McpOwner.Project
  $file=$work+'/mcp_window.py'
  Set-McpField $McpNames.Command 'python3'
  Set-McpField $McpNames.Arguments ('-I'+[char]10+$file)
  Set-McpField $McpNames.Folder $work
  Invoke-McpControl $McpNames.Connect
  Invoke-McpControl $McpNames.Run $false $McpNames.CheckCommand {
    Assert-McpNoView
    Assert-McpFixture
    $context=$McpNames.CheckCommand
    foreach ($expected in @(('python3 -I '+$file),($McpNames.WorkAt+': '+$work),$McpNames.Source,$McpNames.Empty)) {
      if (!(Find-McpNode Text $expected $false $context)) {throw 'approval'}
    }
  }
  $null=Wait-McpNode Option 'show_demo Local fixture'
}

function Get-McpExample {
  Select-McpItem 'show_demo Local fixture'
  $params=Wait-McpNode Edit $McpNames.Input
  if ((Get-McpValue $params) -cne '{}') {throw 'input'}
  Invoke-McpControl $McpNames.Call $false '' {
    Assert-McpNoView
    if ((Get-McpValue (Find-McpNode Edit $McpNames.Input)) -cne '{}') {throw 'input'}
    $item=Find-McpNode Option 'show_demo Local fixture'
    $selected=Get-McpPattern $item ([System.Windows.Automation.SelectionItemPattern]::Pattern)
    if (!$selected -or !$selected.Current.IsSelected) {throw 'selection'}
  }
  Wait-McpText 'Demo result' $false '' $true
  $null=Wait-McpNode Button $McpNames.View
}

function Open-McpExample {
  Assert-McpNoView
  Invoke-McpControl $McpNames.View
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
    # The same exact UIA text check as Wait-McpText, in the original
    # readiness deadline. Only mcp_window.py can complete initialization.
    return ($null -ne (Find-McpNode Text $McpNames.Ready $true))
  }
  $handle=$opening.Handle
  $record=$McpProfiles[$McpProfiles.Count-1]
  if ((Get-McpAppHandle $McpOwner) -ne $handle) {throw 'window'}
  $ready=Get-McpBrowser
  if (!$ready -or $ready.Id -ne $record.Id -or $ready.Started -ne $record.Started -or
      $ready.Folder -ine $record.Folder) {throw 'profile'}
  if ((Get-McpAppHandle $McpOwner) -ne $handle) {throw 'window'}
  return $handle
}

function Close-McpExample {
  Invoke-McpControl $McpNames.Return
  Wait-McpCondition {Test-McpCleanup} 20
  Wait-McpText 'Demo result' $false '' $true
}

function Disconnect-McpExample {
  Assert-McpNoView
  Invoke-McpControl $McpNames.Disconnect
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
  Assert-McpNoView
  Invoke-McpControl $McpNames.Agents $false $McpNames.Sections
  # Merely choosing a profile can probe its capabilities.
  Assert-McpChatFixture
  Invoke-McpControl $McpNames.New $false $McpNames.List {Assert-McpChatFixture}
  Select-McpCombo $McpNames.Tools 's7 chat' {Assert-McpChatFixture}
  Select-McpItem $McpNames.Project 'Radio'
  Select-McpCombo $McpNames.Project 'P-TOOLS'
  Select-McpItem $McpNames.Chat 'Radio'
  Wait-McpText $McpNames.ProjectHere
  Set-McpField $McpNames.Prompt 's7-instruction'
  Invoke-McpControl $McpNames.Start $false $McpNames.NewTitle {
    Assert-McpChatFixture
    if ((Get-McpValue (Find-McpNode Combo $McpNames.Tools)) -cne 's7 chat' -or
        (Get-McpValue (Find-McpNode Combo $McpNames.Project)) -cne 'P-TOOLS' -or
        !(Test-McpRadio $McpNames.Chat) -or !(Test-McpRadio $McpNames.Project) -or
        (Get-McpValue (Find-McpNode Edit $McpNames.Prompt)) -cne 's7-instruction') {throw 'selection'}
  }
  Wait-McpCondition {Test-McpMarker 'sent' 'I'} 20
  Wait-McpText 's7-never-run' $false $McpNames.Chat $true
}

function Add-McpDraft {
  Invoke-McpControl $McpNames.Propose $true
  Wait-McpText $McpNames.Proposed
  Assert-McpReview
  $recipient='s7-instruction'+$McpNames.Dot+'s7-chat'+$McpNames.Dot+$McpOwner.Project
  Select-McpCombo $McpNames.Recipient $recipient
  Invoke-McpControl $McpNames.Review
  Wait-McpText 'Devbox draft demo' $false $McpNames.McpMessage $true
  Invoke-McpControl $McpNames.DraftApprove $false $McpNames.McpMessage {
    Assert-McpReview
    foreach ($text in @('s7-instruction','s7-chat',$McpOwner.Project,'Devbox draft demo',$McpNames.DraftLabel)) {
      if (!(Find-McpNode Text $text $false $McpNames.McpMessage $true)) {throw 'approval'}
    }
    if (!(Test-McpMarker 'sent' 'I')) {throw 'marker'}
  }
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
  Assert-McpInitial
  Connect-McpExample
  $McpChecks.connected=$true
  Get-McpExample
  $McpChecks.result=$true
  $McpActiveView=Open-McpExample
  $McpChecks.isolated=$true
  Invoke-McpControl $McpNames.Read $true
  Wait-McpText $McpNames.Resource $true
  $McpChecks.resource=$true
  Invoke-McpControl $McpNames.Propose $true
  Wait-McpText $McpNames.Proposed
  Invoke-McpControl $McpNames.Refuse $false $McpNames.McpMessage {Assert-McpReview}
  Wait-McpText $McpNames.DraftDenied $true
  Assert-McpInitial
  $McpChecks.draftDenied=$true
  Invoke-McpControl $McpNames.Follow $true
  Invoke-McpControl $McpNames.Refuse $false $McpNames.ConfirmTool {Assert-McpFollow}
  Wait-McpText $McpNames.Denied $true
  Assert-McpInitial
  $McpChecks.callDenied=$true
  Close-McpExample
  $McpChecks.returned=$true
  $McpActiveView=Open-McpExample
  Invoke-McpControl $McpNames.Follow $true
  Invoke-McpControl $McpNames.Permit $false $McpNames.ConfirmTool {Assert-McpFollow}
  $McpChecks.approved=$true
  Wait-McpText $McpNames.Confirmed $true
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
  Invoke-McpControl $McpNames.Agents $false $McpNames.Sections
  Select-McpItem 's7-instruction' 'Tab' $McpNames.Tabs
  Wait-McpCondition {
    $tab=Find-McpNode Tab 's7-instruction' $false $McpNames.Tabs
    $tab -and (Get-McpPattern $tab ([System.Windows.Automation.SelectionItemPattern]::Pattern)).Current.IsSelected
  }
  $editor=Wait-McpNode Edit $McpNames.Composer
  if (!(Test-McpDraft (Get-McpValue $editor)) -or !(Test-McpMarker 'sent' 'I')) {throw 'input'}
  $McpChecks.draftOnly=$true
  Assert-McpNoView
  if (!(Test-McpMarker 'mcp-confirmed-once' '17')) {throw 'marker'}
  $McpChecks.disconnected=$true
  if ($McpProfiles.Count -ne 3 -or !(Test-McpCleanup)) {throw 'profile'}
  Assert-McpOwner $McpOwner
  $McpChecks.cleanup=$true
}
