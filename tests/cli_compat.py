"""Check every legacy subcommand and flag against an earlier CLI."""
import re
import sys
import subprocess


def help_text(binary, *args):
    return subprocess.check_output([binary, *args, "--help"], encoding="utf-8", timeout=20)


def compare(original, current):
    names = re.findall(r"^  ([\w-]+)\s", help_text(original), re.M)
    assert len(names) >= 61
    count = 0
    for name in names:
        if name == "help":
            continue
        flags = lambda binary: set(re.findall(r"(?m)^ +(?:-\w, )?(--[\w-]+)", help_text(binary, name)))
        old = flags(original)
        missing = old - flags(current)
        assert not missing, (name, missing)
        count += len(old - {"--help"})
    print(f"PASS {len(set(names) - {'help'})} commands, {count} legacy flags")


if __name__ == "__main__":
    compare(*sys.argv[1:])
