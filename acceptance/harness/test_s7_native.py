from test_s7_support import harness_readme
from pathlib import Path
from unittest.mock import patch
import foreign_files
import io
import re
import tempfile
import unittest
import validate
import test_s7_harness
from test_s7_support import BASE


class V101Scripts(unittest.TestCase):
    """D3 and D4, static: the launch paths and the encoding of the PowerShell helpers."""

    def test_every_ps1_is_pure_ascii(self):
        names = sorted(path.name for path in BASE.glob('*.ps1'))
        self.assertEqual(names, ['mcp-msaa.ps1', 'mcp-owner.ps1', 'mcp-steps.ps1', 'mcp-uia.ps1', 'native-cdp.ps1',
                                 'native-lifecycle.ps1', 'native-mcp-app.ps1', 'native-observe.ps1',
                                 'native-window.ps1', 'process-launch.ps1'])
        for name in names:
            data = (BASE / name).read_bytes()
            self.assertEqual([byte for byte in data if byte >= 0x80], [], name)
        self.assertEqual(validate.scan_ps1_encoding(), [])

    def test_encoding_scan(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            (base / 'ascii.ps1').write_bytes(b"$a='x'\n")
            (base / 'bom.ps1').write_bytes(b'\xef\xbb\xbf' + "# \uc124\uce58\n".encode('utf-8'))
            (base / 'not-a-script.txt').write_bytes("\uc124\uce58".encode('utf-8'))
            self.assertEqual(validate.scan_ps1_encoding(base), [])
            (base / 'bare.ps1').write_bytes(b"$a=1\n$b=2\n# " + "\u00a7".encode('utf-8') + b"5\n")
            (base / 'broken.ps1').write_bytes(b'\xef\xbb\xbf# \xff\n')
            findings = validate.scan_ps1_encoding(base)
            self.assertEqual(len(findings), 2)
            self.assertIn('bare.ps1:3: non-ASCII byte 0xc2 in a .ps1 without a UTF-8 BOM', findings)
            self.assertTrue(any(f.startswith('broken.ps1: has a UTF-8 BOM but is not valid UTF-8') for f in findings))
        # The validator's own run fails on it too.
        with patch.object(validate, 'scan_ps1_encoding', lambda base=None: ['x.ps1:1: non-ASCII byte 0xc2 in a .ps1 without a UTF-8 BOM']), \
                patch('sys.stdout', io.StringIO()):
            with self.assertRaisesRegex(ValueError, 'non-ASCII byte'):
                validate.main(['--worktree', '/nonexistent'])

    def test_no_start_process_with_redirection(self):
        self.assertEqual(validate.scan_ps1_launch(validate.helpers()), [])
        bad = {'x.ps1': "$a=1\n$p=Start-Process -FilePath $exe -PassThru -RedirectStandardOutput $o -RedirectStandardError $e\n# Start-Process -RedirectStandardOutput\n"
                        "Start-Process $exe -NoNewWindow\nStart-Process -FilePath $setup -ArgumentList '/S' -PassThru\n", 'x.py': 'Start-Process -RedirectStandardOutput'}
        self.assertEqual([f.split(':')[1] for f in validate.scan_ps1_launch(bad)], ['2', '4'])

    def test_the_owned_executable_starts_only_through_the_handle_list(self):
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        launcher = (BASE / 'process-launch.ps1').read_text()
        self.assertNotIn('-RedirectStandard', lifecycle)
        self.assertEqual(lifecycle.count("Invoke-OwnedLoggedProcess -Executable $exe -Arguments '--self-check --channel accept'"), 2)
        window = (BASE / 'native-window.ps1').read_text()
        self.assertEqual(lifecycle.count('. (Load-Launcher)'), 3)  # install, upgrade, launch
        self.assertEqual(window.count('. (Load-Launcher)'), 1)  # A8's second start
        self.assertIn('Start-OwnedLoggedProcess -Executable $exe -StandardOutput $stdout -StandardError $stderr', lifecycle)
        handover = 'Invoke-OwnedHandover -Executable $exe -StandardOutput $out -StandardError $err -WaitMilliseconds 5000'
        self.assertEqual((lifecycle.count(handover), window.count(handover)), (0, 1))
        self.assertNotIn('-RedirectStandard', window)
        self.assertEqual([line for line in window.splitlines() if 'Start-Process' in line.split('#', 1)[0]], [])
        # The only other starts are the installers and the uninstaller: ShellExecute, no redirection, a bounded wait.
        starts = [line.strip() for line in lifecycle.splitlines() if 'Start-Process' in line.split('#', 1)[0]]
        self.assertEqual(len(starts), 3)
        self.assertTrue(all('-PassThru' in line and ('$setup' in line or '$staged.setup' in line or '$uninstall' in line) for line in starts))
        self.assertIn('new IntPtr(0x20002)', launcher)  # PROC_THREAD_ATTRIBUTE_HANDLE_LIST
        self.assertIn('Marshal.AllocHGlobal(IntPtr.Size*3)', launcher)  # exactly NUL and the two logs
        self.assertIn('public static long[] Run(', launcher)
        self.assertIn('WaitForSingleObject(info.process,(uint)wait)', launcher)
        self.assertFalse(launcher.encode().startswith(b'\xef\xbb\xbf'))

    def test_launch_environment_is_per_process_and_restored(self):
        block = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'launch')
        self.assertIn('$env:DEVBOX_UPDATE_FIXTURE=$UpdateFixture', block)
        self.assertIn('} finally {$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=$old;$env:DEVBOX_UPDATE_FIXTURE=$oldFixture}', block)
        self.assertLess(block.index("throw 'The update fixture must be the update folder of the owned stage'"), block.index('$env:DEVBOX_UPDATE_FIXTURE=$UpdateFixture'))
        self.assertIn("-ne 'installer.exe|metadata.json|owner.json'", block)
        self.assertIn("--remote-debugging-port=$CdpPort --remote-debugging-address=127.0.0.1", block)

    def test_cdp_helper_is_bounded_and_owned(self):
        text = (BASE / 'native-cdp.ps1').read_text()
        self.assertIn("[ValidateSet('update_status','update_check','update_download','update_install_summary','update_install_confirm')][string]$Command", text)
        for bound in ('$request.Timeout=5000', '$request.ReadWriteTimeout=5000', "5000 'Debug socket connect'", "5000 'Debug socket send'",
                      "Await $receive $left 'Debug socket reply'", '$TimeoutMs -lt 1000 -or $TimeoutMs -gt 60000', '$cancel.CancelAfter($TimeoutMs+15000)'):
            self.assertIn(bound, text)
        for rule in ("throw 'The debug port does not belong to exactly one running owned app'", "throw 'The debug port listens beyond 127.0.0.1'",
                     "throw 'The debug port listener does not descend from the owned app'", "throw 'The page debugger address is not on the owned port'",
                     "'http://127.0.0.1:'+$Port+'/json/list'"):
            self.assertIn(rule, text)
        for verb in ('Start-Process', 'Stop-Process', 'Remove-Item', 'Set-Content', 'Input.dispatch', 'quit_prepared', 'quit_app', '.Kill('):
            self.assertNotIn(verb, text)
        self.assertRegex(text, r'finally \{\s+\$cancel\.Cancel\(\)\s+\$socket\.Abort\(\)')
        stopped = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'assert-stopped')
        self.assertIn("throw ('An owned debug port is still listening; preserve and report: '", stopped)
        self.assertIn("throw 'An update runner or installer of the owned app is still running; preserve and report'", stopped)

    def test_prod_fingerprint_reads_the_running_app_and_the_protocol_command(self):
        text = (BASE / 'native-observe.ps1').read_text()
        block = text[text.index('# fingerprint: prod channel identity only, read-only.'):]
        self.assertIn("[string]::Equals($image,$_,[StringComparison]::OrdinalIgnoreCase)", block)
        self.assertIn("@{pid=$_.Id;path=$_.Path;startedUtc=$_.StartTime.ToUniversalTime().ToString('o')}", block)
        self.assertIn("$protocolKey='HKCU:\\Software\\Classes\\devbox\\shell\\open\\command'", block)
        self.assertIn('protocolCommand=$protocolCommand;', block)
        self.assertIn('processes=$processes;', block)
        self.assertIn("$_+'\\Devbox.exe'", block)
        # One row per install folder: the registry's quoted InstallLocation and the plain default folder are the same folder.
        trim = block.index("$root=([string]$dir).Trim().Trim('\"').TrimEnd('\\')")
        unique = block.index("if ($root -and -not @($installs | Where-Object { [string]::Equals($_,$root,[StringComparison]::OrdinalIgnoreCase) }).Count) { $installs+=$root }")
        self.assertLess(trim, unique)
        self.assertLess(unique, block.index('foreach ($dir in $installs) { $files+= @{root=$dir;'))
        self.assertNotIn('Select-Object -Unique', block)
        self.assertFalse(any(verb in block for verb in ('Remove-', 'Set-', 'New-Item', 'Stop-', 'Start-', '.Kill(', 'Add-Type')))  # read-only

    def test_update_install_target_is_guarded(self):
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        self.assertIn("$nsisKey='HKCU:\\Software\\github\\Devbox Accept'", lifecycle)
        self.assertIn('$defaultInstall="$local\\Devbox Accept"', lifecycle)
        memory = lifecycle[lifecycle.index('function Test-InstallMemory {'):lifecycle.index('function Remove-OwnedNsisKey {')]
        self.assertIn("$value=$key.GetValue('')", memory)  # the (default) value, as every earlier run recorded it
        self.assertIn("[string]::Equals($value.TrimEnd('\\'),$install.TrimEnd('\\'),[StringComparison]::OrdinalIgnoreCase)", memory)
        block = lifecycle[lifecycle.index("if ($Action -like 'update-*') {"):lifecycle.index("$exe=Check-Exe $native")]
        begin = block[block.index("if ($Action -eq 'update-begin')"):block.index("if (-not $native.update) {throw 'No update was begun in this run'}")]
        recorded = begin.index('Add-Member -NotePropertyName update ')
        self.assertLess(begin.index("if (-not (Test-InstallMemory)) {throw"), recorded)  # before the update is even recorded as begun
        self.assertLess(begin.index("if (Test-Path -LiteralPath $defaultInstall) {throw"), recorded)
        adopt = block[block.index("if ($Action -eq 'update-adopt')"):]
        saved = adopt.index('Save-Native $native')
        self.assertLess(saved, adopt.index("if ($row.defaultInstallPresent) {throw"))  # the relaunched app is recorded first, so it can be stopped
        self.assertLess(adopt.index("if ($row.defaultInstallPresent) {throw"), adopt.index('$row | ConvertTo-Json'))
        stopped = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'assert-stopped')
        self.assertIn("if (Test-Path -LiteralPath $defaultInstall) {throw", stopped)
        launch = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'launch')
        tie = launch.index("throw 'The update fixture installer is not the staged candidate installer'")
        self.assertLess(launch.index("$candidate=Check-Stage (Join-Path $stageRoot 'candidate')"), tie)
        self.assertLess(tie, launch.index('$env:DEVBOX_UPDATE_FIXTURE=$UpdateFixture'))
        uninstall = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'uninstall')
        self.assertLess(uninstall.index("throw 'Unexpected foreign file name'"), uninstall.index("Start-Process -FilePath $uninstall -ArgumentList '/S' -PassThru"))
        self.assertLess(uninstall.index("throw 'Foreign file plan belongs to another run'"), uninstall.index("Start-Process -FilePath $uninstall"))

    def test_a_self_check_that_does_not_end_is_stopped_on_its_own_handle(self):
        launcher = (BASE / 'process-launch.ps1').read_text()
        self.assertIn('else if(state==0x102) { code=(stopLate&&TerminateProcess(info.process,1)&&WaitForSingleObject(info.process,10000)==0)?-2:-1; }', launcher)
        run = launcher[launcher.index('public static long[] Run('):launcher.index('public static long[] Handover(')]
        self.assertIn('return Launch(executable,arguments,stdout,stderr,wait,true);', run)  # the self-check still stops a late run
        self.assertIn('stoppedOnTimeout=($row[2] -eq -2)', launcher)
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        self.assertEqual(lifecycle.count('stoppedOnTimeout=$self.stoppedOnTimeout'), 2)
        self.assertEqual(lifecycle.count("{'NOT stopped: retain and report'}"), 2)

    def test_readme_names_the_recovery_after_an_update(self):
        text = harness_readme()
        section = text[text.index('## 5. If a run is interrupted'):text.index('## 6. ')]
        order = [section.index("-Action 'update-adopt'"), section.index("-Action 'stop-owned'"), section.index("-Action 'assert-stopped'"),
                 section.index("-Action 'uninstall'")]
        self.assertEqual(order, sorted(order))
        self.assertIn("-WaitSeconds '600'", section)

    def test_update_actions_never_stop_a_process(self):
        lifecycle = (BASE / 'native-lifecycle.ps1').read_text()
        block = lifecycle[lifecycle.index("if ($Action -like 'update-*') {"):lifecycle.index("$exe=Check-Exe $native")]
        self.assertNotIn('Stop-Process', block)
        self.assertNotIn('Remove-Item', block)
        self.assertIn("throw 'The update runner or installer is still running; nothing is adopted; retain and report'", block)
        self.assertLess(block.index("if ($Action -eq 'update-begin')"), block.index("if ($Action -eq 'update-observe')"))
        self.assertIn("if ($apps.Count -ne 1) {throw 'Exactly one running owned app with a debug port and the update fixture is required'}", block)
        self.assertEqual(block.count('Save-Native $native'), 2)  # begin and adopt; observe writes nothing

    def test_uninstall_reads_the_foreign_files_before_the_owned_removal(self):
        block = test_s7_harness.NativeScripts.block(test_s7_harness.NativeScripts('test_uninstall_poll_before_throw'), 'uninstall')
        read, removal = block.index('$foreignFirst=Foreign-Rows'), block.index('Remove-Item -LiteralPath $owned -Recurse -Force')
        self.assertLess(block.index("throw 'Uninstaller left installed executable; preserve and report'"), read)
        self.assertLess(read, removal)
        # The read waits (read-only, bounded) for the uninstaller's own end, and is taken twice.
        wait = block.index('while (((Test-Path -LiteralPath $uninstall) -or (Test-Path -LiteralPath $foreignKey)) -and [DateTime]::UtcNow -lt $deadline)')
        self.assertLess(block.index("$foreignKey='HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Devbox Accept'"), wait)
        self.assertLess(wait, block.index('$foreignEnded=-not'))
        self.assertLess(block.index('$foreignEnded=-not'), read)
        self.assertLess(read, block.index('Start-Sleep -Milliseconds 1000'))
        self.assertLess(block.index('Start-Sleep -Milliseconds 1000'), block.index('$foreignRows=Foreign-Rows'))
        for name in ('foreignAfterUninstall', 'foreignUninstallerEnded', 'foreignStable', 'foreignWaitMs'):
            self.assertIn('Add-Member -NotePropertyName ' + name + ' ', block)
        first_removal = block.index('foreach ($row in $foreignRows) { if ($row.exists) { Remove-Item')
        self.assertLess(block.index('Add-Member -NotePropertyName foreignStable '), first_removal)  # recorded before anything is removed
        pattern = re.search(r"\(\$prefix\+'([^']+)'\)\) \{throw 'Unexpected foreign file name'\}", block).group(1)
        token = 'owned-0123456789ab'
        for kind in foreign_files.SETS:
            for name, _ in foreign_files.plan(token, kind):
                self.assertRegex(name, '^' + re.escape(foreign_files.prefix(token)) + pattern, name)
            self.assertRegex(foreign_files.directory_name(token, kind), '^' + re.escape(foreign_files.prefix(token)) + '[a-z0-9]+$')
        for bad in ('s7-foreign-%s-../x.txt' % token, 's7-foreign-%s-a/b/c.txt' % token, 'Devbox.exe', 's7-foreign-owned-ffffffffffff-u1.txt'):
            self.assertNotRegex(bad, '^' + re.escape(foreign_files.prefix(token)) + pattern)
