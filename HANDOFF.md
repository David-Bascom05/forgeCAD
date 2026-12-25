# Handoff: ENVIRONMENTS worker

Everything is on main (train 4b merged ui/environments-frame 99ecbe54, which brings ui/environments 21194735; ui/env-machine-groups f528e6d1 merged; ui/environments-timeline 43a31773 and the Bend Simulation browser scenario arrived in train 5's squash bdf6cd73). Nothing unpushed, no open PRs; the ui/* branches are stale and can be deleted.
Framework: interface/forge-render/src/shell/env/ (design note research/ui/environments.md); tests: `cargo test --test environments`, `node web/tests/environments.cjs OUT` (headless GPU tests need a Vulkan adapter, e.g. mesa-vulkan-drivers, or they skip).
