//! Repeated hits for CalcDefence.simulateHits. The UI breakdown still uses
//! reducePoolsByDamage. Here only the state carried between hits is needed.

type Damage = [f64; 5]; // Physical, Lightning, Cold, Fire, Chaos
const CHAOS: usize = 4;
const WARD: usize = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct Ally {
    remaining: f64,
    fraction: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pools {
    life: f64,
    mana: f64,
    es: f64,
    ward: f64,
    aegis: Damage,
    elemental: f64,
    shared: f64,
    guard: Damage,
    shared_guard: f64,
    allies: [Ally; 7],
    deferred: f64,
    low_deferred: f64,
    recoup: Damage,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Simulation {
    initial: Pools,
    damage: Damage,
    guard_rate: Damage,
    shared_rate: f64,
    bypass: Damage,
    mom: Damage,
    max_life: f64,
    prevention: f64,
    low_prevention: f64,
    arctic_hits: f64,
    arctic_mitigation: f64,
    gain: [f64; 4],
    max_damage: f64,
    speed: f64,
    max_iterations: u32,
    ally_count: u32,
    double_chaos: u8,
    eternal: u8,
    ward_applies: u8,
    prevent: u8,
    below_half: u8,
    gain_on_hit: u8,
    record: u8,
}

// LuaJIT min/max return the second operand for unordered values and ties.
fn min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
fn max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

fn absorb(damage: &mut f64, pool: &mut f64, rate: Option<f64>) {
    if *pool > 0. {
        let eligible = match rate {
            Some(percent) => *damage * percent / 100.,
            None => *damage,
        };
        let taken = min(eligible, *pool);
        *pool -= taken;
        *damage -= taken;
    }
}

impl Pools {
    fn recover(&mut self, cfg: &Simulation, times: f64, cap: f64) {
        let initial = &cfg.initial;
        self.life = min(self.life + cfg.gain[0] * times, initial.life * cap);
        self.mana = min(self.mana + cfg.gain[1] * times, initial.mana * cap);
        self.es = min(self.es + cfg.gain[2] * times, initial.es * cap);
        self.ward = min(self.ward + cfg.gain[WARD] * times, initial.ward * cap);
    }

    fn hit(&mut self, cfg: &Simulation, mut damage: Damage) -> f64 {
        // Shared pools are consumed in conversion order, ES and life in reverse.
        for (i, d) in damage.iter_mut().enumerate() {
            if cfg.damage[i] <= 0. {
                continue;
            }
            for ally in &mut self.allies[..cfg.ally_count as usize] {
                if ally.remaining > 0. {
                    let taken = min(*d * ally.fraction, ally.remaining);
                    ally.remaining -= taken;
                    *d -= taken;
                }
            }
            self.recoup[i] += *d;
            absorb(d, &mut self.aegis[i], None);
            if (1..=3).contains(&i) {
                absorb(d, &mut self.elemental, None);
            }
            absorb(d, &mut self.shared, None);
            absorb(d, &mut self.guard[i], Some(cfg.guard_rate[i]));
            absorb(d, &mut self.shared_guard, Some(cfg.shared_rate));
        }
        let mut overkill = 0.;
        let half = cfg.max_life * 0.5;
        let prevent = cfg.prevention / 100.;
        let low = cfg.low_prevention / 100.;
        for (i, mut d) in damage.into_iter().enumerate().rev() {
            if d <= 0. || d.is_nan() {
                continue;
            }
            let scale = if i == CHAOS && cfg.double_chaos != 0 {
                2.
            } else {
                1.
            };
            let bypass = cfg.bypass[i];
            let above = max(self.life - half, 0.) / (1. - prevent);
            let hit_pool = above + min(self.life, half) / (1. - low) / (1. - prevent);
            let mom = cfg.mom[i];
            let mana_pool = if mom < 1. {
                min(hit_pool / (1. - mom) - hit_pool, self.mana)
            } else {
                self.mana
            };
            if self.es > 0. && cfg.eternal != 0 {
                let taken = min(d, self.es / (1. - bypass) / scale);
                self.es -= taken * (1. - bypass) * scale;
                d -= taken;
            } else if self.es > 0. && bypass < 1. {
                let es_pool = if bypass > 0. {
                    let combined = mana_pool + hit_pool;
                    min(combined / bypass * scale - combined, self.es)
                } else {
                    self.es
                };
                let taken = min(d * (1. - bypass), es_pool / scale);
                self.es -= taken * scale;
                d -= taken;
            }
            if mom > 0. && self.mana > 0. {
                let taken = min(d * mom, mana_pool);
                self.mana -= taken;
                d -= taken;
            }
            if cfg.prevent != 0 {
                let available = above + max(min(self.life, half), 0.) / (1. - low) / (1. - prevent);
                if available < d {
                    overkill = overkill + d - available;
                    d = available;
                }
                if cfg.below_half != 0 {
                    let split = min(d, above);
                    self.deferred += split * prevent;
                    self.life -= split * (1. - prevent);
                    d -= split;
                    if self.life <= half {
                        let amount = d * prevent;
                        self.deferred += amount;
                        d -= amount;
                        let amount = d * low;
                        self.low_deferred += amount;
                        d -= amount;
                    }
                } else {
                    let amount = d * cfg.prevention / 100.;
                    self.deferred += amount;
                    d -= amount;
                }
            }
            if self.life > 0. {
                let taken = min(d, self.life - 1.);
                self.life -= taken;
                d -= taken;
                if cfg.ward_applies != 0 {
                    absorb(&mut d, &mut self.ward, None);
                }
                if d > 0. {
                    let taken = min(d, self.life);
                    self.life -= taken;
                    d -= taken;
                }
            }
            overkill += d;
        }
        overkill
    }
}

impl Simulation {
    fn simulate(
        &self,
        damage: Damage,
        cycles: f64,
        iterations: &mut u32,
        pools: &mut Pools,
    ) -> Option<f64> {
        let total = damage.iter().fold(0., |a, b| a + b);
        if total == 0. {
            return None;
        }
        let mut arctic = self.arctic_hits;
        if cycles > 1. {
            arctic = 0.;
            pools.ward = 0.;
        }
        let mut hits = 0.;
        let mut multiplier = 1.;
        let mut batched = false;
        let mut overkill = 0.;
        while pools.life > 0. && *iterations < self.max_iterations {
            *iterations += 1;
            let mitigation = if arctic > 0. {
                1. - self.arctic_mitigation * min(arctic / multiplier, 1.)
            } else {
                1.
            };
            arctic -= multiplier;
            let hit = damage.map(|d| {
                if d > 0. {
                    d * multiplier * mitigation
                } else {
                    0.
                }
            });
            if self.gain_on_hit != 0 && (multiplier > 1. || cycles > 1.) {
                let gain = multiplier * cycles;
                pools.recover(self, gain - 1., gain);
            }
            overkill = pools.hit(self, hit);
            if pools.life > 0. && total >= self.max_damage {
                return None;
            }
            if self.gain_on_hit != 0 && pools.life > 0. {
                pools.recover(self, 1., 1.);
            }
            multiplier = 1.;
            if !batched && pools.life > 0. && *iterations < self.max_iterations {
                let speed = self.speed;
                let mut probe = self.initial;
                let estimate = self.simulate(
                    damage.map(|d| d * speed),
                    cycles * speed,
                    iterations,
                    &mut probe,
                )?;
                multiplier = max((estimate - 1.) * speed - 1., 1.);
                if multiplier == f64::INFINITY {
                    return None;
                }
                batched = true;
            }
            hits += multiplier;
        }
        if pools.life == 0. && cycles == 1. {
            hits -= overkill / total;
        }
        let dealt = damage.iter().fold(0., |acc, d| acc + d * hits);
        if pools.life >= 0. && dealt >= self.max_damage {
            return Some(f64::INFINITY);
        }
        Some(max(hits, 0.))
    }
}

// Bump the symbol version for layout changes, including same-sized fields.
#[unsafe(no_mangle)]
pub extern "C" fn pob_simulation_size_v1() -> usize {
    std::mem::size_of::<Simulation>()
}

/// # Safety
/// Caller owns one initialized simulation matching NativeEhp.lua for the duration
/// of the call. The input pools are replaced by the final pools.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_simulate_hits(input: *mut Simulation) -> f64 {
    let cfg = unsafe { &mut *input };
    if cfg.ally_count > 7 || cfg.max_iterations > 512 {
        return f64::NAN;
    }
    let mut pools = cfg.initial;
    let hits = cfg.simulate(cfg.damage, 1., &mut 0, &mut pools);
    // Early infinite-survival exits skip recoup, unlike the final damage cap.
    cfg.record = hits.is_some() as u8;
    cfg.initial = pools;
    hits.unwrap_or(f64::INFINITY)
}

/// Evaluate independent post-mitigation hit vectors for one fixed actor.
/// Blocking batch API for headless callers. Each lane needs only one copy
/// of the actor and doesn't access a Lua state.
///
/// # Safety
/// Inputs must remain readable for this call. Rows contains count arrays of
/// five doubles. Output is a disjoint, writable slice of count doubles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_hit_sweep(
    input: *const Simulation,
    rows: *const Damage,
    output: *mut f64,
    count: usize,
    threads: usize,
) -> usize {
    let cfg = unsafe { &*input };
    if cfg.ally_count > 7 || cfg.max_iterations > 512 || count == 0 || threads == 0 {
        return 0;
    }
    let rows = unsafe { std::slice::from_raw_parts(rows, count) };
    let output = unsafe { std::slice::from_raw_parts_mut(output, count) };
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let chunk = count.div_ceil(threads.min(cores));
    std::thread::scope(|scope| {
        let mut lanes = 0;
        for (src, dst) in rows.chunks(chunk).zip(output.chunks_mut(chunk)) {
            let mut actor = *cfg;
            let run = move || {
                for (&damage, result) in src.iter().zip(dst) {
                    actor.damage = damage;
                    let mut pools = actor.initial;
                    *result = actor
                        .simulate(damage, 1., &mut 0, &mut pools)
                        .unwrap_or(f64::INFINITY);
                }
            };
            if std::thread::Builder::new()
                .spawn_scoped(scope, run)
                .is_err()
            {
                return 0;
            }
            lanes += 1;
        }
        lanes
    })
}
