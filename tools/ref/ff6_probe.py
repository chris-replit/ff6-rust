"""Reads FF6 game state out of snes9x memory.

Every address here comes from the disassembly's RAM maps
(reference/ff6disasm/notes/{field,battle,menu}-ram.txt). `probe` returns the small
set of neutral fields the scene script steers by; `game_state` returns the richer
record that is compared field-by-field against the Rust engine.
"""
import re
import struct

MODULES = {0xC0: "field", 0xC1: "battle", 0xC2: "battle", 0xC3: "menu", 0xEE: "world", 0x7E: "cutscene"}


def u16(b, o):
    return b[o] | (b[o + 1] << 8)


# btlgfx/cursor.asm "update menu state $xx" headers.
BATTLE_UI = {0x05: "command", 0x38: "target", 0x2A: "magitek", 0x0E: "magic", 0x0A: "item"}
# menu/field_menu.asm, equip.asm "menu state $xx" headers.
MENU_STATE = {0x05: "main", 0x06: "main_char_select", 0x08: "item_list", 0x17: "item_options",
              0x0A: "skills", 0x36: "equip", 0x59: "relic", 0x0C: "status", 0x0E: "config"}


def probe(core):
    """The neutral fields the scene script steers by. `ff6-host --ref-script` builds the
    same record from the Rust engine (crates/ff6-host/src/refscript.rs)."""
    zp = core.peek(0x0000, 0x100)
    module = MODULES.get(core.peek(0x1503, 1)[0], "other")     # bank of the RAM NMI vector (JML at $1500)
    p = {
        "module": module,
        "map": u16(core.peek(0x1F64, 2), 0) & 0x01FF,           # $1F64 map index
        "song": core.peek(0x1305, 1)[0],                        # $1305 current song
        "dialog_id": -1, "dialog_wait": False, "dialog_progress": -1,
        "player_control": False,
        "battle_ui": "none", "battle_actor": -1,
        "menu_state": "none", "menu_cursor": -1,
    }
    if module == "field":
        dflags = core.peek(0x0568, 1)[0]                        # $0568 dialog flags
        window_open = zp[0xBA] != 0                             # $BA dialog window state
        if dflags != 0 or window_open:
            p["dialog_id"] = u16(zp, 0xD0)                      # $D0 dialog index
            p["dialog_wait"] = zp[0xD3] == 1                    # $D3 keypress state: 1 = waiting for A
            p["dialog_progress"] = u16(zp, 0xC9) * 256 + zp[0xCF]  # $C9 text pointer, $CF buffer position
        event_pc = zp[0xE5] | (zp[0xE6] << 8) | (zp[0xE7] << 16)   # $E5 event script pointer
        p["player_control"] = event_pc == 0xCA0000 and dflags == 0 and zp[0x4C] >= 0xF0
    elif module == "battle":
        opened = core.peek(0x7BCA, 1)[0] != 0                   # $7BCA menu open or opening
        settled = core.peek(0x7BF0, 1)[0] == 0                  # $7BF0 current menu window state (0 = idle)
        if opened and settled:
            st = core.peek(0x7BC2, 1)[0]                        # $7BC2 current menu cursor state
            p["battle_ui"] = BATTLE_UI.get(st, f"state_{st:02X}")
            p["battle_actor"] = core.peek(0x62CA, 1)[0]         # $62CA active character (command select)
    elif module == "menu":
        st = zp[0x26]                                           # $26 current menu state
        p["menu_state"] = MENU_STATE.get(st, f"state_{st:02X}")
        p["menu_cursor"] = zp[0x4E]                             # $4E cursor y position
    return p


def _name(raw):
    out = ""
    for c in raw:
        if c == 0xFF:
            break
        if 0x80 <= c <= 0x99:
            out += chr(ord("A") + c - 0x80)
        elif 0x9A <= c <= 0xB3:
            out += chr(ord("a") + c - 0x9A)
        elif 0xB4 <= c <= 0xBD:
            out += chr(ord("0") + c - 0xB4)
        elif c == 0xBF:
            out += "?"
        else:
            out += f"<{c:02X}>"
    return out


