# Official Sway baseline acquisition (private reference only)

Verified 2026-12-30 UTC; owner explicitly authorized downloading the free Sway beta for research. The official [Sway Hair site](https://marsiellia-cc.github.io/sway-hair.html) and [release metadata](https://marsiellia-cc.github.io/content.js?v=81fbc8b3) identify 1.0 beta, December 27, 2026, Sims 4 PC 1.130.87.1020. Official download: [creator-linked Sim File Share](https://www.simfileshare.net/download/6419984/).

Downloaded only from the creator-linked host. Outer and inner ZIP integrity verified before inspecting metadata. No executable run, installation, code extraction/decompilation, or public redistribution was performed.

| Component | Bytes | SHA-256 |
|---|---:|---|
| Official archive | 718652 | b69895b4b98cd9cbb6631df53f54ab14fc78ffd0fdf86908400adc447e5267b3 |
| Native addon | 881664 | dc22fc8ff804189629434d12da53f84e983cba3dcaffa40a557db97c9b2b135e |
| Optional script archive | 5350 | 10dddefa418fcf694c4b9dc65e1cd84dd8ea1e6d0ec727e81011fc0be936cd86 |
| Optional moodlet package | 4528 | 6b8693d18dbf270db887d6a6a485c2a49aa1479220916f1b87c168c6b3d7ca4a |

Observed archive metadata: x64 native stripped unsigned PE DLL, KERNEL32/USER32/UCRT imports, exports `NAME`, `DESCRIPTION`, `HairDebug`, `HairOut`. The optional script archive contains compiled Python bytecode rather than source, and the optional package is DBPF 2.1 with 22 records. Installation PDF, readme and third-party licenses are included; no original C/C++/shader/Python source was supplied.

Independent implementation lessons: core movement and optional wetness/game events must be loosely coupled, user can opt out of wetness, runtime settings and debug/diagnostics should be small and explicit. Do not assume the observed exports establish our own game integration or copy author binaries into version control. Public third-party headers/libraries may be independently integrated subject to their actual licenses. If the owner later supplies authorized original source, review specific code and provenance before using it; a compiled binary is not a source drop.

The creator's public terms/installation guidance request no reupload. This project does not bundle the reference binaries or assets. Local reference archive is kept separate for controlled behavior testing if and when an isolated Windows Sims 4 environment is authorized.
