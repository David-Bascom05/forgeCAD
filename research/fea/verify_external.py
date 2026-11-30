#!/usr/bin/env python3
"""Solve forge-fea-verify's decks with outside solvers and compare them with our solution.

    cargo run --release -p forge-fea-verify -- --out OUT
    python3 research/fea/verify_external.py OUT --ccx ccx [--aster-image simvia/code_aster:17.4.22]

Each case in OUT is one discrete problem: the same nodes, Tet10 cells, prescribed displacements,
consistent nodal loads and nodal temperatures. CalculiX (C3D10) and Code_Aster (TETRA10, 3D) run as
separate processes; nothing of theirs is linked into ForgeCAD. For each solver this compares:

  displacement   relative L2 over every nodal component
  reaction       relative L2 over every prescribed component (CalculiX RF minus the applied load
                 there; Code_Aster REAC_NODA)
  stress         relative L2 over the four C3D10 integration points of every cell (CalculiX only)

It also restates the analytic and published checks from OUT/report.json, and writes
OUT/external.json and OUT/external.md. It exits 1 if any comparison exceeds its tolerance or a
solver fails, and 0 otherwise. A solver that is not installed is reported as not run, and fails
only with --require.
"""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

# CalculiX's .dat prints 7 significant digits, which limits its comparison near 1e-6; C3D10 uses
# the same four-point stiffness rule as ours. Code_Aster prints 16 digits but integrates TETRA10
# stiffness with a different rule. Both rules are exact on straight-sided cells, so there it must
# agree to round-off. On curved cells the two discrete problems differ by quadrature error, so
# that comparison is looser. Near incompressibility (nu >= 0.49) on curved cells the rules lock
# differently; that is not compared, and the analytic checks carry those cases.
TOL = {
    'ccx': {'displacement': 1e-5, 'reaction': 1e-4, 'stress': 1e-5},
    'aster': {'displacement': 1e-8, 'reaction': 1e-7},
    'aster_curved': {'displacement': 2e-3, 'reaction': 2e-2},
}


def straight(deck):
    """Whether every midside node of every cell is the midpoint of its corners."""
    nodes, cells, card = {}, [], None
    for line in deck.splitlines():
        if line.startswith('*'):
            card = line.split(',')[0].strip().upper()
            continue
        f = [x.strip() for x in line.split(',')]
        if card == '*NODE':
            nodes[int(f[0])] = list(map(float, f[1:4]))
        elif card == '*ELEMENT':
            cells.append(list(map(int, f[1:11])))
    edges = ((0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3))
    for c in cells:
        for k, (a, b) in enumerate(edges):
            pa, pb, m = nodes[c[a]], nodes[c[b]], nodes[c[4 + k]]
            span = math.dist(pa, pb)
            if math.dist(m, [(x + y) / 2 for x, y in zip(pa, pb)]) > 1e-12 * span:
                return False
    return True


def poisson(deck):
    lines = deck.splitlines()
    i = next(i for i, l in enumerate(lines) if l.upper().startswith('*ELASTIC'))
    return float(lines[i + 1].split(',')[1])


def ours(path):
    u, r, s = {}, {}, {}
    for line in path.read_text().splitlines():
        f = line.split()
        if not f or f[0] == '#':
            continue
        if f[0] == 'N':
            u[int(f[1])] = list(map(float, f[2:5]))
            r[int(f[1])] = list(map(float, f[5:8]))
        elif f[0] == 'S':
            s[(int(f[1]), int(f[2]))] = list(map(float, f[3:9]))
    return u, r, s


def deck_conditions(deck):
    held, loads, card = [], {}, None
    for line in deck.splitlines():
        if line.startswith('*'):
            card = line.split(',')[0].strip().upper()
            continue
        f = [x.strip() for x in line.split(',')]
        if card == '*BOUNDARY':
            held.append((int(f[0]), int(f[1]) - 1))
        elif card == '*CLOAD':
            loads[(int(f[0]), int(f[1]) - 1)] = float(f[2])
    return held, loads


