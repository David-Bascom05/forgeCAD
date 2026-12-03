#!/bin/sh
# The browser's CI: build the app, the native references (forgecad, forge-parity), then the
# end-to-end and parity tests in Chromium (software WebGPU, no GPU needed). From the repository
# root: sh interface/forge-render/web/tests/ci.sh [OUT]. Needs Node and Playwright
# (`require("playwright")`, its Chromium installed); PARITY_EXAMPLES=N tests the first N examples;
# THREADED=1 builds and tests the threaded artifact.
set -e
root=$(pwd)
out=${1:-$root/target/web}
cargo build --release --locked -p forge-cli -p forge-server
cd interface/forge-render
rustup target add wasm32-unknown-unknown
command -v wasm-bindgen >/dev/null || cargo install wasm-bindgen-cli --version 0.2.130 --locked
# the browser build stays warning-free (it broke unseen before: a native-only dependency), and
# calls none of std's that panic or fail in a page (web/clippy/clippy.toml)
CLIPPY_CONF_DIR="$PWD/web/clippy" cargo clippy --lib --locked --target wasm32-unknown-unknown -- -D warnings
cargo build --release --locked --bin forge-parity
# THREADED=1: the threaded artifact too, and the tests run on it (forgecad web isolates the page)
NO_MESHES=1 THREADS=$THREADED sh web/build.sh "$out"
node web/tests/e2e.cjs "$out"
# the page's agent through forgecad web --agent, a stand-in claude (research/agent-tab)
node web/tests/agent.cjs "$out"
node web/tests/idle.cjs "$out"
node web/tests/cam.cjs "$out"
node web/tests/electronics.cjs "$out"
node web/tests/nopanic.cjs "$out"
node web/tests/shade.cjs "$out"
node web/tests/history.cjs "$out"
node web/tests/pace.cjs "$out"
node web/tests/select.cjs "$out"
node web/tests/fea.cjs "$out"
node web/tests/fea_edge_swap.cjs "$out"
node web/tests/fea_imported.cjs "$out"
node web/tests/fea_assembly.cjs "$out"
node web/tests/fea_solid.cjs "$out"
node web/tests/sketches.cjs "$out"
node web/tests/export.cjs "$out"
node web/tests/chrome.cjs "$out"
node web/tests/wall.cjs "$out"
node web/tests/simplify.cjs "$out"
node web/tests/deeplink.cjs "$out"
node web/tests/import.cjs "$out"
node web/tests/import_fcstd.cjs "$out"
node web/tests/clipboard.cjs "$out"
node web/tests/decal.cjs "$out"
node web/tests/urdf.cjs "$out"
# hosted collaboration: two tabs on one part served by forge-server
node web/tests/served.cjs "$out"
# Home's Import into a server folder (the picker and a drop, uploaded with the session cookie)
node web/tests/home_import.cjs "$out"
# Home in the page, state by state (This browser's documents, file operations, Import, a viewer, Account)
node web/tests/home_web.cjs "$out"
# hosted end to end: two desktop sessions and a tab on one forge-server (research/hosted/STATUS.md)
cargo build --release --locked --example hosted_peer
node web/tests/hosted_e2e.cjs "$out"
if [ -n "$PARITY_EXAMPLES" ]; then
  node web/tests/parity.cjs "$out" --examples "$PARITY_EXAMPLES"
else
  node web/tests/parity.cjs "$out"
fi
# the threaded artifact: the page never blocks for a build
if [ -n "$THREADED" ]; then
  node web/tests/responsive.cjs "$out"
fi
