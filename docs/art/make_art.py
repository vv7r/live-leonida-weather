"""Draws the mod's cover (1920x1080) and icon (512x512) as SVG. Original artwork, flat shapes only.
Usage: python make_art.py   (writes cover.svg and icon.svg beside this file; render.cmd turns them into PNG)."""
import math, os, random

HERE = os.path.dirname(os.path.abspath(__file__))
W, H = 1920, 1080
SPLIT_TOP, SPLIT_BOTTOM = 1090, 830          # the diagonal between the sunny and the stormy half
HORIZON = 800

def cloud(cx, cy, s, fill, opacity=1.0):
    parts = [(0, 0, 150, 62), (-105, 18, 95, 46), (110, 20, 100, 44), (-40, -42, 88, 58), (52, -34, 78, 50)]
    out = [f'<g fill="{fill}" opacity="{opacity}">']
    for dx, dy, rx, ry in parts:
        out.append(f'<ellipse cx="{cx + dx * s:.1f}" cy="{cy + dy * s:.1f}" rx="{rx * s:.1f}" ry="{ry * s:.1f}"/>')
    out.append(f'<rect x="{cx - 190 * s:.1f}" y="{cy + 14 * s:.1f}" width="{385 * s:.1f}" height="{52 * s:.1f}" rx="{26 * s:.1f}"/></g>')
    return "\n".join(out)

def skyline(rng, x0, x1, base, fill, lit=None, tall=1.0):
    out, x = [], x0
    while x < x1:
        w = rng.choice([46, 58, 70, 84, 96, 118])
        h = int(rng.choice([70, 95, 120, 150, 185, 230, 290]) * tall)
        out.append(f'<rect x="{x}" y="{base - h}" width="{w}" height="{h + 4}" fill="{fill}"/>')
        if h > 180 and rng.random() < 0.5:                       # a stepped top
            out.append(f'<rect x="{x + w * 0.25:.0f}" y="{base - h - 26}" width="{w * 0.5:.0f}" height="28" fill="{fill}"/>')
        if h > 220 and rng.random() < 0.45:                      # an antenna
            out.append(f'<rect x="{x + w / 2 - 2:.0f}" y="{base - h - 70}" width="4" height="72" fill="{fill}"/>')
        if lit:
            for wy in range(base - h + 16, base - 12, 26):
                for wx in range(x + 10, x + w - 12, 18):
                    if rng.random() < 0.30:
                        out.append(f'<rect x="{wx}" y="{wy}" width="8" height="12" fill="{lit}" opacity="{rng.choice([0.55, 0.8, 1])}"/>')
        x += w + rng.choice([0, 0, 6, 14])
    return "\n".join(out)

def palm(x, base, height, lean, fill):
    top_x, top_y = x + lean, base - height
    out = [f'<path d="M{x - 9},{base} Q{x + lean * 0.35:.0f},{base - height * 0.55:.0f} {top_x - 5},{top_y} L{top_x + 6},{top_y} '
           f'Q{x + lean * 0.35 + 16:.0f},{base - height * 0.55:.0f} {x + 9},{base} Z" fill="{fill}"/>']
    for angle, length in [(-165, 150), (-135, 160), (-100, 140), (-70, 150), (-35, 165), (-10, 150), (195, 120)]:
        a = math.radians(angle)
        ex, ey = top_x + math.cos(a) * length, top_y + math.sin(a) * length
        mx, my = top_x + math.cos(a) * length * 0.5, top_y + math.sin(a) * length * 0.5 - 46
        out.append(f'<path d="M{top_x},{top_y} Q{mx:.0f},{my:.0f} {ex:.0f},{ey + 40:.0f} Q{mx:.0f},{my + 34:.0f} {top_x},{top_y + 8} Z" fill="{fill}"/>')
    return "\n".join(out)

def bolt(x, y, s, fill):
    pts = [(0, 0), (-58, 150), (-8, 150), (-62, 320), (62, 110), (10, 110), (52, 0)]
    return f'<polygon points="{" ".join(f"{x + px * s:.1f},{y + py * s:.1f}" for px, py in pts)}" fill="{fill}"/>'

