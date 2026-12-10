#!/usr/bin/env python3
"""Draws the DMG window background as SVG: soft glassy blobs in the icon's colours, film grain,
and a sprinkled arch (a bridge) from the app to the Applications folder, ending in an arrow.

    python3 scripts/dmg-background.py > assets/dmg-background.svg

The window is 660 x 420 points; icons sit at (170, 200) and (490, 200) (see scripts/dmg-settings.py).
"""
import math
import random

W, H = 660, 420
APP, APPS = (170, 200), (490, 200)
rnd = random.Random(7)

VIOLET, BLUE, TEAL, YELLOW = "#7C5CFF", "#4F6BF5", "#14B8A6", "#FFD166"


def blob(cx, cy, rx, ry, rot, color, opacity, rim=True):
    """A soft glass pebble: blurred body, a lighter inner highlight and a faint rim."""
    out = [
        f'<g transform="rotate({rot} {cx} {cy})">',
        f'<ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" fill="{color}" opacity="{opacity}" filter="url(#soft)"/>',
        f'<ellipse cx="{cx - rx * 0.18}" cy="{cy - ry * 0.25}" rx="{rx * 0.55}" ry="{ry * 0.45}" fill="#fff" opacity="0.35" filter="url(#soft)"/>',
    ]
    if rim:
        out.append(
            f'<ellipse cx="{cx}" cy="{cy}" rx="{rx * 0.96}" ry="{ry * 0.96}" fill="none" stroke="#fff" stroke-opacity="0.55" stroke-width="1.5"/>'
        )
    out.append("</g>")
    return "\n".join(out)


def arch_point(t):
    """A bridge-like arch from just right of the app icon to just left of the folder."""
    p0 = (APP[0] + 78, APP[1] - 4)
    p1 = (APP[0] + 120, APP[1] - 95)
    p2 = (APPS[0] - 150, APPS[1] - 85)
    p3 = (APPS[0] - 82, APPS[1] - 20)
    u = 1 - t
    x = u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0]
    y = u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1]
    dx = 3 * u * u * (p1[0] - p0[0]) + 6 * u * t * (p2[0] - p1[0]) + 3 * t * t * (p3[0] - p2[0])
    dy = 3 * u * u * (p1[1] - p0[1]) + 6 * u * t * (p2[1] - p1[1]) + 3 * t * t * (p3[1] - p2[1])
    return x, y, math.atan2(dy, dx)


def lerp_color(a, b, t):
    pa = [int(a[i:i + 2], 16) for i in (1, 3, 5)]
    pb = [int(b[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x + (y - x) * t):02x}" for x, y in zip(pa, pb))


def sprinkles():
    """Dots scattered around the arch, sparse and pale at the start, dense and saturated at the end."""
    dots = []
    for _ in range(900):
        t = rnd.random() ** 0.9 * 0.97
        x, y, ang = arch_point(t)
        spread = 12 * (1 - t) + 2.2
        nx, ny = -math.sin(ang), math.cos(ang)
        off = rnd.gauss(0, spread)
        x, y = x + nx * off + rnd.gauss(0, 2), y + ny * off + rnd.gauss(0, 2)
        color = lerp_color(YELLOW, VIOLET, min(1, t * 1.3)) if t < 0.6 else lerp_color(VIOLET, TEAL, (t - 0.6) / 0.4)
        r = rnd.uniform(0.5, 1.4)
        op = 0.15 + 0.6 * t * rnd.uniform(0.6, 1)
        dots.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{r:.2f}" fill="{color}" opacity="{op:.2f}"/>')
    # Loose dust near the blobs, like the grain on frosted glass.
    for cx, cy, sx, sy in [(70, 40, 120, 70), (620, 60, 90, 80), (40, 380, 120, 60), (600, 390, 120, 60), (330, 410, 160, 25)]:
        for _ in range(160):
            x, y = rnd.gauss(cx, sx * 0.5), rnd.gauss(cy, sy * 0.5)
            dots.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{rnd.uniform(0.4, 1.0):.2f}" fill="#3B3360" opacity="{rnd.uniform(0.08, 0.3):.2f}"/>')
    return "\n".join(dots)


def arrowhead():
    x, y, ang = arch_point(1.0)
    a1, a2 = ang + math.radians(150), ang - math.radians(150)
    L = 18
    p1 = (x + L * math.cos(a1), y + L * math.sin(a1))
    p2 = (x + L * math.cos(a2), y + L * math.sin(a2))
    return (
        f'<path d="M{p1[0]:.1f} {p1[1]:.1f} L{x:.1f} {y:.1f} L{p2[0]:.1f} {p2[1]:.1f}" fill="none" '
        f'stroke="{VIOLET}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" opacity="0.9"/>'
    )


def main():
    print(f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}">
<defs>
  <filter id="soft" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="9"/></filter>
  <filter id="grain" x="0" y="0" width="100%" height="100%">
    <feTurbulence type="fractalNoise" baseFrequency="0.9" numOctaves="2" seed="3"/>
    <feColorMatrix values="0 0 0 0 0.23  0 0 0 0 0.2  0 0 0 0 0.38  0 0 0 0.05 0"/>
  </filter>
  <radialGradient id="wash" cx="0.5" cy="0.45" r="0.75">
    <stop offset="0" stop-color="#FFFFFF"/>
    <stop offset="1" stop-color="#F3F1FB"/>
  </radialGradient>
</defs>
<rect width="{W}" height="{H}" fill="url(#wash)"/>
{blob(40, 30, 150, 70, -25, VIOLET, 0.55)}
{blob(640, 40, 80, 120, 30, BLUE, 0.6)}
{blob(10, 360, 70, 140, 15, TEAL, 0.45)}
{blob(330, 450, 190, 60, -6, YELLOW, 0.55)}
{blob(660, 400, 120, 70, -40, VIOLET, 0.35)}
<rect width="{W}" height="{H}" filter="url(#grain)"/>
{sprinkles()}
{arrowhead()}
<text x="{W / 2}" y="{H - 52}" text-anchor="middle" font-family="-apple-system, 'SF Pro Text', 'Helvetica Neue', sans-serif" font-size="13" fill="#6B6585">Drag Timebridge onto Applications to install</text>
</svg>''')


if __name__ == "__main__":
    main()
