// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! Known-answer checks, run before any timing. A failed check is named in
//! an `RB:` line and that primitive is not timed.
//!
//! The 14-byte frame is the quest's ELRS-auth sketch, packed as
//! `b"rc1" || direction || counter (u32 LE) || 6 zero bytes`. The key bytes
//! are a bench constant, not a flight key. HMAC-SHA256 of that input was
//! checked on the host against Python's `hmac`; the AEAD tags against
//! `cryptography`'s AESGCM and ChaCha20Poly1305; X25519 and HKDF against
//! RFC 7748 §6.1 and RFC 5869 appendix A.1.

#[cfg(any(feature = "hmac", feature = "chacha20poly1305"))]
pub const KEY32: [u8; 32] = [0x42; 32];
#[cfg(feature = "aes_gcm")]
pub const KEY16: [u8; 16] = [0x42; 16];

/// `rc1 || 0x01 || 42u32 LE || 6 zero bytes`.
#[cfg(any(feature = "hmac", feature = "aes_gcm", feature = "chacha20poly1305"))]
pub const FRAME: [u8; 14] = [
    b'r', b'c', b'1', 0x01, 0x2a, 0x00, 0x00, 0x00, 0, 0, 0, 0, 0, 0,
];

fn matches(got: &[u8], want: &[u8]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g == w)
}

#[cfg(feature = "hmac")]
pub fn hmac() -> Result<(), &'static str> {
    use rind::hmac;
    // RFC 4231 test case 2.
    const RFC: [u8; 32] = [
        0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95, 0x75,
        0xc7, 0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9, 0x64, 0xec,
        0x38, 0x43,
    ];
    let key = hmac::Key::new(&hmac::HMAC_SHA256, b"Jefe");
    let tag = hmac::sign(&key, b"what do ya want for nothing?");
    if !matches(tag.as_ref(), &RFC) {
        return Err("hmac-sha256/rfc4231-tc2");
    }
    // Full tag of FRAME under KEY32, then the 4-byte prefix the link sends.
    const FULL: [u8; 32] = [
        0x69, 0x28, 0xdc, 0x65, 0x94, 0x32, 0xcf, 0x13, 0x88, 0x14, 0x54, 0x6d, 0xfe, 0xf0, 0xa2,
        0xde, 0x98, 0xa6, 0x97, 0x08, 0x1e, 0x11, 0x5b, 0x1a, 0x6f, 0xef, 0x81, 0x44, 0xe8, 0xbd,
        0x93, 0xfb,
    ];
    let key = hmac::Key::new(&hmac::HMAC_SHA256, &KEY32);
    let tag = hmac::sign(&key, &FRAME);
    if !matches(tag.as_ref(), &FULL) {
        return Err("hmac-sha256/elrs-14B");
    }
    if rind::constant_time::verify(&FULL[..4], &tag.as_ref()[..4]).is_err() {
        return Err("hmac-sha256/elrs-14B/tag4");
    }
    Ok(())
}

#[cfg(feature = "aes_gcm")]
pub fn aes_gcm() -> Result<(), &'static str> {
    use rind::aead;
    // All-zero key, nonce, and empty plaintext. Tag from the same vector
    // AES-GCM implementations print for that input.
    const EMPTY_TAG: [u8; 16] = [
        0x58, 0xe2, 0xfc, 0xce, 0xfa, 0x7e, 0x30, 0x61, 0x36, 0x7f, 0x1d, 0x57, 0xa4, 0xe7, 0x45,
        0x5a,
    ];
    let key = aead::Key::new(&aead::AES_128_GCM, &[0; 16]).map_err(|_| "aes-128-gcm/key")?;
    let tag = key
        .seal_in_place_separate_tag(nonce(), &[], &mut [])
        .map_err(|_| "aes-128-gcm/empty")?;
    if !matches(tag.as_ref(), &EMPTY_TAG) {
        return Err("aes-128-gcm/empty");
    }
    let key = aead::Key::new(&aead::AES_128_GCM, &KEY16).map_err(|_| "aes-128-gcm/key")?;
    seal_open(&key, &FRAME_AES_CT, &FRAME_AES_TAG, "aes-128-gcm/14B")
}

