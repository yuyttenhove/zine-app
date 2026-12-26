# Bundled CMYK output profiles

The three ICC files are unmodified copies from the Postext profile catalogue,
commit `658012a7a423353615d81f85bc2402f41813c4cf` (retrieved 2026-12-20):

https://github.com/drnachio/postext/tree/658012a7a423353615d81f85bc2402f41813c4cf/packages/postext/icc

The upstream ICC-specific CC0 declaration and provenance are preserved in
[UPSTREAM-README.md](UPSTREAM-README.md). CC0 1.0 terms:
https://creativecommons.org/publicdomain/zero/1.0/legalcode

| File | Profile author / provenance | SHA-256 |
| --- | --- | --- |
| `fogra51.icc` | Postext; ArgyllCMS from Fogra FOGRA51 characterization data | `27bcbf605082726320fdd5a02f0821f37e2d5afa2bb3fe782dcc5c5640e4de9a` |
| `fogra52.icc` | Postext; ArgyllCMS from Fogra FOGRA52 characterization data | `2c7a21df1b066de1b12485ef180c06903152b49408c33a2166214f911a057e25` |
| `fogra39.icc` | colord FOGRA39L_coated; obtained through Postext | `19d6cd1de88bf48816a7d2bfea5b71e3fff65d09ba0bb4b26f58f76cb4840929` |

Fogra is the source of the underlying characterization data:
https://fogra.org/en/information/work-tools/characterisation-data
The FOGRA names identify reference printing conditions and do not imply Fogra
certification, endorsement, or approval of this application or its output.

These are **not** ECI's PSO Coated v3, PSO Uncoated v3, or ISO Coated v2 profile
binaries. ECI profiles require written permission for software redistribution;
users can import their own permitted profile when a printer requires an exact
ECI separation. Profiles for the same printing condition can yield different
separations and black generation.
