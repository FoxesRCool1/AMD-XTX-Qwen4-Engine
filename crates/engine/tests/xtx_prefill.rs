//! GPU parity checks for the optional XTX prefill. No model weights required.
//! Compare the whole recurrent state, output and padded rows, including the 1M tail.
mod scan {
    use gpu::{Args, Gpu, Heap, Staging, kernels};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Scan {
        state: u64,
        qkv: u64,
        ba: u64,
        dt: u64,
        a: u64,
        out: u64,
        n: u32,
        ba_stride: u32,
        n_all: u32,
        pad: u32,
    }
    unsafe impl Args for Scan {}
    fn fixture(i: usize) -> f32 {
        let x = (i as u32).wrapping_add(127).wrapping_mul(2654435761);
        ((x ^ (x >> 13)).wrapping_mul(0x536d3f23) >> 8) as f32 / 8388608.0 - 1.
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Conv {
        qkv: u64,
        w: u64,
        win: u64,
        outv: u64,
        eps: f32,
        stride: u32,
    }
    unsafe impl Args for Conv {}
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Project {
        conv: Conv,
        ba: u64,
        dt_bias: u64,
        a: u64,
    }
    unsafe impl Args for Project {}

    #[test]
    #[ignore = "uses the selected GPU"]
    fn folded_scan_matches_output_and_recurrent_state() {
        let g = Gpu::new().unwrap();
        let mut st = Staging::new(&g, 8 << 20).unwrap();
        let max = 2112u64;
        let mut make = |n: u64, f: fn(usize) -> f32| {
            let b = g.buffer(Heap::Device, n * 4).unwrap();
            st.upload_with(&g, &b, 0, b.size, |o, p| {
                for (i, d) in p.chunks_exact_mut(4).enumerate() {
                    d.copy_from_slice(&f(o as usize / 4 + i).to_le_bytes());
                }
                Ok(())
            })
            .unwrap();
            st.flush(&g).unwrap();
            b
        };
        let src = make(32 * 128 * 128, fixture);
        let proj = make(max * 12288, fixture);
        let win = make(3 * 8192, |i| fixture(i + 111));
        let w = make(4 * 8192, |i| fixture(i + 42));
        let gates = make(max * 64, |i| fixture(i) * 75.);
        let dt = make(32, |i| fixture(i + 28));
        let a = make(32, |i| -fixture(i).abs());
        let state = g.buffer(Heap::Device, src.size).unwrap();
        let ba = g.buffer(Heap::Device, gates.size).unwrap();
        let conv = g.buffer(Heap::Device, max * 8192 * 4).unwrap();
        let out = g.buffer(Heap::Device, max * 4096 * 4).unwrap();
        let base = g
            .kernel("pf_gdn_conv", kernels::PF_GDN_CONV, 32, &[])
            .unwrap();
        let scan = g
            .kernel("pf_gdn_delta", kernels::PF_GDN_DELTA, 32, &[])
            .unwrap();
        let prepared = g
            .kernel(
                "pf_xtx_gdn_conv_gate",
                kernels::PF_XTX_GDN_CONV_GATE,
                32,
                &[4, 1],
            )
            .unwrap();
        let folded = g
            .kernel(
                "pf_xtx_gdn_pair",
                kernels::PF_XTX_GDN_PAIR,
                32,
                &[256, 2, 3, 0],
            )
            .unwrap();
        let read = |b: &gpu::Buffer, n: u64| {
            let mut v = vec![0u8; n as usize];
            g.download(b, 0, &mut v).unwrap();
            v
        };
        for n in [
            1, 2, 3, 4, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 257, 287, 575,
            2047, 2048, 2049,
        ] {
            let n_all = engine::gemm::pad(n);
            let conv_args = Conv {
                qkv: proj.addr,
                w: w.addr,
                win: win.addr,
                outv: conv.addr,
                eps: 1e-6,
                stride: 12288,
            };
            let cmd = |optimized: bool| {
                let mut r = g.record(false).unwrap();
                if !optimized {
                    r.dispatch(&base, [64, n_all, 1], &conv_args);
                } else {
                    r.dispatch(
                        &prepared,
                        [64, n_all / 4, 1],
                        &Project {
                            conv: conv_args,
                            ba: ba.addr,
                            dt_bias: dt.addr,
                            a: a.addr,
                        },
                    );
                }
                r.barrier();
                r.dispatch(
                    if optimized { &folded } else { &scan },
                    [4, 32, 1],
                    &Scan {
                        state: state.addr,
                        qkv: conv.addr,
                        ba: ba.addr,
                        dt: dt.addr,
                        a: a.addr,
                        out: out.addr,
                        n,
                        ba_stride: 64,
                        n_all,
                        pad: 0,
                    },
                );
                r.barrier();
                r.finish().unwrap()
            };
            let run = |cmd: &gpu::Commands| {
                g.once(|r| {
                    r.copy(&src, 0, &state, 0, src.size);
                    r.copy(&gates, 0, &ba, 0, gates.size);
                    r.barrier();
                })
                .unwrap();
                g.run(cmd).unwrap();
            };
            run(&cmd(false));
            let cbytes = n_all as u64 * 8192 * 4;
            let refs = [
                read(&conv, cbytes),
                read(&out, cbytes / 2),
                read(&state, state.size),
            ];
            run(&cmd(true));
            for (ix, b) in [&conv, &out, &state].into_iter().enumerate() {
                let expected = &refs[ix];
                if let Some(i) = read(b, expected.len() as u64)
                    .iter()
                    .zip(expected)
                    .position(|(a, b)| a != b)
                {
                    panic!("GDN mismatch n={n} plane={ix} byte={i}");
                }
            }
        }
        for k in [base, scan, prepared, folded] {
            g.destroy_kernel(k);
        }
        for b in [src, proj, win, w, gates, dt, a, state, ba, conv, out] {
            g.free(b);
        }
        st.destroy(&g);
    }
}
mod norm {
    use engine::gemm::{Gemm, pad};
    use gpu::{Args, Gpu, Heap, Staging, kernels};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Norm {
        o: u64,
        z: u64,
        gamma: u64,
        y: u64,
        eps: f32,
        zs: u32,
        unused: [u64; 4],
    }
    unsafe impl Args for Norm {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Packed {
        o: u64,
        z: u64,
        gamma: u64,
        y16: u64,
        eps: f32,
        nr: u32,
    }
    unsafe impl Args for Packed {}

