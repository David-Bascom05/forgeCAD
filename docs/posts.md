# Posts, and a project's own post

A post turns a certified toolpath into a control's NC text. forgecad's milling posts are data,
one table each (kernel/forge-post/data/*.toml), written by one fixed printer and read back by one
reader. No post runs code.

```
forgecad post list                        the built-in milling posts
forgecad post show fanuc                  a built-in's table, the start of your own
forgecad post check cam/posts/NAME.toml   your post read as data, and a sample program posted,
                                          printed and read back (exit 0 good, 1 refused)
```

## Your own post

1. Copy a built-in table into your project: `forgecad post show fanuc > cam/posts/shop.toml`.
   The folder `cam/posts/` sits beside the machining document.
2. Change `name` to the file's name (`name = "shop"`), then change the codes you need.
3. Check it: `forgecad post check cam/posts/shop.toml`.
4. Post with it: `program(op1, post: "shop", number: 1001)`.

A name that is a built-in post's always means the built-in. A project's file of that name is not
read.

A program posted with your post is handled like any other:
- It is quantised, printed, read back, and certified on what the text means.
- It is run on its machine, and the machine reads it with your table.
- The reply's program carries `"post_file": "cam/posts/shop.toml"`.
- A warning says that the codes are yours and that no source cites them.

If the text does not read back as the program, the program is refused (`RoundTrip`) and the
refusal names your file. Two things cause this:
- a code that means something else, such as a spindle stop written as `M08`;
- a placeholder in a key whose block does not fill it.

`examples/machined/cam/posts/shop-fanuc.toml` is an example. `flange_shop_cam.fg` posts with it,
and its kept program `flange_shop_cam.nc` is checked byte for byte (tracked_nc).

## What a post may say (the sandbox)

A post is read as data only:
- The file holds at most 64 KiB.
- It sets only the keys below.
- Its templates use only the placeholders below.
- Its name must not be a built-in post's or a refused control's.

A key nothing reads would be ignored, and a placeholder nothing fills would be printed as written
(`{name}` in your program). Both are refused, with the key or placeholder named.
`verify/forge-cam/ForgeCam/UserPost.lean` proves the reasons: a released text reads back as the
program it was printed from, and an unfilled hole comes out verbatim.

**Keys**

- **Identity:** `name`, `extension`, `source`, `taken`, `note`, `cite_required`, and
  `[[dialect.cite]]` entries (`key`, `status`, `source`, `taken`, `where`, `note`).
- **Numbers:** `decimals`, `feed_decimals`, `point` (`always`, `never` or `full`), `sign`,
  `g_digits`, `units_mm`, `units_inch`, `inch_decimals`, `inch_feed_decimals`.
- **Blocks:** `program_open`, `program_close`, `safe_start`, `comment`, `comment_strip`,
  `comment_eol`, `block_end`, `line_numbers`, `line_numbers_required`, `line_start`, `line_step`.
- **Tools and spindle:** `tool_change`, `tool_word`, `length_comp`, `spindle_cw`, `spindle_ccw`,
  `spindle_stop`, `retract_home`.
- **Work offsets:** `wcs`, `wcs_first`, `wcs_count`.
- **Motion:** `arc` (`ijk` or `r`).
- **Coolant:** `coolant_flood`, `coolant_mist`, `coolant_through`, `coolant_through_off`,
  `coolant_off`.
- **Dwell:** `dwell`.
- **Stops:** `program_stop` (M00: between setups, and an op's `stop:`), `optional_stop` (M01:
  an op's `optional_stop:`, only with the control's optional-stop switch on).
- **Canned cycles:** `cycle_drill`, `cycle_dwell`, `cycle_peck`, `cycle_chipbreak`, `cycle_tap`,
  `cycle_ream`, `cycle_next`, `cycle_cancel`.
- **Cutter compensation:** `comp_left`, `comp_right`, `comp_off`, `comp_corner`, `comp_entry`,
  `comp_corner_tolerance`.
- **Probing:** `probe_move`, `probe_on`, `probe_off`, `probe_protected`, `probe_surface`.
- **Indexing (3+2):** `rotary_index` (the rotary axes' rapid block, `G0 {abc}`: an indexed
  setup's `G0 B30. C90.`, posted after `retract_home`), `rotary_modulo` (a modulo axis's word,
  `{a}=DC({v})`: SINUMERIK's shortest-path absolute, its value 0 to 360), `work_plane` (a
  tilted-plane function of the control that is not posted because no source for its motion has
  been read, such as `G68.2`: an indexed setup on that post is refused, naming it), and the
  tilted frame: `frame_on` (`TRAORI`), `frame_rot` (one block per rotation, `AROT {axis}{deg}`,
  each about the frame's own axis as it stands) and `frame_off` (`TRAFOOF`).
- **Native SINUMERIK:** `native` (`"840d"`: the program is the 840D's own language, read by
  forge-machine's 840D reader; `;` comments, whole blocks for the home retract and the frame).
- **Reading:** `read_g_ignore`, `read_g_skip`, `read_words`.

**Placeholders, and the keys whose blocks fill them**

| Placeholder | Filled in |
|---|---|
| `{num}`, `{num:04}`, `{title}` | `program_open`, `program_close` |
| `{units}` | `program_open`, `program_close`, `safe_start` |
| `{text}` | `comment` |
| `{t}`, `{h}`, `{name}` | `tool_change` (`{h}` also in `length_comp`) |
| `{rpm}` | `spindle_cw`, `spindle_ccw` |
| `{n}` | `wcs` |
| `{ms}`, `{s}` | `dwell`, `cycle_dwell` |
| `{x}`, `{y}`, `{z}`, `{r}`, `{q}`, `{f}` | the canned cycles (`{x}`, `{y}` also in `cycle_next`), `probe_move`, `probe_protected` |
| `{d}` | `comp_left`, `comp_right` |
| `{axis}`, `{at}`, `{q}`, `{set}` | `probe_surface` |
| `{abc}` | `rotary_index` |
| `{a}`, `{v}` | `rotary_modulo` |
| `{axis}`, `{deg}` | `frame_rot` |

A placeholder used in a key whose block does not fill it is printed as written. The post's check
then refuses it, because its text does not read back.
