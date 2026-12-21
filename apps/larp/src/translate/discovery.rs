//! Locate possible shader containers before reading their bodies. An archive can
//! carry its SGD5 signature after the records, and packed shaders precede raw
//! ones in the preparation order regardless of their offsets.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use larp_game::sgd5;
use larp_shader::Container;
use memchr::memmem;

use super::MAX_FILE;

const BLOCK: usize = 1 << 20;
// Match larp-shader/src/dxbc.rs. Reject impossible tables before a large
// body can coalesce every other valid candidate into a single read.
const MAX_DXBC_PARTS: usize = 256;

// Cover a marker at the last byte of a block, including the preceding
// kind and size in an SGD5 record or the rest of a raw DXBC header.
const BEFORE: usize = 6;
const AFTER: usize = 31;
const WINDOW: usize = BLOCK + BEFORE + AFTER;

fn reserve(buf: &mut Vec<u8>, size: usize) -> io::Result<()> {
    if size <= buf.capacity() {
        return Ok(());
    }
    // Release old storage before growing. Limit spare capacity to the
    // next power of two for small files and one window for larger files.
    let next = if size > BLOCK {
        WINDOW
    } else {
        (buf.capacity() * 2).min(size.next_power_of_two())
    };
    *buf = Vec::new();
    if size < next && buf.try_reserve_exact(next).is_ok() {
        return Ok(());
    }
    buf.try_reserve_exact(size)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))
}

