# Actual fixed-step portable replay qualification — 2026-12-30 UTC

Final release replay executable SHA-256 `CCEB4E24F2B91F9AD7C02123F1F00A90732AC0AB1745FF3059D4F2448E79511E` (412,672 bytes); exact source `40A351B9...63C` / benchmark `7A68DC68...DD6`. Both runs returned 0, source/executable whole bytes rehashed unchanged, stderr empty. Each scene executed all 140 fixed updates, with every untimed per-frame state and every timed step report/final state exactly equal across sequential and persistent worker paths. No game or live pose was used. The shared machine had unrelated authorized disk publication; one paired sample is diagnostic only, not a definitive controlled performance comparison.

| Scope | Virtual Sims | Guides | p50 serial→4-worker (ms) | p99 serial→4-worker (ms) | Capsule calls | Capsule certification samples |
|---|---:|---:|---:|---:|---:|---:|
| Static spheres | 1 | 16 | 0.019600→0.014300 | 0.027700→0.035600 | 0 | 0 |
| Static spheres | 8 | 128 | 0.156900→0.071700 | 0.223100→0.112800 | 0 | 0 |
| Static spheres | 20 | 320 | 0.395800→0.175600 | 0.747000→0.274200 | 0 | 0 |
| Static spheres | 40 | 640 | 0.790300→0.340300 | 1.783700→0.511500 | 0 | 0 |
| Static spheres + swept capsule queries | 1 | 16 | 0.028800→0.020800 | 0.046400→0.056900 | 2240 | 35840 |
| Static spheres + swept capsule queries | 8 | 128 | 0.245700→0.102600 | 0.336900→0.152900 | 17920 | 286720 |
| Static spheres + swept capsule queries | 20 | 320 | 0.639900→0.240600 | 0.829700→0.304900 | 44800 | 716800 |
| Static spheres + swept capsule queries | 40 | 640 | 1.265000→0.474300 | 1.725500→0.628400 | 89600 | 1433600 |

All reported capsule queries are from the incumbent independent capsule kernel, not new body/clothing contact integration. Synthetic capsule positions were chosen to exercise query/certification work, not claim actual dynamic body contact or visual quality. Contacts that genuinely displace a guide are separately tested in the Rust unit suite. The one-Sim p99 worsened in both diagnostics, so a blanket parallel policy is not proven. Use a controlled 5-pair same-work benchmark for automatic threshold choice.

Private actual receipts (SHA-256/extent; full raw outputs retained separately):
- `492386A4AE85E6F843C8AEBCD3E927D693E04270B16A9991B2338568C520C301` / 4,043 bytes — sprint-replay-final-correctness-R1
- `57FCB5F1A0ED24DF95ED0FAF4FCFA79CD828D157CA588B18B6E431AC5CFCE70B` / 4,112 bytes — sprint-replay-final-capsule-correctness-R1

Actual Sims 4 FPS, live capture, integrated native renderer, real hair/body/clothing contact and save/reopen are still separate acceptance gates.
