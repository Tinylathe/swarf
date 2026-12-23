//! Measures a scan: cargo run --release --example time -- C:\ [threads]

use std::path::Path;
use swarf::scan::{Scan, prepare};
use swarf::{fmt, tree::ROOT};

fn main() {
    let mut args = std::env::args().skip(1);
    let place = args.next().expect("which folder?");
    let threads = args.next().map(|t| t.parse().expect("a number of threads"));
    let (root, links) = prepare(Path::new(&place)).expect("this folder can't be opened");
    let scan = match threads {
        Some(n) => Scan::with_threads(root, links, n),
        None => Scan::start(root, links),
    };
    scan.wait();
    let tree = scan.tree.read().unwrap();
    println!(
        "{place}: {} files, {} in {:.2} s, {} threads, {} folders closed, tree {}",
        fmt::count(tree.node(ROOT).files.into()),
        fmt::size(tree.node(ROOT).size),
        scan.millis() as f64 / 1000.0,
        threads.map_or("default".into(), |n: usize| n.to_string()),
        tree.denied,
        fmt::size(tree.memory() as u64),
    );
}
