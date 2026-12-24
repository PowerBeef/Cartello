use cartello_kernels::{Lanes, scalar, vmudh};
use criterion::{Criterion, criterion_group, criterion_main};
use std::{hint::black_box, time::Duration};

fn vector(c: &mut Criterion) {
    let mut seed = 0x2345abcdu32;
    let mut lanes = || -> Lanes {
        std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as i16
        })
    };
    let inputs: Vec<_> = (0..256).map(|_| (lanes(), lanes())).collect();
    let mut state = [1; 8];
    for &(a, b) in &inputs {
        let x = std::array::from_fn(|i| state[i] ^ a[i]);
        let output = vmudh(x, b);
        assert_eq!(output, scalar(x, b));
        state = output.0;
    }
    c.bench_function("rsp/vmudh-256", |bench| {
        bench.iter(|| {
            let mut state = [1; 8];
            for &(a, b) in black_box(&inputs) {
                let x = std::array::from_fn(|i| state[i] ^ a[i]);
                state = black_box(vmudh(x, b)).0;
            }
            black_box(state)
        })
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().warm_up_time(Duration::from_millis(300))
        .sample_size(50).measurement_time(Duration::from_secs(2));
    targets = vector
}
criterion_main!(benches);
