"""Close, review and cleanup acceptance cases for owned tasks."""
import daemon_case_helpers
import json
from agents_live import SHELL_ECHO, shell_ready
from common import redact_text, require_lock, trust_context
from daemon_case_helpers import error_code, error_code_of, git_owned, submodule_message
from fixture import P_CL_CLEAN_TOML, P_CL_FAILING_TOML, P_CL_TOML
from pathlib import Path


class CloseRows:
    def wait_closed(self, agent_id, timeout=60):
        deadline = self.clock.monotonic() + timeout
        while True:
            task = self.rpc('agents.get', {'id': agent_id})
            if task.get('state') == 'closed' or self.clock.monotonic() >= deadline:
                return task
            self.clock.sleep(0.5)

    def candidates(self, project_id):
        return self.rpc('agents.cleanup_candidates', {'projectId': project_id})

    def clean(self, project_id, worktrees, branches, row):
        """agents.cleanup as the app's AgentCleanup (AgentCleanup.tsx:53-84): the cleanup preview with the selected folders
        (only when there is one), a fresh candidates read that must still list the whole selection, then the cleanup of
        exactly it. A changed list removes nothing (the app asks the user to select again)."""
        try:
            if worktrees:
                self.ensure(row, trust_context(project_id, 'cleanup', worktrees=worktrees))
            fresh = self.candidates(project_id)
            if any(w not in (fresh.get('worktrees') or []) for w in worktrees) or any(b not in (fresh.get('branches') or []) for b in branches):
                return {'cleanup': 'changed', 'candidates': fresh}
            self.rpc('agents.cleanup', {'projectId': project_id, 'worktrees': worktrees, 'branches': branches})
            return {'cleanup': 'accepted'}
        except Exception as error:
            return {'cleanup': 'refused', 'code': error_code(error), 'error': redact_text(str(error), 300)}

    @staticmethod
    def kept_output(task):
        tree = Path(task['worktreePath'])
        output = tree / 's7-teardown.txt'
        return (not tree.is_symlink() and not output.is_symlink() and output.is_file()
                and output.stat().st_size == 3 and output.read_bytes() == b's7\n')

    def discard_with_output(self, project, project_id, task, row):
        """Only confirm a second time for the expected side effect in the owned CL1 fixture."""
        first = self.discard(task['id'], project_id, row)
        before = {'discard': first, 'retained': False}
        result = {'discard': first, 'beforeRetry': before}
        if first.get('code') != 'agents.state_changed':
            return result
        current = self.rpc('agents.get', {'id': task['id']})
        gone = self.gone(project, task)
        before['retained'] = (current.get('state') == 'review' and current.get('toolExited') is True
                              and all(current.get(k) == task[k] for k in ('id', 'worktreePath', 'branch'))
                              and not any(gone.values()) and self.kept_output(task))
        if before['retained']:
            result['discard'] = self.discard(task['id'], project_id, row, unchanged_head=first['check']['headOid'])
        return result

    def cl1(self):
        """CL1 on the product's three designed paths (plan row CL1, 10-s7-s8-release.md:1041; Ruling 84, round 2 item 7).

        (a) A task with one commit, agents.review and the squash merge: the automatic cleanup (cleanup_after_close) runs
        the passing teardown, which writes s7-teardown.txt. The task closes but the file, folder and branch survive.
        (d) A discard of a task whose passing teardown writes the file: agents.state_changed, retained, then confirmed again and closed as
        discarded, folder and branch gone. (c) The (a) merge with P_CL_FAILING_TOML: closed, cleanupError
        agents.teardown_failed, listed in agents.cleanup_candidates. (b) With P_CL_CLEAN_TOML committed, the cleanup
        preview of exactly (c)'s candidate folder and agents.cleanup of exactly it and its branch, as Settings -> Agents
        does: folder and branch gone. Record only (S7-13 Fix D; actions.rs:402-540; P-OBS-1): a discard with the failing
        teardown is refused with agents.teardown_failed and the task stays open; its state 10 s later; then, with the
        passing teardown, the same task is discarded again so nothing stays open. A row error never leaves the failing
        teardown committed."""
        require_lock()
        m = self.load()
        project = Path(m['projectPaths']['P-CL'])
        project_id = self.project('P-CL')
        row = {'trust': []}  # one preview per action, right before it (fix round 1 item 5)
        # (a): the automatic cleanup after the squash merge, passing teardown.
        a = self.shell_task('CL1', 'P-CL', row)
        self.commit_file(a['worktreePath'], 's7-cl1-a.txt', 'CL1')
        row['a'] = {'id': a['id'], 'worktree': a['worktreePath'], 'branch': a.get('branch'), 'merge': self.squash_merge(a, project_id, row)}
        closed = self.wait_closed(a['id'])
        row['a'].update(state=closed.get('state'), closedHow=closed.get('closedHow'), cleanupError=closed.get('cleanupError'), **self.gone(project, a))
        # (d): discard, passing teardown.
        d = self.shell_task('CL1', 'P-CL', row)
        row['d'] = {'id': d['id'], 'worktree': d['worktreePath'], 'branch': d.get('branch'), **self.discard_with_output(project, project_id, d, row)}
        closed = self.wait_closed(d['id']) if 'task' in row['d']['discard'] else self.rpc('agents.get', {'id': d['id']})
        row['d'].update(state=closed.get('state'), closedHow=closed.get('closedHow'), cleanupError=closed.get('cleanupError'), **self.gone(project, d))
        try:
            self.commit_project_toml('P-CL', P_CL_FAILING_TOML)
            # (c): the same merge, failing teardown.
            c = self.shell_task('CL1', 'P-CL', row)
            self.commit_file(c['worktreePath'], 's7-cl1-c.txt', 'CL1')
            row['c'] = {'id': c['id'], 'worktree': c['worktreePath'], 'branch': c.get('branch'), 'merge': self.squash_merge(c, project_id, row)}
            closed = self.wait_closed(c['id'])
            row['c'].update(state=closed.get('state'), cleanupError=closed.get('cleanupError'), candidates=self.candidates(project_id))
            # Record only: a discard whose teardown fails.
            f = self.shell_task('CL1', 'P-CL', row)
            refused = self.discard(f['id'], project_id, row)
            self.clock.sleep(10)
            row['failingDiscard'] = {'id': f['id'], 'discard': refused, 'stateAfter10s': self.rpc('agents.get', {'id': f['id']}).get('state')}
        finally:
            self.commit_project_toml('P-CL', P_CL_TOML)
        if 'task' not in refused:  # still open: discard it again with the passing teardown
            confirmation = self.discard_with_output(project, project_id, f, row)
            again = confirmation['discard']
            after = self.wait_closed(f['id']) if 'task' in again else self.rpc('agents.get', {'id': f['id']})
            row['failingDiscard']['afterFix'] = {**confirmation, 'state': after.get('state'), 'closedHow': after.get('closedHow')}
        # (b): the manual cleanup of exactly (c)'s candidates.
        self.commit_project_toml('P-CL', P_CL_CLEAN_TOML)
        listed = self.candidates(project_id)
        trees = [w for w in listed.get('worktrees') or [] if w == c['worktreePath']]
        branches = [b for b in listed.get('branches') or [] if b == c['branch']]
        row['b'] = self.clean(project_id, trees, branches, row)
        row['b'].update(selected={'worktrees': trees, 'branches': branches}, **self.gone(project, c))
        row['a'].update(outputKept=self.kept_output(a), registered=self.worktree_listed(project, a['worktreePath']),
                        **self.gone(project, a))
        code = lambda value: (json.loads(value).get('code') if isinstance(value, str) and value.startswith('{') else None)
        ra, rb, rc, rd = row['a'], row['b'], row['c'], row['d']
        parts = {'a': (ra['state'] == 'closed' and ra['closedHow'] == 'merged' and 'error' not in ra['merge']
                       and code(ra['cleanupError']) == 'agents.worktree_dirty' and ra['outputKept']
                       and ra['registered'] and not ra['worktreeGone'] and not ra['branchGone']
                       and a['worktreePath'] not in (listed.get('worktrees') or [])
                       and a['branch'] not in (listed.get('branches') or [])),
                 'b': rb.get('cleanup') == 'accepted' and bool(trees) and bool(branches) and rb['worktreeGone'] and rb['branchGone'],
                 'c': (rc['state'] == 'closed' and code(rc['cleanupError']) == 'agents.teardown_failed'
                       and c['worktreePath'] in (rc['candidates'].get('worktrees') or [])),
                 'd': (rd['beforeRetry']['retained'] and 'task' in rd['discard'] and rd['state'] == 'closed'
                       and rd['closedHow'] == 'discarded' and rd['worktreeGone'] and rd['branchGone'])}
        row['parts'] = parts
        self.finish('CL1', 'PASS' if all(parts.values()) else 'FAIL', row, None if all(parts.values()) else 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))

    # --- CL2 --------------------------------------------------------------------------------------
    def cl2(self):
        require_lock()
        m = self.load()
        project = Path(m['projectPaths']['P-CL'])
        project_id = self.project('P-CL')
        self.commit_project_toml('P-CL', P_CL_FAILING_TOML)
        row = {'trust': []}  # one preview per action, right before it (fix round 1 item 5)
        task = self.shell_task('CL2', 'P-CL', row)  # waits for the prepared folder (fix round 1 item 6)
        tree = Path(task['worktreePath'])
        (tree / 's7-cl2.txt').write_text('s7 cl2\n')
        daemon_case_helpers.git_owned(tree, 'add', 's7-cl2.txt')
        daemon_case_helpers.git_owned(tree, 'commit', '-qm', 's7 cl')
        self.rpc('agents.review', {'id': task['id']})
        # The app's merge (useReviewAction.ts:65-75): the preview with the task id, then agents.changes, then the merge.
        self.ensure(row, trust_context(project_id, 'merge', agent_id=task['id']))
        changes = self.rpc('agents.changes', {'id': task['id']})
        expect = {'headOid': changes['headOid'], 'baseOid': changes['baseOid']}
        try:
            merged = self.rpc('agents.merge', {'id': task['id'], 'strategy': 'squash', 'message': None, 'expect': expect})
            row['merge'] = {'state': merged.get('state'), 'cleanupError': merged.get('cleanupError')}
        except Exception as error:
            row['merge'] = {'error': str(error)[:400], 'code': error_code(error)}
        closed = self.wait_closed(task['id'])
        listed = self.candidates(project_id)
        branch = task.get('branch', '')
        row['a'] = {'candidates': listed, 'state': closed.get('state'), 'cleanupError': closed.get('cleanupError')}
        off = listed.get('offBase') or []
        self.commit_project_toml('P-CL', P_CL_CLEAN_TOML)
        listed = self.candidates(project_id)
        trees = [w for w in listed.get('worktrees') or [] if w == str(tree)]
        branches = [b for b in listed.get('branches') or [] if b == branch]
        row['b'] = self.clean(project_id, trees, branches, row)
        row['b'].update(worktreeGone=not tree.exists(), branchGone=not self.branch_listed(project, 'agent/' + branch.split('/')[-1]))
        code = lambda value: (json.loads(value).get('code') if isinstance(value, str) and value.startswith('{') else None)
        parts = {'a': str(tree) in off and branch in off,
                 'b': (bool(trees) and bool(branches) and row['b'].get('cleanup') == 'accepted'
                       and row['b']['worktreeGone'] and row['b']['branchGone']),
                 'c': code(row['a']['cleanupError']) == 'agents.teardown_failed'}
        row['parts'] = parts
        self.finish('CL2', 'PASS' if all(parts.values()) else 'FAIL', row, None if all(parts.values()) else 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))

    # --- CL3 --------------------------------------------------------------------------------------
    def cl3(self):
        """CL3 requires positive identification of the initialized submodule and keeps the worktree for
        the cleanup refusal. The product also refuses to discard this worktree.

        The prepared folder gets `submodule update --init` and one commit; agents.discard_check is recorded while the task
        is open (c). agents.review and the squash merge follow: the automatic cleanup must be refused with
        agents.worktree_has_submodules (that cleanupError is recorded) and the folder must be listed under `submodules`.
        (a) agents.cleanup of that folder is refused the same way, its detail path is the folder, and the message holds
        the exact command. The daemon's error is {code, detail: {path}}; the message is the app's rendering of it,
        mirrored by submodule_message(). (b) Only a folder that exists and that `git -C P-SUB worktree list` lists gets the
        typed command; after it the folder must be unlisted and gone. The dialog half stays NOT_RUN (CL3.ui)."""
        require_lock()
        m = self.load()
        project = Path(m['projectPaths']['P-SUB'])
        source = Path(m['projectPaths']['sub-src'])
        daemon_case_helpers.git_owned(project, '-c', 'protocol.file.allow=always', 'submodule', 'add', str(source), 'sub')
        daemon_case_helpers.git_owned(project, 'commit', '-qm', 's7 cl3 submodule')
        project_id = self.project('P-SUB')
        row = {'trust': []}
        # Fix round 1 item 6: run 1's exit 128 was a git call on a folder the product had not made yet (`preparing`).
        task = self.shell_task('CL3', 'P-SUB', row)
        tree = task['worktreePath']
        daemon_case_helpers.git_owned(tree, '-c', 'protocol.file.allow=always', 'submodule', 'update', '--init')
        self.commit_file(tree, 's7-cl3.txt', 'CL3')
        row.update(task=task['id'], worktree=tree, discardCheck=self.rpc('agents.discard_check', {'id': task['id']}))
        check = row['discardCheck']
        if check.get('hasSubmodules') is not True or check.get('submodules') != 'present':
            row['parts'] = {'c': False}
            self.finish('CL3', 'FAIL', row, 'Discard check did not identify the initialized submodule')
            return
        row['merge'] = self.squash_merge(task, project_id, row)
        closed = self.wait_closed(task['id'])
        row['closed'] = {'state': closed.get('state'), 'cleanupError': closed.get('cleanupError')}
        listed = self.candidates(project_id)
        row['candidates'] = listed
        held = [w for w in listed.get('submodules') or [] if w == tree]
        # No cleanup preview here: the folder is in `submodules`, never in the app's selection (AgentCleanup.tsx:48-52),
        # and the daemon's cleanup preview refuses a folder outside `worktrees` (trust.rs:35-49). P-SUB has no
        # .devbox/devbox.toml, so there is nothing to approve.
        row['cleanupPreview'] = 'not sent: the held folder is a submodules candidate, outside the app selection'
        refusal = None
        if not held:
            row['cleanup'] = 'not sent: the folder is not listed under submodules'
        else:
            try:
                self.rpc('agents.cleanup', {'projectId': project_id, 'worktrees': held, 'branches': []})
                row['cleanup'] = 'accepted'
            except Exception as error:
                refusal = getattr(error, 'error', None) or {}
                # The domain error is {"code", "detail": {"path"}} (crates/agents/src/teardown_submodule_tests.rs:120-125).
                detail = refusal.get('detail') if isinstance(refusal, dict) else None
                row['cleanup'] = {'code': error_code(error), 'error': refusal,
                                  'appMessage': submodule_message((detail or {}).get('path') if isinstance(detail, dict) else None)}
        path = (((refusal or {}).get('detail') or {}) if isinstance(refusal, dict) else {}).get('path')
        command = "git worktree remove --force '%s'" % tree
        message = row['cleanup'].get('appMessage') if isinstance(row['cleanup'], dict) else None
        code = lambda value: (json.loads(value).get('code') if isinstance(value, str) and value.startswith('{') else None)
        parts = {'a': (code(row['closed']['cleanupError']) == 'agents.worktree_has_submodules' and bool(held)
                       and error_code_of(refusal) == 'agents.worktree_has_submodules' and path == tree and command in (message or ''))}
        # (b): the folder must be there, and listed, before anything is typed.
        before = {'folderExists': Path(tree).exists(), 'listed': self.worktree_listed(project, tree)}
        if not parts['a'] or not all(before.values()):
            row['shell'] = {'before': before, 'typed': False, 'why': 'cleanup refusal and a listed, existing folder are required before typing'}
        else:
            terminal = self.rpc('terminal.create', {'projectId': project_id, 'cwd': str(project), 'title': 's7-cl3'})
            tid = terminal['id']
            try:
                self.pane.begin('CL3')
                # 1.0.1 (D2): type only once the new shell has drawn its prompt and rests (bounded), so the text is not
                # echoed ahead of the prompt; then Enter only once the shell shows the command as its last line (rule (i)).
                previous, deadline = None, self.clock.monotonic() + SHELL_ECHO
                while True:
                    lines = self.pane.capture(tid)
                    ready = self.clock.monotonic() < deadline and shell_ready(previous, lines)
                    if ready or self.clock.monotonic() >= deadline:
                        break
                    previous = lines
                    self.clock.sleep(0.2)
                if not ready:
                    row['shell'] = {'before': before, 'typed': False, 'why': 'the shell did not settle before the deadline'}
                else:
                    self.pane.type_text(tid, command, cl3_folder=tree)
                    echoed, deadline = False, self.clock.monotonic() + SHELL_ECHO
                    while True:
                        self.pane.capture(tid)
                        echoed = self.pane.enter_allowed(tid, 'command')
                        if echoed or self.clock.monotonic() >= deadline:
                            break
                        self.clock.sleep(0.2)
                    if echoed:
                        self.pane.key(tid, 'Enter', 'command')
                        deadline = self.clock.monotonic() + 30
                        while (self.worktree_listed(project, tree) or Path(tree).exists()) and self.clock.monotonic() < deadline:
                            self.clock.sleep(0.5)
                    row['shell'] = {'before': before, 'typed': True, 'echoed': echoed, 'listedAfter': self.worktree_listed(project, tree),
                                    'folderExists': Path(tree).exists()}
                    if not echoed:
                        row['shell']['why'] = 'the shell did not show the typed command as its last line; no Enter was sent'
            finally:
                self.rpc('terminal.close', {'id': tid})
        parts['b'] = (all(before.values()) and row['shell'].get('echoed') is True
                      and row['shell'].get('listedAfter') is False and row['shell'].get('folderExists') is False)
        parts['c'] = True  # verified before the merge
        row['parts'] = parts
        if not all(parts.values()):
            self.finish('CL3', 'FAIL', row, 'Failed parts: ' + ','.join(k for k, v in parts.items() if not v))
        else:
            self.finish('CL3', 'NOT_RUN', row, self._ui('CL3.ui'), partial=sorted(parts))
