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


def test_mcp_schema_exposes_audio_loop_gates():
    script = r'''
      import { studioTools } from "./mcp/studio.mjs";
      const loop = studioTools.find((x) => x.name === "cinecore_quality_loop");
      const critic = studioTools.find((x) => x.name === "cinecore_sound_critic");
      console.log(JSON.stringify({loop: loop.inputSchema.properties, critic: critic.inputSchema.properties}));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    value = json.loads(proc.stdout)
    assert value["loop"]["mode"]["enum"] == ["low", "medium", "high"]
    assert value["loop"]["max_iterations"]["maximum"] == 6
    assert "mix_report" in value["critic"]


def test_plan_profile_keeps_reference_compare_out_of_offline_tools():
    script = r'''
      import { studioTools } from "./mcp/studio.mjs";
      console.log(JSON.stringify(studioTools.some((x) => x.name === "cinecore_reference_compare")));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "plan"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    assert proc.stdout.strip() == "false"


def test_mcp_quality_loop_forwards_resource_mode():
    script = r'''
      import { studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      await studioDispatch("cinecore_quality_loop", {
        plan: "plan.json", out: "master.wav", mode: "high", max_iterations: 6, min_score: 96
      }, async (argv) => { captured = argv; return { code: 0, stdout: "{}", stderr: "" }; });
      console.log(JSON.stringify(captured));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    argv = json.loads(proc.stdout)
    assert "--mode=high" in argv and "--max-iterations=6" in argv and "--min-score=96" in argv


def test_mcp_exposes_audio_review_and_source_policy():
    script = r'''
      import { studioTools, studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      await studioDispatch("cinecore_audio_review_packet", {
        input: "master.wav", out: "packet", mode: "high"
      }, async (argv) => { captured = argv; return { code: 0, stdout: "{}", stderr: "" }; });
      const bridge = studioTools.find((x) => x.name === "cinecore_sound_reel_bridge");
      const packet = studioTools.find((x) => x.name === "cinecore_audio_review_packet");
      console.log(JSON.stringify({captured, policy: bridge.inputSchema.properties.policy.enum,
                                  packet: packet.inputSchema.properties.mode.enum}));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    value = json.loads(proc.stdout)
    assert "--mode=high" in value["captured"]
    assert value["policy"] == ["review", "auto-safe", "auto-source-control"]
    assert value["packet"] == ["low", "medium", "high"]


def test_mcp_exposes_factory_intake_and_enforces_one_input():
    script = r'''
      import { studioTools, studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      const good = await studioDispatch("cinecore_factory_intake", {
        idea: "hook", out: "factory.json", mode: "medium"
      }, async (argv) => { captured = argv; return { code: 0, stdout: "{}", stderr: "" }; });
      const bad = await studioDispatch("cinecore_factory_intake", {
        idea: "hook", input: "clip.mp4", out: "factory.json"
      }, async () => ({ code: 0, stdout: "{}", stderr: "" }));
      const tool = studioTools.find((x) => x.name === "cinecore_factory_intake");
      console.log(JSON.stringify({captured, has: Boolean(tool), bad: bad.isError}));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    value = json.loads(proc.stdout)
    assert value["has"] and value["bad"]
    assert "--idea=hook" in value["captured"] and "--mode=medium" in value["captured"]


def test_mcp_exposes_reference_compare_and_forwards_audio_gate_mode():
    script = r'''
      import { studioTools, studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      const result = await studioDispatch("cinecore_reference_compare", {
        reference: "ref.mp4", candidate: "candidate.mp4", out_json: "compare.json", mode: "high", picture_lock: true
      }, async (argv) => { captured = argv; return { code: 0, stdout: JSON.stringify({ status: "PASS" }), stderr: "" }; });
      const tool = studioTools.find((x) => x.name === "cinecore_reference_compare");
      console.log(JSON.stringify({captured, has: Boolean(tool), mode: tool.inputSchema.properties.mode.enum,
                                  result: result.structuredContent}));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    value = json.loads(proc.stdout)
    assert value["has"]
    assert value["mode"] == ["low", "medium", "high"]
    assert "reference-compare" in value["captured"]
    assert "--out-json=compare.json" in value["captured"] and "--mode=high" in value["captured"]
    assert "--picture-lock" in value["captured"]
    assert value["has"]


def test_mcp_instructions_carry_voice_text_and_transition_contract():
    script = r'''
      import { studioInstructions } from "./mcp/studio.mjs";
      console.log(studioInstructions);
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    text = proc.stdout
    assert "voice as the performance clock" in text
    assert "timed editorial layers" in text
    assert "transition_gate" in text
    assert "strongest available multimodal model" in text
    assert "adversarial-editor" in text
    assert "human_or_multimodal_review_required" in text
    assert "picture_lock" in text
    assert "scene_key" in text and "across chapters" in text
    assert "source_reuse_policy.enabled=true" not in text


def test_mcp_exposes_creative_layers_and_forwards_contract():
    script = r'''
      import { studioTools, studioDispatch } from "./mcp/studio.mjs";
      let captured = [];
      const result = await studioDispatch("cinecore_creative_layers", {
        input: "creative-input.json", out: "creative-report.json"
      }, async (argv) => {
        captured = argv;
        return { code: 0, stdout: JSON.stringify({ status: "PASS" }), stderr: "" };
      });
      const tool = studioTools.find((x) => x.name === "cinecore_creative_layers");
      console.log(JSON.stringify({captured, has: Boolean(tool), result: result.structuredContent}));
    '''
    env = {**os.environ, "CINECORE_MCP_MODE": "studio"}
    proc = subprocess.run(["node", "--input-type=module", "-e", script], cwd=ROOT,
                          env=env, text=True, capture_output=True, check=True)
    value = json.loads(proc.stdout)
    assert value["has"]
    assert value["captured"] == ["creative-layers", "--input=creative-input.json", "--out=creative-report.json"]
    assert value["result"] == {"status": "PASS"}
