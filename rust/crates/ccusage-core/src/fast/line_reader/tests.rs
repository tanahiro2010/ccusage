use std::io::{self, Cursor, Read};

use super::LineReader;

fn read_lines(content: &[u8], capacity: usize) -> Vec<Vec<u8>> {
    let mut reader = LineReader::with_buffer(vec![0; capacity], Cursor::new(content));
    let mut lines = Vec::new();
    while let Some(line) = reader.next_line().unwrap() {
        lines.push(line.to_vec());
    }
    lines
}

#[test]
fn line_reader_splits_lines_across_buffer_boundaries() {
    let content = b"one\n\ntwo lines longer than the buffer\nthree";
    for capacity in [1, 2, 3, 7, 64] {
        let lines = read_lines(content, capacity);
        assert_eq!(
            lines,
            [
                b"one\n".as_slice(),
                b"\n",
                b"two lines longer than the buffer\n",
                b"three"
            ],
        );
        assert_eq!(lines.concat(), content);
    }
    assert!(read_lines(b"", 4).is_empty());
    assert_eq!(read_lines(b"one\n", 4), [b"one\n".to_vec()]);
}

struct Failing;

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("read failed"))
    }
}

#[test]
fn line_reader_keeps_the_partial_line_before_a_read_error() {
    let mut reader =
        LineReader::with_buffer(vec![0; 4], Cursor::new(b"complete\npartial").chain(Failing));
    assert_eq!(reader.next_line().unwrap(), Some(b"complete\n".as_slice()));
    assert!(reader.next_line().is_err());
    assert_eq!(reader.rest(), b"partial");
}

struct Counted<'a> {
    inner: Cursor<&'a [u8]>,
    reads: usize,
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        self.inner.read(buffer)
    }
}

fn read_with_len(content: &[u8], len: u64, capacity: usize) -> (Vec<Vec<u8>>, usize) {
    let source = Counted {
        inner: Cursor::new(content),
        reads: 0,
    };
    let mut reader = LineReader::with_buffer(vec![0; capacity], source).with_len(len);
    let mut lines = Vec::new();
    while let Some(line) = reader.next_line().unwrap() {
        lines.push(line.to_vec());
    }
    (lines, reader.reader.reads)
}

#[test]
fn line_reader_skips_the_end_of_input_read_at_the_expected_length() {
    let content = b"one\ntwo\n";
    assert_eq!(read_lines(content, 64).len(), 2);
    assert_eq!(
        read_with_len(content, 8, 64),
        (vec![b"one\n".to_vec(), b"two\n".to_vec()], 1)
    );
    assert_eq!(read_with_len(content, 8, 3).0, read_lines(content, 3));
}

#[test]
fn line_reader_reads_to_end_of_input_when_the_length_is_not_conclusive() {
    let partial = b"one\ntwo";
    assert_eq!(
        read_with_len(partial, 7, 64),
        (vec![b"one\n".to_vec(), b"two".to_vec()], 2)
    );
    let grown = b"one\ntwo\nthree\n";
    assert_eq!(read_with_len(grown, 4, 64), (read_lines(grown, 64), 2));
    let shrunk = b"one\n";
    assert_eq!(read_with_len(shrunk, 8, 64), (read_lines(shrunk, 64), 2));
    let full_buffer = b"one\n";
    assert_eq!(
        read_with_len(full_buffer, 4, 4),
        (read_lines(full_buffer, 4), 2)
    );
    assert_eq!(read_with_len(b"", 0, 4), (Vec::new(), 1));
}