#[cfg(feature = "chacha20poly1305")]
pub fn chacha() -> Result<(), &'static str> {
    use rind::aead;
    let key =
        aead::Key::new(&aead::CHACHA20_POLY1305, &KEY32).map_err(|_| "chacha20-poly1305/key")?;
    seal_open(
        &key,
        &FRAME_CHACHA_CT,
        &FRAME_CHACHA_TAG,
        "chacha20-poly1305/14B",
    )
}

#[cfg(any(feature = "aes_gcm", feature = "chacha20poly1305"))]
fn nonce() -> rind::aead::Nonce {
    rind::aead::Nonce::assume_unique_for_key([0; 12])
}

#[cfg(any(feature = "aes_gcm", feature = "chacha20poly1305"))]
fn seal_open(
    key: &rind::aead::Key,
    want_ct: &[u8; 14],
    want_tag: &[u8; 16],
    name: &'static str,
) -> Result<(), &'static str> {
    let mut buf = FRAME;
    let tag = key
        .seal_in_place_separate_tag(nonce(), &[], &mut buf)
        .map_err(|_| name)?;
    if !matches(&buf, want_ct) || !matches(tag.as_ref(), want_tag) {
        return Err(name);
    }
    let tag = rind::aead::Tag::try_from(want_tag.as_slice()).map_err(|_| name)?;
    let opened = key
        .open_in_place_separate_tag(nonce(), &[], tag, &mut buf)
        .map_err(|_| name)?;
    if !matches(opened, &FRAME) {
        return Err(name);
    }
    Ok(())
}

#[cfg(feature = "aes_gcm")]
const FRAME_AES_CT: [u8; 14] = [
    0x8e, 0x74, 0xf8, 0xa3, 0xd3, 0xf5, 0xae, 0x95, 0x5e, 0x8d, 0xdf, 0x61, 0xfa, 0x85,
];
#[cfg(feature = "aes_gcm")]
const FRAME_AES_TAG: [u8; 16] = [
    0x8c, 0xb5, 0xbf, 0xa5, 0xa2, 0xee, 0x2d, 0xae, 0xd6, 0x3c, 0x09, 0x26, 0x31, 0x6a, 0x0f, 0xe8,
];

#[cfg(feature = "chacha20poly1305")]
const FRAME_CHACHA_CT: [u8; 14] = [
    0x2b, 0x05, 0xd5, 0x2a, 0x37, 0xb4, 0x33, 0xcd, 0xec, 0xa1, 0x54, 0x34, 0xff, 0x2f,
];
#[cfg(feature = "chacha20poly1305")]
const FRAME_CHACHA_TAG: [u8; 16] = [
    0x64, 0x90, 0xa7, 0x9d, 0x53, 0xd7, 0x16, 0xab, 0x95, 0x7b, 0x91, 0xaf, 0x7d, 0x19, 0xee, 0x32,
];

