"""Regenerate egui polylines from the pinned Lucide SVG originals (standard library only)."""
from pathlib import Path
import math
import re
import xml.etree.ElementTree as ET

ROOT = Path(__file__).parent
ICONS = {
    'Eyedropper': 'eyedropper', 'Magnet': 'magnet', 'Select': 'mouse-pointer-2', 'Hand': 'hand', 'Image': 'image', 'Crop': 'crop',
    'Text': 'type', 'Rectangle': 'rectangle-horizontal', 'Ellipse': 'circle', 'Line': 'slash',
    'Scissors': 'scissors', 'Export': 'upload', 'Import': 'download', 'Save': 'save',
    'Folder': 'folder', 'Search': 'search', 'Grid': 'grid-2x2',
    'TextAlignLeft': 'text-align-start', 'TextAlignCenter': 'text-align-center', 'TextAlignRight': 'text-align-end',
    'AlignLeft': 'align-start-horizontal', 'AlignCenter': 'align-center-horizontal', 'AlignRight': 'align-end-horizontal',
    'AlignTop': 'align-start-horizontal', 'AlignMiddle': 'align-center-horizontal', 'AlignBottom': 'align-end-horizontal',
    'Front': 'bring-to-front', 'Back': 'send-to-back', 'Forward': 'arrow-up', 'Backward': 'arrow-down',
    'RotateLeft': 'rotate-cw', 'MirrorHorizontal': 'mirror-horizontal', 'MirrorVertical': 'mirror-horizontal',
    'Rotate': 'rotate-cw', 'Link': 'link', 'ChevronLeft': 'chevron-left', 'ChevronRight': 'chevron-right',
    'First': 'chevron-first', 'Last': 'chevron-last', 'Check': 'check',
    'Minimize': 'minus', 'Maximize': 'square', 'Restore': 'copy', 'Close': 'x',
    'Fit': 'minimize-2', 'Fill': 'maximize-2', 'ChevronDown': 'chevron-down',
    'Plus': 'plus', 'Minus': 'minus', 'Undo': 'undo-2', 'Redo': 'redo-2',
    'ZoomIn': 'zoom-in', 'ZoomOut': 'zoom-out',
}

def arc(start, args):
    rx, ry, angle, large, sweep, x, y = args
    end = (x, y)
    if start == end:
        return []
    if not rx or not ry:
        return [end]
    rx, ry = abs(rx), abs(ry)
    phi = math.radians(angle % 360)
    cs, sn = math.cos(phi), math.sin(phi)
    dx, dy = (start[0]-x)/2, (start[1]-y)/2
    xp, yp = cs*dx+sn*dy, -sn*dx+cs*dy
    lam = xp*xp/(rx*rx)+yp*yp/(ry*ry)
    if lam > 1:
        rx *= math.sqrt(lam); ry *= math.sqrt(lam)
    numerator = max(0, rx*rx*ry*ry-rx*rx*yp*yp-ry*ry*xp*xp)
    denominator = rx*rx*yp*yp+ry*ry*xp*xp
    coef = (-1 if bool(large) == bool(sweep) else 1)*math.sqrt(numerator/denominator if denominator else 0)
    cxp, cyp = coef*rx*yp/ry, -coef*ry*xp/rx
    cx, cy = cs*cxp-sn*cyp+(start[0]+x)/2, sn*cxp+cs*cyp+(start[1]+y)/2
    ux, uy = (xp-cxp)/rx, (yp-cyp)/ry
    vx, vy = (-xp-cxp)/rx, (-yp-cyp)/ry
    theta = math.atan2(uy, ux)
    delta = math.atan2(ux*vy-uy*vx, ux*vx+uy*vy)
    if not sweep and delta > 0: delta -= math.tau
    if sweep and delta < 0: delta += math.tau
    steps = max(2, math.ceil(abs(delta)*16))
    points = []
    for i in range(1, steps+1):
        a = theta+delta*i/steps
        px, py = rx*math.cos(a), ry*math.sin(a)
        points.append((cs*px-sn*py+cx, sn*px+cs*py+cy))
    points[-1] = end
    return points

