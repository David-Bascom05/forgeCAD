# Handoff: FEEDS-SPEEDS

Everything is merged and nothing is unpushed. All of feeds/model (last head fe2e65bc) is on main through train 6. That includes the layered feeds resolver, maker presets and the P10 generic default, the ream and counterbore data in the hole plan, turning feeds from `part(.., material:)`, and the tests for each. No PR is open.

One leftover: remove `FEED_MARGIN` in interface/forge-cam-lang once the fix for feeds at the machine's exact limit (cam/parity) is on main. Check with `git grep -n FEED_MARGIN`.
