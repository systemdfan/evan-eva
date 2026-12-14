# Sample corpus

Fourteen `.eva` files stand behind every number in `docs/`. They are **not** in
git - they are other people's artwork and one is a licensed binary's payload - so
this file records where each came from and how to put the corpus back together.

```
python tools/eva_fetch.py                      # hunt for new files (FlashPoint catalogue + origins)
python tools/eva_fetch.py --url <URL>          # try one specific file
python tools/dump.py --check research/samples/*.eva
python tools/tag_stats.py                      # what the corpus actually contains
```

## Where they came from

| Group | Source | Notes |
|---|---|---|
| `9vae-00wara`, `01nakinosuke`, `02komatta`, `03animeko`, `04waraparts`, `05munch`, `06transform`, `stamp`, `stamp_eng` | [`dnjiro/9VAeLib`](https://github.com/dnjiro/9VAeLib) at `ios/QvaeLib/data/*.evd`, BSD-style licensed by 9VAeLab | fetched over jsDelivr, e.g. `https://cdn.jsdelivr.net/gh/dnjiro/9VAeLib@master/ios/QvaeLib/data/00wara.evd`, renamed to `.eva`. Written by 9VAe, so they speak the *modern* dialect (level `0x0110`, tags such as `g` that the plug-in ignores) |
| `M1O47NPI.eva` | FlashPoint's archive: content zip `6bc4d90a-9208-437e-a6f1-b46b6763c3c7-1709199469747.zip`, entry `-秘密-` at `http://www4.plala.or.jp/FACTORY/kyara-tabako.htm` | the one genuine 1990s production file available here; 30828 bytes, level `0x0101`, 3087 records, and it pulls a companion file through `'O'`/`'b'` |
| `difc-gradient1_beziergon`, `difc-mono_polyline`, `difc-nested`, `difc-zoom` | reconstructed from the worked examples in the difc notes | synthetic, tiny, and the only files here that exercise a few specific tags; committed under `research/samples/difc-*.eva` because they are this repository's own bytes |

To rename the 9VAe files the way the corpus does:

```
foreach f in 00wara 01nakinosuke 02komatta 03animeko 04waraparts 05munch 06transform stamp stamp_eng; do
  curl -L -o research/samples/9vae-$f.eva \
    https://cdn.jsdelivr.net/gh/dnjiro/9VAeLib@master/ios/QvaeLib/data/$f.evd
done
```

The Japanese hosts that originally served EVA files - `www4.plala.or.jp`,
`www.geocities.co.jp`, individual Zaurus fan sites - are gone or block this
machine, Wayback returned 503 for most of them, and `api.github.com` is refused
here, so `tools/eva_fetch.py` goes through jsDelivr and whatever the Internet
Archive still answers. FlashPoint's catalogue lists 713 EVA entries but holds
content for one; the rest would need `https://fpfss.flashpointarchive.org` mapped
by sha256 from `update_feed.txt`.

## What is in it

Record counts from `python tools/decode_stats.py`; every file tokenizes to `0xff`
with `consumed == filesize`.

| file | records | level | notes |
|---|---|---|---|
| `9vae-00wara.eva` | 75 | `0x0110` | |
| `9vae-01nakinosuke.eva` | 59 | `0x0110` | |
| `9vae-02komatta.eva` | 68 | `0x0110` | |
| `9vae-03animeko.eva` | 111 | `0x0110` | |
| `9vae-04waraparts.eva` | 75 | `0x0110` | |
| `9vae-05munch.eva` | 618 | `0x0101` | |
| `9vae-06transform.eva` | 167 | `0x0110` | |
| `9vae-stamp.eva` | 2122 | `0x0110` | 140 inline resources |
| `9vae-stamp_eng.eva` | 2120 | `0x0110` | the same piece in English |
| `M1O47NPI.eva` | 3087 | `0x0101` | 30828 bytes, `'V'` `0x0101`, `'D'` commands of 8 kinds |
| `difc-gradient1_beziergon.eva` | 7 | `0x0100` | |
| `difc-mono_polyline.eva` | 4 | `0x0100` | |
| `difc-nested.eva` | 16 | `0x0100` | |
| `difc-zoom.eva` | 10 | `0x0100` | |

8539 records total, 229 `'P'` page closers.

## What that corpus cannot say

It is thin in a specific way worth remembering before trusting any single-number
claim:

- `9vae-stamp*.eva` are 4242 of those 8539 records, so anything that only the
  stamp files exercise is close to unverified.
- `'F'`, `'W'`, `'M'`, `'p'`, `'l'`, `'h'`, `'{'`, `'|'`, `'}'` never appear at
  all. `'F'` in particular is described by `difc` and handled by the plug-in, but
  no writer here emits it.
- Only `'D'` codes `0x01`, `0x02`, `0x0b`, `0x0f`, `0x11`, `0x15`, `0x21`, `0x24`
  occur. Sound, zoom-cancel, button-jump and the obsolete codes are documented
  from the builder's switch, not from a file.
- `'O'` appears with types 0 and 4 only; the `bmp` and `wav` paths are unread.
