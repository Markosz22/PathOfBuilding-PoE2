//! Offline Rust actor batch. Each supplied file is one captured build and
//! contains ordered, resolved modifier rows and independent Lua expectations.
//! Only the verifier consumes expected values. The timed loop has no Lua,
//! file access, parsing, allocations or cached results.
#[path = "../src/modifiers.rs"]
mod modifiers;
#[path = "../src/resources.rs"]
mod resources;
use resources::*;
use std::hint::black_box;
use std::time::Instant;

type PoolBits = ([u64; 7], [u8; 3], u8);
type ActorBits = ([u64; 7], u16, [Option<u64>; 3], PoolBits);

fn bits(result: PoolResult) -> PoolBits {
    let [life, mana, spirit] = result.pools;
    (
        [
            result.low,
            result.full,
            life,
            mana,
            spirit,
            result.final_life,
            result.lowest,
        ]
        .map(f64::to_bits),
        result.overrides,
        result.ci,
    )
}

fn actor_bits(a: ActorResult) -> ActorBits {
    let [strength, dex, intelligence] = a.stats;
    (
        [
            strength,
            dex,
            intelligence,
            a.lowest,
            a.total,
            a.devotion,
            a.tribute,
        ]
        .map(f64::to_bits),
        a.conditions,
        a.bonuses.map(|x| x.map(f64::to_bits)),
        bits(a.pools),
    )
}

fn check_markers(counts: [usize; 2], actor: &ActorResult) {
    for (count, index) in counts.into_iter().zip([0, 2]) {
        assert_eq!(
            count,
            usize::from(actor.bonuses[index].is_some()),
            "Missing or duplicate bonus position"
        );
    }
}

fn main() {
    let files = std::env::args().skip(1);
    assert!(files.len() > 0, "Pass one or more captured TSV files");
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        let start = Instant::now();
        let mut cases: Vec<(&str, ActorResult, ActorBuckets)> = Vec::new();
        let mut context = None;
        let mut count = 0;
        let mut markers = [0; 2];
        let mut unique = std::collections::HashSet::new();
        let mut signature = Vec::new();
        let mut accuracy = None;
        let mut awaiting_attributes = false;
        for line in source.lines() {
            let fields = line.split('\t').collect::<Vec<_>>();
            let f = |i: usize| fields[i].parse::<f64>().unwrap();
            let n = |i: usize| fields[i].parse::<i64>().unwrap();
            let flag = |i| {
                let v = n(i);
                assert!((0..=1).contains(&v));
                v as u8
            };
            match fields[0] {
                "H" => {
                    assert_eq!(fields.len(), 16);
                    assert!(!awaiting_attributes);
                    if let Some((_, actor, _)) = cases.last() {
                        check_markers(markers, actor);
                        unique.insert(std::mem::take(&mut signature));
                    }
                    markers = [0; 2];
                    awaiting_attributes = true;
                    let ctx = (n(3), f(2), f(4));
                    assert_eq!(*context.get_or_insert(ctx), ctx);
                    cases.push((
                        fields[1],
                        ActorResult {
                            pools: PoolResult {
                                low: f(5),
                                full: f(6),
                                pools: [f(7), f(8), f(9)],
                                final_life: f(10),
                                lowest: f(11),
                                overrides: [flag(12), flag(13), flag(14)],
                                ci: flag(15),
                            },
                            ..Default::default()
                        },
                        std::array::from_fn(|_| Vec::new()),
                    ));
                }
                "A" => {
                    assert!(awaiting_attributes);
                    awaiting_attributes = false;
                    assert_eq!(fields.len(), 13);
                    let a = &mut cases.last_mut().unwrap().1;
                    a.stats = [f(1), f(2), f(3)];
                    a.lowest = f(4);
                    a.total = f(5);
                    a.devotion = f(6);
                    a.tribute = f(7);
                    a.bonuses = [8, 9, 10].map(|i| (fields[i] != "-").then(|| f(i)));
                    assert_eq!(*accuracy.get_or_insert(f(11)), f(11));
                    a.conditions = n(12).try_into().unwrap();
                }
                "M" => {
                    assert!(!awaiting_attributes);
                    assert_eq!(fields.len(), 7);
                    signature.push(line);
                    if let 16..=17 = n(6) {
                        markers[(n(6) - 16) as usize] += 1;
                    }
                    cases.last_mut().unwrap().2[n(1) as usize].push(
                        PoolMod::new(f(2), n(3), n(4), f(5), n(6).try_into().unwrap()).unwrap(),
                    );
                    count += 1;
                }
                _ => panic!("invalid line {line}"),
            }
        }
        let (mask, level, low) = context.unwrap();
        assert_eq!(cases[0].0, "base");
        assert!(cases.len() > 1);
        check_markers(markers, &cases.last().unwrap().1);
        unique.insert(signature);
        let distinct = unique.len();
        let decoded = start.elapsed();
        let begin = Instant::now();
        assert!(!awaiting_attributes);
        let base = CompiledActor::new(cases[0].2.clone(), mask, level, low, accuracy.unwrap());
        let mut rows = Vec::new();
        let mut expected = Vec::new();
        for (label, result, buckets) in cases {
            rows.push(base.compile(buckets));
            expected.push((label, actor_bits(result)));
        }
        let compiled = begin.elapsed();
        let changed: usize = rows.iter().map(|r| r.changed_buckets()).sum();
        let mut out = vec![ActorResult::default(); rows.len()];
        let mut passes = 0;
        for _ in 0..3 {
            base.evaluate_many(&rows, &mut out);
            for ((label, target), output) in expected.iter().zip(&out) {
                assert_eq!(actor_bits(*output), *target, "{file} {label}");
                passes += 1;
            }
            rows.reverse();
            expected.reverse();
        }
        let repeats = (2_000_000 / rows.len()).max(1);
        let start = Instant::now();
        for _ in 0..repeats {
            black_box(&base).evaluate_many(black_box(&rows), black_box(&mut out));
            black_box(&out);
        }
        let ns = start.elapsed().as_secs_f64() * 1e9 / (repeats * rows.len()) as f64;
        println!(
            "{file} cases={} distinct_inputs={distinct} mods={count} changed_buckets={changed} verified={passes} decode={decoded:?} compile={compiled:?} replay_ns={ns:.2}",
            rows.len()
        );
    }
}
