# UI Automation under one verified top-level handle. No keyboard, pointer,
# clipboard, desktop tree, debugging port, or fallback to coordinate actions.
function Initialize-McpUia {
  Add-Type -AssemblyName UIAutomationClient
  Add-Type -AssemblyName UIAutomationTypes
}

function Assert-McpBudget {
  if ($McpClock.Elapsed.TotalSeconds -gt 230) {throw 'timeout'}
}

function Wait-McpCondition([scriptblock]$Test,[int]$Seconds=12) {
  $until=$McpClock.Elapsed.TotalSeconds+$Seconds
  do {
    Assert-McpBudget
    Assert-McpOwner $McpOwner
    try { if (& $Test) {return} }
    catch [System.Windows.Automation.ElementNotAvailableException] {}
    Start-Sleep -Milliseconds 110
  } while ($McpClock.Elapsed.TotalSeconds -lt $until)
  throw 'timeout'
}

function Get-McpUiaRoot([bool]$App) {
  Assert-McpBudget
  Assert-McpOwner $McpOwner
  $handle=if ($App) {Get-McpAppHandle $McpOwner} else {$McpOwner.Main}
  if (!$handle) {return $null}
  if ($App -and $handle -ne $McpActiveView) {throw 'window'}
  $root=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]::new([long]$handle))
  if (!$root -or $root.Current.NativeWindowHandle -ne $handle -or $root.Current.ProcessId -ne $McpOwner.Pid) {
    throw 'window'
  }
  return $root
}

function Test-McpParent($Node,$Root,[bool]$App,[string]$Under) {
  $walker=[System.Windows.Automation.TreeWalker]::RawViewWalker
  $parent=$Node
  $documents=0
  $found=!$Under
  for ($n=0;$n -lt 96;$n++) {
    $parent=$walker.GetParent($parent)
    if (!$parent) {return $false}
    if ([System.Windows.Automation.Automation]::Compare($Root,$parent)) {
      # An untrusted nested frame can never provide a control of the main UI.
      return ($found -and $documents -ge 1 -and ($App -or $documents -eq 1))
    }
    if ($parent.Current.ControlType -eq [System.Windows.Automation.ControlType]::Document) {
      $documents++
    }
    if ($parent.Current.ControlType -eq [System.Windows.Automation.ControlType]::Window -and
        $parent.Current.NativeWindowHandle -ne 0) {return $false}
    if ($Under -and $parent.Current.Name -ceq $Under) {$found=$true}
  }
  return $false
}

function Get-McpRole([string]$Kind) {
  switch ($Kind) {
    'Button' {return [System.Windows.Automation.ControlType]::Button}
    'Radio' {return [System.Windows.Automation.ControlType]::RadioButton}
    'Edit' {return [System.Windows.Automation.ControlType]::Edit}
    'Option' {return [System.Windows.Automation.ControlType]::ListItem}
    'Tab' {return [System.Windows.Automation.ControlType]::TabItem}
    'Combo' {return [System.Windows.Automation.ControlType]::ComboBox}
    'Text' {return [System.Windows.Automation.ControlType]::Text}
    default {throw 'script'}
  }
}

function Find-McpNode([string]$Kind,[string]$Name,[bool]$App=$false,[string]$Under='',[bool]$Contains=$false) {
  if (!$Name -or ($Contains -and $Kind -cne 'Text')) {throw 'script'}
  $root=Get-McpUiaRoot $App
  if (!$root) {return $null}
  $byRole=[System.Windows.Automation.PropertyCondition]::new(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,(Get-McpRole $Kind))
  $where=$byRole
  if (!$Contains) {
    $byName=[System.Windows.Automation.PropertyCondition]::new(
      [System.Windows.Automation.AutomationElement]::NameProperty,$Name)
    $where=[System.Windows.Automation.AndCondition]::new($byRole,$byName)
  }
  $nodes=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,$where)
  if ($nodes.Count -gt 700) {throw 'ambiguous'}
  $result=$null
  foreach ($node in $nodes) {
    if ($Contains -and !$node.Current.Name.Contains($Name)) {continue}
    if (!(Test-McpParent $node $root $App $Under)) {continue}
    if ($result) {throw 'ambiguous'}
    $result=$node
  }
  return $result
}

function Wait-McpNode([string]$Kind,[string]$Name,[bool]$App=$false,[string]$Under='',[int]$Seconds=12) {
  $until=$McpClock.Elapsed.TotalSeconds+$Seconds
  do {
    try {
      $node=Find-McpNode $Kind $Name $App $Under
      if ($node -and $node.Current.IsEnabled) {return $node}
    } catch [System.Windows.Automation.ElementNotAvailableException] {}
    Start-Sleep -Milliseconds 110
  } while ($McpClock.Elapsed.TotalSeconds -lt $until)
  throw 'timeout'
}

function Wait-McpText([string]$Text,[bool]$App=$false,[string]$Under='',[bool]$Contains=$false) {
  Wait-McpCondition { $null -ne (Find-McpNode Text $Text $App $Under $Contains) }
}

function Get-McpPattern($Node,$Pattern) {
  $value=$null
  if ($Node.TryGetCurrentPattern($Pattern,[ref]$value)) {return $value}
  return $null
}

function Confirm-McpElement($Node,[string]$Kind,[string]$Name,[bool]$App,[string]$Under) {
  # Recheck the browser before resolving the control again. An action can
  # legitimately hide the view, so visibility is required only up to dispatch.
  if ($App) {Assert-McpViewIdentity $McpActiveView}
  $actual=Find-McpNode $Kind $Name $App $Under
  if (!$actual -or ![System.Windows.Automation.Automation]::Compare($Node,$actual) -or
      !$actual.Current.IsEnabled -or $actual.Current.IsPassword -or $actual.Current.Name -cne $Name) {throw 'unexpected'}
  Assert-McpOwner $McpOwner
  if ($App -and (Get-McpAppHandle $McpOwner) -ne $McpActiveView) {throw 'window'}
}

