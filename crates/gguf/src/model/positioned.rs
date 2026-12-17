//! Keep reads on the selected open shard, even if the directory entry changes.
use std::fs::File;
use std::io;
#[cfg(any(test, windows))]
use std::io::ErrorKind;

pub(super) fn read(file: &File, dst: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(dst, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        exact(dst, offset, |buf, pos| file.seek_read(buf, pos))
    }
}

#[cfg(any(test, windows))]
fn exact(
    mut dst: &mut [u8],
    mut offset: u64,
    mut read: impl FnMut(&mut [u8], u64) -> io::Result<usize>,
) -> io::Result<()> {
    while !dst.is_empty() {
        match read(dst, offset) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                offset = offset
                    .checked_add(n as u64)
                    .ok_or(ErrorKind::InvalidInput)?;
                dst = &mut dst[n..];
            }
        }
    }
    Ok(())
}

#[test]
fn retry_and_short_reads() {
    let mut dst = [0; 5];
    let mut first = true;
    exact(&mut dst, 7, |b, o| {
        if std::mem::take(&mut first) {
            return Err(ErrorKind::Interrupted.into());
        }
        let n = b.len().min(2);
        b[..n].fill(o as u8);
        Ok(n)
    })
    .unwrap();
    assert_eq!(dst, [7, 7, 9, 9, 11]);
    assert_eq!(
        exact(&mut dst, 0, |_, _| Ok(0)).unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
    assert_eq!(
        exact(&mut dst, u64::MAX, |_, _| Ok(1)).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}
