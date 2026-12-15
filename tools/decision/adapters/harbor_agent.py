"""Install on the operator's runner only. Model tools dispatch through BaseEnvironment."""

import asyncio
import json
import os
import shlex
from pathlib import Path

import agent
from adapters import rust_agent
from harbor.agents.base import BaseAgent
from harbor.models.task.config import NetworkMode, TaskConfig
from harbor.models.task.verifier_mode import resolve_effective_verifier_env_config

REGISTRY = "terminal-bench/terminal-bench@5"


def verify_task(task):
    # Resolve inherited environments using the same schema as the pinned CLI.
    cfg = TaskConfig.model_validate_toml((task / "task.toml").read_text())
    for phase in [cfg, *(cfg.steps or [])]:
        if any(p.network_mode not in (None, NetworkMode.NO_NETWORK) for p in (phase.agent, phase.verifier)):
            raise ValueError("network override")
        if phase.verifier.env or phase.verifier.collect:
            raise ValueError("verifier dependencies outside protocol")
    for step in cfg.steps or [None]:
        verifier = resolve_effective_verifier_env_config(cfg, step)
        if verifier is None:
            raise ValueError("unverified separation")
        for env in (cfg.environment, verifier):
            if (
                env.network_mode != NetworkMode.NO_NETWORK
                or env.gpus
                or env.gpu_types
                or env.tpu
                or env.env
                or env.mcp_servers
            ):
                raise ValueError("requires independent environment review")
    if any(p.name.lower().endswith(("compose.yml", "compose.yaml")) for p in task.rglob("*")):
        raise ValueError("multi-service task outside protocol")


class DecisionAgent(BaseAgent):
    @staticmethod
    def name():
        return "decision"

    def version(self):
        return "1"

    async def setup(self, environment):
        pass

    async def run(self, instruction, environment, context):
        loop = asyncio.get_running_loop()

        def execute(name, args, timeout, size):
            if name == "terminal":
                cmd = args["command"]
            elif name == "read":
                cmd = "cat -- " + shlex.quote(args["path"])
            elif name == "search":
                cmd = "git grep -n -F -- " + shlex.quote(args["pattern"])
            elif name == "patch":
                cmd = "printf %s " + shlex.quote(args["diff"]) + " | git apply -"
            else:
                raise ValueError("unknown tool")
            bounded = "bash -o pipefail -c " + shlex.quote(
                "bash -c " + shlex.quote(cmd) + f" 2>&1 | head -c {size + 1}"
            )
            future = asyncio.run_coroutine_threadsafe(
                environment.exec(command=bounded, timeout_sec=max(1, int(timeout))), loop
            )
            try:
                result = future.result(timeout=timeout)
            except TimeoutError:
                future.cancel()
                raise
            output = (result.stdout or "") + (result.stderr or "")
            return result.return_code, output[:size] + ("\n[truncated]" if len(output) > size else "")

        # Supplied by trusted process configuration, never mounted into the environment.

        options = json.loads(os.environ["DECISION_TRIAL"])
        data = await asyncio.to_thread(
            (rust_agent if os.environ.get("AMD_AGENT_BINARY") else agent).solve,
            instruction,
            options["arm"],
            options["seed"],
            options["limits"],
            "http://127.0.0.1:18971",
            execute,
        )
        context.n_output_tokens = data["generated"]
        counts = data.get("counters")
        if counts:
            context.n_cache_tokens = counts["cached"]
            context.n_input_tokens = counts["prefill"] + counts["cached"]
        elif "calls" in data:
            context.n_cache_tokens = sum(c["cache_n"] for c in data["calls"])
            context.n_input_tokens = context.n_cache_tokens + sum(c["prompt_n"] for c in data["calls"])
        (Path(self.logs_dir) / "timings.json").write_text(json.dumps(data))
