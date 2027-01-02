"""The installed MCP Apps probe is never part of an ordinary installation."""
from pathlib import Path
import hashlib
import json
import re
import unittest

import driver_support
import evidence
import validate
import view_fixture

CASES = ("A1", "A2", "MCPAPP", "A6", "A7", "M4")


class InstalledApps(unittest.TestCase):
    def test_isolated_controls_recheck_the_opened_window_and_browser_before_actions(self):
        path = Path(__file__).parent
        ui = (path / 'mcp-uia.ps1').read_text(encoding='ascii')
        steps = (path / 'mcp-steps.ps1').read_text(encoding='ascii')
        def function(script, name):
            return script.split('function ' + name, 1)[1].split('\n}', 1)[0]
        root = function(ui, 'Get-McpUiaRoot')
        self.assertIn('$handle -ne $McpActiveView', root)
        self.assertLess(root.index('$handle -ne $McpActiveView'), root.index('::FromHandle('))
        opening = function(steps, 'Open-McpExample')
        self.assertLess(opening.index('$McpActiveView=$opening.Handle'), opening.index('Find-McpNode Text $McpNames.Ready'))
        release = function(steps, 'Release-McpRequest')
        self.assertLess(release.index('Assert-McpViewIdentity'), release.index('Find-McpNode'))
        self.assertGreater(release.rindex('Assert-McpViewIdentity'), release.index('Find-McpNode'))
        self.assertLess(release.rindex('Assert-McpViewIdentity'), release.index('FileMode]::CreateNew'))
        self.assertIn('Find-McpNode Text $shown[$i] $true', release)
        identity = function(steps, 'Assert-McpViewIdentity')
        self.assertIn('$McpProfiles[$McpProfiles.Count-1]', identity)
        self.assertIn('Get-McpBrowser', identity)
        for field in ('Id', 'Started', 'Folder'):
            self.assertIn('$record.' + field, identity)
        for name in ('Invoke-McpControl', 'Get-McpActionNode', 'Confirm-McpElement', 'Invoke-McpMsaa'):
            self.assertNotIn('$App', function(ui, name))
        self.assertIn('Invoke-McpMsaa $node Button $Name $Under $Before', function(ui, 'Invoke-McpControl'))
        for name, act in (('Get-McpActionNode', '$scroll.ScrollIntoView()'), ('Invoke-McpMsaa', '$target.Dispatch(')):
            body = function(ui, name)
            self.assertLess(body.index('Confirm-McpElement'), body.index(act))
        # Follow and Propose may intentionally hide the view after invocation.
        self.assertNotIn('Get-McpAppHandle', function(ui, 'Confirm-McpAction'))

    def test_agent_probes_use_the_pinned_script_and_resume_the_same_tab(self):
        root = Path(__file__).parent
        names = json.loads((root / 'mcp-strings.json').read_text())
        for name, text in view_fixture.files('MCPAPP').items():
            self.assertEqual(names['Pinned'][name], hashlib.sha256(text.encode()).hexdigest())
        steps = (root / 'mcp-steps.ps1').read_text()
        start = steps.split('function Start-McpChat {', 1)[1].split('\n}', 1)[0]
        self.assertLess(start.index('Assert-McpChatFixture'), start.index('Invoke-McpControl $McpNames.New'))
        self.assertIn("Select-McpCombo $McpNames.Tools 's7 chat' {Assert-McpChatFixture}", start)
        self.assertIn("Assert-McpChatFixture", start.split('Invoke-McpControl $McpNames.Start', 1)[1])
        # The row in the task list repeats the permission prompt.
        self.assertIn("Wait-McpText 's7-never-run' $false $McpNames.Chat $true", start)
        self.assertIn("Select-McpItem 's7-instruction' 'Tab' $McpNames.Tabs", steps)
        self.assertLess(steps.index("Select-McpItem 's7-instruction'"), steps.index('Wait-McpNode Edit $McpNames.Composer'))

    def test_validation_stages_only_the_pinned_project(self):
        self.assertEqual(validate.check_fixture()['MCPAPP'], ['P-TOOLS'])

    def test_shutdown_rechecks_the_owner_and_draft_receipt_rejects_collections(self):
        path = Path(__file__).parent
        native = (path / 'native-mcp-app.ps1').read_text()
        ui = (path / 'mcp-steps.ps1').read_text()
        self.assertIn('Get-McpBrowser', native.split('function Test-McpCleanup {', 1)[1].split('\n}', 1)[0])
        self.assertIn('function Test-McpDraft', ui)
        for field in ('source', 'content'):
            self.assertIn('$json.' + field + ' -isnot [string]', ui)
        self.assertIn('Wait-McpCondition', ui.split('function Connect-McpExample {', 1)[1].split('\n}', 1)[0])

    def test_open_attempt_and_browser_identity_are_retained_for_interrupted_cleanup(self):
        path = Path(__file__).parent
        script = (path / 'native-mcp-app.ps1').read_text(encoding='ascii')
        steps = (path / 'mcp-steps.ps1').read_text(encoding='ascii')
        store = script.split('function Save-McpDiagnostic ', 1)[1].split('\n}', 1)[0]
        self.assertIn('FileMode]::CreateNew', store)
        self.assertIn('Assert-McpOwner $McpOwner', store)
        self.assertIn('Assert-McpPath $McpDirectory $true', store)
        self.assertIn('mcp-view-', store)
        self.assertNotIn('Remove-Item', store)
        start = steps.split('function Open-McpExample {', 1)[1].split('\n}', 1)[0]
        self.assertIn("Save-McpDiagnostic 'attempt'", start)
        record = script.split('function Record-McpBrowser {', 1)[1].split('\n}', 1)[0]
        self.assertIn("Save-McpDiagnostic 'browser'", record)
        for field in ('BrowserId','StartedFileTime','ProfileLeaf','GetFileName('):
            self.assertIn(field, record)
        # The recovery note cannot decide the release approval or cleanup.
        self.assertNotIn('mcp-view-', (path / 'driver_cleanup.py').read_text())

    def test_only_the_complete_opt_in_fresh_run_can_open_the_view(self):
        select = driver_support.selected_cases
        for flow in evidence.FLOWS:
            self.assertNotIn("MCPAPP", select(flow))
            if flow != "fresh":
                with self.assertRaises(ValueError):
                    select(flow, ",".join(CASES))
        for case in (*CASES[:2], *CASES[3:]):
            with self.assertRaises(ValueError):
                select("fresh", ",".join(k for k in CASES if k != case))
        for name in ("A8", "DRAFT", "SC10", "MCPAPP", *evidence.PF_CASES):
            with self.assertRaises(ValueError):
                select("fresh", ",".join((*CASES[:2], name, *CASES[2:])))
        self.assertEqual(select("fresh", ",".join(CASES)), list(CASES))
        self.assertEqual(evidence.MCP_APP_CASES, CASES)
        self.assertEqual(evidence.NEEDS["fresh"]["MCPAPP"], {"A1", "A2"})
        self.assertEqual(evidence.TRUST_GATED["MCPAPP"], ("Q0",))
        self.assertIn("MCPAPP", evidence.REQUIRES_NATIVE)

    def test_runner_approves_both_the_native_guard_and_the_ui_operations(self):
        hashes = evidence.helper_hashes(Path(__file__).parent)
        self.assertTrue({"mcp_app_probe.py", "native-mcp-app.ps1", "mcp-uia.ps1", "mcp-steps.ps1",
                         "mcp-owner.ps1", "mcp-msaa.ps1", "mcp-strings.json"} <= hashes.keys())
        for helper in ("native-mcp-app.ps1", "mcp-uia.ps1", "mcp-msaa.ps1", "mcp-steps.ps1"):
            code = Path(__file__).with_name(helper).read_text(encoding="utf-8-sig")
            for word in ("--remote-debugging", "devtools", "setfocus(", "mouse_event(", "sendkeys", "invoke-command"):
                self.assertNotIn(word, code.lower())

    def test_isolated_resources_issue_requests_but_cannot_make_decisions(self):
        path = Path(__file__).parent
        steps = (path / 'mcp-steps.ps1').read_text(encoding='ascii')
        self.assertNotRegex(steps, r'Invoke-McpControl [^\n]+ \$true')
        self.assertEqual(re.findall(r"^\s*Release-McpRequest '([a-z0-9-]+)'", steps, re.M),
                         ['draft-3', 'read', 'draft-1', 'call-1', 'call-2'])
        self.assertIn('Invoke-McpControl $McpNames.Permit $McpNames.ConfirmTool {Assert-McpFollow}', steps)
        self.assertIn('Test-McpMarker \'mcp-confirmed-once\' \'17\'', steps)
        release = steps.split('function Release-McpRequest ', 1)[-1].split('\n}', 1)[0]
        offset = release.index('FileMode]::CreateNew')
        self.assertGreater(offset, release.index('Assert-McpViewIdentity'))
        self.assertLess(release.index('Assert-McpOwner'), offset)
        self.assertLess(offset, release.index('Confirm-McpAction'))
        self.assertNotIn('Invoke-McpControl', release)
        self.assertIn('mcp-exercise', steps)
        self.assertIn('--exercise', steps)
        self.assertIn('mcp_requests.py', evidence.helper_hashes(path))

    def test_no_instrumentation_in_the_isolation_launch(self):
        start = Path(__file__).with_name('native-lifecycle.ps1').read_text()
        guard = start.split("if ($Action -eq 'launch') {", 1)[1].split('$view=if', 1)[0]
        self.assertIn("$m.PSObject.Properties['mcpApps']", guard)
        self.assertIn("A1,A2,MCPAPP,A6,A7,M4", guard)
        for token in ("$CdpPort", "$UpdateFixture", "$m.draftProbe", "$m.pfCase", "DEVBOX_UPDATE_FIXTURE",
                      "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "WEBVIEW2_USER_DATA_FOLDER",
                      "WEBVIEW2_WAIT_FOR_SCRIPT_DEBUGGER", "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
                      "WEBVIEW2_CHANNEL_SEARCH_KIND", "WEBVIEW2_RELEASE_CHANNEL_PREFERENCE",
                      "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", "WEBVIEW2_RELEASE_CHANNELS"):
            self.assertIn(token, guard)
