"""Scene-script interpreter shared in spirit with the Rust driver (`ff6-host --ref-script`).

The script is a flat list of steps played from a cold boot with real joypad input:

  {"run": N, "hold": ["UP"]}                       run N frames, optionally holding buttons
  {"tap": "A", "frames": 6, "then": 30}            press for `frames`, release for `then`
  {"until": [[field, op, value], ...],             run until every condition holds
      "for": N,                                    ... continuously for N frames (default 1)
      "hold": [...], "tap": {"button": "A", "every": 60, "frames": 6},
      "timeout": 6000}
  {"capture": "name", "kind": "still"|"moving"}    dump a frame + state under this name
  {"checkpoint": "name"}                           (reference only) save-state for fast re-runs

Conditions read the neutral probe (see ff6_probe.probe) plus `dialog_page`, the number of
"waiting for A" pauses seen so far in the current dialog. Ops: == != >= <= and
"stable" (value unchanged for N frames). Both drivers must implement these identically;
neither side is allowed to set game state directly.
"""
import json


class ScriptTimeout(Exception):
    pass


class Tracker:
    """Derived fields that depend on history. Mirrors `RefTracker` in the Rust driver."""

    def __init__(self):
        self.dialog_page = 0
        self._last_dialog = -1
        self._last_wait = False
        self._stable = {}

    def update(self, p):
        if p["dialog_id"] != self._last_dialog:
            self.dialog_page = 0
            self._last_dialog = p["dialog_id"]
            self._last_wait = False
        if p["dialog_wait"] and not self._last_wait:
            self.dialog_page += 1
        self._last_wait = p["dialog_wait"]
        p["dialog_page"] = self.dialog_page
        for k, v in p.items():
            prev = self._stable.get(k)
            self._stable[k] = (v, prev[1] + 1) if prev and prev[0] == v else (v, 1)
        return p

    def stable_frames(self, field):
        return self._stable.get(field, (None, 0))[1]


def check(cond, p, tracker):
    for field, op, value in cond:
        v = p.get(field)
        if op == "==":
            ok = v == value
        elif op == "!=":
            ok = v != value
        elif op == ">=":
            ok = v is not None and v >= value
        elif op == "<=":
            ok = v is not None and v <= value
        elif op == "stable":
            ok = tracker.stable_frames(field) >= value
        else:
            raise ValueError(f"unknown op {op}")
        if not ok:
            return False
    return True


def load(path):
    with open(path) as f:
        return json.load(f)["steps"]


def run_script(steps, driver, on_capture, start_at=None, log=print):
    """driver: object with step(hold) -> probe dict, and optional checkpoint hooks."""
    tracker = Tracker()
    skipping = start_at is not None
    p = None
    for idx, step in enumerate(steps):
        if skipping:
            if step.get("checkpoint") == start_at:
                driver.load_checkpoint(start_at)
                p = tracker.update(driver.step([]))
                skipping = False
            continue
        if "run" in step:
            for _ in range(step["run"]):
                p = tracker.update(driver.step(step.get("hold", [])))
        elif "tap" in step and "until" not in step:
            for _ in range(step.get("frames", 6)):
                p = tracker.update(driver.step([step["tap"]]))
            for _ in range(step.get("then", 0)):
                p = tracker.update(driver.step([]))
        elif "until" in step:
            need = step.get("for", 1)
            tap = step.get("tap")
            streak = 0
            for n in range(step.get("timeout", 6000)):
                hold = list(step.get("hold", []))
                if tap and (n % tap["every"]) < tap.get("frames", 6):
                    hold.append(tap["button"])
                p = tracker.update(driver.step(hold))
                streak = streak + 1 if check(step["until"], p, tracker) else 0
                if streak >= need:
                    break
            else:
                raise ScriptTimeout(f"step {idx} timed out: {json.dumps(step)}\n  last probe: {p}")
        elif "capture" in step:
            on_capture(step, p)
        elif "checkpoint" in step:
            driver.save_checkpoint(step["checkpoint"])
        else:
            raise ValueError(f"unknown step {step}")
    return p
