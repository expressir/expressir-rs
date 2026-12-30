//! Corpus benchmark: the VM-first stage split — raw parse, normalize,
//! extract (`model_json`) and wire serialization — summed over the
//! files given on the command line.
//!
//! The production parse entry (`ParsedTree::parse`) runs the parsanol
//! bytecode VM first (expressir-rs#264, parsanol-rs#1134). The
//! raw-parse arm therefore drives `BytecodeVM::run` directly with the
//! same arena setup and full-match contract as `ParsedTree::parse_vm`,
//! then the cumulative arms follow the pipeline
//! `ParsedTree::parse` (VM parse + normalize) → `to_model_json`
//! (extract) → `serde_json::to_string` (wire string).
//!
//! Runs `RUNS` rounds with the arm order rotated per round, so drifting
//! host load spreads over every arm instead of penalising whichever arm
//! happens to run last. Each pass reports wall time and process CPU
//! time (user + system); the stage attribution and shares are computed
//! from the best-of-N CPU time, which stays additive when the shared
//! box is loaded, while wall best-of-N is printed for reference.
//!
//! The pre-VM split measured the packrat walker as the raw-parse arm;
//! compare the rows by their labels, not the arm implementation.
//!
//! Usage: `cargo run --release --example corpus_bench -- <file.exp>...`

use std::time::Instant;

use expressir::ParsedTree;
use parsanol::portable::bytecode::{BytecodeVM, VMConfig};
use parsanol::portable::{compile_bytecode, AstArena, Program};

const RUNS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arm {
    RawVm,
    ParseNormalize,
    ModelJson,
    ModelJsonString,
}

const ARMS: [Arm; 4] = [
    Arm::RawVm,
    Arm::ParseNormalize,
    Arm::ModelJson,
    Arm::ModelJsonString,
];

fn arm_index(arm: Arm) -> usize {
    match arm {
        Arm::RawVm => 0,
        Arm::ParseNormalize => 1,
        Arm::ModelJson => 2,
        Arm::ModelJsonString => 3,
    }
}

fn arm_name(arm: Arm) -> &'static str {
    match arm {
        Arm::RawVm => "raw_vm",
        Arm::ParseNormalize => "parse_normalize",
        Arm::ModelJson => "model_json",
        Arm::ModelJsonString => "model_json_string",
    }
}

