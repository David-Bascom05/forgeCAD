# CAM simulation: colouring the cut stock

Research note, 2026-12-03. Question: how do commercial CAM packages colour the simulated
in-process stock? Sources are vendor help pages, vendor release notes and one reseller blog,
all fetched on 2026-12-03. Where no fetched source confirmed a point it says UNKNOWN, with
what was searched. User forums were read for leads but are not cited as evidence.

## Summary

- **Colour by tool or operation is the normal default.** The Autodesk engine (Fusion, Inventor
  CAM) defaults to one colour per operation and also offers one per tool [1][3]. VERICUT
  colours cuts from a cycling colour table that advances when the tool changes, or from a colour
  stored on each tool in the tool library [4]. Mastercam has a "Color Loop" in Simulator; the
  only option confirmed here is the 2025 "By WCS" one [6].
- **Colours are assigned automatically from a list, and the list wraps.** VERICUT is the only
  package found that documents what happens when there are more tools than colours: with
  "Recycle Cut Color" on, the list repeats, and with it off, the last colour is reused [4].
- **No package found colours the stock by surface type** (floor, wall, fillet, freeform).
- **Colouring by how the tool engaged is rare and is about the motion, not the contact
  geometry.** Inventor CAM has Slope, Climb/Conventional, Engagement angle, Feedrate and
  Movement modes [3]. VERICUT has Feed Range Color [4]. No package found colours by ball versus
  flat versus bull contact, or by side versus end cutting.
- **Gouge and excess are always a separate mode, compared against the design model.** Fusion,
  Inventor CAM and the NX reseller example use the same three colours: red for too much
  removed (gouge), blue or grey for too little removed (excess), green within tolerance
  [1][2][3][9]. VERICUT AUTO-DIFF gives gouge and excess their own colours, and in Surface mode
  uses banded range/colour tables [5]. Fusion lets the user swap red and blue, because its two
  modules once used them the opposite way round [2][8].

## Comparison table

| Package | 1. By tool / operation | 2. By surface type | 3. By engagement | 4. Gouge / excess vs design |
|---|---|---|---|---|
| Autodesk Fusion | Colorization: by Operation (default), Tool [1][3]* | UNKNOWN (none found) | Feedrate, Slope, Climb/Conv., Engagement angle, Movement [3]* | Comparison: blue above, green within, red below tolerance; leftover-stock offset and tolerance; red/blue swappable [1][2][8] |
| Mastercam Simulator | Color Loop: "By WCS" (2025) confirmed; by tool/op UNKNOWN [6] | UNKNOWN | UNKNOWN | UNKNOWN |
| CGTech VERICUT | Cut Color Table (cycles at each tool change), Tool Color (from tool library), NC Program File Color; Recycle Cut Color [4] | UNKNOWN (none found) | Feed Range Color only [4] | AUTO-DIFF: gouge and excess colours plus tolerances; Surface mode uses range/colour bands; Point mode uses the Error colour (red) and magenta [5] |
| Siemens NX CAM | UNKNOWN (KB article PL8008059 is behind a login) | UNKNOWN | UNKNOWN | Simulate Machine > Analyze: user-set ranges; reseller example uses grey excess, green in tolerance, red gouge [9] |
| hyperMILL | UNKNOWN | UNKNOWN | UNKNOWN (toolpath-to-face distance analysis colours the path, not the stock [7]) | UNKNOWN |
| CAMWorks | UNKNOWN | UNKNOWN | UNKNOWN | UNKNOWN (reseller article returned 403; see section) |

\* From the Inventor CAM help page, which documents the same Autodesk stock simulation. The
current Fusion page confirms only that a Colorization setting exists, and that it has a
Comparison option.

## Autodesk Fusion (Manufacture workspace)

- **Where it lives.** In the Simulation environment you show the stock and then choose a
  Colorization option and a Material. Comparison is one of the Colorization options
  [1: "Display stock during simulation"].
- **Comparison.** You set a Leftover Stock offset distance and a Tolerance. Blue means too
  little material was removed, red too much, and green within tolerance [1].
- **Convention.** Fusion now uses one convention for both stock simulation and surface
  inspection. Before, red meant below tolerance in simulation but above tolerance in surface
  inspection [2: "Tolerance colors"]. The user can swap red and blue under Preferences >
  General > Manufacture > Tolerance Colors. The default is "Blue (above) / Red (below)"
  [8: "Select a tolerance color convention"].
