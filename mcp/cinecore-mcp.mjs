#!/usr/bin/env node
import { legacyEnabled, studioDispatch, studioInstructions, studioTools } from "./studio.mjs";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..");

const isWindows = process.platform === "win32";
function resolveCinecoreBin() {
  const configured = process.env.CINECORE_BIN?.trim();
  if (configured) return configured;
  const name = isWindows ? "cinecore.exe" : "cinecore";
  // Prefer the binary recorded by the installer. This prevents a stale
  // target/release executable from shadowing a freshly built GNU binary (or
  // the reverse) when a checkout has been rebuilt with another toolchain.
  const reportPath = path.join(REPO_ROOT, "install-report.json");
  try {
    const report = JSON.parse(fs.readFileSync(reportPath, "utf8").replace(/^\uFEFF/, ""));
    if (report.binary && fs.existsSync(report.binary)) return report.binary;
  } catch {}
  // The Windows installer may have to use the GNU target when MSVC's
  // link.exe is unavailable. Keep the generated MCP server portable by
  // checking that release location before falling back to PATH.
  const dirs = isWindows
    ? ["target/release", "target/x86_64-pc-windows-gnu/release", "bin", "target/debug"]
    : ["target/release", "bin", "target/debug"];
  for (const dir of dirs) {
    const binary = path.join(REPO_ROOT, dir, name);
    if (fs.existsSync(binary)) return binary;
  }
  return name;
}

function resolvePythonBin() {
  const configured = process.env.CINECORE_PYTHON?.trim();
  if (configured) return configured;
  for (const dir of [".studio-venv", ".venv"]) {
    const venv = path.join(REPO_ROOT, dir, isWindows ? "Scripts/python.exe" : "bin/python");
    if (fs.existsSync(venv)) return venv;
  }
  return isWindows ? "python" : "python3";
}

// Keep the agent server local by default. No account meter is available.
const localAI = process.env.CINECORE_ALLOW_CLOUD_AI !== "1";
function runProcess(bin, args) {
  return new Promise((resolve) => {
    const env = { CINECORE_HOME: REPO_ROOT, ...process.env, PYTHONUTF8: "1" };
    if (localAI) {
      for (const key of Object.keys(env)) {
        if (/^(OPENAI|GEMINI)_API_KEY$/i.test(key)) delete env[key];
      }
    }
    if (!env.CINECORE_PYTHON) env.CINECORE_PYTHON = resolvePythonBin();
    const child = spawn(bin, args, { cwd: REPO_ROOT, env, windowsHide: true });
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (d) => {
      if (stdout.length < 8 * 1024 * 1024) stdout += d;
    });
    child.stderr.on("data", (d) => { stderr = (stderr + d).slice(-16384); });
    child.on("error", (err) => {
      resolve({ code: -1, stdout, stderr: `${stderr}\nSpawn error: ${err.message}` });
    });
    child.on("close", (code) => {
      resolve({ code: code ?? -1, stdout: stdout.trim(), stderr: stderr.trim() });
    });
  });
}

async function runCinecore(args) {
  const primary = await runProcess(resolveCinecoreBin(), args);
  if (args[0] !== "reference-compare" || primary.code === 0) return primary;
  // Keep the zero-token audit usable on portable installs whose Rust binary
  // predates this command. A rebuilt CLI remains the preferred path.
  if (!/unrecognized subcommand|unknown subcommand|spawn error/i.test(primary.stderr || "")) return primary;
  const worker = path.join(REPO_ROOT, "workers", "reference_style_compare.py");
  return runProcess(resolvePythonBin(), [worker, ...args.slice(1)]);
}

function writeTempJson(prefix, obj) {
  const fp = path.join(os.tmpdir(), `${prefix}_${Date.now()}_${Math.random().toString(16).slice(2)}.json`);
  fs.writeFileSync(fp, JSON.stringify(obj ?? {}), "utf8");
  return fp;
}

