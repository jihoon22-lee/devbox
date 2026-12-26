# Unseen examples for PR16

Generated with Python 3.14.4 in isolated mode and integer seed 71824613.
Run `python3 -I make.py 71824613` with the supplied input directory in place.
The script reads the supplied lists and screen models, writes UTF-8 data here and checks its counts and references.
The examples use invented dialogue, titles and tasks. Only the supplied file inventories and exclusion pairs describe real paths.

## Terminal screens

The 360 JSON lines cover 168 Codex, 84 Antigravity, 48 Claude, 30 OpenCode and 30 pi screens.
Each tool splits evenly between waiting and ordinary input. Each of the 44 supplied families contributes six screens.
The four additional groups each contain 12 waiting and 12 ordinary screens. They place a previous decision line
above the input box or in scrollback, capture an incomplete redraw, or use a 40- or 60-column terminal.
Each width has six screens of each answer in the narrow group.
A visible Codex composer has rules in half the examples of its group and blank lines in the other half.
The 112 visible Codex composers split 56 and 56. The remaining 56 Codex screens have no composer.

Screen models came from the supplied Codex 0.164.0, 0.166.0 and 0.177.3, Antigravity 1.5.17 and 1.5.29,
Claude Code 2.1.308, OpenCode 1.19.3 and pi 1.3.0 fixtures. These are synthetic reconstructions.
The version identifies the layout model. Current Codex composers can accompany a dialog based on an earlier fixture.
The foreground control determines the answer. An open selector, special editor or pending queue diverts input.
An old selection line in a reply or scrollback has no effect on a restored ordinary field.

## Window titles

Twenty pairs of Linux and mounted Windows roots give 40 profiles. Each pair has 16 context titles and six
additional kinds for a total of 440 titles. Of these, 230 identify one profile and 210 have no single local match.
The local prompts split equally by spacing after the colon. Editor labels split equally between WSL and SSH.
Local titles mentioning another host cover copy commands, mail, documentation, commits and packages.
The ambiguity file keeps 20 adjacent local and remote pairs with identical titles and machine details.
Only the local member of each pair has a profile as its answer.

## File searches

The old catalog supplies 2247 paths. The new catalog groups all 4108 supplied base paths
by directory with up to eight filenames per row. A dot represents the root.
Each catalog contributes 250 queries per kind. The four kinds take word initials, a contiguous fragment,
a stem missing one letter, or ordered letters with gaps from the stem. Each answer is its source path.
All 2,000 queries are distinct ignoring case. Exclusions apply to a query together with its path.
The supplied exclusion file is copied byte for byte.

## Task flows

The 60 single-task sequences have two to six steps. Fifteen resend the same message after a new conversation,
15 include a stopped turn and 30 cover other sequences. The first report, folder ownership and sampling each
split 30 to 30. Completed turns should each yield one notification before the next completion.
A turn stopped with Esc should yield none.
The generator names the input folder it had on the PC that made the sets. The regression tests read only the files kept here.
