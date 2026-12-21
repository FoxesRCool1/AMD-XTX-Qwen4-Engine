use super::*;

/// Compare every logit with the original full head on a recorded command.
/// Each replay changes the coherent slot map without recording the kernel again.
#[test]
#[ignore = "local guarded XTX and real Qwen4 weights"]
fn replay_slots() {
    let model = gguf::Model::open(std::env::var("AMD_ENGINE_MODEL").unwrap()).unwrap();
    let t = model.tensor("output.weight").unwrap();
    assert_eq!(t.ty, GgmlType::Q6_K);
    assert_eq!(t.dims[0], 2048);
    assert_eq!(t.n_rows(), N_VOCAB as u64);
    let g = Gpu::new().unwrap();
    let mv = MatVec::new(&g).unwrap();
    let indexed = indexed_kernel(&g).unwrap();
    const CAP: u32 = 49152;
    let mut st = gpu::Staging::new(&g, 64 << 20).unwrap();
    let w = g.buffer(Heap::Device, t.n_rows() * 1680).unwrap();
    let x = g.buffer(Heap::Device, 8192).unwrap();
    let y = g.buffer(Heap::Device, t.n_rows() * 4).unwrap();
    let z = g.buffer(Heap::Device, CAP as u64 * 4).unwrap();
    let mut map = g.buffer(Heap::Bar, CAP as u64 * 4).unwrap();
    st.upload(&g, &w, 0, model.rows(t, 0, t.n_rows())).unwrap();
    let mut rec = g.record(false).unwrap();
    rec.fill(&z, 0, CAP as u64 * 4, 0x7fc0_0000);
    rec.fill(&y, 0, t.n_rows() * 4, 0x7fc0_0000);
    rec.barrier();
    mv.record(&mut rec, t.ty, w.addr, 2048, N_VOCAB, x.addr, y.addr);
    rec.barrier();
    indexed_logits(&mut rec, &indexed, w.addr, map.addr, x.addr, z.addr, CAP);
    rec.barrier_host();
    let cmd = rec.finish().unwrap();
    let mut full = vec![0; N_VOCAB as usize * 4];
    let mut short = vec![0; CAP as usize * 4];
    for epoch in 0..5u32 {
        let input: Vec<u8> = (0..2048u32)
            .flat_map(|i| {
                let hash = (i + 2048 * epoch).wrapping_mul(2654435761);
                ((hash >> 8) as f32 / 8388608.0 - 1.0).to_le_bytes()
            })
            .collect();
        st.upload(&g, &x, 0, &input).unwrap();
        st.flush(&g).unwrap();
        let mut ids: Vec<_> = (0..CAP)
            .map(|i| {
                if i < 40960 {
                    (i * 4049) % N_VOCAB
                } else if epoch == 0 || epoch == 4 {
                    0
                } else {
                    (i * 4051 + epoch * 5743) % N_VOCAB
                }
            })
            .collect();
        ids[1] = N_VOCAB - 1;
        // SAFETY: g.run below waits for completion before map is rewritten.
        for (out, id) in unsafe { map.bytes_mut() }.chunks_exact_mut(4).zip(&ids) {
            out.copy_from_slice(&id.to_le_bytes());
        }
        g.run(&cmd).unwrap();
        g.download(&y, 0, &mut full).unwrap();
        g.download(&z, 0, &mut short).unwrap();
        for (i, &id) in ids.iter().enumerate() {
            let p = 4 * id as usize;
            let v = &short[4 * i..4 * i + 4];
            assert!(f32::from_le_bytes(v.try_into().unwrap()).is_finite());
            assert_eq!(v, &full[p..p + 4], "epoch {epoch} slot {i} id {id}");
        }
        println!("indexed epoch={epoch} exact={CAP}");
    }
    drop(cmd);
    g.destroy_kernel(indexed);
    mv.destroy(&g);
    st.destroy(&g);
    for b in [w, x, y, z, map] {
        g.free(b);
    }
}