def cover():
    rng = random.Random(6)
    o = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}">']
    o.append(f'''<defs>
  <linearGradient id="sunSky" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#0f8fd8"/><stop offset="0.55" stop-color="#6fd0f2"/><stop offset="0.80" stop-color="#ffe7a6"/><stop offset="1" stop-color="#ffc98a"/>
  </linearGradient>
  <linearGradient id="stormSky" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#141a2a"/><stop offset="0.6" stop-color="#2d3850"/><stop offset="1" stop-color="#4b5871"/>
  </linearGradient>
  <linearGradient id="sunSea" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#21c0cf"/><stop offset="1" stop-color="#0b7f9e"/></linearGradient>
  <linearGradient id="stormSea" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#23314a"/><stop offset="1" stop-color="#111a2b"/></linearGradient>
  <radialGradient id="glow"><stop offset="0" stop-color="#fff6c9" stop-opacity="0.95"/><stop offset="1" stop-color="#fff6c9" stop-opacity="0"/></radialGradient>
  <clipPath id="left"><polygon points="0,0 {SPLIT_TOP},0 {SPLIT_BOTTOM},{H} 0,{H}"/></clipPath>
  <clipPath id="right"><polygon points="{SPLIT_TOP},0 {W},0 {W},{H} {SPLIT_BOTTOM},{H}"/></clipPath>
</defs>''')
    # ---- the sunny half ----
    o.append('<g clip-path="url(#left)">')
    o.append(f'<rect width="{W}" height="{H}" fill="url(#sunSky)"/>')
    o.append('<circle cx="330" cy="250" r="330" fill="url(#glow)"/><circle cx="330" cy="250" r="128" fill="#ffd43b"/><circle cx="330" cy="250" r="128" fill="none" stroke="#fff1a8" stroke-width="10"/>')
    for i in range(12):
        a = math.radians(i * 30 + 8)
        o.append(f'<line x1="{330 + math.cos(a) * 168:.0f}" y1="{250 + math.sin(a) * 168:.0f}" x2="{330 + math.cos(a) * 214:.0f}" y2="{250 + math.sin(a) * 214:.0f}" stroke="#ffe680" stroke-width="14" stroke-linecap="round"/>')
    o.append(cloud(760, 190, 0.72, "#ffffff", 0.95)); o.append(cloud(120, 470, 0.55, "#ffffff", 0.9)); o.append(cloud(930, 420, 0.42, "#ffffff", 0.85))
    o.append(skyline(rng, -20, 1200, HORIZON, "#3d9fc4", tall=0.62))
    o.append(skyline(rng, -30, 1200, HORIZON, "#136d8e"))
    o.append(f'<rect x="0" y="{HORIZON}" width="{W}" height="{H - HORIZON}" fill="url(#sunSea)"/>')
    for i in range(16):
        y = HORIZON + 26 + i * 17
        x = rng.randint(-40, 900)
        o.append(f'<path d="M{x},{y} q30,-10 60,0 t60,0 t60,0" fill="none" stroke="#bff3f7" stroke-width="4" stroke-linecap="round" opacity="{0.35 + rng.random() * 0.4:.2f}"/>')
    o.append(f'<rect x="0" y="{HORIZON - 5}" width="{W}" height="10" fill="#f6e2a4"/>')          # the beach line
    o.append(palm(150, HORIZON + 6, 330, 46, "#0c4f62")); o.append(palm(250, HORIZON + 6, 250, -34, "#0c4f62")); o.append(palm(640, HORIZON + 6, 210, 30, "#0e5c72"))
    o.append('</g>')
    # ---- the stormy half ----
    o.append('<g clip-path="url(#right)">')
    o.append(f'<rect width="{W}" height="{H}" fill="url(#stormSky)"/>')
    o.append(cloud(1700, 120, 1.25, "#232c40")); o.append(cloud(1330, 190, 1.05, "#2c3650")); o.append(cloud(1620, 290, 0.95, "#3a4660")); o.append(cloud(1210, 60, 0.9, "#1c2436"))
    o.append(bolt(1560, 330, 1.0, "#ffe45c")); o.append(bolt(1250, 300, 0.55, "#fff2a0"))
    o.append(skyline(rng, 760, W + 40, HORIZON, "#26324a", tall=0.62))
    o.append(skyline(rng, 780, W + 40, HORIZON, "#0f1626", lit="#ffd166"))
    o.append(f'<rect x="0" y="{HORIZON}" width="{W}" height="{H - HORIZON}" fill="url(#stormSea)"/>')
    for i in range(14):
        y = HORIZON + 30 + i * 19
        x = rng.randint(820, W)
        o.append(f'<ellipse cx="{x}" cy="{y}" rx="{rng.randint(16, 34)}" ry="5" fill="none" stroke="#7f95b8" stroke-width="3" opacity="{0.25 + rng.random() * 0.4:.2f}"/>')
    for _ in range(230):                                                             # rain
        x, y = rng.randint(800, W + 80), rng.randint(250, H)
        length = rng.randint(28, 62)
        o.append(f'<line x1="{x}" y1="{y}" x2="{x - length * 0.32:.0f}" y2="{y + length}" stroke="#a9cbf5" stroke-width="3" stroke-linecap="round" opacity="{0.25 + rng.random() * 0.5:.2f}"/>')
    o.append('</g>')
    # ---- the divide, the title ----
    o.append(f'<line x1="{SPLIT_TOP}" y1="-10" x2="{SPLIT_BOTTOM}" y2="{H + 10}" stroke="#ffffff" stroke-width="10" opacity="0.92"/>')
    title = 'font-family="Segoe UI Black, Arial Black, Impact, sans-serif" font-weight="900" text-anchor="middle" paint-order="stroke" stroke-linejoin="round"'
    o.append(f'<g {title} stroke="#0d1424" stroke-width="26" fill="#ffffff">'
             f'<text x="960" y="560" font-size="176" letter-spacing="3">LIVE LEONIDA</text>'
             f'<text x="960" y="745" font-size="212" letter-spacing="8" fill="#ffd43b">WEATHER</text></g>')
    o.append(f'<g font-family="Bahnschrift, Segoe UI, sans-serif" font-weight="700" text-anchor="middle">'
             f'<rect x="545" y="900" width="830" height="92" rx="46" fill="#0d1424" opacity="0.88"/>'
             f'<text x="960" y="963" font-size="54" fill="#ffffff">Real-world weather in GTA VI</text></g>')
    o.append('</svg>')
    return "\n".join(o)

