#!/usr/bin/env python3
"""Compares this engine's captures against the real game's, exactly.

  python3 tools/ref/capture_ref.py                                   # real game  -> goldens/raw/ref/
  python3 tools/ref/capture_ref.py --core target/release/libff6_snes.so --out target/ref-ours   # ours -> target/ref-ours/
  python3 tools/ref/compare.py                                       # report     -> target/ref-compare/

There is no tolerance: a pixel either has the same 15-bit colour or it is counted. Each scene
ends up in exactly one of: MATCH (0 pixels, 0 state fields differ), DIFF, or NOT REACHED (the
engine could not follow the input script to that point, so the frame is not comparable).
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import png  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
W, H = 256, 224


def diff_values(ref, ours, path, out, unexposed):
    if ours is None and ref is not None:
        unexposed.append(path)
    elif isinstance(ref, dict) and isinstance(ours, dict):
        for k in ref:
            if k in ours:
                diff_values(ref[k], ours[k], f"{path}.{k}" if path else k, out, unexposed)
            else:
                unexposed.append(f"{path}.{k}" if path else k)
    elif isinstance(ref, list) and isinstance(ours, list):
        if len(ref) != len(ours):
            out.append((path, ref, ours))
        else:
            for i, (a, b) in enumerate(zip(ref, ours)):
                diff_values(a, b, f"{path}[{i}]", out, unexposed)
    elif ref != ours:
        out.append((path, ref, ours))


def sprite_key(s, full):
    k = (s["x"], s["y"], s["large"])
    return k + (s["tile"], s["pal"], s["prio"], s["hflip"], s["vflip"]) if full else k


def multiset_common(a, b):
    counts = {}
    for k in a:
        counts[k] = counts.get(k, 0) + 1
    n = 0
    for k in b:
        if counts.get(k, 0) > 0:
            counts[k] -= 1
            n += 1
    return n


def best_shift(ref_px, our_px, max_dx=48, max_dy=64):
    """Diagnostic only, never a pass: is our frame the real one moved by (dx, dy)?

    Returns (dx, dy, differing, compared) for the offset of our image that leaves the fewest
    differing pixels in the overlap, or None when no offset explains at least half the frame.
    """
    sample = [(x, y) for y in range(5, H, 9) for x in range(3, W, 9)]
    best = None
    for dy in range(-max_dy, max_dy + 1):
        for dx in range(-max_dx, max_dx + 1):
            same = total = 0
            for x, y in sample:
                ox, oy = x + dx, y + dy
                if 0 <= ox < W and 0 <= oy < H:
                    total += 1
                    same += ref_px[y * W + x] == our_px[oy * W + ox]
            if total >= len(sample) // 2 and (best is None or same * best[3] > best[2] * total):
                best = (dx, dy, same, total)
    if best is None or (best[0], best[1]) == (0, 0) or best[2] * 2 < best[3]:
        return None
    dx, dy = best[0], best[1]
    differ = compared = 0
    for y in range(max(0, -dy), min(H, H - dy)):
        for x in range(max(0, -dx), min(W, W - dx)):
            compared += 1
            differ += ref_px[y * W + x] != our_px[(y + dy) * W + x + dx]
    return {"dx": dx, "dy": dy, "pixels_differ": differ, "pixels_compared": compared}


def side_by_side(path, ref_px, our_px):
    gap = 4
    width = W * 3 + gap * 2
    rgb = bytearray(width * H * 3)
    for y in range(H):
        row = y * width * 3
        for x in range(W):
            a, b = ref_px[y * W + x], our_px[y * W + x]
            ra = png.bgr555_to_rgb(a)
            rgb[row + x * 3:row + x * 3 + 3] = bytes(ra)
            o = row + (W + gap + x) * 3
            rgb[o:o + 3] = bytes(png.bgr555_to_rgb(b))
            o = row + (2 * (W + gap) + x) * 3
            if a != b:
                rgb[o:o + 3] = b"\xff\x00\xff"
            else:
                rgb[o:o + 3] = bytes(c // 4 for c in ra)
        for g in range(gap):
            for base in (W + g, 2 * W + gap + g):
                rgb[row + base * 3:row + base * 3 + 3] = b"\x40\x40\x40"
    png.write_rgb(path, width, H, rgb)


# Side-specific bookkeeping that only exists to drive the script; never compared.
PROBE_SKIP = set()


def compare_scene(name, step, ref_dir, our_dir, out_dir):
    ref = json.load(open(os.path.join(ref_dir, name + ".json")))
    res = {"name": name, "kind": ref.get("kind", "still"), "ref_frame": ref["frame"]}
    our_json = os.path.join(our_dir, name + ".json")
    if not os.path.exists(our_json):
        res["status"] = "NOT CAPTURED"
        return res
    ours = json.load(open(our_json))
    res["our_frame"] = ours["frame"]
    res["unreached_steps"] = [d["step"] for d in ours.get("diverged_before", [])]

    _, _, ref_px = png.read_bgr555(os.path.join(ref_dir, name + ".png"))
    _, _, our_px = png.read_bgr555(os.path.join(our_dir, name + ".png"))
    n, x0, y0, x1, y1 = 0, W, H, -1, -1
    for i, (a, b) in enumerate(zip(ref_px, our_px)):
        if a != b:
            n += 1
            x, y = i % W, i // W
            x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
    res["pixels_differ"] = n
    res["pixels_total"] = W * H
    res["bbox"] = [x0, y0, x1, y1] if n else None
    res["shift"] = best_shift(ref_px, our_px) if n * 5 > W * H else None
    side_by_side(os.path.join(out_dir, name + ".png"), ref_px, our_px)

    diffs, unexposed = [], []
    strip = lambda p: {k: v for k, v in p.items() if k not in PROBE_SKIP}  # noqa: E731
    diff_values(strip(ref["probe"]), strip(ours["probe"]), "probe", diffs, unexposed)
    if step.get("state", True):  # "state": false = no game in progress yet, save RAM is uninitialised
        diff_values(ref["state"], ours["state"], "state", diffs, unexposed)
    for section in ("field", "battle"):
        if section in ref:
            diff_values(ref[section], ours.get(section), section, diffs, unexposed)
    res["state_diffs"] = [{"field": p, "real": a, "ours": b} for p, a, b in diffs]
    res["not_exposed"] = sorted(set(unexposed))

    rs, os_ = ref["sprites"], ours["sprites"]
    res["sprites"] = {
        "real": len(rs), "ours": len(os_),
        "same_position_and_size": multiset_common([sprite_key(s, False) for s in rs], [sprite_key(s, False) for s in os_]),
        "identical": multiset_common([sprite_key(s, True) for s in rs], [sprite_key(s, True) for s in os_]),
    }
    res["cgram_entries_differ"] = sum(1 for a, b in zip(ref["cgram"], ours["cgram"]) if (a & 0x7FFF) != (b & 0x7FFF))

    if res["unreached_steps"] and any(d["field"].startswith("probe.") and d["field"] not in ("probe.song", "probe.map")
                                       for d in res["state_diffs"]):
        res["status"] = "NOT REACHED"
    elif n == 0 and not diffs:
        res["status"] = "MATCH"
    else:
        res["status"] = "DIFF"
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ref", default=os.path.join(ROOT, "goldens", "raw", "ref"))
    ap.add_argument("--ours", default=os.path.join(ROOT, "target", "ref-ours"))
    ap.add_argument("--out", default=os.path.join(ROOT, "target", "ref-compare"))
    ap.add_argument("--ledger", default=None, help="rewrite the generated block of docs/ACCURACY.md")
    ap.add_argument("--script", default=os.path.join(ROOT, "tools", "ref", "scenes.json"))
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)

    steps = [s for s in json.load(open(args.script))["steps"] if "capture" in s]
    results = [compare_scene(s["capture"], s, args.ref, args.ours, args.out) for s in steps]
    run = json.load(open(os.path.join(args.ours, "_run.json")))

    table = ["| Scene | Result | Pixels differ | Offset (dx,dy → still differ) | State fields differ | Sprites real/ours (same place) | Palette entries differ |",
             "|---|---|---|---|---|---|---|"]
    for r in results:
        if "pixels_differ" not in r:
            table.append(f"| {r['name']} | {r['status']} | | | | | |")
            continue
        pct = 100.0 * r["pixels_differ"] / r["pixels_total"]
        sp, sh = r["sprites"], r["shift"]
        shift = f"({sh['dx']},{sh['dy']}) → {sh['pixels_differ']}/{sh['pixels_compared']}" if sh else "–"
        table.append(f"| {r['name']} | {r['status']} | {r['pixels_differ']} ({pct:.1f}%) | {shift} | {len(r['state_diffs'])} | "
                     f"{sp['real']}/{sp['ours']} ({sp['same_position_and_size']}) | {r['cgram_entries_differ']} |")
    counts = {}
    for r in results:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    body = [f"{len(results)} scenes: " + ", ".join(f"{v} {k}" for k, v in sorted(counts.items())) + ".", ""] + table
    body += ["", "### Script steps this engine could not follow", ""]
    if not run["diverged"]:
        body.append("None.")
    for d in run["diverged"]:
        body.append(f"- step {d['step']}: wanted `{json.dumps(d['wanted']['until'])}`; engine was at "
                    f"`{json.dumps({k: v for k, v in d['last_probe'].items() if v not in (-1, 'none', False)})}`")
    # The same state difference usually repeats across many scenes; list each once with where it shows up.
    seen = {}
    for r in results:
        for d in r.get("state_diffs", []):
            key = (d["field"], json.dumps(d["real"]), json.dumps(d["ours"]))
            seen.setdefault(key, []).append(r["name"])
    body += ["", "### State differences", "", "| Field | Real game | This engine | Scenes |", "|---|---|---|---|"]
    for (field, real, ours_v), where in seen.items():
        cut = lambda t: t if len(t) <= 60 else t[:57] + "..."  # noqa: E731
        scenes = where[0] if len(where) == 1 else f"{where[0]} +{len(where) - 1} more"
        body.append(f"| `{field}` | `{cut(real)}` | `{cut(ours_v)}` | {scenes} |")
    unexposed = sorted({f for r in results for f in r.get("not_exposed", [])})
    body += ["", "### Not checked (engine does not expose these fields)", ""] + [f"- `{f}`" for f in unexposed]

    lines = ["# Reference comparison (real game vs this engine)", "",
             "Exact comparison, no tolerance. Generated by `tools/ref/compare.py`.",
             "`Offset` is a diagnostic: if our frame is the real frame moved by (dx, dy), it says so and how",
             "many pixels still differ once aligned. It never turns a DIFF into a MATCH.", ""] + body
    with open(os.path.join(args.out, "report.md"), "w") as f:
        f.write("\n".join(lines) + "\n")
    with open(os.path.join(args.out, "report.json"), "w") as f:
        json.dump({"scenes": results, "diverged": run["diverged"]}, f, indent=1)
    if args.ledger:
        begin, end = "<!-- BEGIN GENERATED BASELINE -->", "<!-- END GENERATED BASELINE -->"
        doc = open(args.ledger).read()
        a, b = doc.index(begin) + len(begin), doc.index(end)
        with open(args.ledger, "w") as f:
            f.write(doc[:a] + "\n" + "\n".join(body) + "\n" + doc[b:])

    for r in results:
        px = f"{r['pixels_differ']:6d} px" if "pixels_differ" in r else "        -"
        print(f"{r['status']:12s} {r['name']:28s} {px}  state_diffs={len(r.get('state_diffs', []))}")
    print("summary:", ", ".join(f"{k}={v}" for k, v in sorted(counts.items())), f"| steps not followed: {len(run['diverged'])}")
    print("report:", os.path.join(args.out, "report.md"))
    sys.exit(0 if counts.get("MATCH", 0) == len(results) else 1)


if __name__ == "__main__":
    main()