def paths(d):
    tokens = re.findall(r'[A-Za-z]|[-+]?(?:\d*\.\d+|\d+\.?\d*)(?:[eE][-+]?\d+)?', d)
    result, current = [], []
    pos, origin = (0.,0.), (0.,0.)
    i, command = 0, None
    arity = {'M':2,'L':2,'H':1,'V':1,'A':7,'C':6}
    while i < len(tokens):
        if tokens[i].isalpha():
            command = tokens[i]; i += 1
            if command.upper() == 'Z':
                current.append(origin); pos = origin; command = None
                continue
        op = command.upper(); n = arity[op]
        a = list(map(float,tokens[i:i+n])); i += n
        relative = command.islower()
        if op in ['M','L']:
            end = (a[0]+(pos[0] if relative else 0), a[1]+(pos[1] if relative else 0))
            if op == 'M':
                if current: result.append(current)
                current = []; origin = end
                command = 'l' if relative else 'L'
            current.append(end); pos = end
        elif op == 'H':
            pos = (a[0]+(pos[0] if relative else 0), pos[1]); current.append(pos)
        elif op == 'V':
            pos = (pos[0], a[0]+(pos[1] if relative else 0)); current.append(pos)
        elif op == 'A':
            if relative: a[5] += pos[0]; a[6] += pos[1]
            current.extend(arc(pos,a)); pos = (a[5],a[6])
        elif op == 'C':
            if relative:
                for j in [0,2,4]: a[j] += pos[0]; a[j+1] += pos[1]
            x0,y0 = pos; x1,y1,x2,y2,x3,y3 = a
            for j in range(1,33):
                t=j/32; u=1-t
                current.append((u**3*x0+3*u*u*t*x1+3*u*t*t*x2+t**3*x3,u**3*y0+3*u*u*t*y1+3*u*t*t*y2+t**3*y3))
            pos=(x3,y3)
    if current: result.append(current)
    return result

def shapes(filename):
    out=[]
    for e in ET.parse(filename).getroot():
        tag=e.tag.rsplit('}',1)[-1]
        if tag=='path': out.extend(paths(e.get('d')))
        elif tag=='line': out.append([(float(e.get('x1')),float(e.get('y1'))),(float(e.get('x2')),float(e.get('y2')))])
        elif tag=='circle':
            x,y,r=map(float,[e.get('cx'),e.get('cy'),e.get('r')]);out.append([(x+r*math.cos(math.tau*j/96),y+r*math.sin(math.tau*j/96)) for j in range(97)])
        elif tag=='rect':
            x,y,w,h=map(float,[e.get('x','0'),e.get('y','0'),e.get('width'),e.get('height')]);r=float(e.get('rx','0'))
            if not r: out.append([(x,y),(x+w,y),(x+w,y+h),(x,y+h),(x,y)])
            else:
                pts=[]
                for cx,cy,start in [(x+w-r,y+r,-90),(x+w-r,y+h-r,0),(x+r,y+h-r,90),(x+r,y+r,180)]:
                    pts.extend([(cx+r*math.cos(math.radians(start+j*90/24)),cy+r*math.sin(math.radians(start+j*90/24))) for j in range(25)])
                pts.append(pts[0]);out.append(pts)
        else: raise ValueError(tag)
    assert all(len(p)>=2 and all(math.isfinite(v) for q in p for v in q) for p in out)
    return out

def number(v):
    if abs(v)<.000005:v=0
    s=f'{v:.5f}'.rstrip('0').rstrip('.')
    return s+'.0' if '.' not in s else s

lines=['// Generated from pinned Lucide SVGs and original Zine symbols; see NOTICE.md and LICENSE.', '// Run python3 assets/icons/generate_native.py to regenerate.', 'fn lucide_paths(icon: Icon) -> &\'static [&\'static [[f32; 2]]] {', '    match icon {']
for variant,name in ICONS.items():
    lines.append(f'        Icon::{variant} => &[')
    for p in shapes(ROOT/(name+'.svg')):
        lines.append('            &['+','.join('['+number(x)+','+number(y)+']' for x,y in p)+'],')
    lines.append('        ],')
lines += ['    }','}']
(ROOT/'lucide_paths.rs').write_text('\n'.join(lines)+'\n')
