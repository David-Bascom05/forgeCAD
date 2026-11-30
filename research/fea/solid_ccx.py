#!/usr/bin/env python3
"""Run C3D10 decks in CalculiX and compare displacement, stress and support reaction fields.

    python3 research/fea/solid_ccx.py --native target/release/forgecad --ccx ccx

Use --output DIR to keep the generated decks, VTK fields and CalculiX solver products.
The comparison includes all four integration points of every Tet10 and every physical node.
Use --wasm FILE to also check native/WASI output bytes, including named cases,
a guarded centroid split and the bonded two-occurrence assembly.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
CASES = ('machined/bracket_fea', 'structural/bracket_pressure_study',
         'structural/pressure_cylinder_study', 'structural/vm25/internal_pressure',
         'structural/imported_plate/solid_cap_pressure', 'structural/imported_plate/solid_cap_authored')
EDGES = ((0,1),(1,2),(2,0),(0,3),(1,3),(2,3))
DL = ((-1,-1,-1),(1,0,0),(0,1,0),(0,0,1))


def vtk(path):
    lines = path.read_text().splitlines()
    def section(prefix):
        i = next(i for i, line in enumerate(lines) if line.startswith(prefix))
        return i + 1, lines[i].split()
    p, count = section('POINTS ')
    points = [list(map(float,row.split())) for row in lines[p:p+int(count[1])]]
    c, count = section('CELLS ')
    cells = [list(map(int,row.split()[1:])) for row in lines[c:c+int(count[1])]]
    u, _ = section('VECTORS displacement_mm ')
    disp = [list(map(float,row.split())) for row in lines[u:u+len(points)]]
    start, _ = section('CELL_DATA ')
    if lines[start].startswith('TENSORS stress_MPa'):
        native_stress = []
        for i in range(len(cells)):
            a,b,c = [list(map(float,row.split())) for row in lines[start+1+3*i:start+4+3*i]]
            native_stress.append([a[0],b[1],c[2],a[1],a[2],b[2]])
    else:
        assert lines[start].startswith('SCALARS axial_stress_MPa')
        native_stress = [[float(v)] for v in lines[start+2:start+2+len(cells)]]
    return points, cells, disp, native_stress


def dat(path):
    u, rf, stress = {}, {}, {}
    target = None
    for row in path.read_text().splitlines():
        fields = row.split()
        if not fields:
            continue
        if fields[0] in ('displacements','forces','stresses'):
            target = {'displacements':u, 'forces':rf, 'stresses':stress}[fields[0]]
        elif fields[0].isdigit() and target is not None:
            width = 2 if target is stress else 1
            key = tuple(map(int,fields[:width])) if width == 2 else int(fields[0])
            vector = list(map(float,fields[width:]))
            assert key not in target and len(vector) == (6 if target is stress else 3)
            assert all(math.isfinite(v) for v in vector)
            target[key] = vector
        else:
            target = None
    return u,rf,stress


def cross(a,b):
    return [a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]


def dot(a,b):
    return sum(x*y for x,y in zip(a,b))


def derivatives(l):
    return [[(4*l[i]-1)*x for x in dl] for i,dl in enumerate(DL)] + [
        [4*(l[a]*DL[b][k]+l[b]*DL[a][k]) for k in range(3)] for a,b in EDGES]


# C3D10 four integration points. Return Cauchy stress in CalculiX .dat order.
# Evaluate the native displacement interpolation on the physical quadratic mapping, including midside nodes.
def stress_at(x, u, d, young, poisson):
    j = [[sum((p[axis]-x[0][axis])*dv[k] for p,dv in zip(x,d)) for axis in range(3)] for k in range(3)]
    adj = [cross(j[1],j[2]),cross(j[2],j[0]),cross(j[0],j[1])]
    det = dot(j[0],adj[0])
    assert det > 0
    grad = [[sum(dv[k]*adj[k][axis] for k in range(3))/det for axis in range(3)] for dv in d]
    g = [[sum((v[a]-u[0][a])*gn[b] for v,gn in zip(u,grad)) for b in range(3)] for a in range(3)]
    mu = young/(2*(1+poisson))
    lam = young*poisson/((1+poisson)*(1-2*poisson))
    pressure = lam*sum(g[a][a] for a in range(3))
    return [2*mu*g[a][a]+pressure for a in range(3)] + [mu*(g[a][b]+g[b][a]) for a,b in ((0,1),(0,2),(1,2))]


def relative(rows):
    diff = scale = peak = peak_diff = 0.
    for native, ccx in rows:
        diff += sum((a-b)**2 for a,b in zip(native,ccx))
        scale += dot(ccx,ccx)
        peak_diff = max(peak_diff, math.dist(native,ccx))
        peak = max(peak, math.sqrt(dot(ccx,ccx)))
    assert scale > 0 and peak > 0
    return {'relative_l2':math.sqrt(diff/scale), 'max_difference_over_peak':peak_diff/peak}


def pressure_loads(deck, points, cells, rule):
    """Integrate outward-wound quadratic solver faces using an explicit triangle rule."""
    sides = ((0,2,1),(0,1,3),(1,2,3),(2,0,3))
    records = deck.split('*DLOAD\n')[1].split('*',1)[0]
    loads = {}
    for row in records.splitlines():
        elem, side, magnitude = row.split(',')
        pressure = float(magnitude)
        tet = cells[int(elem)-1]
        corners=sides[int(side[1:])-1]
        span = [(corners[k], corners[(k+1)%3]) for k in range(3)]
        mids = [4+next(i for i,pair in enumerate(EDGES) if set(pair)==set(pair2)) for pair2 in span]
        ids = [tet[i] for i in (*corners,*mids)]
        x=[points[n] for n in ids]
        for r,t,w in rule:
            l=(1-r-t,r,t)
            dl=((-1,-1),(1,0),(0,1))
            shape=[a*(2*a-1) for a in l]+[4*l[k]*l[(k+1)%3] for k in range(3)]
            deriv=[[(4*l[i]-1)*d for d in dl[i]] for i in range(3)]
            for k in range(3):
                j=(k+1)%3
                deriv.append([4*(dl[k][d]*l[j]+l[k]*dl[j][d]) for d in range(2)])
            jac=[[sum((x[i][k]-x[0][k])*deriv[i][d] for i in range(6)) for k in range(3)] for d in range(2)]
            area=cross(*jac)
            for n,weight in zip(ids,shape):
                force=loads.setdefault(n,[0.,0.,0.])
                for d in range(3):
                    force[d] -= pressure * w*weight*area[d]
    return loads


def consistent_pressure(deck, points, cells):
    """Replace only DLOAD with independently integrated consistent traction.

    Four-by-four Gauss-Legendre on a Duffy-transformed square integrates the
    quartic Tri6 traction polynomial exactly, independently of ForgeCAD's six-point rule.
    """
    gauss = [(0.06943184420297371,0.1739274225687269), (0.33000947820757187,0.3260725774312731),
             (0.6699905217924281,0.3260725774312731), (0.9305681557970262,0.1739274225687269)]
    rule = [(r,(1-r)*s,wr*ws*(1-r)) for r,wr in gauss for s,ws in gauss]
    loads = pressure_loads(deck, points, cells, rule)
    body, then = deck.split('*DLOAD\n')
    _, next_card = then.split('*',1)
    cards = ''.join(f'{node+1},{d+1},{f:.12e}\n' for node,vec in sorted(loads.items()) for d,f in enumerate(vec) if f)
    return body+'*CLOAD\n'+cards+'*'+next_card


def ccx_applied(deck, points, cells):
    """Recover applied loads at constrained DOFs, where RF also includes applied force."""
    if '*DLOAD\n' in deck:
        rule = [(2/3,1/6,1/6),(1/6,2/3,1/6),(1/6,1/6,1/6)]
        return pressure_loads(deck, points, cells, rule)
    loads = {}
    for row in deck.split('*CLOAD\n')[1].split('*',1)[0].splitlines():
        node,axis,value = row.split(',')
        loads.setdefault(int(node)-1,[0.,0.,0.])[int(axis)-1] += float(value)
    return loads


def restraints(deck):
    fixed = []
    reading = False
    for line in deck.splitlines():
        if line.startswith('*'):
            reading = line == '*BOUNDARY'
        elif reading:
            node,start,end = map(int,line.split(','))
            fixed.extend((node,axis-1) for axis in range(start,end+1))
    return fixed


def invoke(command, folder, env=None):
    job = subprocess.run(command, cwd=folder, env=env, text=True, capture_output=True)
    if job.returncode:
        raise RuntimeError(f"{command!r} failed with {job.returncode}\n{job.stdout[-2000:]}\n{job.stderr[-2000:]}")
    return job.stdout


def parity(work, native, wasm, cases):
    folder = work/'parity'
    folder.mkdir(exist_ok=True)
    compilers = ([native], [ROOT/'tools/wasi-run.mjs', wasm])
    examples = ROOT/'examples'

    def identical(label, a, b):
        if a != b:
            offset = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a),len(b)))
            raise AssertionError(f'{label} differs at byte {offset} (lengths {len(a)} and {len(b)})')
        return hashlib.sha256(a).hexdigest()

    def output(study, options):
        return [invoke([*cli, 'fea', study, *options], folder).encode() for cli in compilers]

    def compare(name, study, options):
        row = {'parity_case': name}
        for flag, suffix in (('--solid-deck', 'inp'), ('--vtk', 'vtk')):
            paths = [folder/f'{name}-{tag}.{suffix}' for tag in ('native','wasi')]
            reports = [invoke([*cli, 'fea', study, *options, flag, path], folder).encode()
                       for cli,path in zip(compilers,paths)]
            identical(f'{name} {flag} report', *reports)
            row[suffix+'_sha256'] = identical(f'{name} {flag}', *(p.read_bytes() for p in paths))
        if '--solid-assembly-case' not in options:
            row['mesh_signature_report_sha256'] = identical(
                name+' mesh signature', *output(study, [*options,'--mesh-signature']))
        print(json.dumps(row,sort_keys=True),flush=True)

    for case in cases:
        compare(case.split('/')[-1], examples/f'{case}.fg', [])
    for name in ('bearing','pull'):
        compare('bracket_'+name, examples/'structural/bracket_cases.fg', ['--case',name])
    edited = folder/'edited'
    edited.mkdir(exist_ok=True)
    prototype = examples/'structural/imported_plate'
    for asset in ('imported.fg','plate.step'):
        shutil.copyfile(prototype/asset, edited/asset)
    study = prototype/'solid_pressure.fg'
    recipes = output(study, ['--split-tet','1'])
    identical('guarded split recipe', *recipes)
    assert b'mesh_controls = [("split", (' in recipes[0] and recipes[0] != study.read_bytes()
    revised = edited/'centroid.fg'
    revised.write_bytes(recipes[0])
    compare('guarded_split', revised, [])
    compare('bonded_tension', examples/'structural/bonded_pair/analysis.fg',
            ['--solid-assembly-case','tension'])


def run(work, forgecad, ccx, case, *, verified_outputs=None):
    name = case.split('/')[-1]
    folder = work/name
    folder.mkdir(exist_ok=True)
    study = ROOT/'examples'/f'{case}.fg'
    if verified_outputs is None:
        report = invoke([forgecad, 'fea', study, '--vtk', folder/'native.vtk'], folder)
        invoke([forgecad, 'fea', study, '--solid-deck', folder/'reference.inp'], folder)
    else:
        field, deck, report_path = verified_outputs
        shutil.copyfile(field, folder/'native.vtk')
        shutil.copyfile(deck, folder/'reference.inp')
        report = report_path.read_text()
    env = {**os.environ, 'OMP_NUM_THREADS':'1', 'CCX_NPROC_RESULTS':'1'}
    result = invoke([ccx, '-i', 'reference'], folder, env)
    assert 'Job finished' in result and '*ERROR' not in result, result[-2000:]
    points,cells,disp,field = vtk(folder/'native.vtk')
    u,rf,stress = dat(folder/'reference.dat')
    assert len(u)==len(points)==len(rf) and len(stress)==4*len(cells)
    displacements = relative((v,u[i+1]) for i,v in enumerate(disp))
    deck = (folder/'reference.inp').read_text()
    source = study.read_text()
    def parameter(name):
        return float(re.search(rf'^{name}\s*=\s*([\d.eE+\-]+)',source,re.M)[1])
    e,nu = parameter('young_mpa'),parameter('poisson')
    a,b = (5-math.sqrt(5))/20,(5+3*math.sqrt(5))/20
    d = [derivatives([b if i==j else a for i in range(4)]) for j in range(4)]
    def stress_pairs():
        for i,cell in enumerate(cells,1):
            x = [points[n] for n in cell]
            v = [disp[n] for n in cell]
            for j, dn in enumerate(d, 1):
                yield stress_at(x, v, dn, e, nu), stress[i,j]
    stresses = relative(stress_pairs())
    center = derivatives([.25]*4)
    direction = None
    if len(field[0]) == 1:
        raw_force = re.search(r'^force_n\s*=\s*\(([^)]+)\)', source, re.M)
        assert raw_force, 'scalar axial stress requires a literal force direction'
        force = [float(component) for component in raw_force[1].split(',')]
        norm = math.hypot(*force)
        assert len(force) == 3 and math.isfinite(norm) and norm > 0.
        direction = [component/norm for component in force]
    def center_pairs(displacements):
        for i,cell in enumerate(cells):
            ref = stress_at([points[n] for n in cell],[displacements[n] for n in cell], center, e,nu)
            if direction is not None:
                x,y,z = direction
                xx,yy,zz,xy,xz,yz = ref
                ref = [xx*x*x + yy*y*y + zz*z*z + 2*(xy*x*y + xz*x*z + yz*y*z)]
            yield field[i], ref
    centers = relative(center_pairs([u[i+1] for i in range(len(points))]))
    # CCX's ASCII displacement print has seven significant digits. Differentiation at a point
    # magnifies rounding; independently check the native reported recovery with full precision too.
    full_precision = relative(center_pairs(disp))
    assert full_precision['max_difference_over_peak'] < 1e-10, full_precision
    sums = [0.,0.,0.]
    at_support = [0.,0.,0.]
    applied = ccx_applied(deck, points, cells)
    scale = 0.
    fixed = set(restraints(deck))
    for node,axis in sorted(fixed):
        value = rf[node][axis]
        load = applied.get(node-1,(0.,0.,0.))[axis]
        sums[axis] += value
        at_support[axis] += load
        scale += abs(value-load)
    support = [force-load for force,load in zip(sums,at_support)]
    raw = re.search(r'^reaction N Vec3 \{ x: (.*?), y: (.*?), z: (.*?) \}',report,re.M)
    assert raw, "native reaction missing from solid report"
    native_reaction = list(map(float,raw.groups()))
    reaction_error = math.dist(native_reaction,support)/max(1.,scale)
    joined = {'case':case,'nodes':len(points),'cells':len(cells),'displacement':displacements,'integration_stress':stresses,'reported_center_stress':centers,
              'ccx_fixed_rf_n':sums,'ccx_applied_on_support_n':at_support,'ccx_reaction_n':support,
              'native_reaction_n':native_reaction,'reaction_error_over_support_force_sum':reaction_error}
    if case == 'structural/imported_plate/solid_cap_pressure':
        analytic = 4*(64*36-math.pi*4**2)
        resultant = -sum(load[2] for load in applied.values())
        # The bore clamp overlaps the loaded cap. Check the external solver's three-point
        # load convention directly against every free nodal component in its printed RF field.
        free_error = max(abs(rf[n][a]-applied.get(n-1,(0.,0.,0.))[a]) for n in rf
                         for a in range(3) if (n,a) not in fixed)
        assert free_error < 5e-5 and abs(at_support[2]) > 60
        assert abs(resultant-analytic) < 0.04 and abs(native_reaction[2]-resultant) < 1e-5
        assert abs(support[2]-resultant) < 0.01, (support,resultant)
        joined.update(analytic_pressure_n=analytic,mesh_pressure_n=resultant,
                      max_ccx_free_nodal_load_error_n=free_error)
    if case == 'structural/bracket_pressure_study':
        alt = folder/'matched.inp'
        alt.write_text(consistent_pressure(deck, points, cells))
        matched = invoke([ccx, '-i', 'matched'], folder, env)
        assert 'Job finished' in matched and '*ERROR' not in matched, matched[-2000:]
        matched_u,_,_ = dat(folder/'matched.dat')
        isolated = relative((disp[n-1],matched_u[n]) for n in range(1,len(points)+1))
        joined['matched_pressure_integration_displacement'] = isolated
        assert isolated['max_difference_over_peak'] < 2e-6, joined
    print(json.dumps(joined,sort_keys=True),flush=True)
    assert displacements['relative_l2'] < .01 and displacements['max_difference_over_peak'] < .02, joined
    assert stresses['relative_l2'] < .01 and stresses['max_difference_over_peak'] < .02, joined
    assert centers['relative_l2'] < .01 and centers['max_difference_over_peak'] < .02, joined
    if 'force_n' in source:
        assert max(*displacements.values(), *stresses.values()) < 2e-6, joined
    assert reaction_error < .002, joined
    if 'coupled_z' in source:
        assert '*EQUATION' in deck
    if 'force_n' in source:
        assert '*CLOAD' in deck and '*DLOAD' not in deck
    else:
        assert '*DLOAD' in deck and '*CLOAD' not in deck


if __name__ == '__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--native',type=Path,required=True)
    parser.add_argument('--ccx',required=True)
    parser.add_argument('--wasm',type=Path)
    parser.add_argument('--case',choices=CASES,action='append')
    parser.add_argument('--output',type=Path)
    args=parser.parse_args()
    ccx=shutil.which(args.ccx)
    if not ccx:
        parser.error('CalculiX executable not found')
    with tempfile.TemporaryDirectory() as tmp:
        out=(args.output or Path(tmp)).resolve()
        out.mkdir(parents=True,exist_ok=True)
        for case in args.case or CASES:
            run(out, args.native.resolve(), Path(ccx).resolve(), case)
        if args.wasm:
            parity(out, args.native.resolve(), args.wasm.resolve(), args.case or CASES)