def rel(pairs):
    diff = scale = 0.
    for a, b in pairs:
        diff += sum((x - y) ** 2 for x, y in zip(a, b))
        scale += sum(y * y for y in b)
    return math.sqrt(diff / scale) if scale > 0 else math.sqrt(diff)


def ccx_dat(path):
    u, rf, s, target = {}, {}, {}, None
    for row in path.read_text().splitlines():
        f = row.split()
        if not f:
            continue
        if f[0] in ('displacements', 'forces', 'stresses'):
            target = {'displacements': u, 'forces': rf, 'stresses': s}[f[0]]
        elif f[0].isdigit() and target is not None:
            if target is s:
                s[(int(f[0]), int(f[1]))] = list(map(float, f[2:8]))
            else:
                target[int(f[0])] = list(map(float, f[1:4]))
        else:
            target = None
    return u, rf, s


def run_ccx(ccx, deck, work):
    shutil.copy(deck, work / 'job.inp')
    job = subprocess.run([ccx, '-i', 'job'], cwd=work, capture_output=True, text=True)
    if job.returncode or not (work / 'job.dat').exists():
        raise RuntimeError(f'ccx failed: {job.stdout[-1500:]}{job.stderr[-500:]}')
    return ccx_dat(work / 'job.dat')


def aster_resu(path):
    fields, current = {'DEPL': {}, 'REAC_NODA': {}}, None
    for line in path.read_text().splitlines():
        if 'NOM SYMBOLIQUE' in line:
            name = line.split()[-1]
            current = fields.get(name)
            continue
        f = line.split()
        if current is not None and len(f) >= 4 and f[0].isdigit():
            try:
                current[int(f[0])] = list(map(float, f[1:4]))
            except ValueError:
                pass
    return fields['DEPL'], fields['REAC_NODA']


