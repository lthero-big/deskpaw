//! Headless workload for scripts/activity-cpu.sh. Excludes GPU and OS calls.
use cat_core::{math::p2, *};
use std::hint::black_box;

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let c = &builtins()[0];
    let mut body = Puppet::new(c);
    let mut pet = Follower::new(c.anchor, 7);
    let mut gate = Fullscreen::default();
    let mut activity = InputActivity::default();
    for i in 0..600_000 {
        if i % 9 == 0 {
            gate.sample(black_box(mode == "fullscreen"));
        }
        if gate.hidden() {
            continue;
        }
        let x = if mode == "follow" { (i as f64 / 60.).sin() * 400. } else { 0. };
        let mouse = MouseSample { p: p2(x, 0.), ..Default::default() };
        let typing = activity.typing(1. / 60., black_box(false), &mouse, || (None, false));
        pet.step_aside(1. / 60., if typing { 1. } else { 0. });
        pet.step(1. / 60., &mouse, &mut body);
        black_box(body.draw(&pet.state));
    }
}
