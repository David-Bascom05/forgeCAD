//! Verification of forge-fea's Tet10 solver.
//!
//! Each case builds a discrete problem (mesh, material, prescribed displacements, consistent
//! nodal loads, optional thermal strain), solves it with forge-fea, and checks measured
//! quantities against an analytic or published target with a recorded tolerance and source. The
//! same discrete problem is written as a CalculiX deck and a Code_Aster study, so an outside
//! solver can solve it as a separate process (`research/fea/verify_external.py`); nothing here
//! links or calls those tools.
pub mod cases;
pub mod mesh;

use forge_fea::general::{self, Prescribed, Problem, Solution};
use forge_math::{Vec3, dmath};
use std::fmt::Write;

thread_local! {
    static METHOD: std::cell::Cell<general::Method> = const { std::cell::Cell::new(general::Method::Automatic) };
    static LAST: std::cell::Cell<Option<(usize, Option<forge_fea::pmg::Stats>)>> = const { std::cell::Cell::new(None) };
}

/// How this thread's verification solves run: the bench compares methods on the same cases.
pub fn set_method(m: general::Method) {
    METHOD.set(m);
}

/// The free unknowns and iterative statistics of this thread's last solve.
pub fn last_solve() -> Option<(usize, Option<forge_fea::pmg::Stats>)> {
    LAST.get()
}

/// One discrete linear static problem.
pub struct Model {
    pub name: String,
    pub points: Vec<Vec3>,
    pub cells: Vec<[usize; 10]>,
    pub young: f64,
    pub nu: f64,
    pub prescribed: Vec<Prescribed>,
    pub nodal_force: Vec<Vec3>,
    /// Thermal expansion coefficient and nodal temperature rise, if a thermal load applies.
    pub thermal: Option<(f64, Vec<f64>)>,
    /// The temperature as a Code_Aster formula of X, Y, Z when it has one (the same expression
    /// that filled the nodal values); else the nodal values go node by node.
    pub temperature_formula: Option<String>,
}

impl Model {
    pub fn new(name: &str, points: Vec<Vec3>, cells: Vec<[usize; 10]>, young: f64, nu: f64) -> Self {
        let n = points.len();
        Self {
            name: name.into(),
            points,
            cells,
            young,
            nu,
            prescribed: vec![[None; 3]; n],
            nodal_force: vec![Vec3::ZERO; n],
            thermal: None,
            temperature_formula: None,
        }
    }

    pub fn hold(&mut self, nodes: &[usize], component: usize, value: impl Fn(Vec3) -> f64) {
        for &i in nodes {
            self.prescribed[i][component] = Some(value(self.points[i]));
        }
    }

    pub fn traction(&mut self, faces: &[[usize; 6]], t: impl Fn(Vec3, Vec3) -> Vec3) -> f64 {
        general::add_traction(&self.points, faces, 5, t, &mut self.nodal_force)
    }

    pub fn body_force(&mut self, b: impl Fn(Vec3) -> Vec3) {
        general::add_body_force(&self.points, &self.cells, 5, b, &mut self.nodal_force);
    }

    pub fn solve(&self) -> Result<Solution, String> {
        let strain = self
            .thermal
            .as_ref()
            .map(|(alpha, t)| t.iter().map(|v| alpha * v).collect::<Vec<_>>());
        let (solution, stats) = general::solve_with(
            &Problem {
                points: &self.points,
                cells: &self.cells,
                young: self.young,
                nu: self.nu,
                prescribed: &self.prescribed,
                nodal_force: &self.nodal_force,
                initial_strain: strain.as_deref(),
            },
            METHOD.get(),
        )?;
        LAST.set(Some((solution.dofs, stats)));
        Ok(solution)
    }

    fn strain_at(&self, cell: &[usize; 10], l: [f64; 4]) -> f64 {
        self.thermal.as_ref().map_or(0., |(alpha, t)| {
            alpha
                * general::shape(l)
                    .iter()
                    .zip(cell)
                    .map(|(s, &i)| s * t[i])
                    .sum::<f64>()
        })
    }

    /// Stress at barycentric `l` of cell `c`.
    pub fn stress(&self, sol: &Solution, c: usize, l: [f64; 4]) -> [f64; 6] {
        let cell = &self.cells[c];
        general::stress(
            &cell.map(|i| self.points[i]),
            &cell.map(|i| sol.u[i]),
            l,
            self.young,
            self.nu,
            self.strain_at(cell, l),
        )
    }

