#!/usr/bin/env python3
"""The simulation exports' outside check (SDF and MJCF). Test tooling only: nothing ForgeCAD
builds or ships depends on it.

  check.py sdf  FILE.sdf..   valid against SDFormat 1.6's published XML Schema (sdf-1.6/, from
                             sdformat.org, Apache-2.0: LICENSE-sdformat.txt), then the model's
                             rules: unique names, every joint's parent and child a link, one tree,
                             inertia positive definite with the triangle inequality, every mesh
                             file there; `gz sdf -k` too when gz is installed
  check.py mjcf FILE.xml..   every element where MuJoCo's published schema puts it, with only its
                             attributes (mujoco/XMLschema.rst, from the MuJoCo repository,
                             Apache-2.0: LICENSE-mujoco.txt), then the model's rules: unique body
                             and joint names, ranges low < high, inertia positive definite, every
                             mesh asset's file there, every actuator's joint a joint; MuJoCo's own
                             loader too when the `mujoco` module is installed

Prints one line per file, `ok FILE` or `FAIL FILE: reason`, and exits 1 if any failed. lxml is
needed for sdf (tools/simcheck/setup.sh makes a venv with it); mjcf needs Python alone.
"""

import os
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))


def fail(why):
    raise ValueError(why)


# ---- shared model rules ------------------------------------------------------------------------


def inertia_ok(ixx, iyy, izz, ixy, ixz, iyz, what):
    m = [[ixx, ixy, ixz], [ixy, iyy, iyz], [ixz, iyz, izz]]
    # positive definite: leading minors
    d1 = m[0][0]
    d2 = m[0][0] * m[1][1] - m[0][1] * m[1][0]
    d3 = (
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    )
    scale = max(abs(ixx), abs(iyy), abs(izz), 1e-30)
    if d1 <= 0 or d2 <= -1e-12 * scale**2 or d3 <= -1e-12 * scale**3:
        fail(f"{what}: inertia not positive definite")
    # principal moments' triangle inequality, on the diagonal of a principal frame: the diagonal
    # moments of any frame satisfy it for a real body too
    tol = 1e-9 * scale
    if ixx + iyy < izz - tol or iyy + izz < ixx - tol or izz + ixx < iyy - tol:
        fail(f"{what}: inertia breaks the triangle inequality")


def mesh_there(base, uri, what):
    path = uri
    if path.startswith("package://"):
        # package://NAME/rest: the rest beside the file's package folder
        path = path[len("package://") :].split("/", 1)[-1]
    if path.startswith("file://"):
        path = path[len("file://") :]
    full = path if os.path.isabs(path) else os.path.join(base, path)
    if not os.path.isfile(full):
        fail(f"{what}: mesh {uri} is not there")


def one_tree(links, edges, what):
    children = {c for _, c in edges}
    roots = [l for l in links if l not in children]
    if len(roots) != 1:
        fail(f"{what}: {len(roots)} roots ({', '.join(sorted(roots)[:4])}), not one tree")
    seen, stack = set(), [roots[0]]
    kids = {}
    for p, c in edges:
        kids.setdefault(p, []).append(c)
    while stack:
        n = stack.pop()
        if n in seen:
            fail(f"{what}: a loop through {n}")
        seen.add(n)
        stack.extend(kids.get(n, []))
    if seen != set(links):
        fail(f"{what}: links not reached from the root: {sorted(set(links) - seen)[:4]}")


# ---- SDF ---------------------------------------------------------------------------------------


def sdf_schema():
    from lxml import etree

    xsd_dir = os.path.join(HERE, "sdf-1.6")

    class Local(etree.Resolver):
        def resolve(self, url, pubid, context):
            name = url.rsplit("/", 1)[-1]
            path = os.path.join(xsd_dir, name)
            if os.path.isfile(path):
                return self.resolve_filename(path, context)
            return None

    parser = etree.XMLParser()
    parser.resolvers.add(Local())
    doc = etree.parse(os.path.join(xsd_dir, "root.xsd"), parser)
    return etree.XMLSchema(doc)