const TOOLS = [
  {
    name: "cinecore_preview_overlay",
    description: "Render a fast 3-frame [15% | 55% | 88%] PNG preview strip of any 2D motion graphic or caption overlay (16:9 or 9:16) and return it inline for visual self-correction.",
    inputSchema: {
      type: "object",
      properties: {
        template: {
          type: "string",
          description: "Template name: kinetic_caption | lower_third_pro | svg_annotator | highlighter_doc | counter_ticker | chat_social_card | stat_bar | timeline | quote_card | comparison | map_route | headline_card | kinetic_metaphor",
        },
        data: { type: "object", description: "Template JSON payload" },
        aspect: { type: "string", enum: ["16:9", "9:16"], default: "16:9" },
        theme: { type: "string", enum: ["auto", "editorial_dark", "paper_archive", "high_energy"], default: "auto" },
        duration_s: { type: "number", default: 3.0 },
        transparent: { type: "boolean", default: true },
        out_png: { type: "string", description: "Optional output PNG path" },
      },
      required: ["template"],
    },
  },
  {
    name: "cinecore_render_overlay",
    description: "Render a full animated 2D motion graphic overlay or kinetic caption video (MP4 or transparent WebM) via Headless Chrome CDP.",
    inputSchema: {
      type: "object",
      properties: {
        template: { type: "string" },
        data: { type: "object" },
        out_path: { type: "string" },
        aspect: { type: "string", enum: ["16:9", "9:16"], default: "16:9" },
        theme: { type: "string", enum: ["auto", "editorial_dark", "paper_archive", "high_energy"], default: "auto" },
        duration_s: { type: "number", default: 3.0 },
        fps: { type: "integer", default: 30 },
        transparent: { type: "boolean", default: true },
        beat_id: { type: "integer" },
        start_ms: { type: "integer" },
        gfx_plan: { type: "string" },
      },
      required: ["template", "out_path"],
    },
  },
  {
    name: "cinecore_hunt",
    description: "Search available providers using a blueprint or reviewed search.json batch. Sends search terms online. Search plans default to discovery only.",
    inputSchema: {
      type: "object",
      properties: {
        blueprint: { type: "string" },
        manifest: { type: "string" },
        media_dir: { type: "string" },
        out_index: { type: "string" },
        search_plan: { type: "string" },
        query_offset: { type: "integer", minimum: 0 },
        max_queries: { type: "integer", minimum: 1, default: 12 },
        max_videos: { type: "integer", default: 3 },
        max_photos: { type: "integer", default: 0 },
        materialize: { type: "boolean", description: "Fetch media only with explicit authorization. Defaults to false." },
      },
      required: ["out_index"],
      oneOf: [{required:["blueprint","manifest"]},{required:["search_plan"]}],
    },
  },
  {
    name: "cinecore_cdp_sniff",
    description: "Intercept clean live HD video/image streams from any JS-heavy webpage using pure-Rust Chrome CDP Network Interception.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string" },
        timeout_s: { type: "integer", default: 12 },
        out_json: { type: "string" },
      },
      required: ["url"],
    },
  },
  {
    name: "cinecore_detect_objects",
    description: "Run GroundingDINO zero-shot object telemetry (Tier 1) on clean Vault atoms and rebuild temporal context graph + inventory.",
    inputSchema: {
      type: "object",
      properties: {
        vault: { type: "string" },
        labels: { type: "string", default: "" },
        max_atoms: { type: "integer", default: 0 },
      },
      required: ["vault"],
    },
  },
  {
    name: "cinecore_track_object",
    description: "Run opt-in SAM2.1 + GroundingDINO subject tracking on a clip (callout | spotlight | text_behind).",
    inputSchema: {
      type: "object",
      properties: {
        video: { type: "string" },
        start_ms: { type: "integer", default: 0 },
        duration_ms: { type: "integer", default: 3000 },
        target: { type: "string", default: "person" },
        mode: { type: "string", enum: ["callout", "spotlight", "text_behind"], default: "spotlight" },
        label: { type: "string", default: "" },
        text_behind: { type: "string", default: "" },
        out_json: { type: "string" },
        out_video: { type: "string" },
        fps: { type: "integer", default: 24 },
      },
      required: ["video", "out_json"],
    },
  },
  {
    name: "cinecore_global_search",
    description: "Query the daemonless Global Compounding Vault and optional Offline Catalog (Archive/Wikimedia/Panda-70M).",
    inputSchema: {
      type: "object",
      properties: {
        query: { type: "string" },
        global_dir: { type: "string" },
        max_results: { type: "integer", default: 10 },
        include_catalog: { type: "boolean", default: true },
      },
      required: ["query"],
    },
  },
  {
    name: "cinecore_edit_plan",
    description: "Inspect a script or a selected timeline using JSON only. Reports blocked beats, review items, word and action timing and shot evidence. Never opens media or calls models.",
    annotations: { readOnlyHint: true, openWorldHint: false },
    inputSchema: {
      type: "object",
      properties: {
        blueprint: { type: "string", description: "Script JSON before selection." },
        solved: { type: "string", description: "Selected edit JSON. Requires vault." },
        vault: { type: "string", description: "Vault JSON. Optional before selection." },
        manifest: { type: "string", description: "Optional source observations from sources.json. Requires vault." },
        recording_ms: { type: "integer", minimum: 1, description: "Known recording length in milliseconds." },
        strict: { type: "boolean", default: false },
      },
      oneOf: [{ required: ["blueprint"] }, { required: ["solved", "vault"] }],
      additionalProperties: false,
    },
  },
  {
    name: "cinecore_cut",
    description: "Run 3-Vector Beam Search Solver to match a DirectorBlueprint against a VaultStore into solved.json.",
    inputSchema: {
      type: "object",
      properties: {
        blueprint: { type: "string" },
        vault: { type: "string" },
        plugin: { type: "string", default: "top15_docu" },
        out: { type: "string" },
        lock: { type: "string" },
        word_timings: { type: "string" },
        align_voice: { type: "boolean", default: false },
        premixed: { type: "boolean", default: false },
        auto_pace: { type: "boolean", default: false },
      },
      required: ["blueprint", "vault", "out"],
    },
  },
  {
    name: "cinecore_audit",
    description: "Audit a SolvedTimeline against editorial guardrails and return the visual audit_reel.jpg strip inline.",
    inputSchema: {
      type: "object",
      properties: {
        solved: { type: "string" },
        vault: { type: "string" },
        plugin: { type: "string", default: "top15_docu" },
        out_dir: { type: "string" },
      },
      required: ["solved", "vault", "out_dir"],
    },
  },
  {
    name: "cinecore_export_capcut",
    description: "Export final multi-track CapCut Desktop project supporting 16:9 or 9:16, Pro 2D Overlays, V6 Kinetic Captions, Studio Visuals, and Master Audio.",
    inputSchema: {
      type: "object",
      properties: {
        solved: { type: "string" },
        vault: { type: "string" },
        plugin: { type: "string", default: "top15_docu" },
        out_dir: { type: "string" },
        gfx_plan: { type: "string" },
        draft_name: { type: "string" },
        aspect: { type: "string", enum: ["16:9", "9:16"], default: "16:9" },
        theme: { type: "string", enum: ["auto", "editorial_dark", "paper_archive", "high_energy"], default: "auto" },
        pro_overlays: { type: "boolean", default: true },
        kinetic_captions: { type: "boolean", default: false },
        studio_visuals: { type: "boolean", default: false },
        master_audio: { type: "boolean", default: false },
        register_in_capcut: { type: "boolean", default: true },
      },
      required: ["solved", "vault", "out_dir"],
    },
  },
  {
    name: "cinecore_video_read",
    description: "Inspect any local video in 2 stages (overview <=420s or zoom <=5s at 8-15fps), returning inline contact sheet(s) + Rhythm & Audio X-Ray image + transcript summary, or compute ±250ms cut refinement via refine_ms.",
    inputSchema: {
      type: "object",
      properties: {
        video: { type: "string" },
        out_dir: { type: "string" },
        mode: { type: "string", enum: ["overview", "zoom"], default: "overview" },
        start_ms: { type: "integer", default: 0 },
        end_ms: { type: "integer" },
        fps: { type: "integer", default: 10 },
        srt: { type: "string" },
        refine_ms: { type: "integer", description: "Optional cut point ms; returns {cut_ms, shift_ms, confidence} instead of sheets." },
      },
      required: ["video"],
    },
  },
  {
    name: "cinecore_extract_web",
    description: "Extract clean article markdown and captioned documentary images from an article URL or saved HTML into an index JSON usable by hunt-v3.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string" },
        out_json: { type: "string" },
        html: { type: "string", description: "Optional local HTML file path instead of fetching URL" },
      },
      required: ["url", "out_json"],
    },
  },
  {
    name: "cinecore_rerank_sheets",
    description: "Render Top-5 diverse candidate contact sheets (Hook/Hero/weak beats) from solved.json + vault.json and return up to 3 sheets inline for LLM/director picking.",
    inputSchema: {
      type: "object",
      properties: {
        solved: { type: "string" },
        vault: { type: "string" },
        out_dir: { type: "string" },
        out_lock: { type: "string" },
        siglip_floor: { type: "number", default: 0.14 },
        batch_size: { type: "integer", default: 8 },
        max_batches: { type: "integer", default: 6 },
      },
      required: ["solved", "vault"],
    },
  },
  {
    name: "cinecore_extract_style_dna",
    description: "Extract pacing curves, shot-size ratios, warmth score, and recommended master_look from any reference video into style_dna.json (0 AI tokens).",
    inputSchema: {
      type: "object",
      properties: {
        video: { type: "string" },
        out_json: { type: "string" },
      },
      required: ["video", "out_json"],
    },
  },
  {
    name: "cinecore_reference_compare",
    description: "Compare a rendered candidate with a reference Style DNA report and return prioritized local edit recommendations (0 AI tokens).",
    inputSchema: {
      type: "object",
      properties: {
        reference: { type: "string" },
        candidate: { type: "string" },
        out_json: { type: "string" },
        mode: { type: "string", enum: ["low", "medium", "high"] },
        picture_lock: { type: "boolean", default: false },
      },
      required: ["reference", "candidate", "out_json"],
    },
  },
  {
    name: "cinecore_seed_faces",
    description: "Auto-seed clean reference portraits into reference_faces/ via Wikipedia, Wikimedia Commons, and optional TMDB.",
    inputSchema: {
      type: "object",
      properties: {
        entity: { type: "string" },
        era: { type: "string", enum: ["", "then", "now"], default: "" },
        blueprint: { type: "string" },
        out_dir: { type: "string", default: "reference_faces" },
        max_photos: { type: "integer", default: 3 },
      },
    },
  },
  {
    name: "cinecore_export_xml",
    description: "Export SolvedTimeline into DaVinci Resolve / Adobe Premiere Pro FCP7 XML (timeline.xml) and OpenTimelineIO JSON (timeline.otio).",
    inputSchema: {
      type: "object",
      properties: {
        solved: { type: "string" },
        vault: { type: "string" },
        gfx_plan: { type: "string" },
        out_xml: { type: "string" },
        out_otio: { type: "string" },
      },
      required: ["solved", "vault"],
    },
  },
  {
    name: "cinecore_produce",
    description: "1-Command Pro Production Pipeline: init -> polish-script -> seed-faces -> hunt-v3 -> vault-ingest -> cut -> targeted watch-critic -> CapCut + Resolve XML/OTIO export.",
    inputSchema: {
      type: "object",
      properties: {
        project_dir: { type: "string" },
        title: { type: "string" },
        topic: { type: "string" },
        plugin: { type: "string", default: "top15_docu" },
        voice: { type: "string" },
        srt: { type: "string" },
        word_timings: { type: "string" },
        align_voice: { type: "boolean", default: false },
        premixed: { type: "boolean", default: false },
        editorial_strict: { type: "boolean", default: true },
        auto_bgm: { type: "boolean", default: false },
        media_dir: { type: "string" },
        style_dna: { type: "string" },
        auto_hunt: { type: "boolean", default: false, description: "Send blueprint queries online and fetch candidates only with permission." },
        seed_faces: { type: "boolean", default: false },
        backend: { type: "string", enum: ["auto", "local", "ollama", "gemini", "openai"], default: "auto" },
        aspect: { type: "string", enum: ["16:9", "9:16"], default: "16:9" },
        master_look: { type: "string", default: "cinematic_warm" },
        arrange_bgm_stems: { type: "boolean", default: false },
        export_xml: { type: "boolean", default: true },
        register_in_capcut: { type: "boolean", default: false },
      },
      required: ["project_dir"],
    },
  },
  {
    name: "cinecore_cutout_png",
    description: "Segment a subject photo into a clean transparent RGBA PNG sticker cutout using GroundingDINO + SAM2.1 (with GrabCut fallback).",
    inputSchema: {
      type: "object",
      properties: {
        input: { type: "string" },
        out_png: { type: "string" },
        target: { type: "string", default: "person. face. airplane. ship. car. building. object." },
        border_px: { type: "integer", default: 6 },
      },
      required: ["input", "out_png"],
    },
  },
];

