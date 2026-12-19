# Performance

Measured against the original Codex app (26.1029; 26.1103 for size) on the same account-free fixture:

| Metric | Original | codex-gpui |
| --- | --- | --- |
| Cold start to sidebar rows painted (median) | 11 079 ms | 1 378 ms |
| Warm start to sidebar rows painted (median) | 9 295 ms | 204 ms |
| Idle memory, RSS at +30 s (all processes), no thread link | 2 034 MB | 155 MB |
| Idle memory, RSS at +30 s, with thread link | 2 118 MB | 181 MB |
| Idle memory, `phys_footprint` at +90 s, no thread link | 798 MB | 93 MB |
| Idle memory, `phys_footprint` at +90 s, with thread link | 892 MB | 123 MB |
| Idle CPU, window visible, no thread link | 2.2 % of one core | 0.7 % |
| Idle CPU, window visible, with thread link | 31.9 % | 0.7 % |
| Idle CPU, window hidden, no thread link | 0.7 % | 0.2 % |
| App size, `.app` (`du -sh`) | 1.9 GB (1 964 200 KB) | 107 MB (109 204 KB), arm64 |
| Download size (`ditto` zip) | 815 MB | 56.2 MB |
| Download size, macOS `.dmg` | not measured | 60.8 MB |

How to reproduce: [docs/BENCHMARKS.md](BENCHMARKS.md).

