"""Rustle icon trial: coin medallion (Pick 2) stamped with the leaf moon (Pick 1).
Writes awake/resting/game SVGs (3D and flat) plus preview.html next to this script."""
import pathlib

OUT = pathlib.Path(__file__).parent

COPPER = dict(hi="#F6B48C", mid="#E58A60", deep="#8C4A31", dark="#4A2418")
AMBER = dict(hi="#FFE2A8", mid="#EBBA6A", deep="#A8732A", dark="#553812")
PAT_LIGHT, PAT_DEEP = "#85C2AC", "#3E7F6E"
NIGHT, NIGHT_DEEP, CREAM = "#1F3B3A", "#112325", "#FFE6C8"

# state -> metal, patina weight, patina covers the whole face (else rim only)
STATES = {
    "awake": (COPPER, 0.30, False),
    "resting": (COPPER, 0.72, True),
    "game": (AMBER, 0.0, False),
}

CX, CY, R, THICK = 128, 116, 100, 12
LEAF_ROT = -38
# leaf: two arcs between tips at (-L, 0) and (L, 0), in leaf-local coords
L, SAG = 68, 37
LR = (L * L + SAG * SAG) / (2 * SAG)
LEAF = (f"M {-L} 0 C {-L + 6} {-SAG * 1.45:.1f} {L - 34} {-SAG * 1.05:.1f} {L} -4 "
        f"C {L - 30} {SAG * 1.1:.1f} {-L + 8} {SAG * 1.35:.1f} {-L} 0 Z")
STEM = f"M {-L + 4} 1 Q {-L - 8} 4 {-L - 16} 14"
# crescent cut: circle A minus circle B
MA, MB = (-16, 2, 27), (-2, -3, 23)