    fn fixture(i: usize, seed: u32) -> f32 {
        let v = (i as u32 ^ seed).wrapping_mul(2654435761);
        ((v >> 8) as f32 * (1.0 / 8388608.0)) - 1.0
    }
    fn workload(i: usize) -> f32 {
        fixture(i, 311) * [0., 1e-8, 1e-4, 1., 10.][(i / 128) % 5]
    }
    fn gate(i: usize) -> f32 {
        fixture(i, 771) * 50.
    }
    fn gamma(i: usize) -> f32 {
        fixture(i, 994) + 1.
    }

    #[test]
    #[ignore = "uses the selected GPU"]
    fn norm_pack() {
        let g = Gpu::new().unwrap();
        let gm = Gemm::new(&g, false).unwrap();
        let norm = g.kernel("gdn_gnorm", kernels::GDN_GNORM, 32, &[]).unwrap();
        let fused = g
            .kernel(
                "pf_xtx_gdn_norm_pack",
                kernels::PF_XTX_GDN_NORM_PACK,
                32,
                &[],
            )
            .unwrap();
        let mut st = Staging::new(&g, 8 << 20).unwrap();
        let buf = |len| g.buffer(Heap::Device, len).unwrap();
        let max = 2112;
        let mut make = |n: u64, f: fn(usize) -> f32| {
            let b = buf(4 * n);
            st.upload_with(&g, &b, 0, b.size, |offset, p| {
                for (j, bytes) in p.chunks_exact_mut(4).enumerate() {
                    bytes.copy_from_slice(&f(offset as usize / 4 + j).to_le_bytes());
                }
                Ok(())
            })
            .unwrap();
            st.flush(&g).unwrap();
            b
        };
        let src = make(max * 4096, workload);
        let o = buf(src.size);
        let z = make(max * 12288, gate);
        let w = make(128, gamma);
        let a = buf(max * 4096 * 2);
        let b = buf(a.size);
        let eps = 1e-6;
        let mut mismatches = 0usize;

        for nr in [
            1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 257, 287, 575, 2047,
            2048, 2049,
        ] {
            let n = pad(nr);
            let mut r = g.record_span().unwrap();
            r.dispatch(
                &norm,
                [32, nr, 1],
                &Norm {
                    o: o.addr,
                    z: z.addr,
                    gamma: w.addr,
                    y: o.addr,
                    eps,
                    zs: 12288,
                    unused: [0; 4],
                },
            );
            r.barrier();
            gm.record_pack(&mut r, o.addr, 4096, 4096, nr, a.addr, 0);
            r.barrier();
            let control = r.finish().unwrap();
            let mut r = g.record_span().unwrap();
            r.dispatch(
                &fused,
                [32, n, 1],
                &Packed {
                    o: o.addr,
                    z: z.addr,
                    gamma: w.addr,
                    y16: b.addr,
                    eps,
                    nr,
                },
            );
            r.barrier();
            let candidate = r.finish().unwrap();
            assert_eq!((control.dispatches(), candidate.dispatches()), (2, 1));
            let run = |arm: usize| {
                g.once(|r| {
                    r.copy(&src, 0, &o, 0, 4096 * 4 * n as u64);
                    r.barrier();
                })
                .unwrap();
                g.run([&control, &candidate][arm])
                    .unwrap()
                    .unwrap()
                    .total_us
            };
            run(0);
            run(1);
            let read = |b: &gpu::Buffer| {
                let mut v = vec![0u8; n as usize * 4096 * 2];
                g.download(b, 0, &mut v).unwrap();
                v
            };
            let (a, b) = (read(&a), read(&b));
            if let Some(i) = a.iter().zip(&b).position(|(x, y)| x != y) {
                let start = i & !1;
                let bits = |v: &[u8]| u16::from_le_bytes([v[start], v[start + 1]]);
                let count = a
                    .chunks_exact(2)
                    .zip(b.chunks_exact(2))
                    .filter(|(x, y)| x != y)
                    .count();
                eprintln!(
                    "packed output mismatch nr={nr} count={count} byte={i} a={:04x} b={:04x}",
                    bits(&a),
                    bits(&b)
                );
                mismatches += count;
                continue;
            }
            let mut worst = 0f32;
            for t in 0..n as usize {
                for h in 0..32 {
                    let base = t * 4096 + h * 128;
                    let rms = ((0..128).map(|d| workload(base + d).powi(2)).sum::<f32>() / 128.
                        + eps)
                        .sqrt();
                    for d in 0..128 {
                        let k = h * 128 + d;
                        let at = (((t / 64 * 256 + k / 16) * 64 + t % 64) * 16 + k % 16) * 2;
                        let got = u16::from_le_bytes([b[at], b[at + 1]]);
                        if t >= nr as usize {
                            assert_eq!(got, 0);
                            continue;
                        }
                        let want = workload(base + d) / rms * gamma(d)
                            / (1. + (-gate(t * 12288 + k)).exp());
                        let error = (quant::f16_to_f32(got) - want).abs();
                        assert!(error <= 0.001 * want.abs() + 1e-6, "{t} {k} {error}");
                        worst = worst.max(error);
                    }
                }
            }
            println!("norm n={nr} dispatches=2,1 f32_abs_max={worst}");
        }
        for b in [src, o, z, w, a, b] {
            g.free(b);
        }
        for k in [norm, fused] {
            g.destroy_kernel(k);
        }
        st.destroy(&g);
        gm.destroy(&g);
        assert_eq!(mismatches, 0);
    }
}
