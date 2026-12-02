// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! The timed operations. Keys and the PRK are built before the clock
//! starts. Cycles are DWT counts; the criterion line's `ns` field divides
//! by the configured CPU frequency (100 MHz nominal, the start record's
//! `sysclk_hz` is the readback). At 100 MHz, microseconds = cycles / 100.

use criterion::Criterion;

#[cfg(any(feature = "hmac", feature = "aes_gcm", feature = "chacha20poly1305"))]
use crate::kat::FRAME;
#[cfg(feature = "aes_gcm")]
use crate::kat::KEY16;
#[cfg(any(feature = "hmac", feature = "chacha20poly1305"))]
use crate::kat::KEY32;

pub fn run(failed: &[&str]) {
    let mut c = Criterion::default();
    #[cfg(feature = "hmac")]
    if !failed.contains(&"hmac") {
        hmac(&mut c);
    }
    #[cfg(feature = "chacha20poly1305")]
    if !failed.contains(&"chacha20poly1305") {
        chacha(&mut c);
    }
    #[cfg(feature = "aes_gcm")]
    if !failed.contains(&"aes_gcm") {
        aes(&mut c);
    }
    #[cfg(feature = "x25519")]
    if !failed.contains(&"x25519") {
        x25519(&mut c);
    }
    #[cfg(feature = "hkdf")]
    if !failed.contains(&"hkdf") {
        hkdf(&mut c);
    }
    c.final_summary();
}

#[cfg(feature = "hmac")]
fn hmac(c: &mut Criterion) {
    use criterion::Throughput;
    use rind::hmac;
    let key = hmac::Key::new(&hmac::HMAC_SHA256, &KEY32);
    let mut group = c.benchmark_group("hmac-sha256");
    group.throughput(Throughput::Bytes(FRAME.len() as u64));
    group.bench_function("elrs-14B/tag4", |b| {
        b.iter(|| {
            let tag = hmac::sign(&key, &FRAME);
            let mut trunc = [0u8; 4];
            trunc.copy_from_slice(&tag.as_ref()[..4]);
            trunc
        });
    });
    let mut expect = [0u8; 4];
    expect.copy_from_slice(&hmac::sign(&key, &FRAME).as_ref()[..4]);
    group.bench_function("elrs-14B/verify4", |b| {
        b.iter(|| {
            let tag = hmac::sign(&key, &FRAME);
            rind::constant_time::verify(&expect, &tag.as_ref()[..4]).is_ok()
        });
    });
    group.finish();
}

#[cfg(feature = "chacha20poly1305")]
fn chacha(c: &mut Criterion) {
    use rind::aead;
    let key = aead::Key::new(&aead::CHACHA20_POLY1305, &KEY32).unwrap();
    aead_group(c, "chacha20-poly1305", &key);
}

#[cfg(feature = "aes_gcm")]
fn aes(c: &mut Criterion) {
    use rind::aead;
    let key = aead::Key::new(&aead::AES_128_GCM, &KEY16).unwrap();
    aead_group(c, "aes-128-gcm", &key);
}

#[cfg(any(feature = "aes_gcm", feature = "chacha20poly1305"))]
fn aead_group(c: &mut Criterion, name: &str, key: &rind::aead::Key) {
    use criterion::{BatchSize, Throughput};
    use rind::aead;
    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Bytes(FRAME.len() as u64));
    group.bench_function("14B/seal", |b| {
        b.iter_batched(
            || FRAME,
            |mut buf| {
                key.seal_in_place_separate_tag(nonce(), &[], &mut buf)
                    .unwrap()
            },
            BatchSize::SmallInput,
        );
    });
    let mut sealed = FRAME;
    let tag = key
        .seal_in_place_separate_tag(nonce(), &[], &mut sealed)
        .unwrap();
    group.bench_function("14B/open", |b| {
        b.iter_batched(
            || sealed,
            |mut buf| {
                let opened = key
                    .open_in_place_separate_tag(nonce(), &[], tag, &mut buf)
                    .unwrap();
                let mut out = [0u8; 14];
                out.copy_from_slice(opened);
                out
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
    // `tag` is Copy. Name the type so a future non-Copy tag fails here.
    let _keep: aead::Tag = tag;
}

#[cfg(any(feature = "aes_gcm", feature = "chacha20poly1305"))]
fn nonce() -> rind::aead::Nonce {
    rind::aead::Nonce::assume_unique_for_key([0; 12])
}

#[cfg(feature = "x25519")]
fn x25519(c: &mut Criterion) {
    use criterion::black_box;
    use rind::agreement;
    // RFC 7748 §6.1 Alice. The public key was checked in the KAT.
    const ALICE: [u8; 32] = [
        0x77, 0x07, 0x6d, 0x0a, 0x73, 0x18, 0xa5, 0x7d, 0x3c, 0x16, 0xc1, 0x72, 0x51, 0xb2, 0x66,
        0x45, 0xdf, 0x4c, 0x2f, 0x87, 0xeb, 0xc0, 0x99, 0x2a, 0xb1, 0x77, 0xfb, 0xa5, 0x1d, 0xb9,
        0x2c, 0x2a,
    ];
    const BOB_PUB: [u8; 32] = [
        0xde, 0x9e, 0xdb, 0x7d, 0x7b, 0x7d, 0xc1, 0xb4, 0xd3, 0x5b, 0x61, 0xc2, 0xec, 0xe4, 0x35,
        0x37, 0x3f, 0x83, 0x43, 0xc8, 0x5b, 0x78, 0x67, 0x4d, 0xad, 0xfc, 0x7e, 0x14, 0x6f, 0x88,
        0x2b, 0x4f,
    ];
    let alice = agreement::PrivateKey::from_scalar(&agreement::X25519, &ALICE).unwrap();
    c.bench_function("x25519/agree", |b| {
        b.iter(|| alice.agree(black_box(&BOB_PUB)).unwrap());
    });
}

#[cfg(feature = "hkdf")]
fn hkdf(c: &mut Criterion) {
    let prk = crate::kat::hkdf_prk();
    let info = crate::kat::HKDF_INFO;
    c.bench_function("hkdf-sha256/expand-32", |b| {
        b.iter(|| {
            let mut out = [0u8; 32];
            prk.fill(&[info.as_slice()], &mut out).unwrap();
            out
        });
    });
}