def game_state(core):
    """Save-RAM derived state ($1600-$1FFF), identical layout in every module."""
    sr = core.peek(0x1600, 0xA00)
    party_setup = sr[0x250:0x260]                               # $1850-$185F verbbppp: row, battle order, party
    chars = []
    for i in range(16):
        c = sr[i * 37:(i + 1) * 37]
        if (party_setup[i] & 0x07) == 0:
            continue
        chars.append({
            "slot": i,
            "order": (party_setup[i] >> 3) & 3,
            "back_row": bool(party_setup[i] & 0x20),
            "actor": c[0],
            "name": _name(c[2:8]),
            "level": c[8],
            "hp": u16(c, 9), "max_hp": u16(c, 11) & 0x3FFF,
            "mp": u16(c, 13), "max_mp": u16(c, 15) & 0x3FFF,
            "exp": c[17] | (c[18] << 8) | (c[19] << 16),
            "status": [c[20], c[21]],
            "commands": list(c[22:26]),
            "vigor": c[26], "speed": c[27], "stamina": c[28], "mag_pwr": c[29],
            "esper": c[30],
            "weapon": c[31], "shield": c[32], "helmet": c[33], "armor": c[34],
            "relics": [c[35], c[36]],
        })
    chars.sort(key=lambda ch: ch["order"])
    items = []
    for i in range(256):
        item, qty = sr[0x269 + i], sr[0x369 + i]               # $1869 item ids, $1969 quantities
        if item != 0xFF and qty:
            items.append([item, qty])
    return {
        "map": u16(core.peek(0x1F64, 2), 0) & 0x01FF,
        "gil": sr[0x260] | (sr[0x261] << 8) | (sr[0x262] << 16),            # $1860
        "game_time": [sr[0x263], sr[0x264], sr[0x265]],                       # $1863 h, m, s
        "steps": sr[0x266] | (sr[0x267] << 8) | (sr[0x268] << 16),          # $1866
        "party": chars,
        "items": items,
    }


def field_state(core):
    """Field-module state: where the camera and the player actually are."""
    zp = core.peek(0x0000, 0x100)
    obj = u16(core.peek(0x0803, 2), 0)                          # $0803 pointer to the player object
    return {
        "bg1_scroll": [u16(zp, 0x5C), u16(zp, 0x60)],           # $5C/$60 BG1 h/v scroll
        "bg2_scroll": [u16(zp, 0x64), u16(zp, 0x68)],           # $64/$68 BG2 h/v scroll
        "player_px": [u16(core.peek(0x086A + obj, 2), 0), u16(core.peek(0x086D + obj, 2), 0)],  # object x/y
        "player_tile": [zp[0xAF], zp[0xB0]],                    # $AF party xy position (in tiles)
        "dialog": dialog_state(core, zp),
        "event": event_state(core, zp),
        "fade": {"ctrl": zp[0x4A], "level": zp[0x4C]},         # $4A fade speed (bit 7 = out), $4C brightness * 16
        "objects": object_state(core, zp),
    }


def object_state(core, zp):
    """The active object list in update order (`$0803`, built by `_c0714a`, field/obj.asm:3932).

    `UpdateObjActions` (field/obj.asm:4239) updates six list entries per frame, so an object's
    place in this list decides which frames its script runs on.
    """
    ptrs = core.peek(0x0803, zp[0xDD])                          # $DD = number of active objects * 2
    out = []
    for i in range(0, zp[0xDD], 2):
        o = u16(ptrs, i)                                        # pointer to the object data, $29 bytes each
        d = core.peek(0x0867 + o, 0x29)
        out.append({
            "id": o // 0x29,                                    # $30 = camera
            "x": u16(d, 0x03), "y": u16(d, 0x06),               # $086A / $086D position in pixels
            "script": (d[0x15] & 0x0F) == 1,                    # $087C movement type 1: object script
        })
    return out


def event_state(core, zp):
    """Event interpreter state (field/event.asm `ExecEvent`)."""
    return {
        "pc": zp[0xE5] | (zp[0xE6] << 8) | (zp[0xE7] << 16),    # $E5 event script pointer
        "pause": u16(zp, 0xE3),                                 # $E3 pause counter
        "wait": zp[0xE1],                                       # $E1 waiting for: $80 object, $40 fade, $20 scroll
        "stack": u16(zp, 0xE8),                                 # $E8 event stack pointer (3 per call)
        "sort_wait": core.peek(0x0798, 1)[0],                   # $0798 waiting for the object sort
        "counter": zp[0x47],                                    # $47 event frame counter
    }


