# Start with CineCore

This is for a first-time operator. You do not need editing knowledge, a footage library
or command-line experience.

## What you can provide

Start with an idea, a `.txt`/`.md`/`.srt` script, a `.wav`/`.mp3` narration, or a folder
of footage, images, music and SFX. A script-only project is valid. The agent will turn
it into a creative brief, list the shots it needs and ask permission before public source
search. If no voice exists, it will ask whether you want to record one or use a permitted
local voice. It will keep missing sources or rights as visible `REVIEW` items.

## First install

1. Install Python 3.11+, Rust/Cargo, Node.js and FFmpeg from official sources.
2. Open Claude, ChatGPT/Codex or Antigravity with local command access.
3. Paste [`BEGINNER_INSTALL_PROMPT.md`](BEGINNER_INSTALL_PROMPT.md) into the agent.
4. Accept the default install path and decline research-only weights and Ollama on the
   first run unless you already need them.
5. Wait for `doctor`, `studio-plan` and `studio-check`. Install the skill for the host
   you are using and reload the agent session if it asks.

The installer keeps project media local, creates an isolated environment, builds the
binary, configures the Studio MCP profile and writes a secret-free `install-report.json`.

For a manual install:

```bash
git clone https://github.com/bababyVN/CineCore.git
cd CineCore
python tools/install.py --python-venv
python tools/install.py --install-base
python tools/install.py --build
```

Use `bin\\cinecore.cmd` on Windows or `bin/cinecore` on macOS/Linux.

## Copy this into the agent for a script-only project

```text
I am new to video production. Use CineCore to turn the script I provide into a cinematic
video plan. I have no footage, music or SFX.

Speak plainly and ask at most three easy questions. Default to Medium, 16:9, 1080p,
local processing and no paid services when I do not know what to choose. Read the script
as an editor, propose the hook/turn/payoff, identify the required shots and sounds, ask
whether public-source search and downloads with clear rights are allowed, then research
and verify candidates if I approve. If I have no narration, offer an authorized local
voice or ask me to record one.

Do not auto-generate subtitles. Add a title, callout, lower-third or phrase only when it
has an editorial reason. Do not fill silence with generic music or SFX. Keep missing
footage, rights and voice decisions visible as REVIEW. Render a workprint, review it,
repair the highest-ROI weakness and report what changed before export.
```

## What the agent will ask

Expect plain questions about the intended feeling, permission to search public sources and
the voice choice. “Choose for me” is a valid answer. The agent records the decision and
continues with Medium.

## Input cases

- **Script only** runs `factory-intake`, creates a creative seed and source budget, then
  researches authorized public sources after approval.
- **Script plus narration** uses the narration as the picture, text and sound clock and
  preserves breath and pauses.
- **Script plus footage** inspects exact frames and treats embedded audio as a candidate
  until auditioned. It does not silently retain a complete premix or burn in a transcript.

The result is a source-aware plan, receipts, a review workprint and an editable export
when the release gates pass. See [`BEGINNER_PRODUCTION_PROMPT.md`](BEGINNER_PRODUCTION_PROMPT.md)
for the detailed production flow.
