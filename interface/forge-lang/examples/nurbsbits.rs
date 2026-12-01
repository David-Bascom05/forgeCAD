//! The exact bits of what spline surfaces read from STEP files go through, for comparing two
//! builds that must agree bit for bit: per solid of each file named, the read (vertex points, edge
//! ranges, face count), its mass, its mesh, and booleans that march spline surfaces against each
//! other (the solid with a nudged copy of itself, intersect and subtract, and each pair of the
//! file's solids where they stand). One line per result; a failure prints its error.
//! usage: nurbsbits FILE.step..
use forge_math::hash::BitHasher;
use forge_math::{Frame, Point3, UnitVec3, Vec3};
use forge_topo::Body;

fn body_hash(b: &Body) -> String {
    let mut h = BitHasher::new();
    for v in &b.vertices {
        h.p3(v.point);
    }
    for e in &b.edges {
        h.f64(e.range.lo);
        h.f64(e.range.hi);
    }
    h.u64(b.faces.len() as u64);
    let m = match forge_topo::mass::mass(b) {
        Ok(m) => format!("{:016x}", m.volume.to_bits()),
        Err(e) => format!("mass:{e:?}"),
    };
    format!("{:016x} faces {} volume {m}", h.finish(), b.face_ids().count())
}

fn mesh_hash(b: &Body) -> String {
    let q = forge_mesh::Quality {
        chord: 0.05,
        max_angle: 0.5,
    };
    match forge_mesh::tessellate(b, &q) {
        Ok(m) => {
            let mut h = BitHasher::new();
            for p in &m.positions {
                h.p3(*p);
            }
            for t in &m.triangles {
                for i in t {
                    h.u64(*i as u64);
                }
            }
            format!("{:016x} tris {}", h.finish(), m.triangles.len())
        }
        Err(e) => format!("error {e:?}"),
    }
}

fn held(f: impl FnOnce() -> String) -> String {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| "panic".into())
}

fn op(a: &Body, b: &Body, o: forge_bool::Op) -> String {
    held(|| match forge_bool::boolean(a, b, o, 9000) {
        Ok(r) => body_hash(&r),
        Err(e) => format!("error {e:?}"),
    })
}

fn main() {
    for path in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        let text = std::fs::read(&path).expect("read");
        let imp = match forge_step::import(&text, &forge_step::Limits::default()) {
            Ok(i) => i,
            Err(e) => {
                println!("{path} import error {e:?}");
                continue;
            }
        };
        println!(
            "{path} solids {} refusals {}",
            imp.solids.len(),
            imp.refusals.len()
        );
        let solids: Vec<&Body> = imp.solids.iter().map(|s| &s.body).take(6).collect();
        for (k, b) in solids.iter().enumerate() {
            println!("{path} {k} read {}", body_hash(b));
            println!("{path} {k} mesh {}", held(|| mesh_hash(b)));
            let bx = b.faces_box();
            let s = 0.07 * bx.diagonal();
            let z: UnitVec3 = Vec3::new(0.02, 0.03, 1.0).normalize().expect("unit");
            let f = Frame::from_zx(Point3::new(0.37 * s, 0.21 * s, -0.13 * s), z, Vec3::X).expect("frame");
            let moved = forge_asm::check::rigid_copy(b, &f);
            println!(
                "{path} {k} nudge-and {}",
                op(b, &moved, forge_bool::Op::Intersect)
            );
            println!("{path} {k} nudge-sub {}", op(b, &moved, forge_bool::Op::Subtract));
        }
        for i in 0..solids.len() {
            for j in i + 1..solids.len() {
                println!(
                    "{path} {i}x{j} and {}",
                    op(solids[i], solids[j], forge_bool::Op::Intersect)
                );
            }
        }
        eprintln!("{path} {:.1} s", t.elapsed().as_secs_f64());
    }
}
