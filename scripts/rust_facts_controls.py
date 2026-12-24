#!/usr/bin/env python3
"""Ask independent tools to confirm what the Rust compiler facts say.

    rust_facts_controls.py [--bless] [--self-test] [--work DIR] rustc|codeql|prusti|miri|all

Each control has a table under tests/fixtures/rust-facts/controls/. Its
first columns are derived from the committed fact files by the libcpg test
`rustfacts::controls_tests`; this script derives the remaining columns
from a tool and requires them to equal the committed ones (`--bless`
writes them instead). Every row gets a class:

    agreement     the tool and the facts say the same
    explained     they differ for a stated reason that is not an error
    unsupported   the tool cannot answer for this row
    disagreement  they contradict each other: the control fails

rustc    reuses each copied or moved place; the borrow checker must
         reject the reuse of a moved place (E0382) and accept the other
codeql   compares the name of each exactly resolved call target with
         CodeQL's static call target
prusti   proves or refutes that the peers' authorization check holds at
         each deletion, and that negating a guard is refuted
miri     runs the cancellation fixture under Miri, which also checks it
         for undefined behaviour, and compares what each cancellation
         dropped with what the facts say

`--self-test` shows that a control can fail. It plants one wrong fact in
a copy of the table (a copy called a move) and requires the tool to
contradict it; the committed table is not touched.

A tool that is not installed is reported as SKIPPED. Exit status: 0 when
every control that ran agrees with its table, 1 otherwise.
"""
import csv
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIXTURES = os.path.join(ROOT, "tests", "fixtures", "rust-facts")
CONTROLS = os.path.join(FIXTURES, "controls")
# The closure parameter case: this Prusti version cannot encode closures.
PRUSTI_UNSUPPORTED = {"twentieth"}
PRUSTI_MUTANT = "fifth"


def read_table(name, libcpg_columns):
    """The header line and, per row, (libcpg columns, tool columns)."""
    lines = open(os.path.join(CONTROLS, name)).read().split("\n")
    header = lines[0]
    rows = []
    for line in lines[1:]:
        if line:
            cells = line.split("\t")
            rows.append((cells[:libcpg_columns], cells[libcpg_columns:]))
    return header, rows


# The wrong fact a self-test plants, per table: (row index, column, value).
PLANTED = {}
# Class counts of the last table settled, for the self-test to read.
LAST_CLASSES = {}


def plant(name, rows):
    """`rows` with the self-test's wrong fact for table `name`, if any."""
    if name not in PLANTED:
        return rows
    select, column, value = PLANTED[name]
    index = next(i for i, (libcpg, _) in enumerate(rows) if select(libcpg))
    libcpg = list(rows[index][0])
    libcpg[column] = value(libcpg[column])
    return rows[:index] + [(libcpg, rows[index][1])] + rows[index + 1:]


def settle(name, header, rows, tool_columns, bless):
    """Compare the tool's columns with the committed ones, or write them."""
    failed = False
    classes = LAST_CLASSES
    classes.clear()
    for (libcpg, committed), tool in zip(rows, tool_columns):
        classes[tool[-1].split(":")[0]] = classes.get(tool[-1].split(":")[0], 0) + 1
        if not bless and committed != tool:
            print(f"{name}: {' '.join(libcpg)}: table says {committed}, tool says {tool}")
            failed = True
    if bless:
        with open(os.path.join(CONTROLS, name), "w") as table:
            table.write(header + "\n")
            for (libcpg, _), tool in zip(rows, tool_columns):
                table.write("\t".join(libcpg + tool) + "\n")
    summary = ", ".join(f"{count} {name}" for name, count in sorted(classes.items()))
    print(f"{name}: {len(rows)} rows: {summary}")
    if classes.get("disagreement"):
        failed = True
    return failed


def run(command, **options):
    return subprocess.run(command, capture_output=True, text=True, **options)


