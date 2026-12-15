"""Operator contracts on artificial metadata. No registry, real task, daemon or model."""

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from adapters import live


class Live(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.predictions = {"a": "diff", "b": " ", "c": "diff"}
        self.selected = self.root / "selected.jsonl"
        self.selected.write_text('{"instance_id":"a"}\n{"instance_id":"b"}\n{"instance_id":"c"}\n')
        self.groups = {
            "submitted": ["a", "b", "c"],
            "success": ["a"],
            "failure": ["c"],
            "empty_patch": ["b"],
            "error": [],
            "incomplete": [],
        }

    def save(self, results):
        results.mkdir(exist_ok=True)
        counts = {k: len(v) for k, v in self.groups.items()}
        counts.update({k + "_ids": v for k, v in self.groups.items()})
        (results / "results.json").write_text(json.dumps(counts))
        for key in ["a", "c"]:
            (results / key).mkdir(exist_ok=True)
            (results / key / "report.json").write_text(
                json.dumps({"instance_id": key, "resolved": key == "a"})
            )

    def test_pinned_invocation(self):
        def evaluator(args, cwd, check):
            self.assertEqual(cwd, self.root)
            self.assertTrue(check)
            self.assertEqual(args[1:3], ["-m", "evaluation.evaluation"])
            self.assertEqual(args[-4:], ["--workers", "1", "--overwrite", "0"])
            self.assertEqual(args[args.index("--dataset") + 1], self.selected)
            path = args[args.index("--patch_dir") + 1]
            self.assertEqual(
                json.loads(path.read_text()),
                {k: {"model_patch": diff} for k, diff in self.predictions.items()},
            )
            self.save(args[args.index("--output_dir") + 1])

        with (
            patch("subprocess.check_output", side_effect=[live.REV, b""]),
            patch("subprocess.run", side_effect=evaluator) as run,
        ):
            scores = live.grade(self.root, self.selected, self.root / "out", self.predictions)
            run.assert_called_once()
            self.assertEqual(scores, {"a": 1, "b": 0, "c": 0})

    def test_unmatched_instances_and_hidden_input(self):
        with self.assertRaises(TypeError):
            live.rollout({"problem_statement": "one", "test_patch": "two"}, None, "high", 11, {})
        for preds in ({"a": "diff"}, {**self.predictions, "extra": "diff"}, dict(self.predictions, a=None)):
            with self.assertRaises(ValueError):
                live.check_selection(self.selected, preds)
        self.selected.write_text('{"instance_id":"a"}\n' * 3)
        with self.assertRaises(ValueError):
            live.check_selection(self.selected, {"a": "diff"})

    def test_evaluator_exit_alone_is_insufficient(self):
        for key in ("error", "incomplete", "success", "failure", "empty_patch"):
            self.groups[key].append("c")
            self.save(self.root)
            with self.assertRaises(ValueError):
                live.read_results(self.root, self.predictions)
            self.groups[key].pop()
        self.save(self.root)
        (self.root / "a/report.json").write_text('{"instance_id":"a","resolved":false}')
        with self.assertRaises(ValueError):
            live.read_results(self.root, self.predictions)


@unittest.skipUnless(importlib.util.find_spec("harbor"), "run with pinned Harbor environment")
class Harbor(unittest.TestCase):
    def setUp(self):
        from adapters import harbor_run

        self.adapter = harbor_run
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.task = self.root / "fixture"
        self.task.mkdir()
        self.cfg = self.task / "task.toml"
        self.offline = '[environment]\nnetwork_mode="no-network"\n[verifier]\nenvironment_mode="separate"\n'
        self.cfg.write_text(self.offline)

    def test_effective_separation(self):
        self.adapter.verify_task(self.task)
        step = '[[steps]]\nname="first"\n'
        self.cfg.write_text(self.offline + step)
        self.adapter.verify_task(self.task)
        for override in (
            '[steps.verifier]\nenvironment_mode="shared"',
            '[steps.verifier.environment]\nnetwork_mode="public"',
            '[steps.verifier.environment]\nnetwork_mode="no-network"\ngpus=1',
            '[steps.verifier.environment]\nnetwork_mode="no-network"\n[steps.verifier.environment.env]\nX="Y"',
            '[steps.agent]\nnetwork_mode="public"',
            '[steps.verifier]\nnetwork_mode="public"',
        ):
            self.cfg.write_text(self.offline + step + override)
            with self.assertRaises(ValueError):
                self.adapter.verify_task(self.task)
        self.cfg.write_text('[environment]\nnetwork_mode="no-network"')
        with self.assertRaises(ValueError):
            self.adapter.verify_task(self.task)

    def test_official_trial(self):
        (self.task / "instruction.md").write_text("adapter fixture")
        (self.task / "tests").mkdir()
        (self.task / "tests/test.sh").touch()
        parsed = self.adapter.Task(self.task)
        trial = self.root / "result/job/trial"
        trial.mkdir(parents=True)
        data = {
            "task_name": parsed.name,
            "task_checksum": parsed.checksum,
            "trial_name": "trial",
            "trial_uri": trial.as_uri(),
            "task_id": {"path": str(self.task)},
            "config": {
                "task": {"path": str(self.task)},
                "agent": {"import_path": "adapters.harbor_agent:DecisionAgent"},
            },
            "finished_at": "2026-12-01T10:30:00Z",
            "agent_info": {"name": "decision", "version": "1"},
            "verifier_environment_mode": "separate",
            "verifier_result": {"rewards": {"reward": 0.625}},
        }

        def reward(**changes):
            (trial / "result.json").write_text(json.dumps(dict(data, **changes)))
            return self.adapter.read_reward(trial.parent.parent, parsed)

        self.assertEqual(reward(), 0.625)
        for changed in (
            {"task_checksum": "wrong"},
            {"verifier_environment_mode": "shared"},
            {"verifier_result": None},
            {"finished_at": None},
            {"verifier_result": {"rewards": {"reward": 1.1}}},
        ):
            with self.assertRaises(ValueError):
                reward(**changed)
        self.cfg.write_text(
            self.offline + '[[steps]]\nname="first"\nmin_reward=0.5\n[[steps]]\nname="second"\n'
        )
        for name in ("first", "second"):
            path = self.task / "steps" / name
            path.mkdir(parents=True)
            (path / "instruction.md").write_text("adapter fixture")
        parsed = self.adapter.Task(self.task)
        data["task_checksum"] = parsed.checksum
        first = {"step_name": "first", "verifier_result": data["verifier_result"]}
        second = dict(first, step_name="second")
        self.assertEqual(reward(step_results=[first, second]), 0.625)
        with self.assertRaises(ValueError):
            reward(step_results=[first])
        first["verifier_result"] = {"rewards": {"reward": 0.25}}
        self.assertEqual(reward(step_results=[first], verifier_result=first["verifier_result"]), 0.25)
        with self.assertRaises(ValueError):
            reward(step_results=[first, second])
        (trial.parent / "another").mkdir()
        (trial.parent / "another/result.json").touch()
        with self.assertRaises(ValueError):
            reward()

    def test_allowlist_only(self):
        allow = {
            "registry": self.adapter.REGISTRY,
            "isolated": True,
            "steps_reviewed": True,
            "tasks": [{"path": "fixture", "sha256": self.adapter.tree(self.task)}],
        }
        self.cfg.write_text(self.offline + "\n")
        with patch("subprocess.run") as run:
            for index in (-1, 0, 1, False):
                with self.assertRaises(ValueError):
                    self.adapter.run(self.root, allow, index, {}, self.root / "out")
            run.assert_not_called()
        (self.task / "link").symlink_to(self.cfg)
        with self.assertRaises(ValueError):
            self.adapter.tree(self.task)
