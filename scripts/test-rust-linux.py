"""Run Linux regressions with a separate process for each desktop fixture.

Linux Local is intentionally bound to one database for the process lifetime.
Use dbus-run-session -- xvfb-run -a python3 scripts/test-rust-linux.py.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def cargo(*args, capture=False):
    result = subprocess.run(["cargo", *args], cwd=ROOT / "rust",
                            text=True, stdout=subprocess.PIPE if capture else None)
    if capture and result.returncode:
        for line in result.stdout.splitlines():
            message = json.loads(line)
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered", ""), file=sys.stderr)
    result.check_returncode()
    return result


def main():
    if sys.platform != "linux":
        raise SystemExit("This runner requires a Linux graphical test session")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop-only", action="store_true")
    parser.add_argument("--binary", type=Path, help="run an already built desktop test binary")
    parser.add_argument("--filter", action="append", default=[])
    options = parser.parse_args()
    os.umask(0o077)
    if not options.binary:
        cargo("build", "--locked", "-j1", "-p", "study-webview-linux", "--features", "gtk-helper")
    if not options.desktop_only and not options.binary:
        with tempfile.TemporaryDirectory(prefix="study-linux-shared-") as work:
            runner = Path(work) / "runner"
            runner.write_text('#!/bin/sh\nset -eu\ncd "$(dirname "$0")"\nexec "$@"\n')
            runner.chmod(0o700)
            key = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"
            previous = os.environ.get(key)
            os.environ[key] = str(runner)
            try:
                cargo("test", "--locked", "-j1", "--workspace", "--exclude", "study-task-desktop",
                      "--", "--test-threads=1")
                cargo("test", "--locked", "-j1", "-p", "study-webview-linux",
                      "--features", "gtk-helper", "--test", "loopback")
            finally:
                if previous is None:
                    del os.environ[key]
                else:
                    os.environ[key] = previous
    if options.binary:
        binary = str(options.binary.resolve())
    else:
        build = cargo("test", "--locked", "-j1", "-p", "study-task-desktop", "--lib",
                      "--no-run", "--message-format=json", capture=True)
        binaries = [message["executable"] for line in build.stdout.splitlines()
                    if (message := json.loads(line)).get("reason") == "compiler-artifact"
                    and message.get("executable") and message.get("profile", {}).get("test")]
        if len(binaries) != 1:
            raise SystemExit("Expected one desktop test binary")
        binary = binaries[0]
    listed = subprocess.check_output([binary, "--list", "--format=terse"], text=True)
    tests = [line.removesuffix(": test") for line in listed.splitlines() if line.endswith(": test")]
    if options.filter:
        tests = [name for name in tests if any(term in name for term in options.filter)]
    if not tests:
        raise SystemExit("No desktop tests discovered")
    failures = []
    with tempfile.TemporaryDirectory(prefix="study-linux-regression-") as work:
        for name in tests:
            completed = subprocess.run([binary, "--exact", name, "--include-ignored", "--test-threads=1"],
                                       cwd=work, text=True, capture_output=True, timeout=120)
            if completed.returncode:
                failures.append(name)
                print(completed.stdout, completed.stderr, flush=True)
            else:
                print("PASS " + name, flush=True)
    print(json.dumps(dict(desktop_passed=len(tests) - len(failures), desktop_failed=failures,
                          process_isolated=True, explicitly_included_ignored=True)), flush=True)
    return bool(failures)


if __name__ == "__main__":
    raise SystemExit(main())
