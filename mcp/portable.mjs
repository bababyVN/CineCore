// Appended at build time to the Studio-only dispatcher. No listening socket,
// repository lookup, file manager, command interpreter or legacy tool table.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

function executeStudio(args) {
  return new Promise((resolve) => {
    const child = spawn(process.env.CINECORE_OPERATOR_BIN, args, {
      windowsHide: true, stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "", stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", chunk => {
      if (stdout.length <= 1024 * 1024) stdout += chunk;
    });
    child.stderr.on("data", chunk => { stderr = (stderr + chunk).slice(-4096); });
    child.on("error", error => resolve({code: 1, stderr: error.message, stdout: ""}));
    child.on("close", code => resolve({code: code ?? 1, stdout: stdout.trim(), stderr: stderr.trim()}));
  });
}

function respond(id, data) {
  process.stdout.write(JSON.stringify({jsonrpc: "2.0", id, ...data}) + "\n");
}

const lines = createInterface({input:process.stdin, crlfDelay:Infinity});
for await (const line of lines) {
  if (!line.trim()) continue;
  let req;
  try { req = JSON.parse(line); }
  catch {
    respond(null, {error:{code:-32700, message:"Invalid JSON"}});
    continue;
  }
  if (!req || req.jsonrpc !== "2.0" || typeof req.method !== "string") {
    respond(null, {error:{code:-32600, message:"Invalid JSON-RPC request"}});
    continue;
  }
  const {id, method, params} = req;
  if (id === undefined) continue;
  try {
    if (method === "initialize") {
      respond(id, {result:{
        protocolVersion: params?.protocolVersion || "2024-11-05",
        capabilities: {tools:{}},
        serverInfo:{name:"cinecore-studio",version:process.env.CINECORE_OPERATOR_VERSION},
        instructions:studioInstructions,
      }});
    } else if (method === "ping") {
      respond(id, {result:{}});
    } else if (method === "tools/list") {
      respond(id, {result:{tools:studioTools}});
    } else if (method === "tools/call") {
      const result = await studioDispatch(params?.name, params?.arguments ?? {}, executeStudio);
      respond(id, {result:result || fail("Unknown Studio tool.")});
    } else {
      respond(id, {error:{code:-32601, message:"Method not found"}});
    }
  } catch (error) {
    respond(id, {error:{code:-32603, message:String(error.message || error).slice(0, 500)}});
  }
}
