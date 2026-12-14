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

## Open the binary in the Ghidra GUI instead

The REA bridge holds its analysis inside its own process and writes no project a
person can open - the project it uses lives under `%TEMP%` and its versioned
store is empty.  So a browsing session is made from the same DLL, once:

```
set JAVA_HOME=C:\Users\User\tools\jdk25
"C:\Program Files\ghidra_12.2_PUBLIC\support\analyzeHeadless.bat" ^
    research\ghidra\project npeva ^
    -import "C:\Flashpoint\FPSoftware\Netscape4\Communicator\Program\Plugins\npeva32.dll"

"C:\Program Files\ghidra_12.2_PUBLIC\ghidraRun.bat" research\ghidra\project\npeva.gpr
```

In the project, double-click `/npeva32.dll` to open it in the CodeBrowser, then
press `G` and type an address from the table below to jump straight to it.  Two
things do not carry over from the dump:

- A `functions/0x<addr>.c` **line number is not a GUI line number**.  The dump's
  lines count REA's header comments and its own blank lines.  Navigate by address.
- Function names do match (`FUN_10006110`), because both runs use Ghidra's default
  analysis profile.  If you change analysis options - or load the C11/OSX/Windows
  class-recovery plugins REA enables - the names and the recovery results drift,
  and then the citations no longer line up.

Ghidra remembers the JDK it used in `%APPDATA%\ghidra\ghidra_12.2_PUBLIC\java_home.save`,
which currently points at `C:\Users\User\tools\jdk25`.  If that file is missing,
set `JAVA_HOME` to that JDK before launching: Ghidra 12.2 will not start on an
older Java, and `ghidraRun.bat` fails with a message that does not say so.

The project keeps its own copy of the plug-in's bytes plus the derived analysis, so
it stays out of git along with the pseudocode dump.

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