const editSchema = TOOLS.find(t => t.name === "cinecore_edit_plan").inputSchema;
TOOLS.push({
  name: "cinecore_agent_folder",
  description: "Create a fresh local planning folder for an agent. Returns up to five urgent issues. Reads project data, does not render or run searches.",
  annotations: { readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  inputSchema: { ...editSchema, required: ["agent_dir"], properties: {
    ...editSchema.properties,
    agent_dir: { type: "string", minLength: 1 },
    hunt_index: { type: "string", description: "Optional local discovery JSON." },
    cartridge: { type: "string", description: "Style TOML for solved sound and graphics cue sheets." },
    prosody: { type: "string", description: "Optional measured voice emphasis JSON for a solved timeline with cartridge." }
  }}
});

async function handleToolCall(name, args) {
  const response = await studioDispatch(name, args, runCinecore);
  if (response) return response;
  const tempFiles = [];
  const cleanup = () => {
    for (const f of tempFiles) {
      try { fs.unlinkSync(f); } catch {}
    }
  };

  try {
    if (name === "cinecore_preview_overlay") {
      const dataPath = writeTempJson("cc_mcp_data", args.data || {});
      tempFiles.push(dataPath);
      const outPng = args.out_png || path.join(os.tmpdir(), `cc_preview_${Date.now()}.png`);
      const cliArgs = [
        "gfx",
        "--template", String(args.template),
        "--data", dataPath,
        "--aspect", String(args.aspect || "16:9"),
        "--theme", String(args.theme || "auto"),
        "--duration", String(args.duration_s ?? 3.0),
        "--preview-strip", outPng,
        "--preview-only",
      ];
      if (args.transparent !== false) cliArgs.push("--transparent");
      const res = await runCinecore(cliArgs);
      if (res.code !== 0 || !fs.existsSync(outPng)) {
        return { isError: true, content: [{ type: "text", text: `Preview failed (exit ${res.code}):\n${res.stderr}\n${res.stdout}` }] };
      }
      const b64 = fs.readFileSync(outPng).toString("base64");
      return {
        content: [
          { type: "text", text: `Preview Strip OK: ${outPng}\n${res.stdout}` },
          { type: "image", data: b64, mimeType: "image/png" },
        ],
      };
    }

    if (name === "cinecore_render_overlay") {
      const dataPath = writeTempJson("cc_mcp_data", args.data || {});
      tempFiles.push(dataPath);
      const cliArgs = [
        "gfx",
        "--template", String(args.template),
        "--data", dataPath,
        "--out", String(args.out_path),
        "--aspect", String(args.aspect || "16:9"),
        "--theme", String(args.theme || "auto"),
        "--duration", String(args.duration_s ?? 3.0),
        "--fps", String(args.fps ?? 30),
      ];
      if (args.transparent !== false) cliArgs.push("--transparent");
      if (args.gfx_plan) cliArgs.push("--gfx-plan", String(args.gfx_plan));
      if (args.beat_id != null) cliArgs.push("--beat-id", String(args.beat_id));
      if (args.start_ms != null) cliArgs.push("--start-ms", String(args.start_ms));
      const res = await runCinecore(cliArgs);
      return {
        isError: res.code !== 0,
        content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }],
      };
    }

    if (name === "cinecore_hunt") {
      if (Boolean(args.blueprint) === Boolean(args.search_plan) || !args.out_index)
        throw new Error("Supply out_index and exactly one of blueprint or search_plan.");
      const download = args.materialize === true;
      if (download && !args.manifest) throw new Error("Downloads require a manifest path.");
      const cliArgs = [
        "hunt-v3",
        ...(args.search_plan ? ["--search-plan", String(args.search_plan), "--query-offset", String(args.query_offset ?? 0)] : ["--blueprint", String(args.blueprint)]),
        "--max-queries", String(args.max_queries ?? 12),
        "--out-index", String(args.out_index),
        "--max-videos", String(args.max_videos ?? 3),
        "--max-photos", String(args.max_photos ?? 0),
      ];
      if (args.media_dir) cliArgs.push("--media-dir", String(args.media_dir));
      if (download) cliArgs.push("--materialize","--manifest",String(args.manifest));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_cdp_sniff") {
      const cliArgs = ["cdp-sniff", "--url", String(args.url), "--timeout", String(args.timeout_s ?? 12)];
      if (args.out_json) cliArgs.push("--out", String(args.out_json));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_detect_objects") {
      const cliArgs = ["detect-objects", "--vault", String(args.vault), "--max-atoms", String(args.max_atoms ?? 0)];
      if (args.labels) cliArgs.push("--labels", String(args.labels));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_track_object") {
      const cliArgs = [
        "track-object",
        "--video", String(args.video),
        "--start-ms", String(args.start_ms ?? 0),
        "--duration-ms", String(args.duration_ms ?? 3000),
        "--target", String(args.target || "person"),
        "--mode", String(args.mode || "spotlight"),
        "--label", String(args.label || ""),
        "--text-behind", String(args.text_behind || ""),
        "--out-json", String(args.out_json),
        "--fps", String(args.fps ?? 24),
      ];
      if (args.out_video) cliArgs.push("--out-video", String(args.out_video));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_global_search") {
      const cliArgs = ["global-search", "--query", String(args.query), "--max-results", String(args.max_results ?? 10)];
      if (args.global_dir) cliArgs.push("--global-dir", String(args.global_dir));
      if (args.include_catalog !== false) cliArgs.push("--include-catalog");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_edit_plan" || name === "cinecore_agent_folder") {
      if (Boolean(args.blueprint) === Boolean(args.solved) || (args.solved && !args.vault)) {
        throw new Error("Choose blueprint, or solved with vault.");
      }
      const cliArgs = ["edit-plan"];
      if (name === "cinecore_agent_folder") {
        if (!args.agent_dir) throw new Error("Missing agent_dir");
        cliArgs.push("--agent-dir", String(args.agent_dir));
        if (args.hunt_index) cliArgs.push("--hunt-index", String(args.hunt_index));
        if (args.cartridge) cliArgs.push("--cartridge", String(args.cartridge));
        if (args.prosody) cliArgs.push("--prosody", String(args.prosody));
      }
      if (args.blueprint) cliArgs.push("--blueprint", String(args.blueprint));
      if (args.solved) cliArgs.push("--solved", String(args.solved));
      if (args.vault) cliArgs.push("--vault", String(args.vault));
      if (args.manifest) cliArgs.push("--manifest", String(args.manifest));
      if (args.recording_ms != null) cliArgs.push("--recording-ms", String(args.recording_ms));
      if (args.strict) cliArgs.push("--strict");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: res.stdout || res.stderr }] };
    }

    if (name === "cinecore_cut") {
      const cliArgs = [
        "cut",
        "--blueprint", String(args.blueprint),
        "--vault", String(args.vault),
        "--plugin", String(args.plugin || "top15_docu"),
        "--out", String(args.out),
      ];
      if (args.lock) cliArgs.push("--lock", String(args.lock));
      if (args.word_timings) cliArgs.push("--word-timings", String(args.word_timings));
      if (args.align_voice) cliArgs.push("--align-voice");
      if (args.premixed) cliArgs.push("--premixed");
      if (args.auto_pace) cliArgs.push("--auto-pace");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_audit") {
      const cliArgs = [
        "audit",
        "--solved", String(args.solved),
        "--vault", String(args.vault),
        "--plugin", String(args.plugin || "top15_docu"),
        "--out-dir", String(args.out_dir),
      ];
      const res = await runCinecore(cliArgs);
      const content = [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }];
      const reelPath = path.join(String(args.out_dir), "audit_reel.jpg");
      if (fs.existsSync(reelPath)) {
        content.push({ type: "image", data: fs.readFileSync(reelPath).toString("base64"), mimeType: "image/jpeg" });
      }
      return { isError: res.code !== 0, content };
    }

    if (name === "cinecore_export_capcut") {
      const cliArgs = [
        "export",
        "--solved", String(args.solved),
        "--vault", String(args.vault),
        "--plugin", String(args.plugin || "top15_docu"),
        "--out-dir", String(args.out_dir),
        "--aspect", String(args.aspect || "16:9"),
        "--theme", String(args.theme || "auto"),
      ];
      if (args.gfx_plan) cliArgs.push("--gfx-plan", String(args.gfx_plan));
      if (args.draft_name) cliArgs.push("--draft-name", String(args.draft_name));
      if (args.pro_overlays) cliArgs.push("--pro-overlays");
      if (args.kinetic_captions) cliArgs.push("--kinetic-captions");
      if (args.studio_visuals) cliArgs.push("--studio-visuals");
      if (args.master_audio) cliArgs.push("--master-audio");
      if (args.register_in_capcut) cliArgs.push("--register-in-capcut");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_video_read") {
      const py = resolvePythonBin();
      const script = path.join(REPO_ROOT, "workers", "video_read.py");
      const outDir = args.out_dir || path.join(os.tmpdir(), "cc_video_read");
      const pyArgs = [
        script,
        "--video", String(args.video),
        "--out-dir", String(outDir),
        "--mode", String(args.mode || "overview"),
        "--start-ms", String(args.start_ms ?? 0),
        "--fps", String(args.fps ?? 10),
      ];
      if (args.end_ms != null) pyArgs.push("--end-ms", String(args.end_ms));
      if (args.srt) pyArgs.push("--srt", String(args.srt));
      if (args.refine_ms != null) pyArgs.push("--refine-ms", String(args.refine_ms));
      const res = await runProcess(py, pyArgs);
      if (res.code !== 0) {
        return { isError: true, content: [{ type: "text", text: `video_read failed: ${res.stderr}\n${res.stdout}`.trim() }] };
      }
      const content = [{ type: "text", text: res.stdout }];
      if (args.refine_ms == null) {
        try {
          const parsed = JSON.parse(res.stdout);
          const manifestPath = parsed.manifest;
          if (manifestPath && fs.existsSync(manifestPath)) {
            const folder = path.dirname(manifestPath);
            const report = JSON.parse(fs.readFileSync(manifestPath, "utf8").replace(/^\uFEFF/, ""));
            for (const fname of (report.images || []).slice(0, 6)) {
              const imgPath = path.join(folder, fname);
              if (!fs.existsSync(imgPath)) continue;
              const mimeType = fname.endsWith(".png") ? "image/png" : "image/jpeg";
              content.push({ type: "image", data: fs.readFileSync(imgPath).toString("base64"), mimeType });
            }
          }
        } catch {}
      }
      return { content };
    }

    if (name === "cinecore_extract_web") {
      const cliArgs = ["extract-web", "--url", String(args.url), "--out", String(args.out_json)];
      if (args.html) cliArgs.push("--html", String(args.html));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_rerank_sheets") {
      const py = resolvePythonBin();
      const script = path.join(REPO_ROOT, "workers", "rerank_candidates.py");
      const solvedDir = path.dirname(path.resolve(String(args.solved)));
      const outDir = args.out_dir || path.join(solvedDir, "rerank_sheets");
      const outLock = args.out_lock || path.join(solvedDir, "director_lock.json");
      const pyArgs = [
        script,
        "--solved", String(args.solved),
        "--vault", String(args.vault),
        "--out-dir", String(outDir),
        "--out-lock", String(outLock),
        "--backend", "none",
        "--siglip-floor", String(args.siglip_floor ?? 0.14),
        "--batch-size", String(args.batch_size ?? 8),
        "--max-batches", String(args.max_batches ?? 6),
      ];
      const res = await runProcess(py, pyArgs);
      if (res.code !== 0) {
        return { isError: true, content: [{ type: "text", text: `rerank_candidates failed: ${res.stderr}\n${res.stdout}`.trim() }] };
      }
      const content = [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }];
      const manifestPath = path.join(String(outDir), "rerank_manifest.json");
      if (fs.existsSync(manifestPath)) {
        try {
          const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8").replace(/^\uFEFF/, ""));
          for (const batch of (manifest.batches || []).slice(0, 3)) {
            if (batch.sheet_path && fs.existsSync(batch.sheet_path)) {
              content.push({
                type: "image",
                data: fs.readFileSync(batch.sheet_path).toString("base64"),
                mimeType: "image/jpeg",
              });
            }
          }
        } catch {}
      }
      return { content };
    }

    if (name === "cinecore_extract_style_dna") {
      const cliArgs = ["extract-style-dna", "--video", String(args.video), "--out", String(args.out_json)];
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_reference_compare") {
      const cliArgs = ["reference-compare", "--reference", String(args.reference), "--candidate", String(args.candidate), "--out", String(args.out_json), "--mode", String(args.mode || "medium")];
      if (args.picture_lock) cliArgs.push("--picture-lock");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_seed_faces") {
      const cliArgs = ["seed-faces", "--out-dir", String(args.out_dir || "reference_faces"), "--max-photos", String(args.max_photos ?? 3)];
      if (args.entity) cliArgs.push("--entity", String(args.entity));
      if (args.era) cliArgs.push("--era", String(args.era));
      if (args.blueprint) cliArgs.push("--blueprint", String(args.blueprint));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_export_xml") {
      const cliArgs = ["export-xml", "--solved", String(args.solved), "--vault", String(args.vault)];
      if (args.gfx_plan) cliArgs.push("--gfx-plan", String(args.gfx_plan));
      if (args.out_xml) cliArgs.push("--out-xml", String(args.out_xml));
      if (args.out_otio) cliArgs.push("--out-otio", String(args.out_otio));
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_produce") {
      if (localAI && args.backend && !["local","auto"].includes(args.backend)) {
        throw new Error("Cloud or external AI disabled in local MCP mode.");
      }
      const cliArgs = [
        "produce",
        "--project-dir", String(args.project_dir),
        "--plugin", String(args.plugin || "top15_docu"),
        "--backend", localAI ? "local" : String(args.backend || "auto"),
        "--aspect", String(args.aspect || "16:9"),
        "--master-look", String(args.master_look || "cinematic_warm"),
      ];
      if (args.title) cliArgs.push("--title", String(args.title));
      if (args.topic) cliArgs.push("--topic", String(args.topic));
      if (args.voice) cliArgs.push("--voice", String(args.voice));
      if (args.srt) cliArgs.push("--srt", String(args.srt));
      if (args.word_timings) cliArgs.push("--word-timings", String(args.word_timings));
      if (args.align_voice) cliArgs.push("--align-voice");
      if (args.premixed) cliArgs.push("--premixed");
      cliArgs.push("--editorial-strict=" + String(args.editorial_strict !== false));
      if (args.auto_bgm) cliArgs.push("--auto-bgm");
      if (args.media_dir) cliArgs.push("--media-dir", String(args.media_dir));
      if (args.style_dna) cliArgs.push("--style-dna", String(args.style_dna));
      if (args.auto_hunt === true) cliArgs.push("--auto-hunt");
      if (args.seed_faces) cliArgs.push("--seed-faces");
      if (args.arrange_bgm_stems) cliArgs.push("--arrange-bgm-stems");
      cliArgs.push("--export-xml", String(args.export_xml !== false));
      if (args.register_in_capcut) cliArgs.push("--register-in-capcut");
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    if (name === "cinecore_cutout_png") {
      const outPath = args.out_png || args.out;
      if (!outPath) {
        return { isError: true, content: [{ type: "text", text: "Missing required argument: out_png" }] };
      }
      const cliArgs = [
        "cutout-png",
        "--input", String(args.input),
        "--out", String(outPath),
        "--target", String(args.target || "person. face. airplane. ship. car. building. object."),
        "--border-px", String(args.border_px ?? 6),
      ];
      const res = await runCinecore(cliArgs);
      return { isError: res.code !== 0, content: [{ type: "text", text: `${res.stdout}\n${res.stderr}`.trim() }] };
    }

    return { isError: true, content: [{ type: "text", text: `Unknown tool: ${name}` }] };
  } finally {
    cleanup();
  }
}