def run_aster(image, case, aster_dir, work):
    for ext in ('comm', 'mail'):
        shutil.copy(aster_dir / f'{case}.{ext}', work / f'job.{ext}')
    (work / 'job.export').write_text(
        'P actions make_etude\nP memory_limit 4096\nP time_limit 3000\nP mpi_nbcpu 1\n'
        'F comm job.comm D 1\nF mail job.mail D 20\nF resu job.resu R 80\nF mess job.mess R 6\n')
    os.chmod(work, 0o777)
    cmd = ['docker', 'run', '--rm', '-v', f'{work}:/w', '-w', '/w', image, 'bash', '-lc',
           'source /opt/activate.sh 2>/dev/null; exec run_aster job.export']
    job = subprocess.run(cmd, capture_output=True, text=True)
    if job.returncode or not (work / 'job.resu').exists():
        mess = (work / 'job.mess').read_text(errors='replace')[-3000:] if (work / 'job.mess').exists() else ''
        raise RuntimeError(f'code_aster failed ({job.returncode}): {job.stdout[-1500:]}{mess}')
    return aster_resu(work / 'job.resu')


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('out', type=Path)
    ap.add_argument('--ccx', help='CalculiX executable')
    ap.add_argument('--aster-image', help='Code_Aster container image (run with docker)')
    ap.add_argument('--require', action='append', default=[], choices=['ccx', 'aster'],
                    help='fail if this solver cannot run')
    ap.add_argument('--only', help='comma-separated case names')
    a = ap.parse_args()
    report = json.loads((a.out / 'report.json').read_text())
    cases = [c['case'] for c in report]
    if a.only:
        cases = [c for c in cases if c in a.only.split(',')]
    ccx = a.ccx and shutil.which(a.ccx)
    aster = a.aster_image if a.aster_image and shutil.which('docker') else None
    ok = True
    notes = []
    for need, have in (('ccx', ccx), ('aster', aster)):
        if not have:
            notes.append(f'{need}: not run (not installed here)')
            ok &= need not in a.require
    rows = []
    for case in cases:
        u, r, s = ours(a.out / 'ours' / f'{case}.txt')
        deck = (a.out / 'ccx' / f'{case}.inp').read_text()
        held, loads = deck_conditions(deck)
        row = {'case': case, 'nodes': len(u), 'straight': straight(deck), 'poisson': poisson(deck)}
        skip_aster = not row['straight'] and row['poisson'] >= 0.49
        if ccx:
            with tempfile.TemporaryDirectory() as t:
                try:
                    cu, crf, cs = run_ccx(ccx, a.out / 'ccx' / f'{case}.inp', Path(t))
                    row['ccx'] = {
                        'displacement': rel((u[i], cu[i]) for i in u),
                        # RF at a held component is the internal force there: ours plus the load
                        'reaction': rel(([r[n][c] + loads.get((n, c), 0.)], [crf[n][c]]) for n, c in held),
                        'stress': rel((s[k], cs[k]) for k in s),
                    }
                except Exception as e:  # a solver failure is a result, not a crash
                    row['ccx'] = {'error': str(e)}
        if aster and skip_aster:
            row['aster'] = {'skipped': 'curved cells near incompressibility: the stiffness rules lock differently'}
        elif aster:
            with tempfile.TemporaryDirectory() as t:
                try:
                    au, ar = run_aster(aster, case, a.out / 'aster', Path(t))
                    row['aster'] = {
                        'displacement': rel((u[i], au[i]) for i in u),
                        'reaction': rel(([r[n][c]], [ar[n][c]]) for n, c in held),
                    }
                except Exception as e:
                    row['aster'] = {'error': str(e)}
        for solver in ('ccx', 'aster'):
            res = row.get(solver)
            if res is None:
                continue
            if 'skipped' in res:
                continue
            if 'error' in res:
                ok = False
                res['pass'] = False
                continue
            tol = TOL['aster_curved' if solver == 'aster' and not row['straight'] else solver]
            res['pass'] = all(res[k] <= tol[k] for k in tol)
            ok &= res['pass']
        rows.append(row)
        print(json.dumps(row), flush=True)
    analytic_ok = all(c['pass'] for c in report)
    ok &= analytic_ok
    (a.out / 'external.json').write_text(json.dumps({'tolerances': TOL, 'notes': notes, 'cases': rows,
                                                     'analytic': report}, indent=1))
    lines = ['# External and analytic verification', '',
             'Tolerances: ' + json.dumps(TOL), ''] + [f'- {n}' for n in notes] + [
        '', '| case | nodes | cells | ccx u | ccx RF | ccx σ | aster u | aster RF |', '|---|---:|---|---:|---:|---:|---:|---:|']
    def cell(row, solver, key):
        res = row.get(solver)
        if res is None:
            return 'not run'
        if 'error' in res:
            return 'ERROR'
        if 'skipped' in res:
            return 'skipped'
        return f'{res[key]:.2e}' if key in res else ''
    for row in rows:
        lines.append(f"| {row['case']} | {row['nodes']} | {'straight' if row['straight'] else 'curved'} | "
                     f"{cell(row, 'ccx', 'displacement')} | "
                     f"{cell(row, 'ccx', 'reaction')} | {cell(row, 'ccx', 'stress')} | "
                     f"{cell(row, 'aster', 'displacement')} | {cell(row, 'aster', 'reaction')} |")
    lines += ['', '| case | quantity | value | target | error | tolerance | pass | source |',
              '|---|---|---:|---:|---:|---:|---|---|']
    for c in report:
        for k in c['checks']:
            lines.append(f"| {c['case']} | {k['quantity']} | {k['value']:.6g} | {k['target']:.6g} | "
                         f"{k['error']:.2e} | {k['tolerance']:.1e} | {'yes' if k['pass'] else 'NO'} | {k['source']} |")
    (a.out / 'external.md').write_text('\n'.join(lines) + '\n')
    print('PASS' if ok else 'FAIL')
    sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
