"""Operator allowlist runner. Local task paths only. No registry downloads or upload."""

import hashlib
import json
import os
import subprocess
from importlib.metadata import version
from pathlib import Path

from adapters.harbor_agent import REGISTRY, verify_task
from harbor.models.task.task import Task
from harbor.models.trial.result import TrialResult


def tree(root):
    if root.is_symlink() or not root.is_dir():
        raise ValueError("invalid task directory")
    h = hashlib.sha256()
    for p in sorted(root.rglob("*")):
        if p.is_symlink():
            raise ValueError("unexpected symlink")
        if p.is_file():
            h.update(str(p.relative_to(root)).encode() + b"\x00")
            with p.open("rb") as stream:
                h.update(hashlib.file_digest(stream, "sha256").digest())
        elif not p.is_dir():
            raise ValueError("unsupported task entry")
    return h.hexdigest()


def read_reward(dest, task):
    """Read the sole trusted trial output. Never search the task's files for a reward."""
    paths = list(dest.glob("*/*/result.json"))
    if len(paths) != 1 or any(p.is_symlink() for p in (paths[0], paths[0].parent, paths[0].parent.parent)):
        raise ValueError("expected one official Harbor trial")
    result = TrialResult.model_validate_json(paths[0].read_bytes())
    if (
        not result.finished_at
        or not result.reward_valid
        or result.task_checksum != task.checksum
        or result.task_name != task.name
        or result.agent_info.name != "decision"
    ):
        raise ValueError("invalid Harbor trial")
    if task.config.steps:
        # Harbor 0.28 does not record per-step separation in result.json.
        # The site driver also verifies actual VM isolation before signing.
        steps = result.step_results or []
        if not steps or [s.step_name for s in steps] != [s.name for s in task.config.steps[: len(steps)]]:
            raise ValueError("inconsistent steps")
        for i, step in enumerate(steps):
            if not step.verifier_result or not step.verifier_result.rewards:
                raise ValueError("missing step verifier")
            threshold = task.config.steps[i].min_reward
            limits = threshold if isinstance(threshold, dict) else {"reward": threshold}
            stopped = threshold is not None and any(
                step.verifier_result.rewards.get(key, float("-inf")) < limit
                for key, limit in limits.items()
            )
            if i + 1 < len(task.config.steps) and stopped != (i + 1 == len(steps)):
                raise ValueError("step sequence contradicts stop rule")
    elif result.step_results or result.verifier_environment_mode != "separate":
        raise ValueError("unverified separation")
    rewards = result.verifier_result.rewards
    if set(rewards) != {"reward"} or not 0 <= rewards["reward"] <= 1:
        raise ValueError("expected one bounded reward")
    return rewards["reward"]


def run(root, allowlist, index, trial, dest):
    if (
        version("harbor") != "0.28.0"
        or allowlist["registry"] != REGISTRY
        or allowlist["isolated"] is not True
        or allowlist["steps_reviewed"] is not True
        or type(index) is not int
        or not 0 <= index < len(allowlist["tasks"])
    ):
        raise ValueError("operator verification required")
    matched = allowlist["tasks"][index]
    relative = Path(matched["path"])
    task = root.resolve() / relative
    if (
        relative.is_absolute()
        or not relative.parts
        or ".." in relative.parts
        or task.resolve() != task
        or tree(task) != matched["sha256"]
    ):
        raise ValueError("allowlist mismatch")
    verify_task(task)
    parsed = Task(task)
    dest.mkdir()
    with (dest / "private.log").open("xb") as log:
        subprocess.run(
            [
                "harbor",
                "run",
                "--path",
                task,
                "--agent",
                "adapters.harbor_agent:DecisionAgent",
                "--n-concurrent",
                "1",
                "--max-retries",
                "0",
                "--jobs-dir",
                dest.resolve(),
            ],
            env={**os.environ, "DECISION_TRIAL": json.dumps(trial)},
            stdout=log,
            stderr=log,
            check=True,
        )
    if tree(task) != matched["sha256"]:
        raise ValueError("task changed")
    return read_reward(dest, parsed)
