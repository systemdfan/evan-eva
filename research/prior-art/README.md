# Prior art, kept for citation

Three external descriptions of EVA exist. They are the only independent check on
anything reconstructed from the binary, so the documents in `docs/` quote them by
name. Their files are archived here on this machine but deliberately **not** in
git: two are other people's writing, one is other people's code, and this
repository's claims never rest on a file a reader cannot re-fetch.

Fetch them again with:

```
python tools/eva_fetch.py --prior-art      # re-download all three, then re-hash
```

## difc - "EVA file structure"

| | |
|---|---|
| URL | `https://difc.sourceforge.io/eva/struct.htm` |
| Also | `https://difc.sourceforge.io/eva/demo.htm`, an annotated opcode list |
| Archived | 2026-12-14, taken from the Wayback snapshot `20231002095701` (byte-identical to the live page on that date) |
| `struct.html` | 30276 bytes, sha256 `e163280402060f3c689d9695b135b062ec2a344644f8a4194bf74612c6d21089` |
| `demo.html` | 183960 bytes, sha256 `9b24b2d99372a417669c569bae58162793ab7e9d545be0e9247fabb9f6de2ff6` |
| `struct.txt` | `tools/html_text.py` conversion used for quoting, 11912 bytes, sha256 `834be8651fff802f775a7455f269589cf248a7ef8e2f9ccd825131f7e1f1c6ed` |

A byte table written against evaViewer and `acvi.dll` **version 1.7**, so it is a
decade older than the `npeva32.dll` Ver. 2.81 this repository reads. It is the
source of the field *names* used for `'X'`, `'H'`, `'A'`, `'T'`, `'B'`, `'d'`,
`'t'`, `'e'`, `'o'`, `'f'`, `'i'`, `'q'`, `'z'`, and of the pen-style bands and the
4000-units-per-degree angle scale. Where it disagrees with the plug-in - mostly on
record lengths it never saw extended - the plug-in wins, and `docs/STATUS.md`
lists the disagreements.

## Danjiro Daiwa - "9VAe / 9svg data format"

| | |
|---|---|
| URL | `https://qiita.com/DaiwaDanjiro/items/8fd10c2c0ac3e2f1049e` |
| Archived | 2026-12-14 |
| `9vae-9svg-format.html` | 558126 bytes, sha256 `fc38381b03d2c423c6acbc28673518605b5bfd812a1b55107bb475a9a25d691a` |
| `9vae-9svg-format.txt` | 65710 bytes, sha256 `35422013ad0d3c456b739dbc9624f94af918c73c6f6cde51332e6fca71745474` |

Written by the author of 9VAe, the editor that produced most of the sample corpus,
and it is a *writer's* vocabulary: it names every tag including the lowercase ones
`difc` never mentions, and it explains groups, ghosts, far links and motion
graphs. It also names records this plug-in has no handler for, which is how those
tags got labelled in `docs/format/records.md` instead of left as `0x67`.

## 9VAeLib - an Objective-C EVA viewer

| | |
|---|---|
| URL | `https://github.com/dnjiro/9VAeLib` (files under `ios/QvaeLib/`) |
| License | BSD-style, `LICENSE.txt` (1014 bytes) accompanies the sources |
| `QvaeView.m` | 38891 bytes, sha256 `cfc1f699bef8eeb1082202e90a4b2c95da0f5bc9f28eb0de30716dc7614f8b3f` |

The only independent implementation anyone has published, and useful mainly as a
*counter-example*: it reads a subset, and where it and the plug-in disagree the
plug-in's behaviour is the one that matters. The sample `.evd` files used in
`research/samples/` came from the same repository's `data/` directory, renamed to
`.eva`.