def icon():
    S = 512
    o = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {S} {S}" width="{S}" height="{S}">']
    o.append(f'''<defs>
  <linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0f8fd8"/><stop offset="0.7" stop-color="#7fd6f4"/><stop offset="1" stop-color="#ffe7a6"/></linearGradient>
  <linearGradient id="b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#141a2a"/><stop offset="1" stop-color="#46536d"/></linearGradient>
  <radialGradient id="g"><stop offset="0.5" stop-color="#fff6c9" stop-opacity="0.75"/><stop offset="1" stop-color="#fff6c9" stop-opacity="0"/></radialGradient>
  <clipPath id="shape"><rect x="16" y="16" width="480" height="480" rx="112"/></clipPath>
  <clipPath id="l"><polygon points="0,0 300,0 212,512 0,512"/></clipPath>
  <clipPath id="r"><polygon points="300,0 512,0 512,512 212,512"/></clipPath>
</defs>
<g clip-path="url(#shape)">
  <g clip-path="url(#l)"><rect width="512" height="512" fill="url(#a)"/>
    <circle cx="150" cy="170" r="170" fill="url(#g)"/><circle cx="150" cy="170" r="84" fill="#ffd43b"/></g>
  <g clip-path="url(#r)"><rect width="512" height="512" fill="url(#b)"/>''')
    rng = random.Random(3)
    for _ in range(26):
        x, y = rng.randint(250, 520), rng.randint(250, 500)
        o.append(f'<line x1="{x}" y1="{y}" x2="{x - 13}" y2="{y + 40}" stroke="#a9cbf5" stroke-width="6" stroke-linecap="round" opacity="{0.4 + rng.random() * 0.5:.2f}"/>')
    o.append('</g>')
    o.append('<line x1="300" y1="-6" x2="212" y2="518" stroke="#ffffff" stroke-width="8" opacity="0.92"/>')
    o.append(cloud(262, 262, 0.72, "#ffffff"))
    o.append(bolt(288, 300, 0.52, "#ffd43b"))
    o.append('</g></svg>')
    return "\n".join(o)

for name, text in (("cover", cover()), ("icon", icon())):
    with open(os.path.join(HERE, name + ".svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(text + "\n")
    print("wrote", name + ".svg", len(text), "bytes")
