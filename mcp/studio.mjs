// Typed Studio tools, no shell expansion, models or decoders in the planning profile.
const text = { type: "string", minLength: 1, maxLength: 4096 };
const flag = { type: "boolean", default: false };
const number = (minimum, maximum) => ({ type: "integer", minimum, maximum });
const real = (minimum, maximum) => ({ type: "number", minimum, maximum });
const project = { project_dir: { ...text, description: "Project directory. Use an absolute local path." } };
const spec = (name, description, properties, required, readOnly = false, production = false) => ({
  name: "cinecore_" + name, description,
  annotations: { readOnlyHint: readOnly, destructiveHint: false, openWorldHint: ["studio_discover", "studio_acquire"].includes(name) },
  inputSchema: { type: "object", properties, required, additionalProperties: false },
  production,
});
const catalog = [
  spec("doctor", "Locate CineCore and its optional tools. Does not load models or inspect media.", {}, [], true),
  spec("studio_genres", "Return built-in genre rules. Custom genre definitions live in studio.json.", {}, [], true),
  spec("studio_modes", "Return all five editorial effort policies. Each retains the footage, evidence and rights checks.", {}, [], true),
  spec("studio_route", "Route a completed Studio report to the cheapest safe editorial modes by measured beat risk.",
    { report: text, out: text, escalation_mode: { ...text, enum: ["high", "xhigh", "max"] },
      high_fraction: real(0, 1), low_fraction: real(0, 1) }, ["report"], false, false),
  spec("studio_guide", "Return the machine-readable first-run workflow and, when project_dir is supplied, the project's next stage. CineCore is the local evidence/edit engine and the agent remains director. Preserve a coherent supplied premix as source_control before making txt_independent or hybrid audio.",
    { project_dir: text, topic: { ...text, enum: ["start", "search", "evidence", "sound", "delivery", "reel"] } }, [], true),
  spec("studio_start", "Start or resume a movie project without exposing CineCore internals. A new project needs genre and intent. An existing project only needs project_dir.",
    { ...project, genre: text, intent: text, mode: { ...text, enum: ["low", "medium", "high", "xhigh", "max"] }, title: text, srt: text, voice: text,
      min_video_percent: number(0, 100) }, ["project_dir"]),
  spec("studio_init", "Create a Studio brief from an existing blueprint.json or a supplied SRT. Never overwrites a brief.",
    { ...project, genre: text, intent: text, srt: text, title: text, voice: text,
      mode: { ...text, enum: ["low", "medium", "high", "xhigh", "max"] },
      min_video_percent: { ...number(0, 100), description: "Default 80% of timeline duration. Change only for an agreed style." } },
    ["project_dir", "genre", "intent"]),
  spec("studio_plan", "Plan offline. Read chapter-plan.json and source-budget.json. Use query_offset=next_query_offset for the next page of this revision. Review video terms before discovery. Omit out_dir for a fresh folder.",
    { ...project, out_dir: text, strict: flag, query_offset: number(0, 1_000_000) }, ["project_dir"]),
  spec("studio_check", "Recompute all release gates. Pass solved to detect changed plans, or beat for one detailed decision. REVIEW and BLOCK return structured reasons.",
    { ...project, solved: text, beat: number(0, Number.MAX_SAFE_INTEGER) }, ["project_dir"], true),
  spec("studio_index", "Import UTF-8 JSONL discovery records into a local CineCore SQLite catalog. Does not fetch links.",
    { input: text, catalog: text }, ["input", "catalog"]),
  spec("studio_discover", "Rank metadata. Use sweep=true for the reviewed list. online=true sends reviewed public terms only. Set duration_minutes or candidate_target for the required source breadth. max_requests caps the whole call. Resume a pending sweep with resume=<previous output>, the same plan and a new out. No download or approval.",
    { plan: text, out: text, catalog: text, online: flag, language: { ...text, pattern: "^[a-z]{2,3}$" },
      max_requests: number(0, 5000), offset: number(0, 4096), batch: number(1, 256), limit: number(1, 40),
      duration_minutes: real(0.01, 240), candidate_target: number(1, 100000),
      sweep: flag, resume: text },
    ["plan", "out"]),
  spec("media_index", "Production only. Index and deduplicate local videos, audio and images. Inventory is independent of timeline coverage.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("audio_strategy", "Measure a local media file and route approved premix to source_control_candidate or new work to production_mix. Signal-level only, no voice or music invention.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("production_mix", "Production only. Build a deterministic dialogue-first master from explicit voice, music, SFX and room-tone layers, then write an audio QC report.",
    { plan: text, out: text }, ["plan", "out"], false, true),
  spec("audio_audit", "Production only. Audit a rendered master for duration, peak, silence, finite samples and mono safety.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("sound_editorial", "Production only. Turn a beat map into a four-stem sound spotting plan with reveal silence, pre-lap, tails and action-locked SFX.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("sound_critic", "Production only. Score a rendered master against its editorial sound plan and return concrete revision triggers.",
    { input: text, plan: text, out: text }, ["input", "plan", "out"], false, true),
  spec("studio_reel", "Production only. Render an agent-authored frame-accurate workprint with an optional safe picture cache. This is a review render, not a release gate.",
    { plan: text, out_dir: text, mode: { ...text, enum: ["low", "medium", "high"] }, cache: flag },
    ["plan", "out_dir"], false, true),
  spec("studio_acquire", "Production only. Register authorized local videos in place, or fetch individually cleared picks from video_queue with online=true. Writes receipt, bindings, sources and a metadata vault. Add the relative batch to footage_batches and inspect trims.",
    { local_dir: text, discovery: text, picks: text, online: flag, out_dir: text,
      max_file_mib: number(1, 2048), max_total_mib: number(1, 8192) },
    ["out_dir"], false, true),
  spec("inspect_clip", "Production only. Extract a timestamped local filmstrip and waveform for a short clip. Times in seconds. Read the image separately. This tool does not certify the content.",
    { input: text, out: text, start: { type: "number", minimum: 0, maximum: 86400 },
      end: { type: "number", minimum: 0, maximum: 86400 }, fps: number(1, 5) },
    ["input", "out", "start", "end"], false, true),
  spec("studio_export", "Production only. Check the current project, exact saved timeline and digests, then create editable drafts. Can render graphics and process local media.",
    { ...project, solved: text, out_dir: text, drafts_root: text, register_in_capcut: flag },
    ["project_dir", "solved", "out_dir"], false, true),
];

// Safe default for direct launches. Legacy tools stay opt-in via `all`.
const mode = process.env.CINECORE_MCP_MODE || "studio";
export const studioInstructions = "Start with cinecore_studio_guide(project_dir), then cinecore_studio_start. Work only on movie data. Never inspect or edit the engine. Read the ordered chapter map, page the unchanged schedule with next_query_offset, preserve rights and exact trim evidence. For new work build production_mix from voice, music, SFX and room tone. Treat a supplied premix as source_control_candidate until approved, then compare it with txt_independent and hybrid. REVIEW and BLOCK close export. " + (mode === "plan"
  ? "Offline planning only. Local catalog matches are metadata. Public search and media tools require a studio connection."
  : "Use cinecore_studio_discover with sweep for reviewed terms. Check actual requests and pending_requests. Resume incomplete web sweeps. Acquire cleared films and inspect exact trims. Never fill gaps with a slideshow.");
if (!["plan", "studio", "all"].includes(mode)) throw new Error("Expected CINECORE_MCP_MODE=plan, studio or all");
export const legacyEnabled = mode === "all";
export const studioTools = catalog.filter(t => mode !== "plan" || !t.production).map(t => {
  const { production, ...tool } = t;
  if (mode === "plan" && tool.name === "cinecore_studio_discover") {
    const properties = { ...tool.inputSchema.properties };
    delete properties.online;
    delete properties.max_requests;
    delete properties.resume;
    return { ...tool, description: "Offline catalog only. Use sweep=true for the complete reviewed list. For authorized web search reconnect in the studio profile.",
      annotations: { ...tool.annotations, openWorldHint: false },
      inputSchema: { ...tool.inputSchema, properties, required: ["plan", "out", "catalog"] } };
  }
  return tool;
});

const fail = (message) => ({ isError: true, content: [{ type: "text", text: String(message).slice(0, 1800) }] });

export async function studioDispatch(name, args, run) {
  const tool = studioTools.find(t => t.name === name);
  if (!tool) return legacyEnabled ? null : fail("Tool unavailable in this CineCore profile.");
  const { required, properties } = tool.inputSchema;
  if (!args || typeof args !== "object" || Array.isArray(args)) return fail("Expected an argument object.");
  for (const key of required) if (!Object.hasOwn(args, key)) return fail("Missing argument " + key);
  const argv = [name.replace(/^cinecore_/, "").replaceAll("_", "-")];
  for (const [key, value] of Object.entries(args)) {
    if (!Object.hasOwn(properties, key)) return fail("Unknown argument " + key);
    const rule = properties[key];
    if (rule.type === "boolean") {
      if (typeof value !== "boolean") return fail("Expected a boolean for " + key);
      if (value) argv.push("--" + key.replaceAll("_", "-"));
      continue;
    }
    if (rule.type === "integer" || rule.type === "number") {
      if (!Number.isFinite(value) || (rule.type === "integer" && !Number.isSafeInteger(value)) ||
          value < rule.minimum || value > rule.maximum) return fail("Invalid number for " + key);
    } else if (typeof value !== "string" || !value.trim() || value.length > rule.maxLength || value.includes("\0")
      || (rule.pattern && !new RegExp(rule.pattern).test(value)) || (rule.enum && !rule.enum.includes(value))) {
      return fail("Invalid text for " + key);
    }
    argv.push("--" + key.replaceAll("_", "-") + "=" + String(value));
  }
  if (name === "cinecore_studio_discover" && !args.online && !args.catalog) return fail("Specify a local catalog.");
  if (name === "cinecore_studio_discover" && ((args.sweep && args.offset) || (args.resume && !(args.online && args.sweep)))) {
    return fail("Use sweep without offset. Resume requires online=true and sweep=true.");
  }
  if (name === "cinecore_studio_acquire" &&
      ((!args.local_dir && !args.online) || (args.local_dir && (args.online || args.discovery || args.picks)) ||
       (args.online && (!args.discovery || !args.picks)))) {
    return fail("Use local_dir, or online with discovery and picks.");
  }
  if (name === "cinecore_inspect_clip") {
    if (args.end <= args.start || args.end - args.start > 60) return fail("Choose a positive trim of at most 60 seconds.");
    argv.push("--json");
  }
  const result = await run(argv);
  let parsed;
  try {
    parsed = JSON.parse(result.stdout);
  } catch {
    if (result.code !== 0) return fail(result.stderr || result.stdout || "CineCore failed.");
    // Some production workers report progress before the final one-line JSON.
    try { parsed = JSON.parse(result.stdout.split(/\r?\n/).at(-1)); }
    catch { return fail("Expected a JSON result from CineCore. Check the binary version."); }
  }
  if (parsed === null || typeof parsed !== "object") return fail("Invalid Studio result.");
  if (name === "cinecore_studio_modes") parsed = { modes: parsed };
  if (name === "cinecore_doctor") parsed.mcp = {
    profile: mode, web_metadata_opt_in: mode !== "plan", media_tools: mode !== "plan",
    workflow: studioInstructions,
  };
  const content = JSON.stringify(parsed);
  if (content.length > 64000) return fail("Response too large. Read the local per-beat report in the plan folder.");
  return { isError: result.code !== 0, structuredContent: parsed, content: [{ type: "text", text: content }] };
}