    /// Stress at a node: the mean over the cells that hold it, each evaluated at the node.
    pub fn nodal_stress(&self, sol: &Solution, node: usize) -> [f64; 6] {
        let mut sum = [0.; 6];
        let mut count = 0.;
        for (c, cell) in self.cells.iter().enumerate() {
            if let Some(j) = cell.iter().position(|&i| i == node) {
                let mut l = [0.; 4];
                if j < 4 {
                    l[j] = 1.;
                } else {
                    let (a, b) = forge_fea::EDGES[j - 4];
                    l[a] = 0.5;
                    l[b] = 0.5;
                }
                for (s, v) in sum.iter_mut().zip(self.stress(sol, c, l)) {
                    *s += v;
                }
                count += 1.;
            }
        }
        sum.map(|s| s / count)
    }

    /// The node nearest `p`.
    pub fn nearest(&self, p: Vec3) -> usize {
        (0..self.points.len())
            .min_by(|&a, &b| {
                (self.points[a] - p)
                    .length()
                    .total_cmp(&(self.points[b] - p).length())
            })
            .unwrap_or(0)
    }

    /// Relative L2 displacement and energy-norm errors against an exact displacement and its
    /// gradient ∂u_i/∂x_j, integrated with a degree-seven rule.
    pub fn errors(
        &self,
        sol: &Solution,
        u: impl Fn(Vec3) -> Vec3,
        grad: impl Fn(Vec3) -> [[f64; 3]; 3],
    ) -> (f64, f64) {
        let mu = self.young / (2. * (1. + self.nu));
        let lambda = 2. * mu * self.nu / (1. - 2. * self.nu);
        let energy = |h: [[f64; 3]; 3]| {
            let e: [[f64; 3]; 3] =
                std::array::from_fn(|i| std::array::from_fn(|j| 0.5 * (h[i][j] + h[j][i])));
            let tr = e[0][0] + e[1][1] + e[2][2];
            lambda * tr * tr + 2. * mu * e.iter().flatten().map(|v| v * v).sum::<f64>()
        };
        let rule = general::tet_rule(5);
        let (mut eu, mut nu_, mut ee, mut ne) = (0., 0., 0., 0.);
        for cell in &self.cells {
            let x = cell.map(|i| self.points[i]);
            let uh = cell.map(|i| sol.u[i]);
            for &(l, w) in &rule {
                let p = general::map(&x, l);
                let j = general::jacobian_det(&x, l) * w;
                let n = general::shape(l);
                let approx = n.iter().zip(&uh).fold(Vec3::ZERO, |s, (&a, &b)| s + b * a);
                let exact = u(p);
                eu += (approx - exact).length_sq() * j;
                nu_ += exact.length_sq() * j;
                let gh = general::displacement_gradient(&x, &uh, l);
                let g = grad(p);
                let d = std::array::from_fn(|i| std::array::from_fn(|k| gh[i][k] - g[i][k]));
                ee += energy(d) * j;
                ne += energy(g) * j;
            }
        }
        ((eu / nu_).sqrt(), (ee / ne).sqrt())
    }

