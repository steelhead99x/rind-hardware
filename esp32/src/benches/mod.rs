// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! The ported bench files, one per image feature, compiled unchanged from
//! `rind/rind-bench/benches` against this crate's `swole` shim. Shared with
//! `esp32/host-check`, which builds the same list on the host.
//!
//! Each file registers its `#[bench]` rows itself; `FILES` names the files
//! this image holds, in upstream's order, for the firmware's `bench` lines.

// Each bench file is its own crate upstream; here they share one binary, and
// a few of their helpers go unused by the rows that build for Xtensa.
#![allow(dead_code, unused_imports, unused_variables, unused_macros)]

#[cfg(feature = "aes_gcm")]
#[path = "../../../rind/rind-bench/benches/aes_gcm.rs"]
pub mod aes_gcm;
#[cfg(feature = "chacha20poly1305")]
#[path = "../../../rind/rind-bench/benches/chacha20poly1305.rs"]
pub mod chacha20poly1305;
#[cfg(feature = "cipher")]
#[path = "../../../rind/rind-bench/benches/cipher.rs"]
pub mod cipher;
#[cfg(feature = "ed25519")]
#[path = "../../../rind/rind-bench/benches/ed25519.rs"]
pub mod ed25519;
#[cfg(feature = "hkdf")]
#[path = "../../../rind/rind-bench/benches/hkdf.rs"]
pub mod hkdf;
#[cfg(feature = "hmac")]
#[path = "../../../rind/rind-bench/benches/hmac.rs"]
pub mod hmac;
#[cfg(feature = "mlkem")]
#[path = "../../../rind/rind-bench/benches/mlkem.rs"]
pub mod mlkem;
#[cfg(feature = "p256")]
#[path = "../../../rind/rind-bench/benches/p256.rs"]
pub mod p256;
#[cfg(feature = "sha2")]
#[path = "../../../rind/rind-bench/benches/sha2.rs"]
pub mod sha2;
#[cfg(feature = "sha3")]
#[path = "../../../rind/rind-bench/benches/sha3.rs"]
pub mod sha3;
#[cfg(feature = "x25519")]
#[path = "../../../rind/rind-bench/benches/x25519.rs"]
pub mod x25519;
#[cfg(feature = "xchacha20poly1305")]
#[path = "../../../rind/rind-bench/benches/xchacha20poly1305.rs"]
pub mod xchacha20poly1305;

/// The bench files in this image, by stem, as swole names their rows.
pub const FILES: &[&str] = &[
    #[cfg(feature = "aes_gcm")]
    "aes_gcm",
    #[cfg(feature = "chacha20poly1305")]
    "chacha20poly1305",
    #[cfg(feature = "xchacha20poly1305")]
    "xchacha20poly1305",
    #[cfg(feature = "cipher")]
    "cipher",
    #[cfg(feature = "x25519")]
    "x25519",
    #[cfg(feature = "p256")]
    "p256",
    #[cfg(feature = "ed25519")]
    "ed25519",
    #[cfg(feature = "sha2")]
    "sha2",
    #[cfg(feature = "sha3")]
    "sha3",
    #[cfg(feature = "hmac")]
    "hmac",
    #[cfg(feature = "hkdf")]
    "hkdf",
    #[cfg(feature = "mlkem")]
    "mlkem",
];