/// Process CPU seconds (user + system). The benchmark is single
/// threaded, so this is the exact work done, independent of how much
/// scheduling the shared host gives the process.
#[cfg(unix)]
fn cpu_seconds() -> f64 {
    #[cfg(target_os = "macos")]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 12;
    #[cfg(not(target_os = "macos"))]
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;

    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }

    extern "C" {
        fn clock_gettime(clk_id: i32, tp: *mut Timespec) -> i32;
    }

    let mut ts = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, properly aligned `timespec` for the call.
    let rc = unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    assert_eq!(rc, 0, "clock_gettime(CLOCK_PROCESS_CPUTIME_ID) failed");
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// Fallback for targets without `clock_gettime`: wall time since start.
#[cfg(not(unix))]
fn cpu_seconds() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Run one arm over the corpus. Returns `(wall_secs, cpu_secs, vm_files)`
/// where `vm_files` counts raw `parse_with_vm` full matches (`RawVm`
/// only).
fn run_arm(arm: Arm, program: &Program, sources: &[String]) -> (f64, f64, usize) {
    let wall0 = Instant::now();
    let cpu0 = cpu_seconds();
    let mut vm_ok = 0usize;
    for source in sources {
        match arm {
            // Raw parse only (VM): the bytecode VM on a fresh arena
            // with the same arena setup and full-match contract as
            // `ParsedTree::parse_vm` (which drives `BytecodeVM::run`
            // directly, skipping `parse_with_vm`'s unused
            // furthest-failure diagnostics). No normalize.
            Arm::RawVm => {
                let mut arena = AstArena::for_input(source.len());
                arena.set_input(source.to_string());
                let mut vm = BytecodeVM::new(program, source, &mut arena, VMConfig::default());
                if let Ok(result) = vm.run() {
                    if result.end_pos == source.len() {
                        std::hint::black_box(&result.value);
                        vm_ok += 1;
                    }
                }
            }
            // + normalize: `ParsedTree::parse` runs the VM first and
            // then `to_parslet_compatible` over the raw tree.
            Arm::ParseNormalize => {
                let tree = ParsedTree::parse(source).expect("parse");
                std::hint::black_box(tree.root());
            }
            // + extract: `to_model_json` emits the wire value tree.
            Arm::ModelJson => {
                let tree = ParsedTree::parse(source).expect("parse");
                let value = tree.to_model_json("x.exp").expect("model json");
                std::hint::black_box(&value);
            }
            // + wire string: `serde_json::to_string`.
            Arm::ModelJsonString => {
                let tree = ParsedTree::parse(source).expect("parse");
                let value = tree.to_model_json("x.exp").expect("model json");
                let string = serde_json::to_string(&value).expect("json string");
                std::hint::black_box(&string);
            }
        }
    }
    (wall0.elapsed().as_secs_f64(), cpu_seconds() - cpu0, vm_ok)
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    assert!(!paths.is_empty(), "usage: corpus_bench <file.exp>...");
    let sources: Vec<String> = paths
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("read"))
        .collect();
    let bytes: usize = sources.iter().map(|s| s.len()).sum();
    println!("{} files, {} bytes", paths.len(), bytes);

    let program = compile_bytecode(expressir::grammar().clone())
        .expect("embedded EXPRESS grammar compiles to bytecode");

    // Rounds rotate the arm order (Latin square) so drifting host load
    // spreads over every arm instead of penalising whichever arm runs
    // last. Best-of-N is taken per arm for wall and CPU separately.
    let mut best_wall = [f64::MAX; 4];
    let mut best_cpu = [f64::MAX; 4];
    let mut vm_files = paths.len();
    for round in 0..RUNS {
        let mut parts = Vec::with_capacity(ARMS.len());
        for i in 0..ARMS.len() {
            let arm = ARMS[(i + round) % ARMS.len()];
            let (wall, cpu, vm_ok) = run_arm(arm, &program, &sources);
            let idx = arm_index(arm);
            best_wall[idx] = best_wall[idx].min(wall);
            best_cpu[idx] = best_cpu[idx].min(cpu);
            if arm == Arm::RawVm {
                vm_files = vm_files.min(vm_ok);
            }
            parts.push(format!("{} wall={wall:.2} cpu={cpu:.2}", arm_name(arm)));
        }
        println!("round {round}: {}", parts.join(" | "));
    }
    println!(
        "vm_first_files: {vm_files}/{} (raw parse_with_vm full match)",
        paths.len()
    );

    let raw = arm_index(Arm::RawVm);
    let pn = arm_index(Arm::ParseNormalize);
    let mj = arm_index(Arm::ModelJson);
    let ms = arm_index(Arm::ModelJsonString);

    let full_cpu = best_cpu[ms];
    let normalize_cpu = best_cpu[pn] - best_cpu[raw];
    let extract_cpu = best_cpu[mj] - best_cpu[pn];
    let model_json_cpu = best_cpu[mj] - best_cpu[raw];
    let stringify_cpu = best_cpu[ms] - best_cpu[mj];

    println!("best of {RUNS} (cumulative arms; cpu shares of full cpu):");
    println!(
        "  raw parse only (VM)                  : cpu {:5.2} s ({:5.1}%)  wall {:5.2} s",
        best_cpu[raw],
        100.0 * best_cpu[raw] / full_cpu,
        best_wall[raw]
    );
    println!(
        "  + normalize (ParsedTree::parse)      : cpu {:5.2} s (+{normalize_cpu:5.2} s, {:5.1}%)  wall {:5.2} s",
        best_cpu[pn],
        100.0 * normalize_cpu / full_cpu,
        best_wall[pn]
    );
    println!(
        "  + model_json (extract)               : cpu {:5.2} s (+{extract_cpu:5.2} s, {:5.1}%)  wall {:5.2} s",
        best_cpu[mj],
        100.0 * extract_cpu / full_cpu,
        best_wall[mj]
    );
    println!(
        "  + serde_json::to_string              : cpu {:5.2} s (+{stringify_cpu:5.2} s, {:5.1}%)  wall {:5.2} s",
        best_cpu[ms],
        100.0 * stringify_cpu / full_cpu,
        best_wall[ms]
    );
    println!("pre-VM table rows (normalize + extract merged):");
    println!(
        "  raw parse only (VM)                  : cpu {:5.2} s ({:5.1}%)  wall {:5.2} s",
        best_cpu[raw],
        100.0 * best_cpu[raw] / full_cpu,
        best_wall[raw]
    );
    println!(
        "  + model_json (normalize + extract)   : cpu {:5.2} s (+{model_json_cpu:5.2} s, {:5.1}%)  wall {:5.2} s",
        best_cpu[mj],
        100.0 * model_json_cpu / full_cpu,
        best_wall[mj]
    );
    println!(
        "  + serde_json::to_string              : cpu {:5.2} s (+{stringify_cpu:5.2} s, {:5.1}%)  wall {:5.2} s",
        best_cpu[ms],
        100.0 * stringify_cpu / full_cpu,
        best_wall[ms]
    );
}
