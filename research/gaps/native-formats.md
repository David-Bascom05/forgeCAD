# Native CAD formats (gap 6e): research

Status: research only, as the plan asks. Nothing is built. This note says what can be read
without a third-party crate or GPL code, what is only a hypothesis until a real file proves it,
and the first experiment for each. Sources are listed at the end. Claims from them are
marked as such; claims marked *(hypothesis)* still need a sample file.

## What we have to build on

- **Parasolid XT** (`kernel/forge-step/src/xt/`): reads `.x_t`/`.x_b` text, neutral, typed and
  bare binary, from Siemens' published XT Format Reference, with each file's embedded schema
  applied as edits of SCH_13006. Every route below that ends in Parasolid ends here.
- **STEP, DWG/DXF, FCStd** are covered elsewhere: STEP in forge-step, DWG in forge-dwg, FCStd
  by its owner (session_01Q19Lzx7fxE3mPEKoMfoFjC). Not part of this note.

## Per format

| Format | Kernel inside | Container | Licence position | Verdict |
|---|---|---|---|---|
| SolidWorks `.sldprt/.sldasm` | Parasolid | MS structured storage per old community notes; newer versions *(hypothesis)* differ | Proprietary format; reading for interop is the user's own data, no SDK needed | **Plausible**, B-rep only, after a file survey |
| Solid Edge `.par/.asm/.psm` | Parasolid | Unconfirmed: proprietary binary *(hypothesis: structured storage)* | Same | **Plausible**, B-rep only, after a file survey |
| Rhino `.3dm` | openNURBS (NURBS, not B-rep solids by default) | openNURBS chunks; no written spec, source is the reference | openNURBS is MIT (McNeel's licence page) | **Feasible but large**: port from the MIT source, licence file beside it |
| Inventor, Fusion, CATIA, NX, Creo | ShapeManager / CGM / Parasolid-NX / Granite | Closed | No public spec | **Not feasible**: STEP is the route |

### SolidWorks

- **Established:** SolidWorks' own Document Manager API documents a call, `GetPartitionStream`,
  that writes a document's Parasolid partition to a file (`.xmp_bin` or `.p_b`). The example
  code reads the partition's stream name from the configuration, branching by version, so the
  name and place differ across releases. So the B-rep is a Parasolid partition inside the file.
- **Established, but dated:** an old community thread says the files are Microsoft structured
  storage (an OLE compound document), with proprietary sub-streams.
- **Unknown:** whether current files (2015 onward) are still compound documents, whether the
  partition is compressed (and with what), and whether a *partition* (`.xmp_bin`, a set of
  parts with their sessions) reads as an XT *transmit file*. Our reader takes transmit files.
- **First experiment:** collect owner-supplied sample parts (2010, 2015, 2020, 2024), never
  committed (dataset rule). Write a compound-document lister (a few hundred lines; the CFB
  format is publicly specified by Microsoft as MS-CFB). Find the partition stream, then try
  `xt::census` on it as is, inflated, and with a transmit header added. Only if a census reads
  is a reader planned: B-rep and bodies only. Features, sketches and mates are proprietary and
  out of reach.

### Solid Edge

- **Established:** Solid Edge's kernel is Parasolid. A commercial reader notes its Solid Edge
  B-rep reading is built on its Parasolid reader, and SolidWorks' importer takes "only the
  Parasolid information" from Solid Edge files. So a Parasolid body is separable from the
  feature data.
- **Unknown:** the container. None of the sources says the file is structured storage, or
  where the body sits.
- **First experiment:** the same lister on sample `.par` files; then the same census tries.

### Rhino 3DM

- **Established:** openNURBS, McNeel's reader and writer, is under the MIT licence. The Library
  of Congress rates the format "partially disclosed": the source is the reference, with no
  written specification.
- **Size:** openNURBS is large, and much of it is geometry we already have (NURBS curves and
  surfaces, trims). A reader would port only the chunk walker, the object table (Brep,
  Extrusion, SubD as reference only, meshes) and the attributes (layers, colours, names).
- **Licence:** an MIT port is allowed. Keep the licence text beside the ported files and say
  in each file what it was ported from. No crate: written in the kernel's own types.
- **First experiment:** read the header and chunk table of a sample file with a 200-line
  walker, and count objects by type, as `xt::census` does.

### Closed formats

Inventor (`.ipt/.iam`), Fusion (`.f3d`), CATIA V5 (`.CATPart`), NX (`.prt`) and Creo (`.prt`):
no public specification, and their kernels' native streams aren't documented. Reading them
would be reverse engineering a closed format. The route is the vendor's own STEP export, which
forge-step reads with names and (PR C, 6c) colours.

## Recommendation

1. **Survey before code.** The owner supplies sample files: SolidWorks and Solid Edge across
   versions, a few Rhino models. They stay out of the repository.
2. **SolidWorks/Solid Edge:** an MS-CFB lister (public spec), then the partition into the XT
   reader. Planned only if the census works on most samples. The result is bodies only:
   "Open SolidWorks part (geometry)", no feature tree.
3. **Rhino:** an MIT port of the 3DM chunk reader, licence file beside it, after the census.
4. **Closed formats:** say so in the Open dialog ("Export STEP from Inventor"), linking to the
   STEP import.

## Sources

- SolidWorks Document Manager API, "Write Parasolid Partition Stream to File" examples:
  https://help.solidworks.com/2018/english/api/swdocmgrapi/Write_Parasolid_Partition_Stream_to_File_Example_CSharp.htm
- Community thread on the .sldprt file format (structured storage):
  https://groups.google.com/g/openmanufacturing/c/Fv2Ovmxnfyw
- Tech Soft 3D, Solid Edge reader (B-rep read through its Parasolid reader):
  https://docs.techsoft3d.com/exchange/latest/start/format/solid_edge_reader.html
- SolidWorks help, Solid Edge files (only the Parasolid information is extracted):
  https://help.solidworks.com/2023/English/SWConnected/swdotworks/t_Solid_Edge_Files.htm
- McNeel developer licence (MIT): https://developer.rhino3d.com/license/
- What is openNURBS: https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/
- Library of Congress, Rhino 3DM format description:
  https://loc.gov/preservation/digital/formats/fdd/fdd000601.shtml