def control_rustc(work, bless):
    if not shutil.which("rustc"):
        print("rustc: SKIPPED (rustc is not installed)")
        return False
    header, rows = read_table("rustc-transfers.tsv", 6)
    rows = plant("rustc-transfers.tsv", rows)
    source = open(os.path.join(FIXTURES, "place_use.rs"), "rb").read()
    tool = []
    for (start, end, _line, _column, expression, facts), _ in rows:
        start, end = int(start), int(end)
        assert source[start:end].decode() == expression
        # Take the place exactly as the source does, then use it again.
        probe = (
            source[:start]
            + f"{{ let probe_taken = {expression}; let _probe_again = &{expression}; probe_taken }}".encode()
            + source[end:]
        )
        path = os.path.join(work, "transfer_probe.rs")
        open(path, "wb").write(probe)
        result = run(
            ["rustc", "--edition=2021", "--crate-type=lib", "--emit=metadata", "-Awarnings",
             "--error-format=json", "-o", os.path.join(work, "transfer_probe.rmeta"), path]
        )
        codes = set()
        for line in result.stderr.split("\n"):
            if line.startswith("{"):
                message = json.loads(line)
                if message.get("level") == "error" and message.get("spans"):
                    codes.add((message.get("code") or {}).get("code") or "syntax")
        if not codes and result.returncode == 0:
            verdict = "copy"
        elif codes == {"E0382"}:
            verdict = "move"
        else:
            verdict = "unsupported"
        if verdict == "unsupported":
            reason = "unsupported: the place is a pattern binding, which a probe cannot replace"
        elif verdict == facts:
            reason = "agreement"
        else:
            reason = "disagreement"
        tool.append([verdict, reason])
    return settle("rustc-transfers.tsv", header, rows, tool, bless)


def control_codeql(work, bless):
    if not shutil.which("codeql"):
        print("codeql: SKIPPED (codeql is not installed)")
        return False
    header, rows = read_table("codeql-call-targets.tsv", 6)
    rows = plant("codeql-call-targets.tsv", rows)
    crate = os.path.join(work, "codeql-crate")
    database = os.path.join(work, "codeql-database")
    for stale in (crate, database):
        shutil.rmtree(stale, ignore_errors=True)
    os.makedirs(os.path.join(crate, "src"))
    shutil.copy(os.path.join(FIXTURES, "resolution.rs"), os.path.join(crate, "src", "lib.rs"))
    open(os.path.join(crate, "Cargo.toml"), "w").write(
        '[package]\nname = "resolution_fixture"\nversion = "0.0.0"\nedition = "2021"\n'
    )
    created = run(["codeql", "database", "create", database, "--language=rust",
                   f"--source-root={crate}"])
    if created.returncode != 0:
        print("codeql: database create failed\n" + created.stderr[-2000:])
        return True
    results = os.path.join(work, "call_targets.bqrs")
    query = os.path.join(CONTROLS, "codeql", "call_targets.ql")
    ran = run(["codeql", "query", "run", f"--database={database}", f"--output={results}", query])
    if ran.returncode != 0:
        print("codeql: SKIPPED (the query did not run; is the pinned codeql/rust-all pack "
              "installed? `codeql pack install` in tests/fixtures/rust-facts/controls/codeql)\n"
              + ran.stderr[-1500:])
        return False
    decoded = run(["codeql", "bqrs", "decode", "--format=csv", results])
    found = {}
    answers = [row for row in csv.reader(decoded.stdout.split("\n")[1:]) if row]
    for line, column, end_line, end_column, target in answers:
        # CodeQL's end column is the last character; the facts' is one past it.
        found[(int(line), int(column), int(end_line), int(end_column) + 1)] = target
    tool = []
    matched = set()
    for (line, column, end_line, end_column, kind, facts), _ in rows:
        key = (int(line), int(column), int(end_line), int(end_column))
        # The facts keep the parentheses of `(a + b)`; CodeQL does not.
        inner = (key[0], key[1] + 1, key[2], key[3] - 1)
        key = key if key in found else inner
        target = found.get(key, "<no-call>")
        matched.add(key)
        if facts == "<not-exact>" and target in ("<none>", "<no-call>"):
            reason = "agreement"
        elif facts.startswith("<"):
            reason = {
                "<not-exact>": "explained: the compiler names no single definition for a "
                               f"{kind} call; CodeQL names the declared method",
                "<elsewhere>": "explained: the definition is outside the file, where the "
                               "facts carry no name",
                "<closure>": "explained: the facts resolve the call to a closure, which "
                             "has no name",
            }[facts]
        elif target == facts:
            reason = "agreement"
        elif target in ("<none>", "<no-call>"):
            reason = "explained: CodeQL resolves no static target here"
        else:
            reason = "disagreement"
        tool.append([target, reason])
    print(f"codeql: {len(found)} calls reported by CodeQL, "
          f"{len(found) - len(matched & set(found))} of them without a fact row")
    return settle("codeql-call-targets.tsv", header, rows, tool, bless)


