#!/usr/bin/env python3
"""Plays tools/ref/scenes.json on the real game (snes9x) and dumps reference captures.

Output (git-ignored, regenerate from your own ROM): goldens/raw/ref/<name>.png + .json
(+ .wram.bin / .vram.bin for deeper digging).

With `--core target/release/libff6_snes.so --out target/ref-ours` the same script, probe and
dump code run against this project's ROM-execution machine instead; that is the "ours" side of
`compare.py`.
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ff6_probe  # noqa: E402
import png  # noqa: E402
import script  # noqa: E402
from libretro import Core, DEFAULT_CORE  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class RefDriver:
    def __init__(self, core, ckpt_dir, trace=None):
        self.core = core
        self.ckpt_dir = ckpt_dir
        self.trace = trace

    def step(self, hold):
        self.core.run(1, hold)
        p = ff6_probe.probe(self.core)
        if self.trace:
            rec = {"frame": self.core.frame, "module": p["module"], "map": p["map"], "dialog_id": p["dialog_id"]}
            if p["module"] == "field":
                rec["field"] = ff6_probe.field_state(self.core)
            self.trace.write(json.dumps(rec) + "\n")
        return p

    def save_checkpoint(self, name):
        os.makedirs(self.ckpt_dir, exist_ok=True)
        with open(os.path.join(self.ckpt_dir, name + ".state"), "wb") as f:
            f.write(self.core.save_state())
        with open(os.path.join(self.ckpt_dir, name + ".frame"), "w") as f:
            f.write(str(self.core.frame))

    def load_checkpoint(self, name):
        self.core.run(2)  # core must have run before it will accept a state
        with open(os.path.join(self.ckpt_dir, name + ".state"), "rb") as f:
            self.core.load_state(f.read())
        self.core.frame = int(open(os.path.join(self.ckpt_dir, name + ".frame")).read())
        self.core.run(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rom", default=os.path.join(ROOT, "vanilla", "ff3.sfc"))
    ap.add_argument("--core", default=DEFAULT_CORE)
    ap.add_argument("--script", default=os.path.join(ROOT, "tools", "ref", "scenes.json"))
    ap.add_argument("--out", default=os.path.join(ROOT, "goldens", "raw", "ref"))
    ap.add_argument("--from", dest="start_at", default=None, help="resume from a named checkpoint")
    ap.add_argument("--trace", default=None,
                    help="write the field state of every frame to this file, one JSON object per line "
                         "(a diagnostic; `ff6-host --ref-trace` writes the same record)")
    args = ap.parse_args()

    os.makedirs(args.out, exist_ok=True)
    core = Core(args.rom, args.core)
    driver = RefDriver(core, os.path.join(args.out, "_checkpoints"), open(args.trace, "w") if args.trace else None)

    def on_capture(step, probe):
        name = step["capture"]
        w, h, px = core.frame_bgr555()
        png.write_bgr555(os.path.join(args.out, name + ".png"), w, h, px)
        ppu = ff6_probe.ppu_state(core)
        rec = {
            "name": name, "kind": step.get("kind", "still"), "frame": core.frame,
            "probe": probe, "state": ff6_probe.game_state(core),
            "cgram": ppu["cgram"], "sprites": ff6_probe.decode_oam(ppu["oam"]),
            "ppu_regs_2100": ppu["regs"].hex(),
        }
        if probe["module"] == "field":
            rec["field"] = ff6_probe.field_state(core)
        if probe["module"] == "battle":
            rec["battle"] = ff6_probe.battle_state(core)
        with open(os.path.join(args.out, name + ".json"), "w") as f:
            json.dump(rec, f, indent=1)
        with open(os.path.join(args.out, name + ".wram.bin"), "wb") as f:
            f.write(core.wram())
        with open(os.path.join(args.out, name + ".vram.bin"), "wb") as f:
            f.write(core.vram())
        print(f"captured {name:32s} frame={core.frame:6d} module={probe['module']} map={probe['map']}")

    captured = []

    def on_capture_logged(step, probe):
        on_capture(step, probe)
        captured.append(step["capture"])

    try:
        script.run_script(script.load(args.script), driver, on_capture_logged, start_at=args.start_at)
    except script.ScriptTimeout as e:
        print(f"SCRIPT TIMEOUT: {e}", file=sys.stderr)
        sys.exit(1)
    # compare.py reads this from the "ours" directory; a script that cannot be followed exits
    # above instead of being recorded as followed
    with open(os.path.join(args.out, "_run.json"), "w") as f:
        json.dump({"captured": captured, "diverged": []}, f)


if __name__ == "__main__":
    main()
