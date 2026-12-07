# Rules for working on this repository

The goal is a 1:1 recreation of Final Fantasy VI from the user's ROM and `reference/ff6disasm/`.

## Verifying against the real game

1. Before saying anything matches the original, run the reference harness (`tools/ref/run.sh`,
   see `docs/ACCURACY.md`) and quote its numbers for the affected scenes. Only `MATCH` means
   "matches". Otherwise say "N pixels differ", "these state fields differ", or "not checked".
2. Never describe real-game behaviour from memory. Read it from the disassembly (cite file and
   line) or from a reference capture.
3. Never make a comparison pass by changing the comparison: no tolerances, no averaged metrics,
   no masking regions, no editing `scenes.json` to skip a step the engine cannot follow. If the
   script cannot be followed, that is a finding to report.
4. Fix state before pixels: if the state record differs (camera, party, command list), fix that
   first; pixel counts mean little until it agrees.
5. When something that is not covered by a scene is changed, add a scene for it first, with the
   wait conditions implemented in `tools/ref/ff6_probe.py` (the harness reads the ROM-execution
   machine through it too; `crates/ff6-host/src/refscript.rs` is the earlier engine's side,
   measured with `run.sh --legacy`).
6. Update `docs/ACCURACY.md` (`compare.py --ledger docs/ACCURACY.md`) in the same commit as a fix.

## Implementation

- Port the routine from the disassembly, not the appearance of its output. Cite the source file
  and line in a comment.
- Game text, tables, positions, palettes and timings come from the ROM. Do not type them in.
- Do not paper over missing ROM data with `unwrap_or` / default values. Fail loudly instead.
- Work on one subsystem at a time and re-run the harness after each change.

## Never commit

`vanilla/`, `reference/`, `goldens/raw/`, or any ROM-derived image or dump.
