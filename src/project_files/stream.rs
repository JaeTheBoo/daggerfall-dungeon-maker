//! How exported project files are packed: the lines of a text, compressed as
//! one gzip stream.
//!
//! There is one stream and it holds no file names, so nothing in such a file
//! can say where anything is written. A file may come from anyone, so reading
//! one trusts nothing it says about itself: lines are unpacked one at a time
//! and counted against limits as they come out (a small file can be made to
//! unpack to a huge one), and the whole stream has to end where the file does
//! with the length and checksum it was written with.

use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use flate2::bufread::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

/// What every gzip file starts with (its marker, then the one compression method there is).
const GZIP_START: [u8; 3] = [0x1F, 0x8B, 8];

/// How hard the text is packed, from 0 to 9. (The usual 6 takes more than twice
/// as long as this on custom models, for 2% less.)
const LEVEL: u32 = 4;

/// How much of a line is looked at to tell how long it may be, in bytes.
const LINE_START: u64 = 16;

/// How large a packed file may be, and what may come out of it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub file: u64,
    /// The most its lines may hold together.
    pub unpacked: u64,
    /// The most they may hold together, as times the size of the file, once
    /// they hold more than [`Limits::always_allowed`]. (Text of cells and
    /// models packs to between a third and a fiftieth.)
    pub ratio: u64,
    pub always_allowed: u64,
}

impl Limits {
    pub(super) const USUAL: Self =
        Self { file: 256 << 20, unpacked: 1 << 30, ratio: 200, always_allowed: 16 << 20 };
}

/// Whether the file at `path` is packed as exported project files are (a
/// saved project is plain text).
pub fn is_packed(path: &Path) -> bool {
    let mut start = [0; GZIP_START.len()];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == GZIP_START
}

/// Packs `lines` into `output`.
pub(super) struct Packer<Output: Write> {
    /// (Buffered, as JSON is written a few bytes at a time.)
    encoder: BufWriter<GzEncoder<Output>>,
}

impl<Output: Write> Packer<Output> {
    /// The stream names no file, time or computer.
    pub(super) fn new(output: Output) -> Self {
        Self { encoder: BufWriter::new(GzEncoder::new(output, Compression::new(LEVEL))) }
    }

    /// Adds `value` as a line of JSON.
    pub(super) fn add(&mut self, value: &impl serde::Serialize) -> Result<(), String> {
        serde_json::to_writer(&mut self.encoder, value).map_err(|error| error.to_string())?;
        self.encoder.write_all(b"\n").map_err(|error| error.to_string())
    }

    /// Ends the stream, and returns what it was packed into.
    pub(super) fn finish(self) -> Result<Output, String> {
        let encoder = self.encoder.into_inner().map_err(|error| error.to_string())?;
        encoder.finish().map_err(|error| error.to_string())
    }
}

/// Reads the file at `path`, if it is no larger than `limits` allow.
pub(super) fn read_file(path: &Path, limits: Limits) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    // Not trusting the size the system gives: it may grow while it is read.
    file.take(limits.file + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limits.file {
        return Err(format!("it is larger than {} MB", limits.file >> 20));
    }
    Ok(bytes)
}