def mix(a, b, t):
    pa = [int(a[i:i + 2], 16) for i in (1, 3, 5)]
    pb = [int(b[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x + (y - x) * t):02X}" for x, y in zip(pa, pb))


def star(x, y, s):
    k = s * 0.28
    return (f"M {x} {y - s} Q {x + k} {y - k} {x + s} {y} Q {x + k} {y + k} {x} {y + s} "
            f"Q {x - k} {y + k} {x - s} {y} Q {x - k} {y - k} {x} {y - s} Z")


def patina_filter(fid, seed):
    # noise (R channel) + weight (source alpha) -> two thresholds: deep then light verdigris
    def thr(cut):
        return f"0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 14 {-14 * cut}"
    return f"""
    <filter id="{fid}" x="0" y="0" width="256" height="256" filterUnits="userSpaceOnUse">
      <feTurbulence type="fractalNoise" baseFrequency="0.05" numOctaves="4" seed="{seed}" result="n"/>
      <feColorMatrix in="n" type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  1 0 0 0 0" result="nr"/>
      <feComposite in="nr" in2="SourceAlpha" operator="arithmetic" k2="1" k3="1" result="sum"/>
      <feColorMatrix in="sum" type="matrix" values="{thr(0.86)}" result="t1"/>
      <feColorMatrix in="sum" type="matrix" values="{thr(0.95)}" result="t2"/>
      <feFlood flood-color="{PAT_DEEP}"/><feComposite in2="t1" operator="in" result="d"/>
      <feFlood flood-color="{PAT_LIGHT}"/><feComposite in2="t2" operator="in" result="l"/>
      <feMerge><feMergeNode in="d"/><feMergeNode in="l"/></feMerge>
    </filter>"""


def icon3d(state):
    m, weight, full = STATES[state]
    s = state
    floor_a, floor_b = mix(m["dark"], m["deep"], 0.55), mix(m["deep"], m["mid"], 0.55)
    leaf_a, leaf_b = m["hi"], mix(m["hi"], m["mid"], 0.55)
    groove = PAT_DEEP if state != "game" else m["deep"]
    leaf_g = f'translate({CX} {CY}) rotate({LEAF_ROT})'
    glow = ""
    if state == "game":
        glow = f'<circle cx="{CX}" cy="{CY + 4}" r="112" fill="url(#glow-{s})"/>'
    patina = ""
    if weight > 0:
        clip = f"url(#face-{s})" if full else f"url(#rim-{s})"
        patina = f"""
      <g clip-path="{clip}">
        <rect width="256" height="256" fill="url(#pw-{s})" filter="url(#pat-{s})"/>
      </g>"""
    leaf_patina = ""
    if full:
        leaf_patina = f"""
      <g clip-path="url(#leafclip-{s})" opacity="0.9">
        <rect width="256" height="256" fill="url(#pwl-{s})" filter="url(#pat-{s})"/>
      </g>"""
    moon_glow = ""
    if state == "game":
        moon_glow = 'filter="url(#mglow)"'
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">
  <defs>
    <linearGradient id="face-g-{s}" x1="0.15" y1="0.05" x2="0.85" y2="0.95">
      <stop offset="0" stop-color="{m['hi']}"/><stop offset="0.45" stop-color="{m['mid']}"/>
      <stop offset="1" stop-color="{m['deep']}"/></linearGradient>
    <linearGradient id="edge-{s}" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{m['deep']}"/><stop offset="1" stop-color="{m['dark']}"/></linearGradient>
    <linearGradient id="floor-{s}" x1="0.2" y1="0.1" x2="0.8" y2="0.9">
      <stop offset="0" stop-color="{floor_a}"/><stop offset="1" stop-color="{floor_b}"/></linearGradient>
    <linearGradient id="wall-{s}" x1="0.2" y1="0.1" x2="0.8" y2="0.9">
      <stop offset="0" stop-color="{m['dark']}" stop-opacity="0.9"/>
      <stop offset="0.5" stop-color="{m['deep']}" stop-opacity="0.2"/>
      <stop offset="1" stop-color="{m['hi']}" stop-opacity="0.95"/></linearGradient>
    <linearGradient id="rimlight-{s}" x1="0.1" y1="0" x2="0.7" y2="0.8">
      <stop offset="0" stop-color="#fff" stop-opacity="0.75"/><stop offset="0.5" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <linearGradient id="leaf-{s}" gradientUnits="userSpaceOnUse" x1="70" y1="40" x2="180" y2="190">
      <stop offset="0" stop-color="{leaf_a}"/><stop offset="1" stop-color="{leaf_b}"/></linearGradient>
    <linearGradient id="leaflight-{s}" gradientUnits="userSpaceOnUse" x1="80" y1="40" x2="150" y2="130">
      <stop offset="0" stop-color="#fff" stop-opacity="0.85"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <linearGradient id="pw-{s}" x1="0" y1="1" x2="1" y2="0">
      <stop offset="0" stop-color="#fff" stop-opacity="{weight:.2f}"/>
      <stop offset="0.75" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <linearGradient id="pwl-{s}" x1="0" y1="1" x2="1" y2="0">
      <stop offset="0" stop-color="#fff" stop-opacity="{weight * 0.8:.2f}"/>
      <stop offset="0.6" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <linearGradient id="fold-{s}" gradientUnits="userSpaceOnUse" x1="0" y1="-42" x2="0" y2="42">
      <stop offset="0" stop-color="#fff" stop-opacity="0.28"/><stop offset="0.48" stop-color="#fff" stop-opacity="0"/>
      <stop offset="0.5" stop-color="{m['dark']}" stop-opacity="0.10"/><stop offset="1" stop-color="{m['dark']}" stop-opacity="0.38"/></linearGradient>
    <radialGradient id="sky-{s}" cx="0.6" cy="0.65" r="0.7">
      <stop offset="0" stop-color="{NIGHT}"/><stop offset="1" stop-color="{NIGHT_DEEP}"/></radialGradient>
    <radialGradient id="glow-{s}"><stop offset="0.55" stop-color="{m['mid']}" stop-opacity="0.55"/>
      <stop offset="1" stop-color="{m['mid']}" stop-opacity="0"/></radialGradient>
    <clipPath id="face-{s}"><circle cx="{CX}" cy="{CY}" r="{R}"/></clipPath>
    <clipPath id="rim-{s}"><path fill-rule="evenodd"
      d="M {CX - R} {CY} a {R} {R} 0 1 0 {2 * R} 0 a {R} {R} 0 1 0 {-2 * R} 0 Z
         M {CX - 84} {CY} a 84 84 0 1 0 168 0 a 84 84 0 1 0 -168 0 Z"/></clipPath>
    <clipPath id="leafclip-{s}"><path d="{LEAF}" transform="{leaf_g}"/></clipPath>
    <mask id="moon-{s}"><rect x="-80" y="-80" width="160" height="160" fill="#000"/>
      <circle cx="{MA[0]}" cy="{MA[1]}" r="{MA[2]}" fill="#fff"/><circle cx="{MB[0]}" cy="{MB[1]}" r="{MB[2]}" fill="#000"/></mask>
    <clipPath id="ca-{s}"><circle cx="{MA[0]}" cy="{MA[1]}" r="{MA[2]}"/></clipPath>
    <filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="5"/></filter>
    <filter id="soft2" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="2.4"/></filter>
    <filter id="mglow" x="-50%" y="-50%" width="200%" height="200%">
      <feGaussianBlur stdDeviation="2.5" result="b"/><feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge></filter>
    {patina_filter(f"pat-{s}", 11)}
  </defs>
  {glow}
  <ellipse cx="{CX}" cy="236" rx="84" ry="9" fill="#000" opacity="0.5" filter="url(#soft)"/>
  <circle cx="{CX}" cy="{CY + THICK}" r="{R}" fill="url(#edge-{s})"/>
  <circle cx="{CX}" cy="{CY}" r="{R}" fill="url(#face-g-{s})"/>
  <circle cx="{CX}" cy="{CY}" r="{R - 1.2}" fill="none" stroke="url(#rimlight-{s})" stroke-width="2.4"/>
  <circle cx="{CX}" cy="{CY}" r="84" fill="url(#floor-{s})"/>
  <circle cx="{CX}" cy="{CY}" r="84" fill="none" stroke="url(#wall-{s})" stroke-width="3.5"/>
  {patina}
  <g transform="{leaf_g}">
    <path d="{LEAF}" fill="none" stroke="{groove}" stroke-width="7" opacity="0.85"/>
    <path d="{STEM}" fill="none" stroke="{groove}" stroke-width="10" stroke-linecap="round" opacity="0.85"/>
  </g>
  <g transform="translate({CX + 4} {CY + 6}) rotate({LEAF_ROT})">
    <path d="{LEAF}" fill="{m['dark']}" opacity="0.6" filter="url(#soft2)"/>
    <path d="{STEM}" fill="none" stroke="{m['dark']}" stroke-width="5" stroke-linecap="round" opacity="0.6" filter="url(#soft2)"/>
  </g>
  <path d="{STEM}" transform="{leaf_g}" fill="none" stroke="url(#leaf-{s})" stroke-width="5" stroke-linecap="round"/>
  <path d="{LEAF}" transform="{leaf_g}" fill="url(#leaf-{s})"/>
  <path d="{LEAF}" transform="{leaf_g}" fill="url(#fold-{s})"/>
  {leaf_patina}
  <path d="{LEAF}" transform="{leaf_g}" fill="none" stroke="url(#leaflight-{s})" stroke-width="2"/>
  <g transform="{leaf_g}">
    <path d="M 14 -2 L {L - 6} -1" stroke="{m['deep']}" stroke-width="2.4" stroke-linecap="round" opacity="0.55"/>
    <path d="M 14 -0.6 L {L - 6} 0.4" stroke="#fff" stroke-width="1" stroke-linecap="round" opacity="0.35"/>
    <path d="M 26 -1.5 L 38 -16 M 40 -1.2 L 50 -12 M 26 -1.5 L 38 13 M 40 -1 L 50 10"
      stroke="{m['deep']}" stroke-width="1.8" stroke-linecap="round" opacity="0.4"/>
    <!-- the crescent is cut into the leaf: cream lit wall, night teal floor shifted up-left -->
    <g clip-path="url(#ca-{s})" {moon_glow}>
      <g mask="url(#moon-{s})">
        <rect x="-80" y="-80" width="160" height="160" fill="{CREAM}"/>
        <g transform="translate(-2 -2.2)">
          <rect x="-80" y="-80" width="160" height="160" fill="url(#sky-{s})" mask="url(#moon-{s})"/>
        </g>
      </g>
    </g>
  </g>
</svg>"""


def icon_flat(state):
    m = STATES[state][0]
    disc = {"awake": m["mid"], "resting": PAT_LIGHT, "game": m["mid"]}[state]
    edge = {"awake": m["deep"], "resting": PAT_DEEP, "game": m["deep"]}[state]
    g = f"translate(128 128) rotate({LEAF_ROT}) scale(1.34)"
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">
  <defs><mask id="fm-{state}"><rect x="-90" y="-90" width="180" height="180" fill="#fff"/>
    <circle cx="{MA[0]}" cy="{MA[1]}" r="{MA[2]}" fill="#000"/></mask>
    <mask id="fc-{state}"><rect x="-90" y="-90" width="180" height="180" fill="#000"/>
    <circle cx="{MA[0]}" cy="{MA[1]}" r="{MA[2]}" fill="#fff"/><circle cx="{MB[0]}" cy="{MB[1]}" r="{MB[2]}" fill="#000"/></mask></defs>
  <circle cx="128" cy="136" r="118" fill="{edge}"/>
  <circle cx="128" cy="124" r="118" fill="{disc}"/>
  <g transform="{g}">
    <path d="{LEAF}" fill="{CREAM}"/>
    <rect x="-90" y="-90" width="180" height="180" fill="{NIGHT}" mask="url(#fc-{state})"/>
  </g>
</svg>"""


def main():
    for st in STATES:
        (OUT / f"rustle-{st}.svg").write_text(icon3d(st), encoding="utf-8")
        (OUT / f"rustle-{st}-flat.svg").write_text(icon_flat(st), encoding="utf-8")
    rows = []
    for bg, fg, label in (("#151316", "#E9E4EA", "On dark graphite"), ("#F3F3F3", "#222", "On a light taskbar")):
        cells = []
        for st in STATES:
            cells.append(f"""
          <div class="state"><div class="name">{st}</div><div class="ladder">
            <img src="rustle-{st}.svg" width="256"><img src="rustle-{st}.svg" width="64">
            <img src="rustle-{st}.svg" width="32"><img src="rustle-{st}-flat.svg" width="24">
            <img src="rustle-{st}-flat.svg" width="16"></div></div>""")
        rows.append(f'<section style="background:{bg};color:{fg}"><h2>{label}</h2>'
                    f'<div class="states">{"".join(cells)}</div></section>')
    tray = "".join(f'<img src="rustle-{st}-flat.svg" width="16">' for st in STATES)
    html = f"""<!DOCTYPE html><html><head><meta charset="utf-8"><title>Rustle icon trial</title>
<style>
 body{{margin:0;font-family:Segoe UI,Inter,sans-serif}}
 section{{padding:28px 36px}} h2{{font-size:13px;letter-spacing:.12em;text-transform:uppercase;opacity:.6;margin:0 0 18px}}
 .states{{display:flex;gap:28px}} .state{{flex:1}} .name{{font-size:15px;font-weight:600;margin-bottom:10px;text-transform:capitalize}}
 .ladder{{display:flex;align-items:flex-end;gap:16px}}
 .tray{{display:flex;align-items:center;gap:14px;background:#202020;color:#fff;padding:8px 16px;width:max-content;border-radius:6px;font-size:12px}}
</style></head><body>{"".join(rows)}
<section style="background:#151316;color:#E9E4EA"><h2>Tray, next to the clock (awake / resting / game)</h2>
<div class="tray">{tray}<span>13:54<br>06/12/2026</span></div></section></body></html>"""
    (OUT / "preview.html").write_text(html, encoding="utf-8")


main()