def dialog_state(core, zp):
    """Dialog window + text state (notes/field-ram.txt; field/text.asm, field/window.asm)."""
    d = core.peek(0x0564, 0x0E)                                 # $0564-$0571
    return {
        "window": zp[0xBA],                                     # $BA window state (0 closed, 1 open(ing), $80 closing)
        "open_step": zp[0xBB],                                  # $BB window open/close step (0-5)
        "window_y": zp[0xBC],                                   # $BC window y position (1 top, 18 bottom)
        "text_only": d[0x00],                                   # $0564 text only (no window)
        "flags": d[0x04],                                       # $0568 dialog flags (1 text active, $80 text done)
        "pause": u16(d, 0x05),                                  # $0569 pause counter
        "key_timer": u16(d, 0x07),                              # $056B keypress counter
        "text_x": zp[0xBF],                                     # $BF current x position
        "tile_ptr": u16(zp, 0xC1),                              # $C1 text tile pointer (line * $200 + tile * $20)
        "text_ptr": zp[0xC9] | (zp[0xCA] << 8) | (zp[0xCB] << 16),  # $C9 pointer to the current dialog byte
        "buf_pos": zp[0xCF],                                    # $CF text buffer position ($80 = empty)
        "clear_region": zp[0xCC],                               # $CC region left to clear before the next page
        "key_state": zp[0xD3],                                  # $D3 keypress state
        "choice": d[0x0A], "num_choices": d[0x0B],              # $056E current / $056F max multiple choice
    }


def battle_state(core):
    """Battle-module state: what each character's command menu actually contains."""
    cmds = core.peek(0x202E, 48)                                # $202E: 4 chars x 4 commands x 3 bytes
    hp = core.peek(0x3BF4, 8)
    max_hp = core.peek(0x3C1C, 8)
    slots = []
    for s in range(4):
        row = cmds[s * 12:(s + 1) * 12]
        slots.append({
            "slot": s,
            "commands": [row[i * 3] for i in range(4)],
            "command_flags": [row[i * 3 + 1] for i in range(4)],
            "hp": u16(hp, s * 2), "max_hp": u16(max_hp, s * 2),
        })
    return {"slots": slots}


# -- PPU state pulled out of a snes9x save state --------------------------------
# Layout of the "PPU" block (snapshot v12). The OAM offset was confirmed by matching
# FF6's own OAM mirror at WRAM $0300; CGRAM sits 1939 bytes before it by struct order.
_PPU_CGRAM = 64
_PPU_OAM = 2003


def ppu_state(core):
    blob = core.save_state()
    blocks = {}
    for m in re.finditer(rb"([A-Z]{3}):(\d{6}):", blob):
        blocks[m.group(1).decode()] = (m.end(), int(m.group(2)))
    off, size = blocks["PPU"]
    ppu = blob[off:off + size]
    cgram = list(struct.unpack(">256H", ppu[_PPU_CGRAM:_PPU_CGRAM + 512]))
    oam = ppu[_PPU_OAM:_PPU_OAM + 544]
    foff, _ = blocks["FIL"]
    regs = blob[foff + 0x2100:foff + 0x2134]                   # last value written to $2100-$2133
    return {"cgram": cgram, "oam": oam, "regs": regs}


def decode_oam(oam):
    """544-byte OAM -> list of visible sprites (x, y, tile, attr, large)."""
    out = []
    for i in range(128):
        x, y, tile, attr = oam[i * 4:i * 4 + 4]
        hi = (oam[512 + i // 4] >> ((i % 4) * 2)) & 3
        x |= (hi & 1) << 8
        if y >= 224 and y < 240:
            continue
        out.append({"i": i, "x": x if x < 256 else x - 512, "y": y, "tile": tile | ((attr & 1) << 8),
                    "pal": (attr >> 1) & 7, "prio": (attr >> 4) & 3, "hflip": bool(attr & 0x40),
                    "vflip": bool(attr & 0x80), "large": bool(hi & 2)})
    return out