/// Unpacks `bytes`, handing each line to `take`, which is told the line's
/// number (from 0) and may refuse it. `line_limit` gives the most bytes a
/// line starting with the given bytes (its first 16, or all of it) may have.
///
/// Whether the stream is whole is only known at its end: what `take` was
/// handed is to be used only once this returns `Ok`.
pub(super) fn unpack(
    bytes: &[u8],
    limits: Limits,
    line_limit: impl Fn(&[u8]) -> u64,
    mut take: impl FnMut(usize, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    if !bytes.starts_with(&GZIP_START) {
        return Err("it is not a compressed file".to_string());
    }
    let allowed = limits.unpacked.min(limits.always_allowed.max(limits.ratio * bytes.len() as u64));
    let mut reader = BufReader::with_capacity(1 << 16, GzDecoder::new(bytes));
    let mut unpacked = 0;
    let mut line = Vec::new();
    for number in 0.. {
        line.clear();
        // Its first bytes tell how long it may be.
        reader.by_ref().take(LINE_START).read_until(b'\n', &mut line).map_err(damage)?;
        if line.is_empty() {
            break;
        }
        let longest = line_limit(&line);
        if !line.ends_with(b"\n") {
            let rest = (longest.min(allowed - unpacked) + 1).saturating_sub(line.len() as u64);
            reader.by_ref().take(rest).read_until(b'\n', &mut line).map_err(damage)?;
        }
        unpacked += line.len() as u64;
        if unpacked > allowed {
            return Err(format!(
                "it unpacks to far more than a file of its size should ({} MB)",
                allowed >> 20
            ));
        }
        if line.len() as u64 > longest {
            return Err("one of its items is far too large".to_string());
        }
        if line.pop() != Some(b'\n') {
            return Err("it breaks off in the middle of an item".to_string());
        }
        take(number, &line)?;
    }
    // The decoder has checked the length and checksum at the end of the stream.
    match reader.into_inner().into_inner().is_empty() {
        true => Ok(()),
        false => Err("something else follows what it holds".to_string()),
    }
}

/// What is wrong with a stream that gives `error`.
fn damage(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::UnexpectedEof => "it breaks off before its end".to_string(),
        _ => format!("its compressed data is damaged ({error})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(lines: &[&str]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        lines.iter().for_each(|line| encoder.write_all(line.as_bytes()).unwrap());
        encoder.finish().unwrap()
    }

    /// The lines `bytes` hold, with limits of 1 MB whole, 1000 bytes a line,
    /// and 50 times the file's size over 10 000 bytes.
    fn read(bytes: &[u8]) -> Result<Vec<String>, String> {
        let limits = Limits { file: 1 << 20, unpacked: 1 << 20, ratio: 50, always_allowed: 10_000 };
        let mut lines = Vec::new();
        unpack(
            bytes,
            limits,
            |_| 1000,
            |number, line| {
                assert_eq!(number, lines.len());
                lines.push(String::from_utf8_lossy(line).into_owned());
                Ok(())
            },
        )?;
        Ok(lines)
    }

    #[test]
    fn lines_read_back_as_packed() {
        let mut packer = Packer::new(Vec::new());
        packer.add(&"first\nline").unwrap();
        packer.add(&[1, 2, 3]).unwrap();
        let bytes = packer.finish().unwrap();
        assert_eq!(read(&bytes).unwrap(), ["\"first\\nline\"", "[1,2,3]"]);
        // No file name, comment, extra field or time.
        assert_eq!(bytes[3..8], [0; 5]);
        assert_eq!(read(&packed(&[])).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn damaged_files_are_refused() {
        let whole = packed(&["one\n", "two\n"]);
        assert_eq!(read(&whole).unwrap(), ["one", "two"]);
        for length in 0..whole.len() {
            assert!(read(&whole[..length]).is_err(), "accepted the first {length} bytes");
        }
        // Any byte changed shows, but for those of the header that say when and where it was packed.
        for index in (0..whole.len()).filter(|index| !(4..10).contains(index)) {
            let mut changed = whole.clone();
            changed[index] ^= 0x55;
            assert!(read(&changed).is_err(), "accepted a change of byte {index}");
        }
        let mut followed = whole.clone();
        followed.extend_from_slice(b"MZ");
        assert!(read(&followed).unwrap_err().contains("follows"));
        // A second stream after the first, which some programs would unpack too.
        let mut twice = whole.clone();
        twice.extend(&whole);
        assert!(read(&twice).unwrap_err().contains("follows"));
        assert!(read(&packed(&["one\n", "tw"])).unwrap_err().contains("middle"));
        assert!(read(b"{\"format\": 1}").unwrap_err().contains("not a compressed file"));
    }

    #[test]
    fn files_that_unpack_to_too_much_are_refused() {
        let line = format!("{}\n", "0".repeat(900));
        // Short enough not to matter, however well it packs.
        assert_eq!(read(&packed(&[line.as_str(); 10])).unwrap().len(), 10);
        let bomb = packed(&vec![line.as_str(); 1000]);
        assert!(bomb.len() < 5000, "{} bytes", bomb.len());
        assert!(read(&bomb).unwrap_err().contains("far more than"));
        let long = "0".repeat(2000);
        assert!(read(&packed(&[&long, "\n"])).unwrap_err().contains("too large"));
    }
}
