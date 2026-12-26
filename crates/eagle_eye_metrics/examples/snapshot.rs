//! Prints the configuration of the Mac, one snapshot, and the cost of each
//! sample.
//!
//! ```sh
//! cargo run --release -p eagle_eye_metrics --example snapshot
//! ```

use std::{
    thread,
    time::{Duration, Instant},
};

use eagle_eye_metrics::{Sampler, SystemConfiguration};

const SAMPLES: u32 = 5;

fn main() {
    let start = Instant::now();
    let configuration = SystemConfiguration::read();
    println!("Configuration: {:.1?}", start.elapsed());
    println!("{configuration:#?}");

    let start = Instant::now();
    let mut sampler = Sampler::new();
    println!("Startup: {:.1?}", start.elapsed());

    let mut total = Duration::ZERO;
    for index in 1..=SAMPLES {
        thread::sleep(Duration::from_secs(1));
        let start = Instant::now();
        let mut snapshot = sampler.sample();
        total += start.elapsed();
        if index < SAMPLES {
            continue;
        }

        let readable = snapshot
            .processes
            .iter()
            .filter(|process| process.usage.is_some())
            .count();
        println!(
            "Processes: {} ({readable} readable)",
            snapshot.processes.len()
        );
        snapshot.processes.sort_by(|a, b| {
            let cpu = |sample: &eagle_eye_metrics::ProcessSample| {
                sample.usage.map_or(0.0, |usage| usage.cpu_percent)
            };
            cpu(b).total_cmp(&cpu(a))
        });
        snapshot.processes.truncate(3);
        println!("{snapshot:#?}");
    }
    println!("Average sample: {:.2?}", total / SAMPLES);
}
