"""Static guard invariants. These tests never open a desktop or a run directory."""
from pathlib import Path
import re
import unittest

import validate
import view_fixture


class McpOwner(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.source = Path(__file__).with_name('mcp-owner.ps1').read_text(encoding='ascii')

    def test_reader_cannot_be_mistaken_for_a_csharp_entry_point(self):
        # Windows PowerShell 5 treats a misdeclared Main as an Add-Type failure.
        self.assertNotRegex(self.source, r'\bMain\s*\(')
        self.assertIn('static bool IsMainWindow(', self.source)

    def function(self, name):
        match = re.search(r'^function ' + re.escape(name) + r'\b.*?^\}$', self.source, re.M | re.S)
        self.assertIsNotNone(match, name)
        return match[0]

    def test_loading_the_approved_helper_performs_no_actions(self):
        source = self.source
        clean = re.sub(r"@'\n.*?^'@", "''", source, flags=re.M | re.S)
        clean = re.sub(r'^function [\w-]+\b.*?^\}$', '', clean, flags=re.M | re.S)
        self.assertFalse([line for line in clean.splitlines() if line.strip() and not line.startswith('#')])
        scripts = {'mcp-owner.ps1': source}
        for scan in (validate.scan_forbidden, validate.scan_window_posts, validate.scan_user32):
            self.assertEqual(scan(scripts), [])
        self.assertNotRegex(source.lower(), r'start-process|stop-process|set-content|remove-item|setfocus|invoke-command')
        for line in source.splitlines():
            if re.search(r'\bthrow\b', line, re.I):
                self.assertRegex(line, r"\bthrow '[a-z-]+'(?:\s*}|\s*$)")

    def test_dedicated_user_approval_and_tool_identity_precede_window_access(self):
        start = self.function('Start-McpOwner')
        self.assertLess(start.index('Read-McpEvidence'), start.index('Initialize-McpReader'))
        self.assertLess(start.index('Assert-McpProcess'), start.index('::MainHandle('))
        self.assertLess(start.index('Assert-McpOwner'), start.index('return $owner'))
        self.assertIn("'" + view_fixture.MCP_SHA256 + "'", self.function('Get-McpProject'))
        self.assertIn('$Cases[$i] -isnot [string]', self.function('Assert-McpCases'))
        self.assertIn('$Value.$name -isnot [string]', self.function('Assert-McpTextFields'))
        self.assertIn('Assert-McpTextFields $binding', self.function('Assert-McpApproval'))
        self.assertIn('Assert-McpTextFields $m ', self.function('Read-McpEvidence'))
        project = self.function('Get-McpProject')
        self.assertIn("$m.projectIdByName.'P-TOOLS'", project)
        self.assertIn('$m.projectIds.Count -ne 1', project)
        self.assertIn('$m.agentIds.Count -ne 0', project)
        for guard in ("$m.mcpApps -isnot [bool]", "$m.answers.Q0 -isnot [bool]", "$m.upgrade -isnot [bool]",
                      "$m.mode -cne 'windows'", "$m.flow -cne 'fresh'", "$m.phase -cne 'candidate'",
                      "$m.channel -cne 'accept'", "$m.phaseSha -cne $m.sourceSha", "['draftProbe']", "['pfCase']",
                      'review-approval-used.json', "$review.status -cne 'APPROVE'", '$binding.candidate.sha',
                      'Assert-McpCases $m.mcpCases', 'Assert-McpCases $binding.cases', 'A1,A2,MCPAPP,A6,A7,M4',
                      'helperSha256', 'sourceBindingSha256', 'mcp-owner.ps1', 'mcp-uia.ps1', 'mcp-steps.ps1',
                      'mcp-strings.json', 'native-mcp-app.ps1', 'mcp_app_probe.py', 'native-lifecycle.ps1',
                      'process-launch.ps1', '/tmp/devbox-s7-fixture-', '/P-TOOLS', '/mcp_window.py',
                      '$m.mcpWindowFile.mode', '$m.mcpWindowFile.sha256'):
            self.assertIn(guard, self.source, guard)

    def test_only_the_normal_launch_of_the_pinned_accept_install_is_observed(self):
        for guard in ('DevboxAccept-s7-', 'C:\\dev\\devbox-s7-accept-', 'io.github.jihoon22lee.devbox.accept',
                      '.s7-accept-owner.json', 'ReparsePoint', 'native-launch-candidate.json', 'installed-identity-candidate.json',
                      '$native.exeSha256', "$native.installedSelfCheck -cne 'PASS'", '$native.autoStarted',
                      '$record.cdpPort', '$record.updateFixture', '$record.startedUtc', '$record.executable',
                      'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', 'WEBVIEW2_USER_DATA_FOLDER', 'DEVBOX_UPDATE_FIXTURE',
                      'Win32_Process', 'CommandLine', 'ProcessId='):
            self.assertIn(guard, self.source, guard)
        process = self.function('Assert-McpProcess')
        self.assertIn('Get-Process -Id $Owner.Pid', process)
        self.assertIn('OrdinalIgnoreCase', process)
        self.assertIn(".StartTime.ToUniversalTime().ToString('o')", process)
        self.assertIn('$Owner.StartedUtc', process)
        self.assertNotRegex(self.source, r'Get-Process\s+(?!-Id\b)')

    def test_every_handle_read_is_bound_to_the_same_process_main_and_input_tick(self):
        check = self.function('Assert-McpOwner')
        for part in ('Assert-McpProcess $Owner', '$Owner.Main', '$Owner.Input', "'desktop-input'"):
            self.assertIn(part, check)
        read = self.function('Get-McpAppHandle')
        self.assertIn('[switch]$IncludeHidden', read)
        self.assertLess(read.index('Assert-McpOwner $Owner'), read.index('::AppHandle('))
        self.assertGreater(read.rindex('Assert-McpOwner $Owner'), read.index('::AppHandle('))
        for part in ('GetLastInputInfo', 'GetTickCount()', '30000', 'IsWindowVisible', 'IsIconic',
                     '"Tauri Window"', '0x00C00000', '0x00000080', 'GetWindow(window,4)', 'GetWindowThreadProcessId',
                     '"Devbox.MCP.Isolated.Host"', 'StringComparison.Ordinal'):
            self.assertIn(part, self.source)
        title = re.search(r'const string AppTitle = "([^"]+)";', self.source)
        self.assertIsNotNone(title)
        self.assertEqual(title[1].encode('ascii').decode('unicode_escape'), 'Devbox · MCP 앱 · 격리된 화면')
        self.assertRegex(self.source, r'GetWindow\(window,4\)\s*!=\s*main')
        self.assertIn('matches > 1', self.source)

    def test_single_idle_baseline_survives_uia_and_bounded_preparation(self):
        start = self.function('Start-McpOwner')
        self.assertRegex(start, r"Phase='initial-idle'\s+\$owner\.Input=Get-McpInputTick\s+\$McpProgress\.Phase='owner-check'")
        native = Path(__file__).with_name('native-mcp-app.ps1').read_text(encoding='ascii')
        uia = Path(__file__).with_name('mcp-uia.ps1').read_text(encoding='ascii')
        steps = Path(__file__).with_name('mcp-steps.ps1').read_text(encoding='ascii')
        scripts = self.source + native + uia + steps
        self.assertEqual(len(re.findall(r'\.\s*Input\s*=', scripts, re.I)), 1)
        self.assertEqual(native.count('Start-McpOwner '), 1)
        self.assertEqual(native.count('Invoke-McpSequence'), 1)
        setup = native.split("Phase='uia'", 1)[1].split('Invoke-McpSequence', 1)[0]
        load, settle = setup.split("Phase='settle'", 1)
        self.assertLess(load.index('Assert-McpOwner'), load.index('Initialize-McpUia'))
        self.assertGreater(load.rindex('Assert-McpOwner'), load.index('Initialize-McpUia'))
        self.assertIn('$poll -lt 10', settle)
        self.assertRegex(settle, r'Assert-McpBudget\s+Start-Sleep -Milliseconds 100\s+Assert-McpOwner \$McpOwner')
        self.assertNotIn('catch', settle)
        self.assertNotIn('Get-McpInputTick', setup)

    def test_action_receipts_never_repeat_input_and_recheck_before_advancing(self):
        uia = Path(__file__).with_name('mcp-uia.ps1').read_text(encoding='ascii')
        check = uia.split('function Confirm-McpAction(', 1)[1].split('\n}', 1)[0]
        self.assertLess(check.index("+'-after'"), check.index('Assert-McpOwner'))
        self.assertLess(check.rindex('Assert-McpOwner'), check.rindex('$McpProgress.Phase=$priorPhase'))
        self.assertNotRegex(check, r'\bcatch\s*[\[{]')
        for name, action in (('Invoke-McpControl', '$action.Invoke()'), ('Set-McpField', '$field.SetValue($Value)'),
                             ('Select-McpItem', '$selected.Select()')):
            fn = uia.split('function ' + name + '(', 1)[1].split('\n}', 1)[0]
            self.assertEqual(fn.count(action), 1)
            self.assertLess(fn.index('Confirm-McpElement'), fn.index(action))
            self.assertGreater(fn.index('Confirm-McpAction'), fn.index(action))

    def test_public_errors_have_only_recognized_probe_reasons(self):
        for name in ('Start-McpOwner', 'Assert-McpOwner', 'Assert-McpProcess', 'Assert-McpPlainLaunch',
                     'Get-McpAppHandle', 'Get-McpInputTick'):
            errors = re.findall(r"throw '([^']+)'", self.function(name))
            self.assertTrue(errors, name)
            self.assertLessEqual(set(errors), {'ownership', 'window', 'desktop-input', 'unavailable'}, name)
