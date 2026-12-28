"""Select the two Linux CLI test groups from Cargo's workspace targets."""
import argparse
import json
import shlex
import subprocess
import sys

PARTS = ("cli-a", "cli-b")


def commands():
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--offline", "--locked", "--format-version", "1"]
    ))
    cli, = (p for p in metadata["packages"] if p["name"] == "devbox-cli")
    tests = []
    missing = {"lib", "bin"}
    for target in cli["targets"]:
        kind = target["kind"]
        if kind == ["test"] and target["test"]:
            tests.append(target["name"])
        elif kind == ["lib"] and target["test"] and target["doctest"]:
            missing.discard("lib")
        elif kind == ["bin"] and target["test"]:
            missing.discard("bin")
        elif kind != ["custom-build"]:
            raise ValueError(f"Uncovered CLI target: {target['name']} {kind}")
    missing.update({"chat_reopen", "chat_tools", "lsp"} - set(tests))
    if missing:
        raise ValueError(f"Missing CLI targets: {sorted(missing)}")
    if len(set(tests)) != len(tests):
        raise ValueError("Duplicate CLI integration test name")

    tests.sort()
    # Alternate by name. If the two long journeys land together, exchange
    # chat_tools with its immediate predecessor to keep the groups balanced.
    tools = tests.index("chat_tools")
    if tools % 2 == tests.index("chat_reopen") % 2:
        tests[tools - 1], tests[tools] = tests[tools], tests[tools - 1]

    cargo = ["cargo", "test", "-p", "devbox-cli", "--locked", "--no-fail-fast"]
    groups = {}
    for index, part in enumerate(PARTS):
        names = tests[index::2]
        steps = []
        if "lsp" in names:
            steps.append(["cargo", "build", "-p", "devbox-lsp", "--locked", "--example", "fake_lsp"])
        units = ["--lib", "--bins"] if index == 0 else []
        steps.append(cargo + units + [arg for name in names for arg in ("--test", name)])
        if index == 1:
            # Cargo does not combine --doc with explicit target selectors.
            steps.append(cargo + ["--doc"])
        groups[part] = steps
    return groups


def run(steps):
    failure = 0
    for command in steps:
        print(shlex.join(command), flush=True)
        code = subprocess.run(command).returncode
        if code and command[1] == "build":
            return code
        failure = failure or code
    return failure


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("part", choices=PARTS)
    part = parser.parse_args().part
    sys.exit(run(commands()[part]))