    /// A CalculiX deck of this exact discrete problem (14 significant digits: CalculiX reads at most
    /// 20 characters a field): C3D10, prescribed values as *BOUNDARY,
    /// our consistent nodal loads as *CLOAD, a thermal load as nodal temperatures.
    pub fn ccx_deck(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "** {} (forge-fea-verify)\n*NODE, NSET=NALL", self.name);
        for (i, p) in self.points.iter().enumerate() {
            let _ = writeln!(s, "{}, {:.13e}, {:.13e}, {:.13e}", i + 1, p.x, p.y, p.z);
        }
        let _ = writeln!(s, "*ELEMENT, TYPE=C3D10, ELSET=EALL");
        for (c, cell) in self.cells.iter().enumerate() {
            let ids = cell
                .iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(s, "{}, {ids}", c + 1);
        }
        let _ = writeln!(
            s,
            "*MATERIAL, NAME=M\n*ELASTIC\n{:.13e}, {:.13e}",
            self.young, self.nu
        );
        if let Some((alpha, _)) = &self.thermal {
            let _ = writeln!(s, "*EXPANSION, ZERO=0.\n{alpha:.13e}");
            let _ = writeln!(s, "*INITIAL CONDITIONS, TYPE=TEMPERATURE\nNALL, 0.");
        }
        let _ = writeln!(
            s,
            "*SOLID SECTION, ELSET=EALL, MATERIAL=M\n*STEP\n*STATIC\n*BOUNDARY"
        );
        for (i, p) in self.prescribed.iter().enumerate() {
            for (c, v) in p.iter().enumerate() {
                if let Some(v) = v {
                    let _ = writeln!(s, "{}, {}, {}, {v:.13e}", i + 1, c + 1, c + 1);
                }
            }
        }
        let loads = self
            .nodal_force
            .iter()
            .enumerate()
            .flat_map(|(i, f)| (0..3).map(move |c| (i, c, f[c])))
            .filter(|&(_, _, v)| v != 0.)
            .collect::<Vec<_>>();
        if !loads.is_empty() {
            let _ = writeln!(s, "*CLOAD");
            for (i, c, v) in loads {
                let _ = writeln!(s, "{}, {}, {v:.13e}", i + 1, c + 1);
            }
        }
        if let Some((_, t)) = &self.thermal {
            let _ = writeln!(s, "*TEMPERATURE");
            for (i, v) in t.iter().enumerate() {
                let _ = writeln!(s, "{}, {v:.13e}", i + 1);
            }
        }
        let _ = writeln!(
            s,
            "*NODE PRINT, NSET=NALL\nU, RF\n*EL PRINT, ELSET=EALL\nS\n*END STEP"
        );
        s
    }

    /// A Code_Aster mesh in its native text format (`LIRE_MAILLAGE(FORMAT='ASTER')`).
    pub fn aster_mesh(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "TITRE\n{}\nFINSF\nCOOR_3D", self.name);
        for (i, p) in self.points.iter().enumerate() {
            let _ = writeln!(s, "N{} {:.17e} {:.17e} {:.17e}", i + 1, p.x, p.y, p.z);
        }
        let _ = writeln!(s, "FINSF\nTETRA10");
        for (c, cell) in self.cells.iter().enumerate() {
            let ids = cell
                .iter()
                .map(|i| format!("N{}", i + 1))
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(s, "M{} {ids}", c + 1);
        }
        let _ = writeln!(s, "FINSF\nGROUP_MA\nALL");
        for c in 0..self.cells.len() {
            let _ = writeln!(s, "M{}", c + 1);
        }
        let _ = writeln!(s, "FINSF");
        // Code_Aster addresses nodes by group only: one group per node a condition names
        for i in 0..self.points.len() {
            if self.named_in_aster(i) {
                let _ = writeln!(s, "GROUP_NO\nG{}\nN{}\nFINSF", i + 1, i + 1);
            }
        }
        for (c, name) in ["DX", "DY", "DZ"].iter().enumerate() {
            let nodes = self.held_zero(c);
            if !nodes.is_empty() {
                let _ = writeln!(s, "GROUP_NO\nH0_{name}");
                for i in nodes {
                    let _ = writeln!(s, "N{}", i + 1);
                }
                let _ = writeln!(s, "FINSF");
            }
        }
        let _ = writeln!(s, "FIN");
        s
    }

    /// Whether node `i` needs a group of its own: a nonzero held value, a load, or a nodal
    /// temperature. Held zeros share one group per component (`H0_DX` ..).
    fn named_in_aster(&self, i: usize) -> bool {
        (self.thermal.is_some() && self.temperature_formula.is_none())
            || self.prescribed[i].iter().any(|v| v.is_some_and(|v| v != 0.))
            || self.nodal_force[i] != Vec3::ZERO
    }

    fn held_zero(&self, c: usize) -> Vec<usize> {
        (0..self.points.len())
            .filter(|&i| self.prescribed[i][c] == Some(0.))
            .collect()
    }

    /// The Code_Aster command file for the same discrete problem. Prescribed values and nodal
    /// loads go node by node, as ours are assembled; a thermal load uses the nodal temperature
    /// field with the same expansion coefficient. MUMPS refines iteratively and does not refuse
    /// its own answer on a thin beam's conditioning (the comparison judges it). It writes nodal displacement and reactions in
    /// a plain table read by the comparison script.
    pub fn aster_comm(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "DEBUT(LANG='EN')\nmesh = LIRE_MAILLAGE(FORMAT='ASTER', UNITE=20)\n\
             model = AFFE_MODELE(MAILLAGE=mesh, AFFE=_F(TOUT='OUI', PHENOMENE='MECANIQUE', MODELISATION='3D'))"
        );
        match &self.thermal {
            Some((alpha, _)) => {
                let _ = writeln!(
                    s,
                    "steel = DEFI_MATERIAU(ELAS=_F(E={:.17e}, NU={:.17e}, ALPHA={alpha:.17e}))",
                    self.young, self.nu
                );
            }
            None => {
                let _ = writeln!(
                    s,
                    "steel = DEFI_MATERIAU(ELAS=_F(E={:.17e}, NU={:.17e}))",
                    self.young, self.nu
                );
            }
        }
        if let (Some(_), Some(f)) = (&self.thermal, &self.temperature_formula) {
            let _ = writeln!(
                s,
                "tform = FORMULE(VALE='{f}', NOM_PARA=('X', 'Y', 'Z'))\n\
                 geom = CREA_CHAMP(TYPE_CHAM='NOEU_GEOM_R', OPERATION='EXTR', MAILLAGE=mesh, NOM_CHAM='GEOMETRIE')\n\
                 tfun = CREA_CHAMP(TYPE_CHAM='NOEU_NEUT_F', OPERATION='AFFE', MAILLAGE=mesh,\n    \
                 AFFE=_F(TOUT='OUI', NOM_CMP='X1', VALE_F=tform))\n\
                 tneu = CREA_CHAMP(TYPE_CHAM='NOEU_NEUT_R', OPERATION='EVAL', CHAM_F=tfun, CHAM_PARA=geom)\n\
                 temp = CREA_CHAMP(TYPE_CHAM='NOEU_TEMP_R', OPERATION='ASSE', MAILLAGE=mesh,\n    \
                 ASSE=_F(TOUT='OUI', CHAM_GD=tneu, NOM_CMP='X1', NOM_CMP_RESU='TEMP'))\n\
                 mater = AFFE_MATERIAU(MAILLAGE=mesh, AFFE=_F(TOUT='OUI', MATER=steel),\n    \
                 AFFE_VARC=_F(TOUT='OUI', NOM_VARC='TEMP', CHAM_GD=temp, VALE_REF=0.))"
            );
        } else if let Some((_, t)) = &self.thermal {
            let _ = writeln!(s, "temps = (");
            for (i, v) in t.iter().enumerate() {
                let _ = writeln!(s, "    ('G{}', {v:.17e}),", i + 1);
            }
            let _ = writeln!(
                s,
                ")\ntemp = CREA_CHAMP(TYPE_CHAM='NOEU_TEMP_R', OPERATION='AFFE', MAILLAGE=mesh,\n    \
                 AFFE=[_F(GROUP_NO=n, NOM_CMP='TEMP', VALE=v) for n, v in temps])\n\
                 mater = AFFE_MATERIAU(MAILLAGE=mesh, AFFE=_F(TOUT='OUI', MATER=steel),\n    \
                 AFFE_VARC=_F(TOUT='OUI', NOM_VARC='TEMP', CHAM_GD=temp, VALE_REF=0.))"
            );
        } else {
            let _ = writeln!(
                s,
                "mater = AFFE_MATERIAU(MAILLAGE=mesh, AFFE=_F(TOUT='OUI', MATER=steel))"
            );
        }
        let _ = writeln!(s, "held = (");
        for (c, name) in ["DX", "DY", "DZ"].iter().enumerate() {
            if !self.held_zero(c).is_empty() {
                let _ = writeln!(s, "    ('H0_{name}', '{name}', 0.),");
            }
        }
        for (i, p) in self.prescribed.iter().enumerate() {
            for (c, v) in p.iter().enumerate() {
                if let Some(v) = v.filter(|&v| v != 0.) {
                    let _ = writeln!(s, "    ('G{}', '{}', {v:.17e}),", i + 1, ["DX", "DY", "DZ"][c]);
                }
            }
        }
        let _ = writeln!(s, ")\nforces = (");
        for (i, f) in self.nodal_force.iter().enumerate() {
            if *f != Vec3::ZERO {
                let _ = writeln!(s, "    ('G{}', {:.17e}, {:.17e}, {:.17e}),", i + 1, f.x, f.y, f.z);
            }
        }
        let _ = writeln!(
            s,
            ")\nbc = AFFE_CHAR_MECA(MODELE=model, DDL_IMPO=[_F(GROUP_NO=n, **{{c: v}}) for n, c, v in held])"
        );
        let mut loads = "_F(CHARGE=bc)".to_string();
        if self.nodal_force.iter().any(|f| *f != Vec3::ZERO) {
            let _ = writeln!(
                s,
                "load = AFFE_CHAR_MECA(MODELE=model, FORCE_NODALE=[_F(GROUP_NO=n, FX=x, FY=y, FZ=z) for n, x, y, z in forces])"
            );
            loads.push_str(", _F(CHARGE=load)");
        }
        let _ = writeln!(
            s,
            "res = MECA_STATIQUE(MODELE=model, CHAM_MATER=mater, EXCIT=({loads},),\n    \
             SOLVEUR=_F(METHODE='MUMPS', POSTTRAITEMENTS='FORCE', RESI_RELA=-1.0))\n\
             res = CALC_CHAMP(reuse=res, RESULTAT=res, FORCE='REAC_NODA')\n\
             IMPR_RESU(FORMAT='RESULTAT', UNITE=80, RESU=_F(RESULTAT=res, NOM_CHAM=('DEPL', 'REAC_NODA'),\n    \
             FORMAT_R='1PE23.15'))\nFIN()"
        );
        s
    }

    /// Our solution as plain text for the comparison script: one line per node (u, reaction),
    /// then one line per integration point (cell, point 1-4 as C3D10 numbers them, stress in
    /// CalculiX order xx yy zz xy xz yz).
    pub fn results(&self, sol: &Solution) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# {} nodes {} cells {}",
            self.name,
            self.points.len(),
            self.cells.len()
        );
        for (i, (u, r)) in sol.u.iter().zip(&sol.reaction).enumerate() {
            let _ = writeln!(
                s,
                "N {} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e}",
                i + 1,
                u.x,
                u.y,
                u.z,
                r.x,
                r.y,
                r.z
            );
        }
        for c in 0..self.cells.len() {
            for (j, l) in general::stiffness_points().into_iter().enumerate() {
                let t = self.stress(sol, c, l);
                let _ = writeln!(
                    s,
                    "S {} {} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e}",
                    c + 1,
                    j + 1,
                    t[0],
                    t[1],
                    t[2],
                    t[3],
                    t[5],
                    t[4]
                );
            }
        }
        s
    }
}

