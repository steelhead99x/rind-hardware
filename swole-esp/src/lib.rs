// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! The part of [swole]'s API that `rind-bench/benches` calls, for a target
//! swole cannot run on: one with no Valgrind, no perf counters, no process
//! to re-run per benchmark, and no command line, such as an ESP32.
//!
//! A dependent names this crate `swole` (`swole = { package =
//! "rind-bench-swole-esp", .. }`), so the bench files' `use swole::bench` and
//! the attribute's expansion, which calls `::swole::__private`, resolve here.
//! The attribute is swole's own `swole-macros`, at rind-bench's pin, so each
//! benchmark is set up and called as swole calls it: setup, `before` and
//! `after` steps outside the clock, a kept input borrowed across calls, a
//! fresh one built just before each call, or a benchmark timing itself.
//!
//! Each case is timed by criterion-esp's sampler ([`criterion::bench_timed`])
//! with the cycle counter the firmware installs there, and printed as its
//! `RB:` `result` line, under the ID `admin/bench-report`'s `bench_id` gives
//! swole's name (`sha256/rind/32B` for
//! `rind-bench/benches/sha2.rs::sha256::rind[32B]`), with swole's name beside
//! it as `"swole"`.
//!
//! Registration: swole collects `#[bench]` functions with `inventory`, whose
//! constructors ESP-IDF's target is not among. This crate's `inventory::submit!`
//! places its own constructor in `.ctors` when `target_os = "espidf"` (ESP-IDF's
//! linker script runs `.ctors`; an `.init_array` input leaves a gap between
//! `.flash.appdesc` and `.flash.rodata`) and in `.init_array` on host targets,
//! which glibc and Rust's test harness run, and links each benchmark into a
//! list [`benches`] reads.
//!
//! [swole]: https://github.com/kixel-ai/swole

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicPtr, Ordering};

pub use swole_macros::bench;

/// The sampler and output this crate runs on, for the firmware to configure.
pub use criterion;

/// How many times a benchmark that times itself runs its work, as a loop takes
/// it: `for _ in iterations`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Iterations(u64);

impl Iterations {
    /// The count.
    pub fn get(self) -> u64 {
        self.0
    }
}

impl IntoIterator for Iterations {
    type Item = u64;
    type IntoIter = core::ops::Range<u64>;

    fn into_iter(self) -> Self::IntoIter {
        0..self.0
    }
}

/// swole's `main`. The firmware runs the benchmarks itself ([`run_file`]), so
/// a bench file's own `main` only compiles.
pub fn main() {
    run_all();
}

/// One registered case, ready to set up: its swole name, its ID, what each
/// call processes, and its builder.
pub struct Listed {
    /// swole's name: `rind-bench/benches/sha2.rs::sha256::rind[32B]`.
    pub name: String,
    /// `admin/bench-report`'s ID of it: `sha256/rind/32B`.
    pub id: String,
    /// The bench file's stem: `sha2`.
    pub file: String,
    throughput: Option<criterion::Throughput>,
    build: Box<dyn FnOnce() -> Box<dyn __private::Sampler>>,
}

/// Every registered case, sorted by swole name as swole lists them.
pub fn benches() -> Vec<Listed> {
    let mut by_name = BTreeMap::new();
    let mut node = __private::HEAD.load(Ordering::Acquire);
    while !node.is_null() {
        // SAFETY: nodes are statics, linked once each by `register`.
        let n = unsafe { &*node };
        let b = &n.value;
        let file = file_of(b.file);
        let stem = file
            .rsplit('/')
            .next()
            .unwrap_or(&file)
            .trim_end_matches(".rs")
            .to_string();
        let path = path_in_file(b.module, &stem);
        for case in (b.cases)() {
            let base = if path.is_empty() {
                format!("{file}::{}", b.name)
            } else {
                format!("{file}::{path}::{}", b.name)
            };
            let name = match &case.arg {
                Some(arg) => format!("{base}[{arg}]"),
                None => base,
            };
            let id = bench_id(&name);
            let throughput = case.throughput.and_then(|t| match (t.unit, t.amount) {
                ("bytes", Some(n)) => Some(criterion::Throughput::Bytes(n)),
                ("items", Some(n)) => Some(criterion::Throughput::Elements(n)),
                _ => None,
            });
            let listed = Listed {
                name: name.clone(),
                id,
                file: stem.clone(),
                throughput,
                build: case.build,
            };
            assert!(
                by_name.insert(name.clone(), listed).is_none(),
                "two benchmarks are named {name}"
            );
        }
        node = n.next.load(Ordering::Acquire);
    }
    by_name.into_values().collect()
}

