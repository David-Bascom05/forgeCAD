#!/usr/bin/env python3
"""Compare native and WASI CAD-bound solid selections, Tet4 fills, Tet10 fields and decks.

    python3 research/fea/general_solid_parity.py --native target/release/forgecad \
        --wasm target/wasm32-wasip1/release/forgecad.wasm

An optional --output directory keeps the generated STEP, decks, VTK and reports.
Pass --ccx PATH to solve the chamfered bracket, cross-drilled housing and turned collar in CalculiX
and compare all physical nodes and all four stress integration points per Tet10.
--housing-only runs just the authored and AP242 cross-drilled housing checks.
--collar-only runs the 6 mm axial pull on the authored and AP242 turned collar.
--shop-parts surveys the linear material fill on every part source in examples/machined.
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
EXAMPLES = ROOT/'examples'
GENERAL = EXAMPLES/'structural/general_solid'


def invoke(command):
    run = subprocess.run(command, capture_output=True)
    if run.returncode:
        raise RuntimeError(f'{command!r}\n{run.stdout[-1024:].decode()}\n{run.stderr[-2048:].decode()}')
    return run.stdout


def same(name, a, b):
    if a != b:
        offset = next((i for i, pair in enumerate(zip(a,b)) if pair[0] != pair[1]), min(len(a),len(b)))
        raise AssertionError(f'{name} differs at byte {offset}, lengths {len(a)} and {len(b)}')
    return hashlib.sha256(a).hexdigest()


def survey_shop_parts(dest, native, wasm):
    """Record refusals as well as accepted meshes. A crash or platform mismatch fails the run."""
    parts = [p for p in sorted((EXAMPLES/'machined').glob('*.fg'))
             if not p.stem.endswith(('_cam', '_dwg', '_turn', '_fea'))]
    filled = 0
    for part in parts:
        fields, reports, refusals = [], [], []
        for tag, cli in [('native', [native]), ('wasi', [ROOT/'tools/wasi-run.mjs', wasm])]:
            with tempfile.TemporaryDirectory(dir=dest) as staging:
                field = Path(staging)/f'{part.stem}-{tag}.vtk'
                call = subprocess.run([*cli, 'fea', part, '--inspect-volume', '0.1', '--vtk', field],
                                      capture_output=True, timeout=120, env={**os.environ, 'NODE_NO_WARNINGS': '1'})
                if call.returncode:
                    if call.returncode < 0 or field.exists() or not call.stderr.startswith(b'FEA:'):
                        raise RuntimeError(f'{part.name} {tag} exited {call.returncode}: {call.stderr!r}')
                    refusals.append(call.stderr)
                else:
                    fields.append(field.read_bytes())
                    field.replace(dest/field.name)
            reports.append(call.stdout)
        record = {'part': part.name, 'report_sha256': same(part.name, *reports)}
        if len(refusals) == 2:
            same(part.name, *refusals)
            record.update(status='refused', reason=refusals[0].decode().strip())
        elif len(fields) == 2:
            record.update(status='filled', vtk_sha256=same(part.name, *fields))
            filled += 1
        else:
            raise AssertionError(f'{part.name}: native and WASI disagree on acceptance')
        print(json.dumps(record, sort_keys=True), flush=True)
    print(json.dumps({'chord_mm': 0.1, 'filled': filled, 'refused': len(parts)-filled}), flush=True)


def axial_end_load(path, axis, fixed_at, loaded_at):
    # Recover the clamped patch and distributed end load from physical exported nodes.
    deck = path.read_text()
    def rows(card):
        return [r.split(',') for r in deck.split(card+'\n')[1].split('*',1)[0].strip().splitlines()]
    nodes = {int(n):list(map(float,xyz)) for n,*xyz in rows('*NODE,NSET=NALL')}
    fixed = rows('*BOUNDARY')
    assert fixed and all((start,end)==('1','3') for _,start,end in fixed)
    assert {int(n) for n,_,_ in fixed} == {n for n,p in nodes.items() if abs(p[axis]-fixed_at) < 1e-8}
    records = rows('*CLOAD')
    assert all(int(component)==axis+1 for _,component,_ in records)
    loads = [(nodes[int(n)],float(v)) for n,_,v in records]
    assert all(abs(p[axis]-loaded_at) < 1e-8 for p,_ in loads)
    total = sum(v for _,v in loads)
    assert abs(total-1000.) < 1e-8
    return loads,total


def housing_end_load(path):
    # End wall 24 x 16 mm with a diameter-4 opening at world y=6, z=5.
    loads,total = axial_end_load(path, 0, 0., 36.)
    hole = 4*math.pi
    for axis,center,bore in [(1,12.,6.), (2,8.,5.)]:
        exact = (24*16*center-hole*bore)/(24*16-hole)
        mesh = sum(p[axis]*v for p,v in loads)/total
        assert abs(mesh-exact) < 1e-4, (path,axis,mesh,exact)


def housing_result(name, report):
    text = report.read_text()
    def number(prefix):
        return float(re.search('^'+re.escape(prefix)+r'\s+(\S+)', text, re.M)[1])
    def vector(prefix):
        match = re.search('^'+re.escape(prefix)+r' Vec3 \{ x: ([^,]+), y: ([^,]+), z: ([^ ]+) \}',text,re.M)
        return tuple(map(float,match.groups()))
    volume = number('mesh volume mm3')
    area = number('loaded area mm2')
    ux = vector('mean loaded displacement mm')[0]
    assert abs(volume-12056.68443) < 0.001*12056.68443
    assert abs(area-(24*16-4*math.pi)) < 0.4
    assert ux > 0 and number('free residual N') < 1e-4
    assert math.dist(vector('reaction N'),(-1000.,0.,0.)) < 1e-4
    assert math.hypot(*vector('moment imbalance N mm')) < 1e-3
    return {'case':name,'cells':int(number('Tet10 elements')),'nodes':int(number('nodes')),
            'mesh_volume_mm3':volume,'loaded_area_mm2':area,'mean_end_displacement_x_mm':ux}


def run(dest, native, wasm, ccx=None, housing_only=False, collar_only=False):
    clis = ([native], [ROOT/'tools/wasi-run.mjs', wasm])

    def compare(name, args, ext=None):
        reports, outputs = [], []
        for tag, cli in zip(('native','wasi'), clis):
            out = dest/f'{name}-{tag}.{ext}'
            report = invoke([*cli, 'fea', *args, *([out] if ext else [])])
            (dest/f'{name}-{tag}.txt').write_bytes(report)
            reports.append(report)
            if ext:
                outputs.append(out.read_bytes())
        row = {'case':name, 'report_sha256':same(name+' report', *reports)}
        if ext:
            row[ext+'_sha256'] = same(name+' '+ext, *outputs)
        print(json.dumps(row, sort_keys=True), flush=True)

    def step(name, source):
        directory = dest/name
        directory.mkdir(exist_ok=True)
        part = directory/'part.fg'
        part.write_text(source)
        invoke([native, 'export', part, 'ap242', '-o', directory/'body.step'])
        imported = directory/'imported.fg'
        imported.write_text('body = import("body.step")\n')
        return part, imported

    def compare_solids(cases):
        for name,study,case in cases:
            compare(name+'-signature', [study,*case,'--mesh-signature'])
            compare(name+'-deck', [study,*case,'--solid-deck'], 'inp')
            compare(name+'-field', [study,*case,'--vtk'], 'vtk')

    if ccx:
        from solid_ccx import run as compare_calculix
    if not housing_only:
        collar = ((EXAMPLES/'machined/collar.fg').read_text()
                  + '\nsketch spindle(on: xy) {\n  bore = circle((0,0),2.5)\n}\nclearance = cut(spindle.bore,40)\n')
        for kind,part in zip(('authored','step'), step('collar',collar)):
            name = 'collar-'+kind
            study = part.with_name(name+'.fg')
            study.write_text(f'structural\npart = "{part.name}"\ndomain = "solid"\nmesher = "unstructured"\n'
                             'fixed = "plane_at(0,0,-1,5,0,-40)"\nloaded = "plane_at(0,0,1,5,0,0)"\n'
                             'force_n = (0,0,1000)\nyoung_mpa = 70000\npoisson = 0.33\nsize_mm = 6\n')
            compare_solids([(name,study,[])])
            deck = dest/(name+'-deck-native.inp')
            field = dest/(name+'-field-native.vtk')
            report = dest/(name+'-field-native.txt')
            loads,total = axial_end_load(deck, 2, -40., 0.)
            assert all(2.5-1e-4 <= math.hypot(p[0],p[1]) <= 8.+1e-4 for p,_ in loads)
            centroid = [sum(p[axis]*force for p,force in loads)/total for axis in (0,1)]
            assert math.hypot(*centroid) < 0.01,centroid
            print(json.dumps({'case':name,'axial_load_n':total,'force_centroid_xy_mm':centroid}),flush=True)
            if ccx:
                compare_calculix(dest, native, ccx, str(study.with_suffix('')),
                                 verified_outputs=(field,deck,report))
    if collar_only:
        return

    ramp = (GENERAL/'ramp_study.fg').read_text()
    bracket = (EXAMPLES/'machined/bracket.fg').read_text() + '\nlip = chamfer(edges(of: bore_h, crease: "convex"), 1)\n'
    for name,source,fixed,loaded in [
        ('chamfer', bracket, 'plane_at(0,1,0,24,45,7)', 'cylinder_at(0,0,1,5,38,22,7)'),
        ('housing', (GENERAL/'housing.fg').read_text(), 'plane_at(-1,0,0,0,13,12)', 'plane_at(0,0,1,6,15,8)'),
    ]:
        if housing_only and name != 'housing':
            continue
        for kind, part in zip(('authored','step'), step(name,source)):
            case = part.with_name(kind+'_study.fg')
            case.write_text(f'structural\npart = "{part.name}"\ndomain = "solid"\nfixed = "{fixed}"\n'
                            f'loaded = "{loaded}"\npressure_mpa = 4\nyoung_mpa = 70000\npoisson = 0.3\nsize_mm = 8\n')
            compare(name+'-'+kind+'-faces', [case,'--inspect-faces'])
            compare(name+'-'+kind+'-linear', [part,'--inspect-volume','0.1','--vtk'], 'vtk')

    housing_source = (GENERAL/'housing_study.fg').read_text()
    native_housing = housing_source.replace('"housing.fg"','"part.fg"')
    step_housing = (housing_source.replace('"housing.fg"','"imported.fg"')
                    .replace('block.side(base.section[3])','plane_at(-1,0,0,0,14,6)')
                    .replace('block.side(base.section[1])','plane_at(1,0,0,36,14,6)'))
    previous = {}
    for size in ('5','3.5'):
        displacement = {}
        for kind,source in [('authored',native_housing),('step',step_housing)]:
            label = size.replace('.','p')+'mm'
            name = ('housing-' if kind=='authored' else 'housing-step-')+label
            study = dest/'housing'/(kind+'_'+label+'.fg')
            study.write_text(source.replace('size_mm = 5','size_mm = '+size))
            compare_solids([(name,study,[])])
            deck = dest/(name+'-deck-native.inp')
            field = dest/(name+'-field-native.vtk')
            report = dest/(name+'-field-native.txt')
            housing_end_load(deck)
            row = housing_result(name,report)
            n,u = row['cells'],row['mean_end_displacement_x_mm']
            if kind in previous:
                coarse_n, coarse_u = previous[kind]
                assert n > coarse_n and abs((u-coarse_u)/u) < 0.15
                row['relative_change_from_coarse'] = (u-coarse_u)/u
            if 'authored' in displacement:
                assert abs((u-displacement['authored'])/displacement['authored']) < 0.04
            previous[kind] = n,u
            displacement[kind] = u
            print(json.dumps(row,sort_keys=True),flush=True)
            if ccx:
                compare_calculix(dest, native, ccx, str(study.with_suffix('')),
                                 verified_outputs=(field,deck,report))
    if housing_only:
        return
    cases = [(f'pocket-{case}', GENERAL/'blind_pocket_study.fg', ['--case',case]) for case in ('pull','floor')]
    # Keep the actual machined bracket's 10 mm global size, 2 mm bore refinement,
    # authored end load and mid-thickness stress probe as the lip is chamfered.
    chamfer_case = dest/'chamfer'/'probe_study.fg'
    chamfer_case.write_text((EXAMPLES/'machined/bracket_fea.fg').read_text()
                            .replace('part = "bracket.fg"','part = "part.fg"') + '\nmesher = "unstructured"\n')
    cases.append(('chamfer-probe',chamfer_case,[]))
    imported_chamfer = dest/'chamfer'/'step_probe.fg'
    imported_chamfer.write_text(chamfer_case.read_text().replace('"part.fg"','"imported.fg"')
                                .replace('plate.side(plan.outline[9])','plane_at(-1,0,0,0,14,7)')
                                .replace('plate.side(plan.outline[1])','plane_at(1,0,0,70,14,7)')
                                .replace('bore_h.wall','cylinder_at(0,0,1,5,38,22,7)'))
    cases.append(('chamfer-step-probe',imported_chamfer,[]))
    for kind, part in zip(('authored','step'), step('ramp',(GENERAL/'ramp.fg').read_text())):
        study = part.with_name(kind+'_study.fg')
        study.write_text(ramp.replace('ramp.fg',part.name))
        cases.append(('ramp-'+kind, study, []))
    cap = dest/'cap'
    cap.mkdir(exist_ok=True)
    original = EXAMPLES/'structural/imported_plate'
    for asset in ('imported.fg','plate.step'):
        shutil.copyfile(original/asset, cap/asset)
    for case,force in [('axial','(120, 0, 0)'),('mixed','(-120, 30, -45)')]:
        study = cap/(case+'.fg')
        study.write_text((original/'solid_cap_pressure.fg').read_text().replace('pressure_mpa = 4','force_n = '+force))
        cases.append(('cap-'+case,study,[]))
    compare_solids(cases)
    for name, target in [('axial',(120.,0.,0.)),('mixed',(-120.,30.,-45.))]:
        deck = (dest/f'cap-{name}-deck-native.inp').read_text()
        records = [s.split(',') for s in deck.split('*CLOAD\n')[1].split('*')[0].splitlines()]
        for axis,force in enumerate(target,1):
            total = sum(float(v) for _,a,v in records if int(a)==axis)
            assert abs(total-force) < 1e-10, (name,axis,total,force)
        # Some contributions of the quadratic shape functions near the curved trim are negative.
        assert min(float(v)/target[0] for _,a,v in records if a=='1') < 0., name
    if ccx:
        compare_calculix(dest, native, ccx, str(chamfer_case.with_suffix('')))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--native',required=True,type=Path)
    parser.add_argument('--wasm',required=True,type=Path)
    parser.add_argument('--output',type=Path)
    parser.add_argument('--ccx',help='Optional CalculiX executable for the bracket, housing and collar')
    subset = parser.add_mutually_exclusive_group()
    subset.add_argument('--housing-only',action='store_true')
    subset.add_argument('--collar-only',action='store_true')
    subset.add_argument('--shop-parts',action='store_true')
    args = parser.parse_args()
    ccx = shutil.which(args.ccx) if args.ccx else None
    if args.ccx and not ccx:
        parser.error('CalculiX executable not found')
    with tempfile.TemporaryDirectory() as scratch:
        destination = (args.output or Path(scratch)).resolve()
        destination.mkdir(parents=True,exist_ok=True)
        if args.shop_parts:
            survey_shop_parts(destination, args.native.resolve(), args.wasm.resolve())
        else:
            run(destination, args.native.resolve(), args.wasm.resolve(), Path(ccx).resolve() if ccx else None,
                args.housing_only,args.collar_only)
