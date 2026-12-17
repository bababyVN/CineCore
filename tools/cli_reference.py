"""Generate a browsable command reference from a compiled CineCore CLI."""

import argparse
import re
import subprocess
from pathlib import Path


def render(binary):
    def read(*args):
        text = subprocess.check_output(
            [str(binary), *args], encoding="utf-8", timeout=20
        )
        return text.replace("cinecore.exe", "cinecore").rstrip()

    version = read("--version")
    commands = re.findall(r"^  ([\w-]+)\s+([^\n]*)", read("--help"), re.MULTILINE)
    commands = sorted((name, summary) for name, summary in commands if name != "help")
    if not commands:
        raise ValueError("No commands in the help output")
    lines = [
        f"# CineCore CLI {version.split()[-1]}",
        "",
        f"The {len(commands)} commands below come from `cinecore --help`. Use `cinecore <command> --help` for defaults and allowed values.",
        "",
        "Regenerate from the repository root after a release build with `python tools/cli_reference.py target/release/cinecore.exe`.",
        "",
    ]
    for name, summary in commands:
        help_text = read(name, "--help")
        usage = re.search(r"^Usage: (.*)$", help_text, re.MULTILINE).group(1)
        flags = re.findall(r"^ +(?:-\w, )?(--[\w-]+)", help_text, re.MULTILINE)
        opts = [f"`{flag}`" for flag in flags if flag != "--help"]
        lines += [f"## {name}", "", summary.rstrip(".") + ".", "", f"`{usage}`", ""]
        if opts:
            lines += [" · ".join(opts), ""]
    return "\n".join(lines)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("--check", action="store_true")
    args = p.parse_args()
    target = Path(__file__).resolve().parents[1] / "docs" / "CLI.md"
    markdown = render(args.binary.resolve(strict=True))
    if args.check:
        if target.read_text(encoding="utf-8") != markdown:
            raise SystemExit(
                "CLI reference is stale. Regenerate with tools/cli_reference.py"
            )
    else:
        target.parent.mkdir(exist_ok=True)
        target.write_text(markdown, encoding="utf-8", newline="\n")
    print(f"Verified {markdown.count(chr(10) + '## ')} commands")
