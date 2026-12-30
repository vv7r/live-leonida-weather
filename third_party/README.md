# Third-party headers

Copies, unchanged, of the two C headers the plugin's interfaces are transcribed from. They
are here so that `test/vise_host_sim.c` builds from this repository alone. Nothing of them
is compiled into the plugin.

| Folder | What | From | Licence |
|---|---|---|---|
| `vise/` | `vise.h`, the VISE plugin ABI 1.8 | the ViceHook SDK 0.27.0 (`compat/vise/`), which carries VISE's own header | MIT, Copyright (c) 2026 letilav0 |
| `kerosene/` | `kerosene_addon.h`, Kerosene's addon API 1.3 | Kerosene, tag v0.14.1-alpha | MIT, Copyright (c) 2026 ACDevkit and the Kerosene contributors |

Each folder has its `LICENSE`.