/// `file!()` from `rind-bench/` on, as swole names it from rind's workspace:
/// the firmware includes the file by a relative `#[path]`, so `file!()` holds
/// its own route there.
fn file_of(file: &str) -> String {
    let file = file.replace('\\', "/");
    match file.rfind("rind-bench/") {
        Some(i) => file[i..].to_string(),
        None => file,
    }
}

/// The module path inside the bench file: `module_path!()` after the file's
/// own module, which the firmware names after the file's stem.
fn path_in_file(module: &str, stem: &str) -> String {
    let segs: Vec<&str> = module.split("::").collect();
    match segs.iter().position(|s| *s == stem) {
        Some(i) => segs[i + 1..].join("::"),
        None => segs.get(1..).map(|s| s.join("::")).unwrap_or_default(),
    }
}

/// admin/bench-report's `bench_id`: the path after the file, `/` for `::`
/// and `-` for `_`, then the argument.
pub fn bench_id(name: &str) -> String {
    let path = name.split_once("::").map_or(name, |(_, p)| p);
    let (path, arg) = match path.find('[') {
        Some(i) if path.ends_with(']') => (&path[..i], Some(&path[i + 1..path.len() - 1])),
        _ => (path, None),
    };
    let path = path.replace("::", "/").replace('_', "-");
    match arg {
        Some(arg) => format!("{path}/{arg}"),
        None => path,
    }
}

/// Runs every registered case of the bench file `stem` (`sha2`), in swole's
/// order, through criterion-esp; returns how many were found.
pub fn run_file(stem: &str) -> usize {
    let mut n = 0;
    for case in benches().into_iter().filter(|c| c.file == stem) {
        run_case(case);
        n += 1;
    }
    n
}

/// Runs every registered case.
pub fn run_all() -> usize {
    let all = benches();
    let n = all.len();
    all.into_iter().for_each(run_case);
    n
}

/// Lists the registered cases' IDs and names as `RB:` `listed` lines,
/// without setting any up.
pub fn list() {
    for c in benches() {
        criterion::emit(&format!(
            "{{\"type\":\"listed\",\"id\":{},\"swole\":{}}}",
            quote(&c.id),
            quote(&c.name)
        ));
    }
}

fn run_case(case: Listed) {
    let extra = format!(",\"swole\":{}", quote(&case.name));
    // The setup runs only when the case is not filtered or excluded out.
    let mut build = Some(case.build);
    let mut sampler: Option<Box<dyn __private::Sampler>> = None;
    criterion::bench_timed(case.id, case.throughput, &extra, move |iters| {
        let s = sampler.get_or_insert_with(|| (build.take().expect("built once"))());
        s.time(iters)
    });
}