// The caller reserves the whole window before retaining any overlap.
// Reuse initialized bytes so each read can ask for the entire remainder
// without zeroing another MiB or restarting read_to_end at a small size.
fn read_window<'a>(
    input: &mut impl Read,
    buf: &'a mut Vec<u8>,
    mut filled: usize,
    size: usize,
) -> io::Result<&'a [u8]> {
    debug_assert!(filled <= buf.len() && filled <= size && size <= buf.capacity());
    if size > WINDOW {
        // A nested container may span most of the file. Avoid
        // initializing the whole range before the read succeeds.
        debug_assert_eq!(filled, 0);
        buf.clear();
        input.take(size as u64).read_to_end(buf)?;
        return Ok(buf);
    }
    if buf.len() < size {
        buf.resize(size, 0);
    }
    while filled < size {
        match input.read(&mut buf[filled..size]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    // The unused tail can still contain valid shaders from an earlier read.
    Ok(&buf[..filled])
}

// Nearby candidates share a read. Never split an overlapping pair:
// a nested marker must be visited only once, in its original order.
fn cover(spans: &mut Vec<Range<usize>>, bytes: Range<usize>) {
    if let Some(last) = spans.last_mut()
        && (bytes.start < last.end || bytes.end - last.start <= BLOCK)
    {
        last.end = last.end.max(bytes.end);
    } else {
        spans.push(bytes);
    }
}

// A small file and a candidate window use the same streaming paths. Stop
// before parsing the next container if the queue closes.
fn visit_slice(data: &[u8], packed: bool, emit: &mut impl FnMut(Cow<'_, [u8]>) -> bool) -> bool {
    if packed {
        return sgd5::unpacked(data).all(|bytes| emit(Cow::Owned(bytes)));
    }
    for at in memmem::find_iter(data, b"DXBC") {
        if let Ok(shader) = Container::parse(&data[at..])
            && !emit(Cow::Borrowed(shader.raw))
        {
            return false;
        }
    }
    true
}

/// Reuse one read window across files in a preparation pass.
#[derive(Default)]
pub(super) struct Scanner {
    buf: Vec<u8>,
}

impl Scanner {
    /// Stop reading candidates as soon as the downstream queue declines a record.
    pub(super) fn visit(
        &mut self,
        path: &Path,
        emit: impl FnMut(Cow<'_, [u8]>) -> bool,
    ) -> io::Result<()> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len > MAX_FILE {
            return Ok(());
        }
        let result = scan(&mut file, len as usize, &mut self.buf, emit);
        // Overlapping candidates can require a much larger read. Release it
        // even when the scan failed or the queue stopped accepting records.
        if self.buf.capacity() > WINDOW {
            self.buf = Vec::new();
        }
        result
    }
}

fn scan(
    input: &mut (impl Read + Seek),
    mut len: usize,
    buf: &mut Vec<u8>,
    mut emit: impl FnMut(Cow<'_, [u8]>) -> bool,
) -> io::Result<()> {
    reserve(buf, len.min(WINDOW))?;
    if len <= BLOCK {
        let data = read_window(input, buf, 0, len)?;
        if sgd5::is_sgd5(data) && !visit_slice(data, true, &mut emit) {
            return Ok(());
        }
        visit_slice(data, false, &mut emit);
        return Ok(());
    }

    let mut raw = Vec::new();
    let mut packed = Vec::new();
    let mut archive = false;
    let mut kept = 0;
    let mut start = 0usize;
    while start < len {
        let left = start.saturating_sub(BEFORE);
        let right = (start + BLOCK + AFTER).min(len);
        let data = read_window(input, buf, kept, right - left)?;
        // A file can shrink between metadata and either read.
        if data.len() < right - left {
            len = left + data.len();
        }
        let until = (start + BLOCK).min(len);
        archive = archive || sgd5::is_sgd5(data);
        let from = start - left;
        let markers = &data[from..(until - left + 3).min(data.len())];
        for pos in memmem::find_iter(markers, b"DXBC") {
            // Size is only a read hint. Container::parse still validates
            // the complete header, offsets and parts below.
            let at = start + pos;
            if len - at >= 32 {
                let word = from + pos + 24;
                let size = u32::from_le_bytes(data[word..word + 4].try_into().unwrap()) as usize;
                let parts =
                    u32::from_le_bytes(data[word + 4..word + 8].try_into().unwrap()) as usize;
                if (32..=len - at).contains(&size)
                    && parts <= MAX_DXBC_PARTS
                    && parts <= (size - 32) / 4
                {
                    cover(&mut raw, at..at + size);
                }
            }
        }
        for (offset, size) in sgd5::record_headers(data) {
            let at = left + offset;
            if (start..until).contains(&at) && size <= len - at {
                cover(&mut packed, at - BEFORE..at + size);
            }
        }
        start = until;
        if start < len {
            // Carry only the overlap needed by the next window, including
            // a short tail if we reached EOF in the lookahead.
            let next = start - BEFORE - left;
            let end = data.len();
            kept = end - next;
            buf.copy_within(next..end, 0);
        }
    }

    let mut read_to = len;
    for (spans, is_packed) in [(&packed, true), (&raw, false)] {
        if is_packed && !archive {
            continue;
        }
        for range in spans {
            if range.start >= len {
                break;
            }
            if read_to != range.start {
                input.seek(SeekFrom::Start(range.start as u64))?;
            }
            let size = range.end.min(len) - range.start;
            reserve(buf, size)?;
            let data = read_window(input, buf, 0, size)?;
            read_to = range.start + data.len();
            if data.len() < size {
                len = read_to;
            }
            if !visit_slice(data, is_packed, &mut emit) {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::sources;
    use super::*;
    use std::io::Cursor;

    fn scan(
        input: &mut (impl Read + Seek),
        len: usize,
        mut emit: impl FnMut(Cow<'_, [u8]>),
    ) -> io::Result<()> {
        super::scan(input, len, &mut Vec::new(), |bytes| {
            emit(bytes);
            true
        })
    }

    // Raw deflate containing the same empty DXBC as the small-file scan fixture.
    const PACKED: &[u8] = b"\x00\x32\x17\0\0\0\xe7\xdc\x0d\0\x17\0\0\0\x20\0\0\0\x73\x89\x70\x72\x66\xc0\x02\x14\xa0\x34\x00";

    fn raw(id: u8, size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        data[..4].copy_from_slice(b"DXBC");
        data[4] = id;
        data[24..28].copy_from_slice(&(size as u32).to_le_bytes());
        data
    }

    fn compare(data: &[u8]) -> Vec<Vec<u8>> {
        let expected: Vec<_> = sources(data)
            .into_iter()
            .filter_map(|source| source.bytes().map(Cow::into_owned))
            .collect();
        let mut got = Vec::new();
        scan(&mut Cursor::new(data), data.len(), |s| {
            got.push(s.into_owned())
        })
        .unwrap();
        assert_eq!(got, expected);
        got
    }

    #[test]
    fn packed_records_precede_raw_and_can_stop_both_scan_paths() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("vodka-mixed-{}-{nonce}", std::process::id()));
        let mut scanner = Scanner::default();
        for padding in [0, BLOCK] {
            let mut data = raw(1, 32);
            data.extend_from_slice(PACKED);
            data.extend_from_slice(PACKED);
            data.resize(data.len() + padding, 0);
            data.extend_from_slice(b"SGD5");
            std::fs::write(&path, data)?;
            let mut ids = Vec::new();
            scanner.visit(&path, |bytes| {
                ids.push(bytes[4]);
                false
            })?;
            assert_eq!(ids, [0]);
            ids.clear();
            scanner.visit(&path, |bytes| {
                ids.push(bytes[4]);
                true
            })?;
            std::fs::remove_file(&path)?;
            assert_eq!(ids, [0, 0, 1]);
        }
        Ok(())
    }

    #[test]
    fn reuses_a_window_without_carrying_bytes_or_oversized_reads_between_files() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path =
            std::env::temp_dir().join(format!("vodka-window-{}-{nonce}", std::process::id()));
        let mut scanner = Scanner::default();
        let mut ids = Vec::new();
        for size in [BLOCK + 1, BLOCK, 32, BLOCK + 1] {
            let mut data = raw(1, 32);
            data.resize(size, 0);
            std::fs::write(&path, data)?;
            scanner.visit(&path, |bytes| {
                ids.push(bytes[4]);
                true
            })?;
            assert!((BLOCK..=WINDOW).contains(&scanner.buf.capacity()));
        }
        assert_eq!(ids, [1, 1, 1, 1]);
        std::fs::write(&path, [])?;
        scanner.visit(&path, |_| unreachable!())?;
        std::fs::write(&path, raw(2, WINDOW + 1))?;
        scanner.visit(&path, |bytes| {
            ids.push(bytes[4]);
            false
        })?;
        std::fs::remove_file(&path)?;
        assert_eq!(ids, [1, 1, 1, 1, 2]);
        assert!(scanner.buf.capacity() <= WINDOW);
        Ok(())
    }

    #[test]
    fn split_headers_and_late_archive_magic_keep_packed_then_raw_order() {
        for offset in [
            BLOCK - 31,
            BLOCK - 3,
            BLOCK - 1,
            BLOCK,
            BLOCK + 1,
            BLOCK + 5,
        ] {
            let mut data = vec![0; 3 * BLOCK + 2];
            data[..32].copy_from_slice(&raw(1, 32));
            data[offset..offset + 32].copy_from_slice(&raw(2, 32));
            let start = BLOCK + offset - BEFORE;
            data[start..start + PACKED.len()].copy_from_slice(PACKED);
            data[3 * BLOCK - 2..].copy_from_slice(b"SGD5");
            let got = compare(&data);
            assert_eq!(got, [raw(0, 32), raw(1, 32), raw(2, 32)]);
            data[3 * BLOCK - 2] = 0;
            assert_eq!(compare(&data).len(), 2);
        }
    }

    #[test]
    fn nested_and_repeated_raw_containers_are_emitted_once_per_offset() {
        let mut data = raw(1, 2 * BLOCK + 32);
        for at in [BLOCK - 1, BLOCK + 31, 2 * BLOCK] {
            data[at..at + 32].copy_from_slice(&raw(2, 32));
        }
        assert_eq!(compare(&data).len(), 4);
    }

    #[test]
    fn invalid_lengths_corrupt_bodies_and_incomplete_tails_do_not_hide_valid_records() {
        let mut data = vec![0; BLOCK + 512];
        data[..4].copy_from_slice(b"SGD5");
        data[16..48].copy_from_slice(&raw(1, 32));
        data[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        data[64..96].copy_from_slice(&raw(2, 32));
        data[92..96].copy_from_slice(&1u32.to_le_bytes());
        data[128..128 + PACKED.len()].copy_from_slice(PACKED);
        data[146] = 0xff;
        data[BLOCK..BLOCK + 32].copy_from_slice(&raw(3, 32));
        data.extend_from_slice(&PACKED[..PACKED.len() - 1]);
        assert_eq!(compare(&data), [raw(3, 32)]);
        data.extend_from_slice(b"DXBC");
        compare(&data);
    }

    #[test]
    fn full_windows_read_once_and_adjacent_candidates_stay_sequential() -> io::Result<()> {
        struct Counted {
            data: Cursor<Vec<u8>>,
            reads: Vec<usize>,
            seeks: Vec<SeekFrom>,
        }
        impl Read for Counted {
            fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
                self.reads.push(dst.len());
                self.data.read(dst)
            }
        }
        impl Seek for Counted {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.seeks.push(pos);
                self.data.seek(pos)
            }
        }

        let mut input = Counted {
            data: Cursor::new(raw(7, BLOCK).repeat(3)),
            reads: Vec::new(),
            seeks: Vec::new(),
        };
        let mut ids = Vec::new();
        scan(&mut input, 3 * BLOCK, |s| ids.push(s[4]))?;
        assert_eq!(ids, [7, 7, 7]);
        assert_eq!(
            input.reads,
            [BLOCK + AFTER, BLOCK, BLOCK - AFTER, BLOCK, BLOCK, BLOCK]
        );
        assert_eq!(input.seeks, [SeekFrom::Start(0)]);
        Ok(())
    }

    #[test]
    fn interrupted_windows_retry_and_short_files_hide_old_bytes() -> io::Result<()> {
        struct Partial(usize);
        impl Read for Partial {
            fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 | 3 => Err(io::ErrorKind::Interrupted.into()),
                    2 | 4 => {
                        dst[0] = self.0 as u8;
                        Ok(1)
                    }
                    5 => Ok(0),
                    _ => Err(io::ErrorKind::PermissionDenied.into()),
                }
            }
        }
        let mut input = Partial(0);
        let mut buf = vec![9; 64];
        let bytes = read_window(&mut input, &mut buf, 2, 32)?;
        assert_eq!(bytes, [9, 9, 2, 4]);
        let error = read_window(&mut input, &mut buf, 0, 32).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);

        let mut longer = Cursor::new([1; 64]);
        assert_eq!(read_window(&mut longer, &mut buf, 0, 32)?, [1; 32]);
        assert_eq!(longer.position(), 32);

        let mut stale = raw(1, 32);
        let mut empty = Cursor::new(Vec::<u8>::new());
        super::scan(&mut empty, 32, &mut stale, |_| panic!("stale shader"))?;
        Ok(())
    }

    #[test]
    fn dense_input_handles_short_reads_without_requesting_the_whole_file() {
        struct ShortReads(Cursor<Vec<u8>>);
        impl Read for ShortReads {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert!(buf.len() <= BLOCK + BEFORE + AFTER);
                let len = buf.len().min(8191);
                self.0.read(&mut buf[..len])
            }
        }
        impl Seek for ShortReads {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.0.seek(pos)
            }
        }

        let data = raw(7, 16384).repeat(192);
        let len = data.len();
        let mut input = ShortReads(Cursor::new(data));
        let mut count = 0;
        scan(&mut input, len, |s| {
            assert_eq!(s.len(), 16384);
            count += 1;
        })
        .unwrap();
        assert_eq!(count, 192);
    }

    #[test]
    fn invalid_part_count_does_not_force_a_whole_file_reread() {
        let mut data = vec![0; 3 * BLOCK];
        data[..4].copy_from_slice(b"DXBC");
        data[24..28].copy_from_slice(&(3 * BLOCK as u32).to_le_bytes());
        data[BLOCK..BLOCK + 32].copy_from_slice(&raw(1, 32));
        data[2 * BLOCK..2 * BLOCK + 32].copy_from_slice(&raw(2, 32));
        // 257 offsets fit in the declared body but exceed the parser's limit.
        for count in [257u32, u32::MAX] {
            data[28..32].copy_from_slice(&count.to_le_bytes());
            assert!(Container::parse(&data).is_err());
            let mut input = Cursor::new(&data);
            let mut ids = Vec::new();
            scan(&mut input, data.len(), |bytes| ids.push(bytes[4])).unwrap();
            assert_eq!(ids, [1, 2]);
            assert_eq!(input.position(), (2 * BLOCK + 32) as u64);
        }
    }

    #[test]
    fn smaller_reads_reuse_the_existing_allocation() -> io::Result<()> {
        let mut buf = vec![1; 4096];
        let storage = buf.as_ptr();
        let capacity = buf.capacity();
        reserve(&mut buf, 32)?;
        assert_eq!(buf.len(), 4096);
        assert_eq!(buf.capacity(), capacity);
        assert_eq!(buf.as_ptr(), storage);
        Ok(())
    }

    #[test]
    fn growth_stops_at_the_next_power_of_two_inside_the_window() -> io::Result<()> {
        let mut buf = vec![1; 192 << 10];
        reserve(&mut buf, 224 << 10)?;
        assert!((224 << 10..=256 << 10).contains(&buf.capacity()));
        assert!(buf.is_empty());
        Ok(())
    }

    #[test]
    fn failed_buffer_growth_is_reported_as_out_of_memory() {
        let err = reserve(&mut Vec::new(), usize::MAX).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::OutOfMemory);
    }

    #[test]
    fn truncation_on_either_pass_preserves_complete_records() {
        struct Shrinking(Cursor<Vec<u8>>);
        impl Read for Shrinking {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl Seek for Shrinking {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.0.get_mut().truncate(BLOCK + 63);
                self.0.seek(pos)
            }
        }

        let mut data = vec![0; BLOCK];
        data.extend(raw(1, 32));
        data.extend(raw(2, 32));
        let mut prefix = Cursor::new(&data[..data.len() - 1]);
        let mut first = Vec::new();
        scan(&mut prefix, data.len(), |s| first.push(s.into_owned())).unwrap();
        assert_eq!(first, [raw(1, 32)]);
        let len = data.len();
        let mut second = Vec::new();
        scan(&mut Shrinking(Cursor::new(data)), len, |s| {
            second.push(s.into_owned())
        })
        .unwrap();
        assert_eq!(second, first);
    }
}
