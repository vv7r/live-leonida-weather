# Third-party notices

Live Leonida Weather is MIT licensed (see `LICENSE`). It builds on the work below.

## VISE plugin ABI

`src/vise_abi.rs` is a Rust transcription of the VISE public C header `vise.h` (ABI 1.8),
and `test/vise_host_sim.c` includes that header. A copy of it, unchanged, is in
`third_party/vise/` with its licence. It is used under its MIT licence:

```
MIT License

Copyright (c) 2026 letilav0

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Kerosene addon interface

`src/kerosene.rs` is a Rust transcription of the part of Kerosene's `kerosene_addon.h`
(addon API 1.3) the menu page uses, and `test/vise_host_sim.c` includes that header. A copy
of it, unchanged, is in `third_party/kerosene/` with its licence. It is used under its MIT
licence, whose text is the one above with this copyright line:

```
Copyright (c) 2026 ACDevkit and the Kerosene contributors (https://github.com/ACDevkit/Kerosene, https://kerosene.gg)
```

## Weather data

Weather and geocoding data come from [Open-Meteo](https://open-meteo.com/), under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The free API is for
non-commercial use. No data is shipped with the mod: each player's copy asks the API.

## Native and weather names

The names of the natives the plugin asks the host for (`MISC::SET_WEATHER_TYPE`,
`MISC::SET_WIND_SPEED`, `CLOCK::SET_CLOCK_TIME`) and the way they are called come from the
ViceHook SDK's native table and documentation (https://github.com/0x000NULL/vicehook).
The default weather type names are the game's own identifiers, as listed by ViceHook's
cookbook and by Kerosene's weather page (https://github.com/ACDevkit/Kerosene). No file
of either project is part of this one.

## Rust crates compiled into the `.asi`

Listed with `cargo tree -e normal --target x86_64-pc-windows-msvc -f "{p} {l}"` for
version 0.1.0 (`Cargo.lock` has the exact versions). Run it again before a release: the
list follows the lock file. Crates used only while building (procedural macros) are not
in the binary and not listed.

| Licence | Crates |
|---|---|
| MIT OR Apache-2.0 | base64, cfg-if, equivalent, form_urlencoded, getrandom, hashbrown, idna, idna_adapter, indexmap, itoa, log, once_cell, percent-encoding, rustls-pki-types, serde, serde_core, serde_json, serde_spanned, smallvec, stable_deref_trait, toml, toml_datetime, toml_edit, toml_write, ureq, url, utf8_iter, zeroize |
| Apache-2.0 OR ISC OR MIT | rustls |
| Apache-2.0 AND ISC | ring |
| ISC | rustls-webpki, untrusted |
| BSD-3-Clause | subtle |
| MIT | winnow, zmij |
| Unlicense OR MIT | memchr |
| Unicode-3.0 | icu_collections, icu_locale_core, icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data, icu_provider, litemap, potential_utf, tinystr, writeable, yoke, zerofrom, zerotrie, zerovec |
| CDLA-Permissive-2.0 | webpki-roots (Mozilla's root certificates) |

The full licence texts are in each crate's source, under `~/.cargo/registry/src`.