fn quote(s: &str) -> String {
    let mut q = String::with_capacity(s.len() + 2);
    q.push('"');
    for c in s.chars() {
        match c {
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            c if (c as u32) < 0x20 => q.push_str(&format!("\\u{:04x}", c as u32)),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

/// What `#[bench]`'s expansion calls, with swole's signatures.
#[doc(hidden)]
pub mod __private {
    use core::fmt::Display;
    use std::time::Duration;

    pub use core::hint::black_box;

    use super::{AtomicPtr, Ordering};
    use crate::Iterations;

    /// One `#[bench]` function, as swole registers it.
    pub struct Bench {
        pub file: &'static str,
        pub module: &'static str,
        pub name: &'static str,
        pub cases: fn() -> Vec<Case>,
    }

    /// A registered benchmark, linked into [`HEAD`]'s list by its constructor.
    pub struct Node {
        pub value: Bench,
        pub next: AtomicPtr<Node>,
    }

    pub(crate) static HEAD: AtomicPtr<Node> = AtomicPtr::new(core::ptr::null_mut());

    /// Links `node` into the list; each node's constructor calls it once.
    pub fn register(node: &'static Node) {
        let ptr = node as *const Node as *mut Node;
        let mut head = HEAD.load(Ordering::Acquire);
        loop {
            node.next.store(head, Ordering::Relaxed);
            match HEAD.compare_exchange_weak(head, ptr, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return,
                Err(h) => head = h,
            }
        }
    }

    /// swole's `inventory`, reduced to `submit!` on a constructor in `.ctors`
    /// (ESP-IDF) or `.init_array` (host).
    pub mod inventory {
        pub use crate::__swole_esp_submit as submit;
    }

    pub struct Case {
        pub(crate) arg: Option<String>,
        pub(crate) throughput: Option<Throughput>,
        pub(crate) build: Box<dyn FnOnce() -> Box<dyn Sampler>>,
    }

    #[derive(Clone, Copy)]
    pub struct Throughput {
        pub(crate) unit: &'static str,
        pub(crate) amount: Option<u64>,
    }

    pub fn bytes<N: TryInto<u64>>(n: N) -> Throughput {
        Throughput {
            unit: "bytes",
            amount: n.try_into().ok(),
        }
    }

    pub fn items<N: TryInto<u64>>(n: N) -> Throughput {
        Throughput {
            unit: "items",
            amount: n.try_into().ok(),
        }
    }

    pub fn amount<A: Clone, N>(arg: &A, amount: impl FnOnce(A) -> N) -> N {
        amount(arg.clone())
    }

    /// A case set up: `time(n)` makes `n` calls and returns the cycles of
    /// criterion-esp's counter their timed parts took.
    pub trait Sampler {
        fn time(&mut self, iterations: u64) -> u32;
    }

    fn now() -> u32 {
        criterion::now()
    }

    /// A self-timed benchmark's `Duration` in cycles at the configured clock.
    fn cycles(d: Duration) -> u32 {
        let hz = u128::from(criterion::config().cpu_hz);
        u32::try_from(d.as_nanos() * hz / 1_000_000_000).unwrap_or(u32::MAX)
    }

    /// As swole's `Fresh`: every call takes its own input, built before it.
    struct Fresh<M, F> {
        make: M,
        call: F,
        setup: bool,
    }

    impl<I, O, M: FnMut() -> I, F: FnMut(I) -> O> Sampler for Fresh<M, F> {
        fn time(&mut self, iterations: u64) -> u32 {
            if !self.setup && !core::mem::needs_drop::<I>() && !core::mem::needs_drop::<O>() {
                // Clones with nothing to drop: one clock around the sample.
                let mut inputs: Vec<I> = (0..iterations).map(|_| (self.make)()).collect();
                let start = now();
                for input in inputs.drain(..) {
                    black_box((self.call)(input));
                }
                return now().wrapping_sub(start);
            }
            let mut total = 0u32;
            for _ in 0..iterations {
                let input = (self.make)();
                let start = now();
                let output = black_box((self.call)(input));
                total = total.wrapping_add(now().wrapping_sub(start));
                drop(output);
            }
            total
        }
    }

    type Step<I> = Box<dyn FnMut(&mut I)>;

    /// As swole's `Kept`: one input borrowed across calls, steps outside the clock.
    struct Kept<I, F> {
        input: I,
        call: F,
        before: Option<Step<I>>,
        after: Option<Step<I>>,
    }

    impl<I, O, F: FnMut(&mut I) -> O> Sampler for Kept<I, F> {
        fn time(&mut self, iterations: u64) -> u32 {
            if self.before.is_none() && self.after.is_none() && !core::mem::needs_drop::<O>() {
                let start = now();
                for _ in 0..iterations {
                    black_box((self.call)(&mut self.input));
                }
                return now().wrapping_sub(start);
            }
            let mut total = 0u32;
            for _ in 0..iterations {
                if let Some(before) = &mut self.before {
                    before(&mut self.input);
                }
                let start = now();
                let output = black_box((self.call)(&mut self.input));
                total = total.wrapping_add(now().wrapping_sub(start));
                drop(output);
                if let Some(after) = &mut self.after {
                    after(&mut self.input);
                }
            }
            total
        }
    }

    struct FreshTimed<M, F> {
        make: M,
        call: F,
    }

    impl<I, M: FnMut() -> I, F: FnMut(I, Iterations) -> Duration> Sampler for FreshTimed<M, F> {
        fn time(&mut self, iterations: u64) -> u32 {
            let input = (self.make)();
            cycles((self.call)(input, Iterations(iterations)))
        }
    }

    struct KeptTimed<I, F> {
        input: I,
        call: F,
    }

    impl<I, F: FnMut(&mut I, Iterations) -> Duration> Sampler for KeptTimed<I, F> {
        fn time(&mut self, iterations: u64) -> u32 {
            cycles((self.call)(&mut self.input, Iterations(iterations)))
        }
    }

    pub fn fresh<I: 'static, O: 'static>(
        make: impl FnMut() -> I + 'static,
        call: impl FnMut(I) -> O + 'static,
    ) -> Box<dyn Sampler> {
        Box::new(Fresh {
            make,
            call,
            setup: true,
        })
    }

    pub fn cloned<I: 'static, O: 'static>(
        make: impl FnMut() -> I + 'static,
        call: impl FnMut(I) -> O + 'static,
    ) -> Box<dyn Sampler> {
        Box::new(Fresh {
            make,
            call,
            setup: false,
        })
    }

    pub fn kept<I: 'static, O: 'static>(
        input: I,
        call: impl FnMut(&mut I) -> O + 'static,
        before: Option<Step<I>>,
        after: Option<Step<I>>,
    ) -> Box<dyn Sampler> {
        Box::new(Kept {
            input,
            call,
            before,
            after,
        })
    }

    pub fn fresh_timed<I: 'static>(
        make: impl FnMut() -> I + 'static,
        call: impl FnMut(I, Iterations) -> Duration + 'static,
    ) -> Box<dyn Sampler> {
        Box::new(FreshTimed { make, call })
    }

    pub fn kept_timed<I: 'static>(
        input: I,
        call: impl FnMut(&mut I, Iterations) -> Duration + 'static,
    ) -> Box<dyn Sampler> {
        Box::new(KeptTimed { input, call })
    }

    pub fn step<I>(step: impl FnMut(&mut I) + 'static) -> Option<Step<I>> {
        Some(Box::new(step))
    }

    pub const fn relative(path: &str) -> bool {
        match path.as_bytes() {
            [b'/' | b'\\', ..] => false,
            [_, b':', ..] => false,
            _ => true,
        }
    }

    pub fn single(
        throughput: Option<Throughput>,
        build: impl FnOnce() -> Box<dyn Sampler> + 'static,
    ) -> Vec<Case> {
        vec![Case {
            arg: None,
            throughput,
            build: Box::new(build),
        }]
    }

    pub fn each<A: Display, B: FnOnce() -> Box<dyn Sampler> + 'static>(
        args: impl IntoIterator<Item = A>,
        make: impl Fn(A) -> (Option<Throughput>, B),
    ) -> Vec<Case> {
        args.into_iter()
            .map(|arg| {
                let shown = arg.to_string();
                let (throughput, build) = make(arg);
                Case {
                    arg: Some(shown),
                    throughput,
                    build: Box::new(build),
                }
            })
            .collect()
    }
}

/// `inventory::submit!` for one `Bench`: a static node, and a constructor
/// (`.ctors` on ESP-IDF, `.init_array` on the host) that links it in before `main`.
#[doc(hidden)]
#[macro_export]
macro_rules! __swole_esp_submit {
    ($($value:tt)*) => {
        const _: () = {
            static NODE: $crate::__private::Node = $crate::__private::Node {
                value: $($value)*,
                next: ::core::sync::atomic::AtomicPtr::new(::core::ptr::null_mut()),
            };
            #[used]
            #[cfg_attr(target_os = "espidf", unsafe(link_section = ".ctors"))]
            #[cfg_attr(not(target_os = "espidf"), unsafe(link_section = ".init_array"))]
            static CTOR: unsafe extern "C" fn() = {
                unsafe extern "C" fn ctor() {
                    $crate::__private::register(&NODE);
                }
                ctor
            };
        };
    };
}
