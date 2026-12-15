#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..");

function resolveCinecoreBin() {
  const fromEnv = (process.env.CINECORE_BIN || "").trim();
  if (fromEnv && fs.existsSync(fromEnv)) return fromEnv;
  const relWin = path.join(REPO_ROOT, "target", "release", "cinecore.exe");
  if (fs.existsSync(relWin)) return relWin;
  const dbgWin = path.join(REPO_ROOT, "target", "debug", "cinecore.exe");
  if (fs.existsSync(dbgWin)) return dbgWin;
  return "cinecore";
}

function resolvePythonBin() {
  const fromEnv = (process.env.CINECORE_PYTHON || "").trim();
  if (fromEnv && fs.existsSync(fromEnv)) return fromEnv;
  const venv = "F:\\ai_movie_editor\\.venv\\Scripts\\python.exe";
  if (fs.existsSync(venv)) return venv;
  return "python";
}

function runProcess(bin, args) {
  return new Promise((resolve) => {
    const env = { ...process.env, PYTHONUTF8: "1" };
    if (!env.HF_HOME && fs.existsSync("F:\\AME_models\\hf")) {
      env.HF_HOME = "F:\\AME_models\\hf";
    }
    const child = spawn(bin, args, { cwd: REPO_ROOT, env, windowsHide: true });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => { stdout += d.toString(); });
    child.stderr.on("data", (d) => { stderr += d.toString(); });
    child.on("error", (err) => {
      resolve({ code: -1, stdout, stderr: `${stderr}\nSpawn error: ${err.message}` });
    });
    child.on("close", (code) => {
      resolve({ code: code ?? -1, stdout: stdout.trim(), stderr: stderr.trim() });
    });
  });
}

function runCinecore(args) {
  return runProcess(resolveCinecoreBin(), args);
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
    description: "Run multi-provider zero-key Internet source discovery (hunt-v3) for a DirectorBlueprint.",
    inputSchema: {
      type: "object",
      properties: {
        blueprint: { type: "string" },
        manifest: { type: "string" },
        media_dir: { type: "string" },
        out_index: { type: "string" },
        max_videos: { type: "integer", default: 2 },
        max_photos: { type: "integer", default: 2 },
        materialize: { type: "boolean", default: true },
      },
      required: ["blueprint", "manifest", "out_index"],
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
];

async function handleToolCall(name, args) {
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
      const cliArgs = [
        "hunt-v3",
        "--blueprint", String(args.blueprint),
        "--manifest", String(args.manifest),
        "--out-index", String(args.out_index),
        "--max-videos", String(args.max_videos ?? 2),
        "--max-photos", String(args.max_photos ?? 2),
      ];
      if (args.media_dir) cliArgs.push("--media-dir", String(args.media_dir));
      if (args.materialize !== false) cliArgs.push("--materialize");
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

    if (name === "cinecore_cut") {
      const cliArgs = [
        "cut",
        "--blueprint", String(args.blueprint),
        "--vault", String(args.vault),
        "--plugin", String(args.plugin || "top15_docu"),
        "--out", String(args.out),
      ];
      if (args.lock) cliArgs.push("--lock", String(args.lock));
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
          serverInfo: { name: "cinecore-mcp", version: "9.0.0" },
        },
      });
    } else if (method === "ping") {
      send({ jsonrpc: "2.0", id, result: {} });
    } else if (method === "tools/list") {
      send({ jsonrpc: "2.0", id, result: { tools: TOOLS } });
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
