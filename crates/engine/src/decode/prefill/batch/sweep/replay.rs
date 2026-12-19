use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Arm {
    X,
    Local,
    Plain,
    Pinned280,
    Pinned440,
}

pub(super) struct Replay {
    pool: Buffer,
    plane: u64,
    window: Window,
    saved: Buffer,
    dump: Buffer,
    base: Addrs,
    chunks: Vec<Part>,
}

impl Replay {
    pub(super) fn new(d: &Decoder, pf: &Prefill, pool: Buffer) -> Result<Self> {
        let mut base = pf.a;
        // X fits between the live output projection and the *start* of the
        // family. Extending to the residual here would alias attention.
        let start = base.wbig + pf.gemm.w_scratch(ATTN_OUT.0, ATTN_OUT.1);
        assert!(start <= base.mixed && base.out < base.fam && base.fam < base.res);
        let stage = Stage::bounded(start, base.fam - start, CTX, u64::MAX).unwrap();
        assert!(stage.sv + (stage.sv - stage.sk) <= base.fam);
        println!(
            "sweep family_slots={} x_slots={} pool={} layer=39",
            base.stage.map_or(0, |s| s.slots),
            stage.slots,
            pool.size
        );
        base.stage = Some(stage);
        let bytes = base.wide.inj + u64::from(BATCH) * 16 - base.res;
        let saved = d.gpu.buffer(Heap::Host, bytes + d.states.buffer.size)?;
        let dump = d.gpu.buffer(Heap::Host, SELECT + OUTPUT)?;
        let this = Self {
            pool,
            plane: 0,
            window: Window::plan(START, END, START, false, 280).unwrap(),
            saved,
            dump,
            base,
            chunks: parts(BATCH),
        };
        this.reset(d, pf, true)?;
        Ok(this)
    }

    pub(super) fn free(self, g: &Gpu) {
        for b in [self.pool, self.saved, self.dump] {
            g.free(b);
        }
    }

    fn reset(&self, d: &Decoder, pf: &Prefill, save: bool) -> Result<()> {
        let states = &d.states.buffer;
        let bytes = self.saved.size - states.size;
        d.gpu.once(|r| {
            r.barrier();
            for (buf, off, at, n) in [
                (&pf.buf, self.base.res - pf.buf.addr, 0, bytes),
                (states, 0, bytes, states.size),
            ] {
                if save {
                    r.copy(buf, off, &self.saved, at, n);
                } else {
                    r.copy(&self.saved, at, buf, off, n);
                }
            }
            r.barrier();
        })
    }

    fn load(&self, r: &mut Recorder, host: &Buffer, first: u32, last: u32) {
        assert!(
            first < last
                && last <= START
                && (first >= self.window.pin || last <= first + PAGE && first.is_multiple_of(PAGE))
        );
        let dest = self.window.physical(first, IA as u32);
        let n = u64::from(last - first) * CELL;
        assert!(u64::from(dest) * CELL + n <= self.plane);
        for plane in 0..2 {
            r.copy(
                host,
                (plane * u64::from(CTX) + u64::from(first)) * CELL,
                &self.pool,
                plane * self.plane + u64::from(dest) * CELL,
                n,
            );
        }
    }

