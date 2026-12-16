# Performance & Memory Budget Log

## Hard Budgets

| Metric | Budget | Stretch |
| --- | --- | --- |
| Private Working Set (collapsed idle) | <= 20 MB | <= 12 MB |
| Private Working Set (music + lyrics) | <= 35 MB | — |
| Dedicated GPU Memory | <= 20 MB | — |
| Idle CPU (static) | 0.0% | — |
| Idle CPU (eye animation) | < 1% | — |
| CPU (lyric scrolling) | < 3% | — |
| Executable Size | <= 5 MB | — |
| Cold Start | < 300 ms | — |

## Optimization Notes

- Pending Phase 0–5 measurements from `tools/bench.ps1`.