def check_sdf(path, schema):
    from lxml import etree

    doc = etree.parse(path)
    if not schema.validate(doc):
        e = schema.error_log.filter_from_errors()[0]
        fail(f"schema, line {e.line}: {e.message}")
    root = doc.getroot()
    if root.get("version") != "1.6":
        fail(f"sdf version {root.get('version')}, not 1.6")
    base = os.path.dirname(os.path.abspath(path))
    for model in root.iter("model"):
        mname = model.get("name")
        links = [l.get("name") for l in model.findall("link")]
        if len(set(links)) != len(links):
            fail(f"model {mname}: two links of one name")
        joints = model.findall("joint")
        names = [j.get("name") for j in joints]
        if len(set(names)) != len(names):
            fail(f"model {mname}: two joints of one name")
        edges = []
        for j in joints:
            p, c = j.findtext("parent"), j.findtext("child")
            for end in (p, c):
                if end not in links and end != "world":
                    fail(f"joint {j.get('name')}: {end} is no link")
            if p != "world":
                edges.append((p, c))
            if j.get("type") in ("revolute", "prismatic"):
                lim = j.find("axis/limit")
                if lim is None:
                    fail(f"joint {j.get('name')}: no limit")
                lo, hi = float(lim.findtext("lower")), float(lim.findtext("upper"))
                if not lo <= hi:
                    fail(f"joint {j.get('name')}: lower {lo} above upper {hi}")
        one_tree(links, edges, f"model {mname}")
        for l in model.findall("link"):
            i = l.find("inertial")
            if i is None:
                continue
            m = float(i.findtext("mass"))
            if m <= 0:
                fail(f"link {l.get('name')}: mass {m}")
            t = i.find("inertia")
            v = {k: float(t.findtext(k)) for k in ("ixx", "iyy", "izz", "ixy", "ixz", "iyz")}
            inertia_ok(v["ixx"], v["iyy"], v["izz"], v["ixy"], v["ixz"], v["iyz"], f"link {l.get('name')}")
        for uri in model.iter("uri"):
            mesh_there(base, uri.text.strip(), f"model {mname}")
    gz = shutil.which("gz")
    if gz:
        r = subprocess.run([gz, "sdf", "-k", path], capture_output=True, text=True)
        if r.returncode != 0 or "Error" in r.stdout + r.stderr:
            fail(f"gz sdf -k: {(r.stdout + r.stderr).strip()[:300]}")


# ---- MJCF --------------------------------------------------------------------------------------


def mjcf_schema():
    """MuJoCo's published schema as {element path: (attributes, children)}: read from its
    reStructuredText tree, an element a `dropdown` (nested by indentation), its attributes the
    `grid-item`s inside it. An element with no children is a `grid-item`-only dropdown; a leaf
    element is written `.. dropdown::` too."""
    text = open(os.path.join(HERE, "mujoco", "XMLschema.rst"), encoding="utf-8").read()
    elements = {}  # path tuple -> {"attrs": set, "kids": set}
    stack = []  # (indent, path)
    head = re.compile(r"^(\s*)\.\. dropdown:: :ref:`([A-Za-z0-9_\-()]+)<")
    attr = re.compile(r"^\s*:ref:`([A-Za-z0-9_\-:]+)<")
    in_item = None
    for line in text.splitlines():
        m = head.match(line)
        if m:
            indent, name = len(m.group(1)), m.group(2)
            while stack and stack[-1][0] >= indent:
                stack.pop()
            # `(world)body` is both `worldbody` and `body`, and `sync` marks an element that
            # nests in itself (a body in a body): one entry, its names aliased below
            name = name.replace("(world)", "")
            path = (stack[-1][1] + (name,)) if stack else (name,)
            elements.setdefault(path, {"attrs": set(), "kids": set()})
            if ":octicon:`sync`" in line:
                elements[path]["kids"].add(name)
            if stack:
                elements[stack[-1][1]]["kids"].add(name)
            stack.append((indent, path))
            in_item = None
            continue
        if line.strip() == ".. grid-item::":
            in_item = len(line) - len(line.lstrip())
            continue
        if in_item is not None:
            a = attr.match(line)
            if a and stack:
                elements[stack[-1][1]]["attrs"].add(a.group(1))
                in_item = None
    if not elements:
        fail("the MuJoCo schema read as nothing")
    # by element name: its attributes and children wherever it appears (a `body` nests in a body)
    by_name = {}
    for path, v in elements.items():
        e = by_name.setdefault(path[-1], {"attrs": set(), "kids": set(), "parents": set()})
        e["attrs"] |= v["attrs"]
        e["kids"] |= v["kids"]
        if len(path) > 1:
            e["parents"].add(path[-2])
    # the world body is the body element at the top: its attributes and children, under mujoco
    if "body" in by_name:
        w = by_name.setdefault("worldbody", {"attrs": set(), "kids": set(), "parents": set()})
        w["kids"] |= by_name["body"]["kids"]
        w["attrs"] |= by_name["body"]["attrs"]
        w["parents"].add("mujoco")
        by_name["mujoco"]["kids"].add("worldbody")
        by_name["mujoco"]["kids"].discard("body")
    return by_name