    fn lead<'g>(&self, d: &Decoder<'g>, pf: &mut Prefill, r: &mut Recorder<'g>) {
        d.record_batch(r, pf, &self.base, &self.chunks, START, true, 36..39);
    }

    fn attention<'g>(&self, d: &Decoder<'g>, pf: &mut Prefill, r: &mut Recorder<'g>, local: bool) {
        let l = &d.layers[39];
        let Mixer::Attn(w, c) = &l.mixer else {
            unreachable!()
        };
        assert_eq!(c.base, d.caches[0].addr);
        assert_eq!(c.hk(), d.hosts[IA].addr);
        assert_eq!(pf.pair.as_ref().unwrap().local.is_some(), local);
        pf.stage_on = !local;
        r.barrier();
        for &p in &self.chunks {
            let prev = self.base.moe_part(p);
            let pending = Some(Combine {
                out: prev.out,
                inj: prev.inj[1],
            });
            pf.a = self.base.part(p);
            d.pf_mixer(r, pf, &l.hc_attn, p.n, pf.a.res, pending, pf.a.inj[0]);
            r.barrier();
            d.pf_attn(r, pf, w, c, p.n, p.nr, START + p.at, IA);
            r.barrier();
            if let Some(sel) = &d.pf_sel {
                r.copy(
                    sel,
                    attn::sel_dump_at(IA, 0),
                    &self.dump,
                    u64::from(p.at) * attn::SEL_COL_BYTES,
                    u64::from(p.nr) * attn::SEL_COL_BYTES,
                );
                r.copy(
                    &pf.buf,
                    pf.a.out - pf.buf.addr,
                    &self.dump,
                    SELECT + u64::from(p.at) * 8192,
                    u64::from(p.nr) * 8192,
                );
                r.barrier();
            }
        }
        // Only the candidate mirrors new cells in the measured interval.
        // For X the diagnostic takes the same bytes from the wrapped ring.
        if local || d.pf_sel.is_some() {
            for plane in 0..2 {
                let mut pos = START;
                while pos < END {
                    let (buf, at, n) = if local {
                        (
                            &self.pool,
                            plane * self.plane
                                + u64::from(self.window.physical(pos, IA as u32)) * CELL,
                            END - pos,
                        )
                    } else {
                        (
                            &d.caches[0],
                            (plane * u64::from(c.hot) + u64::from(pos % c.hot)) * CELL,
                            (END - pos).min(c.hot - pos % c.hot),
                        )
                    };
                    r.copy(
                        buf,
                        at,
                        &d.hosts[IA],
                        (plane * u64::from(CTX) + u64::from(pos)) * CELL,
                        u64::from(n) * CELL,
                    );
                    pos += n;
                }
            }
        }
        r.barrier_host();
        pf.a = self.base;
    }

    fn sample(&self, d: &Decoder, pf: &mut Prefill, arm: Arm) -> Result<f64> {
        let g = d.gpu;
        self.reset(d, pf, false)?;
        let host = &d.hosts[IA];
        if arm != Arm::X {
            g.once(|r| {
                if d.pf_sel.is_some() {
                    r.fill(&self.pool, 0, self.pool.size, 0xdeadbeef);
                    for i in 0..2 {
                        r.fill(
                            host,
                            (i * u64::from(CTX) + u64::from(START)) * CELL,
                            u64::from(BATCH) * CELL,
                            0xabababab,
                        );
                    }
                    r.barrier();
                }
                // Restore each arm's resident prefix outside its measured span.
                for at in (0..self.window.pin).step_by(PAGE as usize) {
                    self.load(r, host, at, at + PAGE);
                }
                if arm == Arm::Local {
                    self.load(r, host, self.window.pin, START);
                }
                r.barrier();
            })?;
        }
        let timing = {
            let mut r = g.record_span()?;
            self.lead(d, pf, &mut r);
            if arm != Arm::X && arm != Arm::Local {
                self.load(&mut r, host, self.window.pin, START);
            }
            self.attention(d, pf, &mut r, arm != Arm::X);
            g.run(&r.finish()?)?.unwrap()
        };
        Ok(timing.total_us / 1000.)
    }

    fn inspect(&self, d: &Decoder, pf: &Prefill) -> Result<[Vec<u8>; 4]> {
        let mut data = vec![0; self.dump.size as usize];
        d.gpu.download(&self.dump, 0, &mut data)?;
        let out = data.split_off(SELECT as usize);
        let mut ids = Vec::new();
        for (i, col) in data.chunks_exact(attn::SEL_COL_BYTES as usize).enumerate() {
            let mut words = col
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()));
            let list: Vec<_> = words.by_ref().take(512).collect();
            assert_eq!(words.next(), Some(512));
            assert!(list.windows(2).all(|w| w[0] < w[1]) && list[511] < (START + i as u32 + 1) / 4);
            ids.extend_from_slice(&col[..512 * 4]);
        }
        let mut kv = vec![0; 2 * BATCH as usize * CELL as usize];
        for (i, buf) in kv
            .chunks_exact_mut(BATCH as usize * CELL as usize)
            .enumerate()
        {
            d.gpu.download(
                &d.hosts[IA],
                (i as u64 * u64::from(CTX) + u64::from(START)) * CELL,
                buf,
            )?;
        }
        let mut res = vec![0; BATCH as usize * 8192 * 4];
        d.gpu
            .download(&pf.buf, self.base.res - pf.buf.addr, &mut res)?;
        for v in [&res, &out] {
            assert!(
                v.chunks_exact(4)
                    .all(|b| f32::from_le_bytes(b.try_into().unwrap()).is_finite())
            );
        }
        Ok([ids, kv, res, out])
    }

    fn switch(&mut self, pf: &mut Prefill, arm: Arm, view: &mut Option<pair::Local>) -> Result<()> {
        let slot = &mut pf.pair.as_mut().unwrap().local;
        if slot.is_some() != (arm != Arm::X) {
            std::mem::swap(slot, view);
        }
        if let Some(local) = slot {
            let pages = if arm == Arm::Pinned440 { 440 } else { 280 };
            self.plane = Layout::new(CTX, 90112, pages)?.plane;
            self.window = Window::plan(START, END, START, arm != Arm::Plain, pages).unwrap();
            local.v = self.pool.addr + self.plane;
            local.pin = self.window.pin;
            assert!(u64::from(self.window.physical(END - 1, IA as u32) + 1) * CELL <= self.plane);
        }
        Ok(())
    }

    pub(super) fn measure(&mut self, d: &mut Decoder, pf: &mut Prefill) -> Result<()> {
        use Arm::*;
        let g = d.gpu;
        let local = pair::Local::new(g, self.pool.addr, self.pool.addr + self.pool.size / 2, 0)?;
        let mut view = Some(local);
        d.set_pf_sel_dump(true)?;
        self.sample(d, pf, X)?;
        let expected = self.inspect(d, pf)?;
        for arm in [Local, Plain, Pinned280, Pinned440] {
            self.switch(pf, arm, &mut view)?;
            println!(
                "replay arm={arm:?} layer=39 pin={} history={}",
                self.window.pin,
                u64::from(START - self.window.pin) * 2 * CELL
            );
            self.sample(d, pf, arm)?;
            let actual = self.inspect(d, pf)?;
            for (name, (a, b)) in ["ids", "kv", "residual", "projection"]
                .into_iter()
                .zip(actual.iter().zip(&expected))
            {
                assert!(
                    a == b,
                    "{arm:?} {name} mismatch at {:?}",
                    a.iter().zip(b).position(|(a, b)| a != b)
                );
            }
            println!(
                "sweep parity={arm:?} bytes={:?}",
                actual.each_ref().map(Vec::len)
            );
        }
        d.set_pf_sel_dump(false)?;
        let mut order = [X, Local, Plain, Pinned280, Pinned440];
        for rep in 0..9 {
            for arm in order {
                self.switch(pf, arm, &mut view)?;
                let ms = self.sample(d, pf, arm)?;
                println!("sweep rep={rep} arm={arm:?} ms={ms:.6}");
            }
            order.reverse();
        }
        self.switch(pf, X, &mut view)?;
        let local = view.unwrap();
        g.destroy_kernel(local.dense);
        g.destroy_kernel(local.prep);
        g.destroy_kernel(local.read);
        Ok(())
    }
}
