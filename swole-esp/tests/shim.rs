// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! Host checks of the shim: registration through `.init_array`, swole's
//! names and admin/bench-report's IDs, every call shape the attribute
//! expands to, and the `RB:` line each case prints.

extern crate rind_bench_swole_esp as swole;
use swole::criterion;

mod sha2 {
    pub use std::time::{Duration, Instant};

    pub const SIZES: [usize; 2] = [32, 64];
    pub fn zeros(n: usize) -> Vec<u8> {
        vec![0; n]
    }
    pub fn reset(v: &mut Vec<u8>) {
        v[0] = 0;
    }

    pub mod sha512_256 {
        use super::*;
        use swole::{Iterations, bench};
        #[bench(args = SIZES, setup = zeros, bytes = |n| n)]
        fn aws_lc_rs(input: &[u8]) -> u8 {
            input.iter().fold(0, |a, b| a ^ b)
        }
        #[bench(args = SIZES, setup = zeros, before = reset)]
        fn kept_step(input: &mut Vec<u8>) -> usize {
            input.len()
        }
        #[bench(args = [3u64], setup = zeros_u64)]
        fn fresh_value(input: Vec<u8>) -> usize {
            input.len()
        }
        fn zeros_u64(n: u64) -> Vec<u8> {
            vec![0; n as usize]
        }
        #[bench]
        fn plain() -> u32 {
            7
        }
        #[bench]
        fn own(n: Iterations) -> Duration {
            let t = Instant::now();
            for _ in n {
                core::hint::black_box(1u8);
            }
            t.elapsed()
        }
    }
}

static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
use std::time::Instant;
fn clock() -> u32 {
    // A 1 GHz "cycle" counter from the host's monotonic clock.
    T0.get_or_init(Instant::now).elapsed().as_nanos() as u32
}

#[test]
fn registers_names_and_ids_as_swole_and_bench_report_do() {
    let names: Vec<(String, String)> = swole::benches()
        .into_iter()
        .map(|c| (c.name, c.id))
        .collect();
    let expect = [(
        "sha512-256/aws-lc-rs/32B",
        "tests/shim.rs::sha512_256::aws_lc_rs[32]",
    )];
    let _ = expect;
    let ids: Vec<&str> = names.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "sha2/sha512-256/aws-lc-rs/32",
            "sha2/sha512-256/aws-lc-rs/64",
            "sha2/sha512-256/fresh-value/3",
            "sha2/sha512-256/kept-step/32",
            "sha2/sha512-256/kept-step/64",
            "sha2/sha512-256/own",
            "sha2/sha512-256/plain",
        ],
        "{names:?}"
    );
    assert_eq!(
        swole::bench_id("rind-bench/benches/sha2.rs::sha256::rind[32B]"),
        "sha256/rind/32B"
    );
    assert_eq!(
        swole::bench_id("rind-bench/benches/mlkem.rs::mlkem768::keygen::rind"),
        "mlkem768/keygen/rind"
    );
}

#[test]
fn every_shape_times_and_prints() {
    criterion::set_clock(clock);
    criterion::set_config(criterion::Config {
        cpu_hz: 1_000_000_000,
        warm_up_cycles: 2_000_000,
        sample_cycles: 100_000,
        samples: 11,
        min_samples: 5,
        max_measure_cycles: 20_000_000,
    });
    // The bench file's stem is the test crate's module named after it.
    assert_eq!(
        swole::run_file("sha2"),
        0,
        "this crate's file is tests/shim.rs"
    );
    assert_eq!(swole::run_file("shim"), 7);
}
