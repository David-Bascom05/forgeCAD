# Rendering: UX shots (docs/ux/STANDARD.md §11)

Camera paths, document lights and looks on faces, from the plan in
`research/gaps/robotics-rendering-plan.md`. Every shot is made by a test, so it can be made again at
any sha:

- Native (lavapipe), from `interface/forge-render`:
  `FORGE_UI_SHOTS=$PWD/../../research/gaps/rendering-ui/shots cargo test --test campath --test doc_lights --test looks`
  - `campath-turntable-{1400,1600,1024}`: Capture Settings, camera Turntable
  - `campath-preview-{1400,1600,1024}`: a document path chosen: the preview strip at the view's
    foot (transport, scrubber, keys, Add Key Here, Done), the settings window aside
  - `lights-app`, `lights-document-dark-sky`: the view lit by the app, then by `lights(..)`
  - `lights-render-studio`: Render Studio's Lighting fold, Update Document Lights
  - `looks-studio-1400`: Render Studio's Looks, after the red look's row was double-clicked (its
    fields in a column, Roughness between Glossy and Matte)
  - `native-looks-plate-gpu`: examples/looks/looks_plate.fg drawn (paint, brass, box-mapped checker, a
    decal over the paint)
- Web (Chromium, the wasm build), from `interface/forge-render`:
  `FORGE_WEB_SHOTS=... node web/tests/looks.cjs OUT` (OUT from `web/build.sh`), at 1600x1000 and 1024x700
  - `web-looks-drawn-*`: the same plate with its looks; the looks are rows of the browser
  - `web-looks-studio-*`: a look's row double-clicked: Render Studio with it chosen
  - `web-lights-dark-sky-*`: `lights(style: "dark_sky")`
  - `web-campath-preview-*`: examples/demo/camera_tour.fg, its path's row double-clicked: the
    preview strip at the view's foot
