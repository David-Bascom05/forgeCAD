// node web/tests/fea_shots.cjs OUT: the structural documents in the browser for the UX review
// set, the same three as tests/fea_shots.rs (a sheet shell study, a solid study, the meshed rack
// assembly) at 1400×860, 1600×1000 and 1024×700. FORGE_WEB_SHOTS=DIR keeps web-fea-*.png;
// without it each is still opened, meshed and drawn.
const path = require("node:path");
const t = require("./lib.cjs");

const SIZES = [[1400, 860], [1600, 1000], [1024, 700]];
const DOCS = [
  ["shell", "structural/shell_plate_study.fg"],
  ["solid", "structural/bracket_pressure_study.fg"],
  ["assembly", "structural/rack_assembly_mesh.fg"],
];

(async () => {
  const app = path.resolve(process.argv[2] ?? "web/out");
  const examples = path.join(t.repo, "examples");
  let browser, server;
  try {
    server = await t.serve(examples, app);
    browser = await t.browser();
    for (const [w, h] of SIZES) {
      for (const [name, file] of DOCS) {
        const p = await t.page(browser, `${server.url}?open=${file}&offscreen=${w}x${h}`);
        await t.until(p, (s) => s.ready, "application ready", 120000);
        await t.until(p, (s) => s.fea?.path === `/project/${file}` && !s.fea.pending && (s.fea.viewport_ready || s.fea.rasterized)
          && s.places?.some((p) => p.name === "fea:sample"), `${name} meshed and drawn`, 180000);
        const f = await t.pixels(p);
        if (f.colours < 8) throw new Error(`${name} at ${w}x${h} drew ${f.colours} colours`);
        console.log(name, `${w}x${h}`, t.shot(`web-fea-${name}-${w}x${h}.png`, f));
        await p.close();
      }
    }
  } finally {
    await browser?.close();
    server?.proc.kill();
  }
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
