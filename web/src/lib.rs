//! Ueye portable SPA; native storage is reached only through the local API.
#[cfg(target_arch = "wasm32")]
mod browser;
#[allow(dead_code, reason = "the browser paints no picture itself")]
#[path = "../../src/quill.rs"]
mod quill;

#[cfg(any(target_arch = "wasm32", test))]
mod reader;
