"""Persistent GPU resources for stateless FormFrame cloth steps using upstream NeDO."""

import math
import sys
from dataclasses import replace
from functools import lru_cache
from pathlib import Path

import numpy as np
import torch


@lru_cache(maxsize=1)
def _runtime(root):
    # The worker owns one trusted installation, never a path supplied by a scene.
    sys.path.insert(0, str(root))
    from nedo.config import inference_weights, load_checkpoint, load_config, resolve_device
    from nedo.nn.network import LearnedOptimizer

    device = resolve_device()
    cfg = load_config(root / "config.yaml")
    weights = inference_weights(load_checkpoint(root / "checkpoints" / "2026-12-05.pt"))
    network = LearnedOptimizer(**weights["config"]["network"]).to(device).eval()
    network.load_state_dict(weights["network"])
    return device, cfg, network


def _triples(name, data, dtype, count=None):
    if data.dtype != dtype or data.ndim != 2 or data.shape[1] != 3:
        raise ValueError(f"{name} must have shape (N, 3) and dtype {dtype.__name__}")
    if count is not None and len(data) != count:
        raise ValueError(f"{name} must contain {count} rows")
    if dtype == np.float32 and not np.isfinite(data).all():
        raise ValueError(f"{name} contains non-finite coordinates")


class Solver:
    def __init__(self, root: Path, rest, faces, pins, body_faces, config: dict):
        _triples("rest", rest, np.float32)
        _triples("faces", faces, np.int32)
        _triples("body_faces", body_faces, np.int32)
        self.count = len(rest)
        if pins.dtype != np.bool_ or pins.shape != (self.count,):
            raise ValueError("pins must contain one boolean per cloth vertex")
        if not len(faces) or faces.min() < 0 or faces.max() >= self.count:
            raise ValueError("cloth needs triangles with valid vertex indices")
        if not np.bincount(faces.ravel(), minlength=self.count).all():
            raise ValueError("cloth has vertices without incident triangles")
        if len(body_faces) and body_faces.min() < 0:
            raise ValueError("body triangles have negative indices")
        self.body_max = int(body_faces.max()) if len(body_faces) else -1
        if config.keys() - {"sheet_density"}:
            raise ValueError("unsupported NeDO material override")

        self.device, self.cfg, self.network = _runtime(root.resolve(strict=True))
        if "sheet_density" in config:
            density = config["sheet_density"]
            if not math.isfinite(density) or density <= 0:
                raise ValueError("invalid sheet density")
            # Terra's wind-loaded sheets require higher in-plane stiffness
            # than the soft garment in the upstream example. Units are N/m.
            material = replace(self.cfg.material, density=density, tri_ke=500., tri_ka=1000.)
            self.cfg = replace(self.cfg, material=material)
        from nedo.model import ModelBuilder

        self.builder = ModelBuilder(
            self._gpu(rest), self._gpu(faces).long(), pinned=self._gpu(pins)
        )
        self.body_faces = self._gpu(body_faces).long()
        self.key = None
        self.solver = None

    def _gpu(self, array):
        return torch.tensor(array, device=self.device).contiguous()

    def _prepare(self, dt, gravity, body_count):
        from nedo.solver.solver import Solver as NeDO

        # Match the checkpoint's timestep even for coarse render/animation frames.
        ratio = dt / self.cfg.physics.dt
        count = max(1, math.ceil(ratio - 1e-6 * ratio))
        key = (dt / count, gravity, body_count)
        if key != self.key:
            physics = replace(self.cfg.physics, dt=key[0], gravity=gravity)
            model = self.builder.build(
                self.cfg.material, physics, filter_rings=self.cfg.solver.filter_rings
            )
            self.solver = NeDO(
                model, self.network, self.body_faces,
                config=self.cfg.solver, prescribe_pins=True,
            )
            self.key = key
        return count

    @torch.no_grad()
    def step(self, positions, velocities, targets, body, next_body, dt, gravity):
        from nedo.state import Control, State

        _triples("positions", positions, np.float32, self.count)
        _triples("velocities", velocities, np.float32, self.count)
        _triples("targets", targets, np.float32, self.count)
        _triples("body", body, np.float32)
        _triples("next_body", next_body, np.float32, len(body))
        if self.body_max >= len(body) or (self.body_max == -1 and len(body)):
            raise ValueError("body vertices do not match the collider topology")
        if not (0 < dt <= 1 and math.isfinite(gravity) and gravity >= 0):
            raise ValueError("expected dt in (0, 1] seconds and finite nonnegative gravity")

        count = self._prepare(dt, gravity, len(body))
        # Graph residency is keyed on State identity. Start each incoming frame
        # with fresh optimizer history, previous velocity and collision snapshot.
        state = State(self._gpu(positions), self._gpu(velocities))
        start, end = self._gpu(body), self._gpu(next_body)
        if self.solver.has_pins:
            indices = self.solver.pin_indices
            initial = state.positions[indices]
            goal = self._gpu(targets)[indices]
        controls = []
        previous = start
        for i in range(1, count + 1):
            current = end if i == count else torch.lerp(start, end, i / count)
            pins = None
            if self.solver.has_pins:
                pins = goal if i == count else torch.lerp(initial, goal, i / count)
            controls.append(Control(previous, current, pins))
            previous = current
        self.solver.step_many(state, controls, compute_last_energy=False)
        if self.solver.has_pins:
            state.positions[indices] = goal
            state.velocity[indices] = (goal - initial) / dt
        result = state.positions.cpu().numpy(), state.velocity.cpu().numpy()
        if not all(np.isfinite(array).all() for array in result):
            raise FloatingPointError("NeDO returned non-finite cloth state")
        return result
