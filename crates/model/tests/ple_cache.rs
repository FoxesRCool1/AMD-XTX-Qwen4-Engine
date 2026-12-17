//! Experimental row cache. No references or decoded rows survive a mapping change.
use model::ple;
use std::time::Instant;

const ROW: usize = 72;
type Slot = (u64, [f32; 128]);

struct Reader<'a> {
    table: &'a [u8],
    slots: Vec<Slot>,
}

impl Reader<'_> {
    fn read(&mut self, id: u64, dst: &mut [f32]) -> bool {
        let start = id as usize * ROW;
        let row = &self.table[start..start + ROW];
        if self.slots.is_empty() {
            quant::deq_iq4_nl(row, dst);
            return false;
        }
        let i = id as usize % self.slots.len();
        let (tag, values) = &mut self.slots[i];
        let hit = *tag == id;
        if !hit {
            quant::deq_iq4_nl(row, values);
            *tag = id;
        }
        dst.copy_from_slice(values);
        hit
    }

    fn gather(
        &mut self,
        ids: &[u64],
        out: &mut [f32],
        hint: impl Fn(&[u8]) -> bool,
    ) -> (usize, usize) {
        let mut errors = 0;
        let mut hits = 0;
        assert_eq!(ids.len() * 128, out.len());
        for (src, dst) in ids.chunks(64).zip(out.chunks_mut(64 * 128)) {
            for id in src {
                let at = *id as usize * ROW;
                errors += usize::from(!hint(&self.table[at..at + ROW]));
            }
            for (id, row) in src.iter().zip(dst.chunks_exact_mut(128)) {
                hits += usize::from(self.read(*id, row));
            }
        }
        (hits, errors)
    }
}

#[test]
fn collision_reload_and_failed_hints() {
    let a = [0x33; ROW * 3];
    let b = [0x24; ROW * 3];
    let mut previous = None;
    for table in [&a, &b, &a] {
        let mut reader = Reader {
            table,
            slots: vec![(u64::MAX, [0.; 128]); 2],
        };
        let mut out = [0.; 512];
        assert_eq!(reader.gather(&[0, 2, 0, 0], &mut out, |_| false), (1, 4));
        for (i, dst) in [0, 2, 0, 0].into_iter().zip(out.chunks_exact(128)) {
            let mut reference = [0.; 128];
            quant::deq_iq4_nl(&table[i * ROW..][..ROW], &mut reference);
            assert_eq!(dst, reference);
        }
        assert_ne!(previous, Some(out[0]));
        previous = Some(out[0]);
    }
}

#[cfg(windows)]
fn hint(row: &[u8]) -> bool {
    #[repr(C)]
    struct Range {
        addr: *const u8,
        size: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn PrefetchVirtualMemory(p: isize, n: usize, r: *const Range, flags: u32) -> i32;
    }
    let range = Range {
        addr: row.as_ptr(),
        size: row.len(),
    };
    // SAFETY: this live mapping belongs to the calling process. Only an advisory read.
    unsafe { PrefetchVirtualMemory(GetCurrentProcess(), 1, &range, 0) != 0 }
}

#[cfg(target_os = "linux")]
fn hint(row: &[u8]) -> bool {
    unsafe extern "C" {
        fn madvise(addr: *const u8, size: usize, advice: i32) -> i32;
    }
    // SAFETY: on the x86-64 test host the mmap starts on a 4-KiB page.
    let offset = row.as_ptr() as usize % 4096;
    unsafe { madvise(row.as_ptr().wrapping_sub(offset), offset + row.len(), 3) == 0 }
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
#[ignore = "requires the installed IQ4_NL shard"]
fn four_arms() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    assert_eq!(w.ngram.format, gguf::GgmlType::IQ4_NL);
    assert_eq!(w.ngram.row_bytes, ROW as u64);
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let mut ids = tok.encode(include_str!("../src/ple.rs"), false);
    ids.truncate(128);
    ids.extend_from_within(..);
    let rows = ple::rows_for_sequence(&w.cfg, &ids)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let mut expected = vec![0.; ids.len() * ple::WIDTH];
    ple::window_into(&w, &[], &ids, &mut expected);
    let mut out = vec![0.; expected.len()];
    let data = w.ple_table.bytes(&w.model);
    #[cfg(target_os = "linux")]
    let sample = private_sample(&w, &rows, data);
    for rep in 0..7 {
        for arm in 0..4 {
            let mode = (arm + rep) % 4;
            let (cached, prefetch) = (mode & 1 != 0, mode & 2 != 0);
            let start = Instant::now();
            let slots = vec![(u64::MAX, [0.; 128]); if cached { 1 << 18 } else { 0 }];
            let alloc_us = start.elapsed().as_micros();
            #[cfg(target_os = "linux")]
            let file = sample.reopen();
            #[cfg(target_os = "linux")]
            let data = &file.mmap[w.ngram.offset as usize..];
            let mut reader = Reader { table: data, slots };
            for pass in 0..2 {
                let t = Instant::now();
                let (hits, errors) = reader.gather(&rows, &mut out, |row| !prefetch || hint(row));
                let ns = t.elapsed().as_nanos();
                assert!(
                    expected
                        .iter()
                        .zip(&out)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
                );
                println!("PLE {rep},{cached},{prefetch},{pass},{alloc_us},{ns},{hits},{errors}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
struct Sample(std::path::PathBuf, std::fs::File);
#[cfg(target_os = "linux")]
impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
#[cfg(target_os = "linux")]
impl Sample {
    fn reopen(&self) -> gguf::GgufFile {
        use std::os::fd::AsRawFd;
        unsafe extern "C" {
            fn posix_fadvise(fd: i32, off: i64, len: i64, advice: i32) -> i32;
        }
        // SAFETY: valid descriptor of our synced, private sparse fixture only.
        assert_eq!(unsafe { posix_fadvise(self.1.as_raw_fd(), 0, 0, 4) }, 0);
        gguf::GgufFile::open(&self.0, 1).unwrap()
    }
}

#[cfg(target_os = "linux")]
fn private_sample(w: &model::Weights, rows: &[u64], data: &[u8]) -> Sample {
    use std::{
        io::{Seek, SeekFrom, Write},
        os::unix::fs::OpenOptionsExt,
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/ple-{}.tmp", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    let mut sample = Sample(path, file);
    let f = &mut sample.1;
    f.write_all(&w.model.files[1].mmap[..w.ngram.offset as usize])
        .unwrap();
    f.set_len(w.ngram.mapped_bytes).unwrap();
    for &id in rows {
        let at = id as usize * ROW;
        f.seek(SeekFrom::Start(w.ngram.offset + at as u64)).unwrap();
        f.write_all(&data[at..at + ROW]).unwrap();
    }
    f.sync_all().unwrap();
    sample
}
