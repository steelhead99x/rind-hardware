// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! The ESP32-S3 image's bench files (`esp32/src/benches`) on the host, as
//! the firmware builds them: against the `swole` shim, with no `cfg(graviola)`,
//! `cfg(aws_lc_rs)`, or `cfg(verified_garbage)`, as on Xtensa. It checks that
//! every row builds and runs, and prints the `RB:` lines the firmware would,
//! timed by the host's clock. `--list` lists the rows without running them.
//!
//! `cargo run --release --features all -- --list`

#[path = "../../esp32/src/benches/mod.rs"]
mod benches;

use std::sync::OnceLock;
use std::time::Instant;

static T0: OnceLock<Instant> = OnceLock::new();

/// A 1 GHz counter from the host's monotonic clock, wrapping as CCOUNT does.
fn clock() -> u32 {
    T0.get_or_init(Instant::now).elapsed().as_nanos() as u32
}

fn main() {
    let list = std::env::args().any(|a| a == "--list");
    swole::criterion::set_clock(clock);
    swole::criterion::set_config(swole::criterion::Config {
        cpu_hz: 1_000_000_000,
        warm_up_cycles: 1_000_000,
        sample_cycles: 200_000,
        samples: 5,
        min_samples: 3,
        max_measure_cycles: 5_000_000,
    });
    if let Ok(filter) = std::env::var("RIND_BENCH_FILTER") {
        swole::criterion::set_filter(filter.split(',').map(str::to_string).collect());
    }
    let mut total = 0;
    for file in benches::FILES {
        swole::criterion::emit(&format!("{{\"type\":\"bench\",\"file\":\"{file}\"}}"));
        if list {
            let rows: Vec<_> = swole::benches()
                .into_iter()
                .filter(|c| c.file == *file)
                .collect();
            for c in &rows {
                swole::criterion::emit(&format!(
                    "{{\"type\":\"listed\",\"id\":\"{}\",\"swole\":\"{}\"}}",
                    c.id, c.name
                ));
            }
            assert!(!rows.is_empty(), "{file}: no rows registered");
            total += rows.len();
        } else {
            let n = swole::run_file(file);
            assert!(n > 0, "{file}: no rows registered");
            total += n;
        }
    }
    swole::criterion::emit(&format!("{{\"type\":\"done\",\"rows\":{total}}}"));
}