#[cfg(feature = "x25519")]
pub fn x25519() -> Result<(), &'static str> {
    use rind::agreement;
    // RFC 7748 §6.1.
    const ALICE: [u8; 32] = [
        0x77, 0x07, 0x6d, 0x0a, 0x73, 0x18, 0xa5, 0x7d, 0x3c, 0x16, 0xc1, 0x72, 0x51, 0xb2, 0x66,
        0x45, 0xdf, 0x4c, 0x2f, 0x87, 0xeb, 0xc0, 0x99, 0x2a, 0xb1, 0x77, 0xfb, 0xa5, 0x1d, 0xb9,
        0x2c, 0x2a,
    ];
    const ALICE_PUB: [u8; 32] = [
        0x85, 0x20, 0xf0, 0x09, 0x89, 0x30, 0xa7, 0x54, 0x74, 0x8b, 0x7d, 0xdc, 0xb4, 0x3e, 0xf7,
        0x5a, 0x0d, 0xbf, 0x3a, 0x0d, 0x26, 0x38, 0x1a, 0xf4, 0xeb, 0xa4, 0xa9, 0x8e, 0xaa, 0x9b,
        0x4e, 0x6a,
    ];
    const BOB_PUB: [u8; 32] = [
        0xde, 0x9e, 0xdb, 0x7d, 0x7b, 0x7d, 0xc1, 0xb4, 0xd3, 0x5b, 0x61, 0xc2, 0xec, 0xe4, 0x35,
        0x37, 0x3f, 0x83, 0x43, 0xc8, 0x5b, 0x78, 0x67, 0x4d, 0xad, 0xfc, 0x7e, 0x14, 0x6f, 0x88,
        0x2b, 0x4f,
    ];
    const SHARED: [u8; 32] = [
        0x4a, 0x5d, 0x9d, 0x5b, 0xa4, 0xce, 0x2d, 0xe1, 0x72, 0x8e, 0x3b, 0xf4, 0x80, 0x35, 0x0f,
        0x25, 0xe0, 0x7e, 0x21, 0xc9, 0x47, 0xd1, 0x9e, 0x33, 0x76, 0xf0, 0x9b, 0x3c, 0x1e, 0x16,
        0x17, 0x42,
    ];
    let alice = agreement::PrivateKey::from_scalar(&agreement::X25519, &ALICE)
        .map_err(|_| "x25519/scalar")?;
    if !matches(alice.public_key().as_ref(), &ALICE_PUB) {
        return Err("x25519/public");
    }
    let secret = alice.agree(&BOB_PUB).map_err(|_| "x25519/agree")?;
    if !matches(secret.as_ref(), &SHARED) {
        return Err("x25519/shared");
    }
    Ok(())
}

#[cfg(feature = "hkdf")]
pub fn hkdf() -> Result<(), &'static str> {
    use rind::hkdf;
    // RFC 5869 appendix A.1. The timed call fills the first 32 octets,
    // one SHA-256 block.
    const PRK: [u8; 32] = [
        0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b, 0xba,
        0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a, 0xd7, 0xc2,
        0xb3, 0xe5,
    ];
    const INFO: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
    const OKM: [u8; 42] = [
        0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36, 0x2f,
        0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56, 0xec, 0xc4,
        0xc5, 0xbf, 0x34, 0x00, 0x72, 0x08, 0xd5, 0xb8, 0x87, 0x18, 0x58, 0x65,
    ];
    let prk = hkdf::Prk::new(&hkdf::HKDF_SHA256, &PRK);
    let mut out = [0u8; 42];
    prk.fill(&[&INFO], &mut out).map_err(|_| "hkdf-sha256/a1")?;
    if !matches(&out, &OKM) {
        return Err("hkdf-sha256/a1");
    }
    let mut block = [0u8; 32];
    prk.fill(&[&INFO], &mut block)
        .map_err(|_| "hkdf-sha256/expand-32")?;
    if !matches(&block, &OKM[..32]) {
        return Err("hkdf-sha256/expand-32");
    }
    Ok(())
}

/// The PRK and info the expand benchmark fills. Same bytes as the A.1 check.
#[cfg(feature = "hkdf")]
pub fn hkdf_prk() -> rind::hkdf::Prk {
    use rind::hkdf;
    const PRK: [u8; 32] = [
        0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b, 0xba,
        0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a, 0xd7, 0xc2,
        0xb3, 0xe5,
    ];
    hkdf::Prk::new(&hkdf::HKDF_SHA256, &PRK)
}

#[cfg(feature = "hkdf")]
pub const HKDF_INFO: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