def prusti_harness(skip, negate):
    """The fixture with the peers' check asserted before every deletion."""
    lines = ["use prusti_contracts::*;", ""]
    function, has_user, receiver = None, False, None
    for line in open(os.path.join(FIXTURES, "authz.rs")).read().split("\n"):
        indent = re.match(r"\s*", line).group(0)
        signature = re.match(r"\s*(?:pub )?fn (\w+)\((.*)\)", line)
        if signature:
            function, parameters = signature.group(1), signature.group(2)
            has_user = bool(re.search(r"\buser: u32", parameters))
            receiver = "policy" if "policy: &Admin" in parameters else "self.policy"
            has_body = line.rstrip().endswith("{")
            if function == "authorize":
                # Pure, with a body the verifier does not see: no branch
                # is dead because of what the fixture happens to compute.
                lines.append(indent + "#[pure]")
                if has_body:
                    lines.append(indent + "#[trusted]")
            elif function in ("delete", "other") or function in skip:
                lines.append(indent + "#[trusted]")
            lines.append(line)
            if has_user and has_body and function != "authorize" and function not in skip:
                lines.append(indent + "    let caller_user = user;")
            continue
        if function == negate and line.lstrip().startswith("if ") and "authorize(" in line:
            line = line.replace("if ", "if !", 1)
        if re.match(r"\s*db\.delete\(", line) and function not in skip:
            # Without a `user` parameter the deletion must be unreachable.
            claim = f"{receiver}.authorize(caller_user)" if has_user else "false"
            lines.append(f"{indent}prusti_assert!({claim}); // CONTROL {function}")
        lines.append(line)
    lines.append("fn main() {}")
    return lines


def prusti_verdicts(work, name, skip, negate):
    """{function: proved|refuted}, or None when Prusti reports anything else."""
    lines = prusti_harness(skip, negate)
    path = os.path.join(work, name)
    open(path, "w").write("\n".join(lines) + "\n")
    result = run(["prusti-rustc", "--edition=2021", "-Awarnings", path],
                 env=dict(os.environ, PRUSTI_CHECK_OVERFLOWS="false"), cwd=work)
    log = result.stderr + result.stdout
    refuted, unexpected = set(), []
    for found in re.finditer(r"error: \[Prusti: ([a-z ]+)\] ([^\n]*)\n\s+--> [^:\n]+:(\d+):", log):
        control = re.search(r"// CONTROL (\w+)", lines[int(found.group(3)) - 1])
        if control and found.group(1) == "verification error":
            refuted.add(control.group(1))
        else:
            unexpected.append(f"line {found.group(3)}: [{found.group(1)}] {found.group(2)}")
    for line in log.split("\n"):
        if line.startswith("error") and "[Prusti:" not in line and "aborting due to" not in line:
            unexpected.append(line)
    if unexpected:
        print("prusti: unexpected output:\n  " + "\n  ".join(unexpected))
        return None
    verdicts = {}
    for line in lines:
        control = re.search(r"// CONTROL (\w+)", line)
        if control:
            verdicts[control.group(1)] = "refuted" if control.group(1) in refuted else "proved"
    return verdicts


def control_prusti(work, bless):
    if not shutil.which("prusti-rustc"):
        print("prusti: SKIPPED (prusti-rustc is not installed)")
        return False
    header, rows = read_table("prusti-authz.tsv", 2)
    rows = plant("prusti-authz.tsv", rows)
    verdicts = prusti_verdicts(work, "authz_harness.rs", PRUSTI_UNSUPPORTED, None)
    mutant = prusti_verdicts(work, "authz_mutant.rs", PRUSTI_UNSUPPORTED, PRUSTI_MUTANT)
    if verdicts is None or mutant is None:
        return True
    failed = False
    if verdicts.get(PRUSTI_MUTANT) != "proved" or mutant.get(PRUSTI_MUTANT) != "refuted":
        print(f"prusti: negating the guard of `{PRUSTI_MUTANT}` was not refuted")
        failed = True
    else:
        print(f"prusti: mutant: negating the guard of `{PRUSTI_MUTANT}` is refuted")
    classes = {
        ("not_reported", "proved"): "agreement",
        ("set_aside", "proved"): "agreement",
        ("kept", "refuted"): "agreement",
        ("kept", "proved"): "explained: libcpg keeps a finding whose guard it cannot compare",
        ("set_aside", "refuted"): "disagreement",
        ("not_reported", "refuted"): "disagreement",
    }
    tool = []
    for (function, libcpg), _ in rows:
        if function in PRUSTI_UNSUPPORTED:
            tool.append(["unsupported", "unsupported: this Prusti version cannot encode closures"])
        else:
            verdict = verdicts[function]
            tool.append([verdict, classes[(libcpg, verdict)]])
    return settle("prusti-authz.tsv", header, rows, tool, bless) or failed