/// A measured quantity against its target.
#[derive(Clone, Debug)]
pub struct Check {
    pub quantity: String,
    pub value: f64,
    pub target: f64,
    /// Accepted |value - target| / |target| (or absolute when the target is zero).
    pub tolerance: f64,
    pub source: &'static str,
}

impl Check {
    pub fn new(
        quantity: impl Into<String>,
        value: f64,
        target: f64,
        tolerance: f64,
        source: &'static str,
    ) -> Self {
        Self {
            quantity: quantity.into(),
            value,
            target,
            tolerance,
            source,
        }
    }

    pub fn error(&self) -> f64 {
        if self.target == 0. {
            (self.value - self.target).abs()
        } else {
            ((self.value - self.target) / self.target).abs()
        }
    }

    pub fn pass(&self) -> bool {
        self.value.is_finite() && self.error() <= self.tolerance
    }
}

/// One verification case: its mesh size and its checks. `model` is kept for the decks.
pub struct Case {
    pub name: String,
    pub model: Model,
    pub solution: Solution,
    pub checks: Vec<Check>,
}

impl Case {
    pub fn pass(&self) -> bool {
        self.checks.iter().all(Check::pass)
    }

    pub fn json(&self) -> String {
        let checks = self
            .checks
            .iter()
            .map(|c| {
                format!(
                    "{{\"quantity\":{:?},\"value\":{:e},\"target\":{:e},\"error\":{:e},\"tolerance\":{:e},\"pass\":{},\"source\":{:?}}}",
                    c.quantity,
                    c.value,
                    c.target,
                    c.error(),
                    c.tolerance,
                    c.pass(),
                    c.source
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"case\":{:?},\"nodes\":{},\"cells\":{},\"dofs\":{},\"pass\":{},\"checks\":[{checks}]}}",
            self.name,
            self.model.points.len(),
            self.model.cells.len(),
            self.solution.dofs,
            self.pass()
        )
    }
}

/// Observed order of convergence between two mesh sizes.
pub fn order(h: (f64, f64), e: (f64, f64)) -> f64 {
    dmath::ln(e.0 / e.1) / dmath::ln(h.0 / h.1)
}