function Confirm-McpAction([scriptblock]$Observe=$null) {
  # No catch or retry here. Leave the suffix in place if this check throws.
  $priorPhase=$McpProgress.Phase
  $McpProgress.Phase=$priorPhase+'-after'
  Assert-McpOwner $McpOwner
  if ($Observe) {
    & $Observe
    Assert-McpOwner $McpOwner
  }
  $McpProgress.Phase=$priorPhase
}

function Get-McpActionNode([string]$Kind,[string]$Name,[bool]$App,[string]$Under) {
  $node=Wait-McpNode $Kind $Name $App $Under
  if ($node.Current.IsOffscreen) {
    $scroll=Get-McpPattern $node ([System.Windows.Automation.ScrollItemPattern]::Pattern)
    if (!$scroll) {throw 'unavailable'}
    Confirm-McpElement $node $Kind $Name $App $Under
    $scroll.ScrollIntoView()
    # Scrolling is still preparation, not evidence that the control ran.
    Assert-McpOwner $McpOwner
    Wait-McpCondition {!$node.Current.IsOffscreen} 3
  }
  return $node
}

function Invoke-McpControl([string]$Name,[bool]$App=$false,[string]$Under='',[scriptblock]$Before=$null) {
  $node=Get-McpActionNode Button $Name $App $Under
  $action=Get-McpPattern $node ([System.Windows.Automation.InvokePattern]::Pattern)
  $toggle=$null
  if (!$action -and !$App -and $Under -ceq $McpNames.Sections -and
      $Name -cin $McpNames.Tools,$McpNames.Agents) {
    $toggle=Get-McpPattern $node ([System.Windows.Automation.TogglePattern]::Pattern)
  }
  if (!$action -and !$toggle) {throw 'unavailable'}
  if ($Before) {& $Before}
  Confirm-McpElement $node Button $Name $App $Under
  # Never repeat an invoke, even on a transient UIA exception.
  if ($action) {$action.Invoke()} else {$toggle.Toggle()}
  Confirm-McpAction
}

function Get-McpValue($Node) {
  $field=Get-McpPattern $Node ([System.Windows.Automation.ValuePattern]::Pattern)
  if ($field) {return ($field.Current.Value -replace "\r\n?",([string][char]10))}
  $pick=Get-McpPattern $Node ([System.Windows.Automation.SelectionPattern]::Pattern)
  if ($pick) {
    $current=$pick.GetCurrentSelection()
    if ($current.Count -eq 1) {return $current[0].Current.Name}
  }
  $text=Get-McpPattern $Node ([System.Windows.Automation.TextPattern]::Pattern)
  if ($text) {return $text.DocumentRange.GetText(4096).TrimEnd([char[]]@(10,13))}
  throw 'unavailable'
}

function Set-McpField([string]$Name,[string]$Value) {
  $node=Get-McpActionNode Edit $Name $false ''
  $current=Get-McpValue $node
  if ($current -ceq $Value) {return}
  if ($current -cne '') {throw 'input'}
  $field=Get-McpPattern $node ([System.Windows.Automation.ValuePattern]::Pattern)
  if (!$field -or $field.Current.IsReadOnly) {throw 'unavailable'}
  Confirm-McpElement $node Edit $Name $false ''
  $field.SetValue($Value)
  Confirm-McpAction {
    Wait-McpCondition {
      $again=Find-McpNode Edit $Name
      $again -and (Get-McpValue $again) -ceq $Value
    }
  }
}

function Select-McpItem([string]$Name,[string]$Kind='Option',[string]$Under='',[scriptblock]$Before=$null) {
  if ($Kind -notin 'Option','Radio','Tab') {throw 'script'}
  $node=Get-McpActionNode $Kind $Name $false $Under
  $selected=Get-McpPattern $node ([System.Windows.Automation.SelectionItemPattern]::Pattern)
  if ($selected -and $selected.Current.IsSelected) {return}
  $action=Get-McpPattern $node ([System.Windows.Automation.InvokePattern]::Pattern)
  if ($Before) {& $Before}
  Confirm-McpElement $node $Kind $Name $false $Under
  if ($action) {$action.Invoke()}
  elseif ($selected) {$selected.Select()}
  else {throw 'unavailable'}
  Confirm-McpAction
}

function Test-McpRadio([string]$Name) {
  $node=Find-McpNode Radio $Name
  if (!$node -or !$node.Current.IsEnabled) {return $false}
  $chosen=Get-McpPattern $node ([System.Windows.Automation.SelectionItemPattern]::Pattern)
  if (!$chosen) {throw 'unavailable'}
  return $chosen.Current.IsSelected
}

function Select-McpCombo([string]$Name,[string]$Label,[scriptblock]$Before=$null) {
  $combo=Get-McpActionNode Combo $Name $false ''
  if ((Get-McpValue $combo) -ceq $Label) {return}
  $expand=Get-McpPattern $combo ([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
  $action=Get-McpPattern $combo ([System.Windows.Automation.InvokePattern]::Pattern)
  Confirm-McpElement $combo Combo $Name $false ''
  if ($expand) {$expand.Expand()}
  elseif ($action) {$action.Invoke()}
  else {throw 'unavailable'}
  Assert-McpOwner $McpOwner
  Select-McpItem $Label 'Option' '' $Before
  Wait-McpCondition {
    $again=Find-McpNode Combo $Name
    $again -and (Get-McpValue $again) -ceq $Label
  }
}
