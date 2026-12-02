// SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0

//! Puts `memory.x` on the linker's search path. cortex-m-rt's `link.x`
//! picks it up from there.

use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("memory.x", out.join("memory.x")).unwrap();
    println!("cargo::rustc-link-search={}", out.display());
    println!("cargo::rerun-if-changed=memory.x");
}
