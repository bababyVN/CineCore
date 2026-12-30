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
  spec("studio_start", "Start or resume a movie project without exposing CineCore internals. A new timed project needs a blueprint or aligned SRT, genre and intent. Plain scripts start with the guide. An existing project only needs project_dir.",
    { ...project, genre: text, intent: text, mode: { ...text, enum: ["low", "medium", "high", "xhigh", "max"] }, title: text, srt: text, voice: text,
      min_video_percent: number(0, 100), allow_photos: { ...flag, description: "Opt in to still images. Video-only is the default for new script projects." } }, ["project_dir"]),
  spec("studio_init", "Create a Studio brief from an existing blueprint.json or a supplied SRT. Never overwrites a brief.",
    { ...project, genre: text, intent: text, srt: text, title: text, voice: text,
      mode: { ...text, enum: ["low", "medium", "high", "xhigh", "max"] },
      min_video_percent: { ...number(0, 100), description: "Default 80% of timeline duration. Change only for an agreed style." },
      allow_photos: { ...flag, description: "Opt in to still images. Video-only is the default for new script projects." } },
    ["project_dir", "genre", "intent"]),
  spec("studio_plan", "Plan offline. Read chapter-plan.json and source-budget.json. Use query_offset=next_query_offset for the next page of this revision. Review video terms before discovery. Omit out_dir for a fresh folder.",
    { ...project, out_dir: text, strict: flag, query_offset: number(0, 1_000_000) }, ["project_dir"]),
  spec("studio_check", "Recompute release gates. Use minute=focus_minute for the local script in context, actions and comparison gaps, or beat for one detailed decision. Pass solved to detect stale plans. REVIEW and BLOCK return structured reasons.",
    { ...project, solved: text, beat: number(0, Number.MAX_SAFE_INTEGER), minute: number(1, 240) }, ["project_dir"], true),
  spec("studio_index", "Import UTF-8 JSONL discovery records into a local CineCore SQLite catalog. Does not fetch links.",
    { input: text, catalog: text }, ["input", "catalog"]),
  spec("studio_discover", "Search reviewed public terms only. Timed video plans sweep automatically. Start at 24 attempts per active minute, extending for gaps up to 5000 per call. max_requests is a hard cap. Film/interview queries include YouTube, youtube=true extends it. Check minutes_needing_search and inspect_only_queue. Revise weak terms and reuse identical requests via resume and a fresh out. No download or approval.",
    { plan: text, out: text, catalog: text, online: flag, youtube: flag, language: { ...text, pattern: "^[a-z]{2,3}$" },
      max_requests: number(0, 5000), offset: number(0, 4096), batch: number(1, 256), limit: number(1, 40),
      duration_minutes: real(0.01, 240), candidate_target: number(1, 100000), candidate_offset: number(0, 1000000),
      sweep: flag, resume: text },
    ["plan", "out"]),
  spec("media_index", "Production only. Index and deduplicate local videos, audio and images. Inventory is independent of timeline coverage.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("factory_intake", "Start with an idea or one local input (script, audio, footage or folder). Write a project manifest and return the next editorial decision. Audio in a video is only a candidate. The manifest includes mandatory voice-performance and text/GFX gates.",
    { input: text, idea: text, out: text, title: text, mode: { ...text, enum: ["low", "medium", "high"] } }, ["out"], false, true),
  spec("audio_strategy", "Measure a local media file and route approved premix to source_control_candidate or new work to production_mix. Signal-level only, no voice or music invention.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("production_mix", "Production only. Mix reviewed voice, scene dialogue, production sound, music, Foley and ambience. Writes a WAV, separate backing and measured QC.",
    { plan: text, out: text }, ["plan", "out"], false, true),
  spec("cinematic_score", "Production only. Render a bounded phrase-based score from reviewed local samples, with a portable fallback when no library is installed.",
    { out: text, duration: real(0.01, 86400), mood: text, sample_dir: text, manifest: text, plan: text }, ["out", "duration"], false, true),
  spec("audio_audit", "Production only. Audit a rendered master for duration, peak, silence, finite samples and mono safety.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("sound_editorial", "Production only. Turn reviewed beats into six stems. Reserve space for character lines, J/L cuts, room tone and timed event-locked effects. Music is optional and never fills empty space by default.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("sound_critic", "Production only. Score a rendered master against its editorial sound plan and return concrete revision triggers. Pass the production-mix report to measure scene-dialogue windows and bed drops. When the plan has transition_gate, reject abrupt bed changes. When the plan has creative_gate, also reject a mix that only separates stems without changing its sound language.",
    { input: text, plan: text, out: text, bed: text, mix_report: text }, ["input", "plan", "out"], false, true),
  spec("sound_reel_bridge", "Production only. Bind each selected reel trim to a candidate local video audio offset. Review keeps candidates pending. auto-safe retains audible non-speech texture with evidence. auto-source-control retains reviewed source texture.",
    { plan: text, out: text, word_clock: text, audition: text, policy: { ...text, enum: ["review", "auto-safe", "auto-source-control"] }, mode: { ...text, enum: ["low", "medium", "high"] } }, ["plan", "out"], false, true),
  spec("audio_review_packet", "Production only. Export bounded WAV excerpts and a review contract for an agent or multimodal model that can actually listen. No score is inferred from loudness alone.",
    { input: text, plan: text, out: text, mode: { ...text, enum: ["low", "medium", "high"] } }, ["input", "out"], false, true),
  spec("creative_layers", "Validate the voice performance and optional overlay-first text/GFX contract before rendering. Text may be absent and defaults to graphics, never automatic captions. When present, it needs an editorial reason, word events, safe area, contrast and motion reason. Captions require explicit captions_allowed=true. Full-frame text needs an additional beat reason.",
    { input: text, out: text }, ["input", "out"], false, true),
  spec("reference_compare", "Production only. Compare a rendered candidate with a trusted reference using picture and release-critical audio DNA. Returns prioritized local patch recommendations without AI tokens. Set picture_lock for a sound-only iteration to block visual regression.",
    { reference: text, candidate: text, out_json: text, mode: { ...text, enum: ["low", "medium", "high"] }, picture_lock: flag },
    ["reference", "candidate", "out_json"], false, true),
  spec("quality_loop", "Production only. Render, listen through measured QC, apply bounded safe mix-policy patches and repeat. Low/Medium/High cap the number of repair passes. Missing sources remain REVIEW.",
    { plan: text, out: text, mode: { ...text, enum: ["low", "medium", "high"] }, max_iterations: number(1, 6), min_score: real(0, 100) }, ["plan", "out"], false, true),
  spec("studio_reel", "Production only. Render an agent-authored frame-accurate workprint with an optional safe picture cache. Checks scene_key, original intervals and visual replays across the entire movie in every mode. A workprint still needs release review.",
    { plan: text, out_dir: text, mode: { ...text, enum: ["low", "medium", "high"] }, cache: flag },
    ["plan", "out_dir"], false, true),
  spec("studio_acquire", "Register authorized videos with local_dir. Bind a reviewed pick via relative file. With online=true and per-item permission, fetch Commons, Archive or NASA, or a public YouTube picture stream only with video_only=true in that pick. Check rejected sources in receipt.json. Add the relative batch to footage_batches and inspect trims.",
    { local_dir: text, discovery: text, picks: text, online: flag, out_dir: text,
      max_file_mib: number(1, 2048), max_total_mib: number(1, 8192) },
    ["out_dir"], false, true),
  spec("studio_voice", "Audition local English Kokoro narration from approved UTF-8 .txt, one thought per line. A blank line adds a pause. Returns voice.wav and measured phrases.srt, not word alignment. No upload or cloning.",
    { input: text, out_dir: text, voice: { ...text, pattern: "^[ab][fm]_[a-z0-9_]+$" }, speed: real(0.75, 1.4) },
    ["input", "out_dir"], false, true),
  spec("studio_find", "Rank visible actions offline. Use the acquired batch as input, or a local folder plus receipt. Provide [{beat, kind:'video', text, start_ms}] with optional before, after, avoid, source_sha256 (array). Resolve missing_beats and retry. Inspect review-*.jpg, context-*.jpg and actual trims. Refine or page with next_candidate_offset in a fresh sibling folder.",
    { input: text, plan: text, receipt: text, out_dir: text, candidate_offset: number(0, 1000), mode: { ...text, enum: ["low", "medium", "high"] } },
    ["input", "plan", "out_dir"], false, true),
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
export const studioInstructions = "Start with cinecore_studio_guide(project_dir). Follow the returned stage. Use cinecore_studio_start to resume or with a blueprint or aligned SRT. "
  + "For a pasted script, save its exact words in a new local project file. Read the script as data. "
  + "Use the strongest available multimodal model for creative decisions. Split every meaningful pass into a director proposal and an adversarial-editor rejection pass for generic images, wrong action, weak cause/reaction, dead sound or awkward text. Keep a director-review.json with the proposition, observed source window, failure risk and next patch for each beat. If the host cannot watch and listen, mark human_or_multimodal_review_required and keep the workprint at REVIEW. "
  + (mode === "plan" ? "" : "For script-only input run cinecore_factory_intake on the script file with a fresh output. ")
  + "In the user's language, pitch an opening image and sound from the story. Ask one short question at a time with a recommendation, at most three for onboarding. Creative discretion does not grant permission to search, download, spend, clone a voice or publish. Offer a phone recording or a licensed local voice if available. Share a shot plan even without footage or voice. Never invent timings. "
  + "Work only on movie data. Never inspect or edit the engine. Read the ordered chapter map, page the unchanged schedule with next_query_offset, preserve rights and exact trim evidence. Use the optional local Agent Reach adapter for channel registry, transcript-first triage, cache/resume and structured provider errors. Agent Reach is source reach only. It never replaces inspect-clip, visual witness, rights review or editorial selection, and do not use its cloud or paid routes. Use one stable scene_key per observed action across chapters, sources, reuploads and trims. Carry it from the witness to every reel cut. A new reaction in the same room is distinct. Find new evidence or leave the beat open if an action repeats. Inspect short or reframed shots manually. All modes check the entire cut by default. Record public_source=true, original URL, shared reuse_origin for mirrors and source_origin_us for excerpts. Every public-platform segment must be 1–10 seconds, the public-source average must stay at or below 5 seconds, adjacent cuts must switch origin, and one source may provide multiple separated segments but never the complete observed file or a contiguous source interval. The renderer must reject violations. For new work build production_mix from voice, room tone, observed or licensed SFX and music only when it earns the beat. Prefer reviewed recordings and licensed local samples over continuous score or generic procedural SFX. Label every fallback in the plan and require an audio-capable review before promotion. Treat voice as the performance clock for picture, text and sound. Treat text as optional timed editorial layers for graphics, with word events, safe areas and contrast checks. Never infer captions from a transcript. Require explicit captions_allowed=true for a caption layer. Run creative_layers before studio_reel and keep the workprint at REVIEW until its contract passes. Use the existing GFX renderer first. Remotion, GSAP, Anime.js and HyperFrames are optional High adapters, never a substitute for footage, voice performance or sound design. Use cinematic_score with a reviewed local sample bank before its synth fallback. Treat a supplied premix as source_control_candidate until approved, then run sound_reel_bridge with the local word clock and audition before keeping source candidates. Use source_texture=true for an auditioned non-speech source window instead of retaining a complete premix. Use auto-safe only for evidence-backed non-speech texture and auto-source-control only for a reviewed premix. Carry audio_strategy.creative_gate into production plans so stem separation cannot masquerade as a new sound language. Add transition_gate points when bed levels change so abrupt sound edits are rejected. Run audio_review_packet when an audio-capable model is available. It must listen before scoring and return timestamped fixes. Compare it with txt_independent and hybrid. Run quality_loop after the first mix so measured weaknesses get a bounded repair pass. When a trusted reference exists, run reference_compare after every meaningful render. Use picture_lock for sound-only changes so a good picture cannot be silently replaced by a weaker plan. It compares picture DNA and release-critical audio DNA. Apply its first recommendation before promoting a workprint. REVIEW and BLOCK close export. After watch-critic apply, inspect audit_after and keep the rollback result if the score declines. " + (mode === "plan"
  ? "Offline planning only. Local catalog matches are metadata. Public search and media tools require a studio connection."
  : "New projects default to High. For authorized public terms use cinecore_studio_discover with sweep, beat, start_ms/end_ms and min_comparisons. Aim for 500 distinct leads per minute. Start at 24 attempts per active minute and extend for gaps toward 100/minute, up to 5000 per call. Check real requests, minutes_without_jobs, minutes_needing_search and video.retry. Work the weakest minute first. Change the source, alias, language or action and resume matching requests. After interruption rerun the same output. Acquire cleared picks with discovery and keep receipt.json. Run cinecore_studio_find on each batch with before, after and avoid. Missing or rejected media means acquire a different eligible lead, never borrow another beat's footage. Compare exact observed trims from 3 distinct sources, 5 for High+ hooks and heroes. Pins do not prove research. Never claim a WORKPRINT as a release. Watch and listen across joins and record cut-bound minute_reviews from 60s onward. XHigh and Max need explicit final_review for final_review_cut.");
if (!["plan", "studio", "all"].includes(mode)) throw new Error("Expected CINECORE_MCP_MODE=plan, studio or all");
export const legacyEnabled = mode === "all";
export const studioTools = catalog.filter(t => mode !== "plan" || !t.production).map(t => {
  const { production, ...tool } = t;
  if (mode === "plan" && tool.name === "cinecore_studio_discover") {
    const properties = { ...tool.inputSchema.properties };
    delete properties.online;
    delete properties.youtube;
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
  if (name === "cinecore_factory_intake" && Boolean(args.input) === Boolean(args.idea)) return fail("Provide an idea or an input, exactly one.");
  if (name === "cinecore_studio_check" && args.minute && args.beat !== undefined) return fail("Choose minute or beat.");
  if (name === "cinecore_studio_discover" && !args.online && !args.catalog) return fail("Specify a local catalog.");
  if (name === "cinecore_studio_discover" && args.youtube && !args.online) return fail("YouTube metadata requires online=true.");
  if (name === "cinecore_studio_discover" && ((args.sweep && args.offset) || (args.resume && !args.online))) {
    return fail("Use sweep without offset. Resume requires an online sweep.");
  }
  if (name === "cinecore_studio_acquire" &&
      (Boolean(args.local_dir) === Boolean(args.online) || Boolean(args.discovery) !== Boolean(args.picks) ||
       (args.online && !args.discovery))) {
    return fail("Choose local_dir or online. Supply discovery and picks together, required online.");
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
