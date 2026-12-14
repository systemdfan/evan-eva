# Ghidra evidence for `npeva32.dll`

The plug-in's pseudocode is **not committed**. Everything in `docs/` is cited by
function address and line number so it can be regenerated locally.

## Target

| | |
|---|---|
| file | `npeva32.dll` — "SHARP EVA Animater Plug-in", Ver. 2.81 |
| sha256 | `9f654c49c15da36a33d007064af13aa851058d94ccb38a158442ad36dee0a4c7` |
| format | 32-bit x86 PE DLL, image base `0x10000000`, NPAPI (`NP_GetEntryPoints`, `NP_Initialize`, `NP_Shutdown`) |
| found with | FlashPoint Archive's bundled Netscape 4 plug-in, at `C:\Flashpoint\FPSoftware\Netscape4\Communicator\Program\Plugins\npeva32.dll` |

## Reproduce the dump

With the REA MCP server (or the `rea` CLI) pointed at the DLL:

1. `open_binary` on the path above — this runs Ghidra's default auto-analysis.
2. `decompile_all` with `layout = "address"` and the output directory set to
   `research/ghidra/decompiled`.

The run that backs `docs/` used Ghidra 12.2 with analysis profile digest
`649890d3b21e33afde4fcfa72aaa4dc63a19a11f3d3bcb16a9db4540b029f2d1`, all 1135
Ghidra functions selected, and wrote one file per function as
`functions/0x<address>.c` plus `decompile-index.json` (name/address map, 942 of
the 1135 have a decompilable body) and `decompile-journal.jsonl`.

Line numbers in the documentation are the file's own 1-based lines, counting the
eight `//` header comment lines that REA prepends, i.e. the numbers `grep -n`
reports.

## Functions worth opening first

| address | role |
|---|---|
| `0x10004a90` | open the `.eva` file, check the `#`/`EVA` header |
| `0x10004d50` | record driver: one call per record, ends on `0xff`, page-close on `'P'` |
| `0x10006110` | the record dispatcher: framing rules and one handler per tag byte |
| `0x10008170` | `'D'` command builder, command codes |
| `0x100050a0` | per-frame pass that evaluates animation values before drawing |
| `0x10019340` | read helper: zero-fill, `ReadFile`, full-length-or-fail |
| `0x100043a0` | big-endian 16-bit load |
| `0x10003b50` / `0x10003bc0` | object and block allocation |
