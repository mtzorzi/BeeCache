#![no_main]

// Compile the production codec without storage, networking or TLS.
#[path = "../../tests/support/framing.rs"]
mod framing;
#[path = "../../src/resp2.rs"]
pub mod resp2;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    framing::exercise(data);
});
