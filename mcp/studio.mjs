// Typed Studio tools, no shell expansion, models or decoders in the planning profile.
const text = { type: "string", minLength: 1, maxLength: 4096 };
const flag = { type: "boolean", default: false };
const number = (minimum, maximum) => ({ type: "integer", minimum, maximum });
const project = { project_dir: { ...text, description: "Project directory. Use an absolute local path." } };
const spec = (name, description, properties, required, readOnly = false, production = false) => ({
  name: "cinecore_" + name, description,
  annotations: { readOnlyHint: readOnly, destructiveHint: false, openWorldHint: name === "studio_discover" },
  inputSchema: { type: "object", properties, required, additionalProperties: false },
  production,
});
const catalog = [
  spec("doctor", "Locate CineCore and its optional tools. Does not load models or inspect media.", {}, [], true),
  spec("studio_genres", "Return built-in genre rules. Custom genre definitions live in studio.json.", {}, [], true),
  spec("studio_init", "Create a Studio brief from an existing blueprint.json or a supplied SRT. Never overwrites a brief.",
    { ...project, genre: text, intent: text, srt: text, title: text, voice: text }, ["project_dir", "genre", "intent"]),
  spec("studio_plan", "Create a new local Studio handoff with a script, exact trims, audio cues and open issues. Reads JSON and optional style TOML only.",
    { ...project, out_dir: text, strict: flag }, ["project_dir"]),
  spec("studio_check", "Recompute all release gates. Pass solved to detect changed plans, or beat for one detailed decision. REVIEW and BLOCK return structured reasons.",
    { ...project, solved: text, beat: number(0, Number.MAX_SAFE_INTEGER) }, ["project_dir"], true),
  spec("studio_index", "Import UTF-8 JSONL discovery records into a local CineCore SQLite catalog. Does not fetch links.",
    { input: text, catalog: text }, ["input", "catalog"]),
  spec("studio_discover", "Rank untrusted source metadata from a local catalog. Outside planning mode, online=true sends only approved query terms to public search providers. No automatic download or approval.",
    { plan: text, out: text, catalog: text, online: flag, language: { ...text, pattern: "^[a-z]{2,3}$" },
      max_requests: number(0, 300), offset: number(0, 4096), batch: number(1, 256), limit: number(1, 40) },
    ["plan", "out"]),
  spec("studio_export", "Production only. Check the current project, exact saved timeline and digests, then create editable drafts. Can render graphics and process local media.",
    { ...project, solved: text, out_dir: text, drafts_root: text, register_in_capcut: flag },
    ["project_dir", "solved", "out_dir"], false, true),
];

const mode = process.env.CINECORE_MCP_MODE || "all";
if (!["plan", "studio", "all"].includes(mode)) throw new Error("Expected CINECORE_MCP_MODE=plan, studio or all");
export const legacyEnabled = mode === "all";
export const studioTools = catalog.filter(t => mode !== "plan" || !t.production).map(t => {
  const { production, ...tool } = t;
  if (mode === "plan" && tool.name === "cinecore_studio_discover") {
    const properties = { ...tool.inputSchema.properties };
    delete properties.online;
    delete properties.max_requests;
    return { ...tool, annotations: { ...tool.annotations, openWorldHint: false },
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
    if (rule.type === "integer") {
      if (!Number.isSafeInteger(value) || value < rule.minimum || value > rule.maximum) return fail("Invalid integer for " + key);
    } else if (typeof value !== "string" || !value.trim() || value.length > rule.maxLength || value.includes("\0")
      || (rule.pattern && !new RegExp(rule.pattern).test(value)) || (rule.enum && !rule.enum.includes(value))) {
      return fail("Invalid text for " + key);
    }
    argv.push("--" + key.replaceAll("_", "-") + "=" + String(value));
  }
  if (name === "cinecore_studio_discover" && !args.online && !args.catalog) return fail("Specify a local catalog.");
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
  const content = JSON.stringify(parsed);
  if (content.length > 64000) return fail("Response too large. Read the local per-beat report in the plan folder.");
  return { isError: result.code !== 0, structuredContent: parsed, content: [{ type: "text", text: content }] };
}