function send(obj) {
  process.stdout.write(`${JSON.stringify(obj)}\n`);
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch (err) {
    send({ jsonrpc: "2.0", id: null, error: { code: -32700, message: `Parse error: ${err.message}` } });
    return;
  }

  if (!req || typeof req !== "object" || Array.isArray(req) || typeof req.method !== "string") {
    send({ jsonrpc: "2.0", id: null, error: { code: -32600, message: "Invalid request" } });
    return;
  }
  const { id, method, params } = req;
  if (method === "notifications/initialized" || id === undefined) {
    return;
  }

  try {
    if (method === "initialize") {
      send({
        jsonrpc: "2.0",
        id,
        result: {
          protocolVersion: params?.protocolVersion || "2024-11-05",
          capabilities: { tools: {} },
          serverInfo: { name: "cinecore-mcp", version: "0.10.0" },
          instructions: studioInstructions,
        },
      });
    } else if (method === "ping") {
      send({ jsonrpc: "2.0", id, result: {} });
    } else if (method === "tools/list") {
      const legacyTools = TOOLS.filter((tool) => !studioTools.some((studioTool) => studioTool.name === tool.name));
      send({ jsonrpc: "2.0", id, result: { tools: legacyEnabled ? [...studioTools, ...legacyTools] : studioTools } });
    } else if (method === "tools/call") {
      const result = await handleToolCall(params?.name, params?.arguments || {});
      send({ jsonrpc: "2.0", id, result });
    } else {
      send({ jsonrpc: "2.0", id, error: { code: -32601, message: `Method not found: ${method}` } });
    }
  } catch (err) {
    send({ jsonrpc: "2.0", id, error: { code: -32603, message: err?.message || String(err) } });
  }
});