- **Point probe.** Inspect > Stock to Model shows the shortest distance from the cursor to the
  model. A positive value is excess stock and a negative one is a gouge. The page shows this on
  stock in Comparison colorization [10: "Show the shortest distance between the stock and the
  model"].
- **Other colorization modes.** The current Fusion help does not list them. The Inventor CAM
  2020 page "About Showing Stock Simulation" [3] lists the modes of the same Autodesk stock
  simulation:
  - Use material
  - Operation: a unique colour per operation
  - Tool: a unique colour "by tool number"
  - Movement: rapid, ramp, cutting, lead-in, lead-out
  - Feedrate: blue for the slowest feed, red for the fastest
  - Slope: up and down milling in Z, red and blue
  - Direction: XY cut angle
  - Type: linear, arc, clash
  - Flow
  - Climb/Conventional: climb red, conventional blue
  - Engagement angle: the angle of the tool perimeter in contact, climb half red, conventional
    half blue

  In Inventor CAM, comparison is a separate "Show part comparison" checkbox: red is a gouge and
  blue is excess [3]. Whether every one of these modes is in current Fusion is not confirmed.
- **Surface type, and ball versus flat contact.** UNKNOWN. Not in [1], [3] or [10].
- **Colour-choice guidance.** None found beyond the convention change and the swap option.

## Mastercam (Simulator / Verify)

- **Color Loop.** Mastercam 2025 adds a "By WCS" option to the Simulator's Color Loop. With it,
  each unique work coordinate system shows in the cut geometry in its own colour, during and
  after verification, and the progress bar uses the same colours [6: "Color Loop Options for
  Unique planes"]. The page calls it a new option "added to the Color Loop", which suggests
  other loop modes already exist. Whether they include by tool or by operation is not confirmed
  from a fetched source (UNKNOWN).
- **Surface type and engagement.** UNKNOWN. Searched mastercam.com and my.mastercam.com
  (Simulator what's-new pages 2024 to 2026) and the Mastercam 2022 what's-new PDF; nothing
  found.
- **Gouge and excess (Verify > Compare).** UNKNOWN from vendor sources. Search results pointed to
  a Compare function with colour bands and tolerances, but only through user forums and a
  reseller tips page that now redirects (inhousesolutions.com to mastercam.ca). The
  help.icam.com "Compare" pages that came up describe ICAM's own simulator, not Mastercam's.
  Not confirmed.

## CGTech VERICUT

- **Cut colour methods.** These are on the Color window's Cut Colors tab
  [4: "94.01 color window"]:
  - Cut Color Table: colours come from a Cut Sequence/Color list, and a new sequence starts
    "when the tool shape changes".
  - Tool Color: the colour stored as a property of the tool in a VERICUT Tool Library.
  - Feed Range Color: colours by programmed feed rate, from a Feed Range/Color list.
  - NC Program File Color: the sequence advances when the NC program file changes.
- **Running out of colours.** With "Recycle Cut Color" on, the colours repeat in order once
  there are more tools than colours. With it off, the last colour is used for every remaining
  tool [4]. Reset Cut Color, Reset Cut Color to Stock Component and Repaint Cut Colors recolour
  stock that has already been cut [4].
- **Surface type, and contact type.** UNKNOWN. Not in [4] or [5]. Feed rate is the only
  process-based method found.
- **AUTO-DIFF (gouge and excess)** [5: "7.01 auto diff window"]:
  - Solid compare shades gouges and excess each in their own colour, with their own tolerance.
  - Surface compare uses separate Gouge and Excess Range/Color lists, which act as tolerance
    bands. Each band takes "the color assigned to the lower tolerance value in the range".
  - Point compare draws gouge points in the Error colour, normally red, and excess points in
    the 5th Shade colour, normally magenta.
  - Excess below a "Minimum Excess" value is drawn in its own colour.
- **Colour-choice guidance.** None found beyond the recycle rule.

## Siemens NX CAM (IPW / Verify)

- **Per-tool colour.** UNKNOWN. A Siemens knowledge-base article named "Changing the IPW
  Material Removal to a Different Color for each Tool during Verify" (PL8008059) exists, but the
  link redirects to a Siemens login. It was not read, so its content is not used here. The
  title alone suggests that per-tool IPW colour is not the default; not confirmed.
- **Deviation colour map.** A blog by Janus Engineering, an NX reseller (dated 2025-05-20), shows
  the method [9: "Color analysis at the IPW"]:
  - After Simulate Machine, the user clicks "Analyze", which overlays the nominal model on the
    machined part.
  - The blog cuts the number of ranges to three, sets Divisions and Min/Max to "User-Defined",
    and uses a ±0.2 mm tolerance.
  - Result: excess is grey, within tolerance is green, gouge is red. It switches the display
    from "Soft Edges" to "Sharp Edges" for sharper contrast.
  - So the bands, limits and colours are all set by the user. The blog shows no fixed default.
- **Surface type and engagement.** UNKNOWN. Not in [9]. The Siemens KB results that came up were
  behind the same login.

## OPEN MIND hyperMILL (SIMULATION Center)

- **The vendor's own pages.** The VIRTUAL Machining Center page lists stock removal simulation
  and analysis functions but says nothing about colours [11: "hyperMILL VIRTUAL Machining
  Center"].
- **Release notes.** The hyperMILL 2026 Update 4 release notes [7] have no stock-colour
  settings. They add "Analyze distance toolpath-shape", which works only for ball mills:
  - Two target distances split the toolpath into three steps.
  - Areas at or below Min are red by default and areas at or above Max are blue.
  - "Fixed steps" turns the smooth colour gradient off.
  - Each colour can be changed by double-clicking it.

  This colours the toolpath, not the stock, but it is the same red/blue pattern used for
  gouge and excess.
- **Unconfirmed lead.** A copy of the hyperMILL 2025 Update 4 release notes on a third-party host
  lists a "Color table" with a Stock model "Material feedback" group: stock model, removed
  material, and material to be removed. That copy is not an OPEN MIND URL, so it is not cited.
  Not confirmed.
- **All four aspects for the stock.** UNKNOWN. Searched openmind-tech.com, the 2025 and 2026
  release notes, and general web search.

## CAMWorks (Simulate Toolpath)

- **All four aspects.** UNKNOWN. No CAMWorks help page could be found publicly.
- **Reseller lead, not read.** A Hawk Ridge Systems support article, "Graphical Accuracy of
  CAMWorks Simulation", returned HTTP 403 when fetched. A search-engine snippet of it describes
  green stock as cut to size, blue as excess and red as overcut, plus a Resolution slider and a
  "Target part deviation" setting under Options. The page itself was not read, so this is not
  confirmed.

## What forgeCAD takes from this

- **Make per-operation tint the default, with per-tool as the other choice.** That is Autodesk's
  default [1][3], and VERICUT's table advances at each tool change [4]. Assign colours
  automatically from a fixed list. Say what happens when the list runs out: wrap around, as
  VERICUT's Recycle Cut Color does [4]. Let a tool carry its own colour if the library sets
  one, as VERICUT's Tool Color does [4].
- **Colouring by surface type (floor, wall, fillet, freeform) has no precedent** in the packages
  checked. If forgeCAD offers it, it is new. It cannot reuse the tool-tint palette without
  becoming ambiguous, so it should be a separate mode, not mixed into the default.
- **Engagement colouring that exists is about motion,** not contact type: feed, slope,
  climb/conventional, engagement angle [3][4]. Colouring by side versus end cutting, or ball
  versus flat versus bull contact, has no precedent found. Treat it as a separate analysis
  mode, like Autodesk's.
- **Keep gouge and excess as their own mode, with fixed meanings, against the design model.**
  Use red for gouge, green for within tolerance, and blue (or grey) for excess. Use a stock-to-
  leave offset and a tolerance as the two inputs [1][9], and optional banded ranges for
  thickness [5][9]. These colours must never be reused as tool tints. VERICUT ties gouge to its
  global "Error" colour [5].
- **Make the red/blue sense of the comparison a setting, and use it everywhere.** Fusion changed
  to one convention after red meant opposite things in two of its modules, and kept a swap
  option [2][8]. Do the same for every view that shows deviation: simulation, inspection and
  section.
- **No vendor colourblind or visibility guidance was found.** The defaults found rely on red
  versus green versus blue, which is a problem for red-green colour blindness. forgeCAD should
  give the comparison mode a hover or probe readout of signed distance, as Fusion's Stock to
  Model does [10]. It should also pick a default palette that does not separate gouge from
  in-tolerance only by red versus green, for example by varying lightness as well, or by using
  sharp band edges as the NX blog does [9].

## What forgeCAD built (cam/sim-face-colors)

Display ▸ Stock ▸ Colour: **Material** (off, the default), **By tool**, **By operation**, **By
surface type**, **Compare with the part** (unchanged). Agent and test words: `colour=material|
tool|op|surface|compare`.

- **From what the sim knows, never guessed.** Each z-map column records the cut that made its
  top (`ZMap::mark`, 2 bytes): the sim's (op, tool) pair and the surface kind. The kind is the
  angle between the cut surface's normal and the tool's axis (+z in the setup's frame). The
  swept envelope's normal at a point is the cutter's own normal at the contact, so it is read
  from the cutter's envelope slope at the radius that made the column's top (`Cutter::at_c`):
  - floor: within 10° of square to the axis (the tool's end; a ball's scallops at a 10%
    stepover lean 5.7°, still floor);
  - wall: within 10° of parallel; a column's side faces, where neighbours stand apart, are
    walls too, tinted by the cut that lowered the lower neighbour (the one that made the face);
  - fillet or blend: between, in a 2.5D op (the tool's corner: radius, ball, chamfer, drill
    point);
  - freeform: between, in a 3D surfacing or finishing op (`forge_cam_lang::surf3d`).
- **By tool / by operation** follow Autodesk and VERICUT (above). Five tints in a fixed order,
  repeated from the sixth (VERICUT's Recycle Cut Color); the legend says so. The legend lists
  the tools (or ops) of the setup shown, in program order.
- **By surface type** is forgeCAD's own: no package checked has it.
- **Uncut stock stays plain** (machined aluminium). **A gouge stays red** in every tinted mode
  where the part is mapped (the comparison's own class). Compare with the part keeps its three
  colours unchanged.
- **Colours.** Machined aluminium mixed 1:9 with five hues, chosen by search and checked with
  the dataviz validator's measures (OKLab ΔE ×100, Machado CVD simulation): every pair at
  least 11.6 apart under protan, deutan and tritan simulation and at least 15.2 in normal
  vision; each at least 13 from the gouge's red under all four, and at least 11 from the
  selection's blue in normal vision (6.1 under tritan simulation: the selection's blue is drawn
  on toolpaths, never on the stock). In order: straw #EDCB70, lavender #A39AEC, aqua #7AE5D9,
  salmon #EC907A, slate #5F88A1 (slate last, so a part cut by one tool does not read as
  selected). By surface: floor straw, wall slate, fillet salmon, freeform
  lavender. The stock is lit (baked light), so the tints read as tinted metal and keep the
  cut's cusps and facets. They are stronger than a "subtle" tint would be: weaker ones failed
  the colour-blind separation (at a 1:1 mix the worst pair fell to ΔE 2.9 under deutan).
- **Display only**, like the rest of the z-map: the verdicts are the certified checks'.

## Sources

All accessed 2026-12-03.

1. https://help.autodesk.com/cloudhelp/ENU/Fusion-CAM/files/GUIDB27B568A-3BBF-48A6-B430-BBA619B906D0.htm,
   "Display stock during simulation" (Autodesk Fusion help).
2. https://help.autodesk.com/cloudhelp/ENU/Fusion-CAM/files/MFG-TOLERANCE-COLORS.htm, "Tolerance
   colors" (Autodesk Fusion help).
3. https://help.autodesk.com/cloudhelp/2020/ENU/INVCAM/files/GUID-0AA0BB5B-ED6B-43C0-BE38-009D9A19E592.htm,
   "About Showing Stock Simulation" (Autodesk Inventor CAM 2020 help).
4. https://help.vericut.com/vdaf_help/94.01_color_window, "94.01 Color window" (CGTech VERICUT
   help).
5. https://help.vericut.com/4_vericut_help/7.01_auto_diff_window, "7.01 AUTO-DIFF window" (CGTech
   VERICUT help).
6. https://my.mastercam.com/whats-new-2025/whats-new-2025_color_loop_option, "Color Loop Options
   for Unique planes" (Mastercam 2025 What's New).
7. https://openmind-tech.com/fileadmin/user_upload/pdf/service/hypermill-readme-en.pdf, "hyperMILL
   Release notes 2026 Update 4" (OPEN MIND).
8. https://help.autodesk.com/cloudhelp/ENU/Fusion-CAM/files/MFG-SELECT-TOLERANCE-COLOR-CONVENTION.htm,
   "Select a tolerance color convention" (Autodesk Fusion help).
9. https://blog.janus-engineering.com/en_en/details/article/color-analysis-at-the-ipw, "Color
   analysis at the IPW" (Janus Engineering, NX reseller blog, 2025-05-20).
10. https://help.autodesk.com/cloudhelp/ENU/Fusion-CAM/files/MFG-SIMULATE-STOCK-TO-MODEL.htm, "Show
    the shortest distance between the stock and the model" (Autodesk Fusion help).
11. https://www.openmind-tech.com/en-us/cam/hypermill-virtual-machining/center, "hyperMILL VIRTUAL
    Machining Center" (OPEN MIND).

Not used as evidence, because they could not be read: Siemens KB PL8008059 (login),
Hawk Ridge "Graphical Accuracy of CAMWorks Simulation" (403), the inhousesolutions.com
Mastercam Verify tips (redirects to a home page).
