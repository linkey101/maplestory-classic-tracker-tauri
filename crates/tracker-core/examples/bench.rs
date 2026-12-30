use std::time::Instant;
use tracker_core::{parse_pickup_line, validate_reading};

fn main() {
    let t = Instant::now();
    let mut n = 0;
    for _ in 0..100_000 {
        if parse_pickup_line("You have gained mesos (+24)").is_some() {
            n += 1;
        }
    }
    println!("Rust parse pickup x100k: {:.1} ms ({n})", t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    let mut n = 0;
    for _ in 0..10_000 {
        if validate_reading(5_807, 52.60).accepted {
            n += 1;
        }
    }
    println!("Rust validate EXP reading x10k: {:.1} ms ({n})", t.elapsed().as_secs_f64() * 1000.0);
}