def check_mjcf(path, schema):
    tree = ET.parse(path)
    root = tree.getroot()
    if root.tag != "mujoco":
        fail(f"root element {root.tag}, not mujoco")

    def walk(e, parent):
        s = schema.get(e.tag)
        if s is None:
            fail(f"element <{e.tag}> is not in MuJoCo's schema")
        if parent is not None and e.tag not in schema[parent.tag]["kids"]:
            fail(f"<{e.tag}> may not be inside <{parent.tag}>")
        for a in e.attrib:
            if a not in s["attrs"]:
                fail(f"<{e.tag}> has no attribute {a}")
        for c in e:
            walk(c, e)

    walk(root, None)
    base = os.path.dirname(os.path.abspath(path))
    meshdir = ""
    comp = root.find("compiler")
    if comp is not None:
        meshdir = comp.get("meshdir", "")
    bodies = [b.get("name") for b in root.iter("body")]
    if len([b for b in bodies if b]) != len({b for b in bodies if b}):
        fail("two bodies of one name")
    joints = [j.get("name") for j in root.iter("joint") if j.get("name")]
    if len(joints) != len(set(joints)):
        fail("two joints of one name")
    for j in root.iter("joint"):
        r = j.get("range")
        if r:
            lo, hi = (float(x) for x in r.split())
            if not lo < hi:
                fail(f"joint {j.get('name')}: range {r}")
    for i in root.iter("inertial"):
        if float(i.get("mass", "0")) <= 0:
            fail("an inertial of no mass")
        f = i.get("fullinertia")
        if f:
            ixx, iyy, izz, ixy, ixz, iyz = (float(x) for x in f.split())
            inertia_ok(ixx, iyy, izz, ixy, ixz, iyz, "an inertial")
        d = i.get("diaginertia")
        if d:
            ixx, iyy, izz = (float(x) for x in d.split())
            inertia_ok(ixx, iyy, izz, 0, 0, 0, "an inertial")
    meshes = set()
    for m in root.iter("mesh"):
        if m.get("file"):
            mesh_there(os.path.join(base, meshdir), m.get("file"), "an asset")
            meshes.add(m.get("name") or os.path.splitext(os.path.basename(m.get("file")))[0])
    for g in root.iter("geom"):
        if g.get("type") == "mesh" and g.get("mesh") not in meshes:
            fail(f"geom {g.get('name')}: no mesh asset {g.get('mesh')}")
    act = root.find("actuator")
    if act is not None:
        for a in act:
            if a.get("joint") and a.get("joint") not in joints:
                fail(f"actuator {a.get('name')}: no joint {a.get('joint')}")
    try:
        import mujoco  # noqa: F401
    except ImportError:
        return
    import mujoco as mj

    mj.MjModel.from_xml_path(path)


def main(argv):
    if len(argv) < 3 or argv[1] not in ("sdf", "mjcf"):
        print(__doc__)
        return 2
    kind, files = argv[1], argv[2:]
    schema = sdf_schema() if kind == "sdf" else mjcf_schema()
    bad = 0
    for f in files:
        try:
            (check_sdf if kind == "sdf" else check_mjcf)(f, schema)
            print(f"ok {f}")
        except Exception as e:  # every failure is the file's, said on its line
            bad += 1
            print(f"FAIL {f}: {e}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
