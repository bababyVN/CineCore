from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def test_studio_mcp_exposes_duration_breadth_and_forwards_it():
    script = r'''
      import { studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      const result = await studioDispatch("cinecore_studio_discover", {
        plan: "queries.json", out: "hits.json", online: true, sweep: true,
        duration_minutes: 30, candidate_target: 15000, max_requests: 4050, limit: 40
      }, async (argv) => {
        captured = argv;
        return { code: 0, stdout: JSON.stringify({ ok: true }), stderr: "" };
      });
      console.log(JSON.stringify({ captured, result: result.structuredContent }));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(
        ["node", "--input-type=module", "-e", script],
        cwd=ROOT, env=env, text=True, capture_output=True, check=True,
    )
    value = json.loads(proc.stdout)
    assert "--duration-minutes=30" in value["captured"]
    assert "--candidate-target=15000" in value["captured"]
    assert "--max-requests=4050" in value["captured"]
    assert "--limit=40" in value["captured"]


def test_mcp_schema_allows_full_discovery_budget():
    script = r'''
      import { studioTools } from "./mcp/studio.mjs";
      const tool = studioTools.find((x) => x.name === "cinecore_studio_discover");
      console.log(JSON.stringify(tool.inputSchema.properties));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(
        ["node", "--input-type=module", "-e", script],
        cwd=ROOT, env=env, text=True, capture_output=True, check=True,
    )
    props = json.loads(proc.stdout)
    assert props["max_requests"]["maximum"] == 5000
    assert props["duration_minutes"]["type"] == "number"
    assert props["candidate_target"]["maximum"] == 100000

