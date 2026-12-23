# Chinese script conversion

The application links `ferrous-opencc` 0.4.0 (including its build compiler),
declared Apache-2.0 by its publisher:
https://github.com/apoint123/ferrous-opencc
https://crates.io/crates/ferrous-opencc/0.4.0

It compiles and embeds Open Chinese Convert (OpenCC) dictionaries/configurations,
copyright OpenCC contributors, distributed under Apache License 2.0:
https://github.com/BYVoid/OpenCC

The dependency sources and dictionaries are unmodified. GachaScribe uses the
built-in `t2s` and `s2t` configurations, without external runtime files or network
conversion. A copy of the upstream license is included in
[licenses/OpenCC-LICENSE.txt](licenses/OpenCC-LICENSE.txt).


# Local database and web font

The application links native Turso 0.8.3 (MIT) locally, without cloud or sync
configuration: https://github.com/tursodatabase/turso
HTML import uses scraper 0.24 (ISC): https://github.com/causal-agent/scraper
These dependencies are unmodified. Their license metadata is retained by Cargo.

The web reader embeds Noto Sans SC from Google Fonts under the SIL Open Font
License 1.1. Its license and copyright notices are preserved in
[assets/fonts/OFL.txt](assets/fonts/OFL.txt). No system font installation occurs.