def control_miri(work, bless):
    probe = run(["cargo", "+nightly", "miri", "--version"])
    if probe.returncode != 0:
        print("miri: SKIPPED (no `nightly` toolchain with the miri component)")
        return False
    header, rows = read_table("miri-cancellation.tsv", 2)
    rows = plant("miri-cancellation.tsv", rows)
    crate = os.path.join(work, "miri-crate")
    shutil.rmtree(crate, ignore_errors=True)
    os.makedirs(os.path.join(crate, "src"))
    shutil.copy(os.path.join(FIXTURES, "cancellation_runtime.rs"),
                os.path.join(crate, "src", "fixture.rs"))
    shutil.copy(os.path.join(CONTROLS, "cancellation_runtime_main.rs"),
                os.path.join(crate, "src", "main.rs"))
    open(os.path.join(crate, "Cargo.toml"), "w").write(
        '[package]\nname = "cancellation_runtime_control"\nversion = "0.0.0"\n'
        'edition = "2021"\n\n[workspace]\n'
    )
    result = run(["cargo", "+nightly", "miri", "run", "--offline", "--quiet"], cwd=crate,
                 env=dict(os.environ, RUSTFLAGS="-Awarnings"))
    masks = result.stdout.split()
    if result.returncode != 0 or len(masks) != len(rows):
        # Miri stops at undefined behaviour with a non-zero status.
        print("miri: the run failed\n" + result.stderr[-2000:])
        return True
    tool = [[mask, "agreement" if mask == libcpg[1] else "disagreement"]
            for (libcpg, _), mask in zip(rows, masks)]
    return settle("miri-cancellation.tsv", header, rows, tool, bless)


# What each self-test plants: the first row the tool can answer for gets
# the opposite fact.
SELF_TESTS = {
    "rustc": ("rustc-transfers.tsv",
              (lambda libcpg: libcpg[5] == "copy" and "." in libcpg[4], 5, lambda _: "move")),
    # An exactly resolved call is given another definition's name.
    "codeql": ("codeql-call-targets.tsv",
               (lambda libcpg: libcpg[5] == "double", 5, lambda _: "side")),
    # An unguarded deletion is claimed to have been set aside.
    "prusti": ("prusti-authz.tsv",
               (lambda libcpg: libcpg[0] == "sixth", 1, lambda _: "set_aside")),
    # A guard given up before the await is claimed to be dropped by it.
    "miri": ("miri-cancellation.tsv",
             (lambda libcpg: libcpg[0] == "first_await", 1, lambda _: "111")),
}


def self_test(name, control, work):
    """Plant a wrong fact; the control must report a disagreement."""
    if name not in SELF_TESTS:
        print(f"{name}: no self-test")
        return False
    table, planted = SELF_TESTS[name]
    PLANTED[table] = planted
    LAST_CLASSES.clear()
    try:
        failed = control(work, False)
    finally:
        del PLANTED[table]
    if not LAST_CLASSES:
        return False  # the tool was skipped
    if failed and LAST_CLASSES.get("disagreement") == 1:
        print(f"{name}: self-test: the planted wrong fact is reported as a disagreement")
        return False
    print(f"{name}: self-test FAILED: the planted wrong fact was not contradicted")
    return True


def main(arguments):
    bless = "--bless" in arguments
    testing = "--self-test" in arguments
    work = os.path.join(ROOT, "target", "verification", "rust-facts-controls")
    if "--work" in arguments:
        work = os.path.abspath(arguments[arguments.index("--work") + 1])
        del arguments[arguments.index("--work"):arguments.index("--work") + 2]
    arguments = [a for a in arguments if a not in ("--bless", "--self-test")]
    controls = {"rustc": control_rustc, "codeql": control_codeql, "prusti": control_prusti,
                "miri": control_miri}
    if len(arguments) != 1 or arguments[0] not in list(controls) + ["all"]:
        print(__doc__, file=sys.stderr)
        return 2
    os.makedirs(work, exist_ok=True)
    chosen = list(controls) if arguments[0] == "all" else arguments
    if testing:
        failed = [name for name in chosen if self_test(name, controls[name], work)]
    else:
        failed = [name for name in chosen if controls[name](work, bless)]
    if failed:
        print("FAILED: " + ", ".join(failed))
        return 1
    print("rust-facts controls: " + ("every self-test passed" if testing else "no disagreement"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
