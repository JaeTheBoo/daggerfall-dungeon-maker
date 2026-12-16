//! Unity asset bundles in the UnityFS format, as Daggerfall Unity's mods
//! (`.dfmod` files) are built: a header, a table of compressed blocks and of
//! the files inside, then the blocks. Daggerfall Unity's mod builder (and
//! this editor's) compresses with LZ4, which is read here; bundles compressed
//! with LZMA are refused.
//!
//! The files inside are a serialized file (`CAB-…`, see
//! [`super::serialized`]) and the resources its objects keep outside it:
//! texture images (`CAB-….resS`) and sounds (`CAB-….resource`).

/// One file of a bundle.
pub struct BundleFile {
    /// Its name, for example `CAB-0123….resS`.
    pub name: String,
    pub data: Vec<u8>,
}

/// Compression of a block (the low six bits of its flags).
const NONE: u32 = 0;
const LZMA: u32 = 1;
const LZ4: u32 = 2;
const LZ4_HC: u32 = 3;
/// Flag of the header: the table of blocks is at the end of the bundle.
const BLOCKS_INFO_AT_END: u32 = 0x80;
/// Flag of the header: the blocks start at a multiple of 16 bytes.
const BLOCKS_PADDED: u32 = 0x200;

/// Reads the files of the UnityFS bundle `bytes`.
pub fn read_bundle(bytes: &[u8]) -> Result<Vec<BundleFile>, String> {
    let mut reader = BigEndian { bytes, position: 0 };
    let signature = reader.string()?;
    if signature != "UnityFS" {
        return Err(format!("it is not a Unity asset bundle of a known kind ({signature})"));
    }
    let version = reader.u32()?;
    let _player_version = reader.string()?;
    let _engine_version = reader.string()?;
    let _size = reader.u64()?;
    let compressed_info = reader.u32()? as usize;
    let info_size = reader.u32()? as usize;
    let flags = reader.u32()?;
    if version >= 7 {
        reader.align(16);
    }
    let info_start = match flags & BLOCKS_INFO_AT_END != 0 {
        true => bytes.len().checked_sub(compressed_info).ok_or("its table of contents is cut short")?,
        false => reader.position,
    };
    let info_bytes =
        bytes.get(info_start..info_start + compressed_info).ok_or("its table of contents is cut short")?;
    let info = decompress(info_bytes, info_size, flags & 0x3f)?;
    if flags & BLOCKS_INFO_AT_END == 0 {
        reader.position += compressed_info;
    }
    if flags & BLOCKS_PADDED != 0 {
        reader.align(16);
    }

    let mut table = BigEndian { bytes: &info, position: 16 };
    let block_count = table.u32()? as usize;
    let mut blocks = Vec::with_capacity(block_count);
    for _ in 0..block_count {
        let size = table.u32()? as usize;
        let compressed = table.u32()? as usize;
        let block_flags = u32::from(table.u16()?);
        blocks.push((size, compressed, block_flags));
    }
    let file_count = table.u32()? as usize;
    let mut entries = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        let offset = table.u64()? as usize;
        let size = table.u64()? as usize;
        let _flags = table.u32()?;
        let name = table.string()?;
        entries.push((offset, size, name));
    }

    let total: usize = blocks.iter().map(|&(size, ..)| size).sum();
    let mut data = Vec::with_capacity(total);
    for (size, compressed, block_flags) in blocks {
        let start = reader.position;
        let block = bytes.get(start..start + compressed).ok_or("a block of it is cut short")?;
        data.extend(decompress(block, size, block_flags & 0x3f)?);
        reader.position += compressed;
    }
    entries
        .into_iter()
        .map(|(offset, size, name)| {
            let data =
                data.get(offset..offset + size).ok_or_else(|| format!("{name} is cut short"))?.to_vec();
            Ok(BundleFile { name, data })
        })
        .collect()
}

/// `bytes` decompressed to `size` bytes with `compression`.
fn decompress(bytes: &[u8], size: usize, compression: u32) -> Result<Vec<u8>, String> {
    match compression {
        NONE => Ok(bytes.to_vec()),
        LZ4 | LZ4_HC => lz4_block(bytes, size),
        LZMA => Err("it is compressed with LZMA, which this editor cannot read: build it with chunk-based \
                     (LZ4) compression"
            .to_string()),
        other => Err(format!("it uses an unknown compression ({other})")),
    }
}

/// Decompresses one LZ4 block (without a frame) of `size` bytes.
pub fn lz4_block(source: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let bad = || "a block of it is damaged".to_string();
    let mut out = Vec::with_capacity(size);
    let mut position = 0;
    // A length of 15 goes on in the bytes after it, each 255 meaning more.
    let length = |position: &mut usize, mut length: usize| -> Result<usize, String> {
        if length == 15 {
            loop {
                let byte = *source.get(*position).ok_or_else(bad)?;
                *position += 1;
                length += usize::from(byte);
                if byte != 255 {
                    break;
                }
            }
        }
        Ok(length)
    };
    while position < source.len() {
        let token = source[position];
        position += 1;
        let literals = length(&mut position, usize::from(token >> 4))?;
        let literal = source.get(position..position + literals).ok_or_else(bad)?;
        out.extend_from_slice(literal);
        position += literals;
        if position >= source.len() {
            break;
        }
        let offset = usize::from(*source.get(position).ok_or_else(bad)?)
            | usize::from(*source.get(position + 1).ok_or_else(bad)?) << 8;
        position += 2;
        let matched = length(&mut position, usize::from(token & 15))? + 4;
        if offset == 0 || offset > out.len() {
            return Err(bad());
        }
        let start = out.len() - offset;
        for index in 0..matched {
            out.push(out[start + index]);
        }
    }
    if out.len() != size {
        return Err(bad());
    }
    Ok(out)
}

/// Reads the big-endian header and tables of a bundle.
struct BigEndian<'bytes> {
    bytes: &'bytes [u8],
    position: usize,
}

impl BigEndian<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let bytes = self
            .bytes
            .get(self.position..self.position + N)
            .ok_or("its header is cut short")?
            .try_into()
            .map_err(|_| "its header is cut short")?;
        self.position += N;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take()?))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take()?))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.take()?))
    }

    /// A string ended by a zero byte.
    fn string(&mut self) -> Result<String, String> {
        let rest = self.bytes.get(self.position..).ok_or("its header is cut short")?;
        let end = rest.iter().position(|&byte| byte == 0).ok_or("its header is cut short")?;
        let text = String::from_utf8_lossy(&rest[..end]).into_owned();
        self.position += end + 1;
        Ok(text)
    }

    fn align(&mut self, step: usize) {
        self.position = self.position.div_ceil(step) * step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lz4_blocks_copy_literals_and_matches() {
        // "abcabcabcX": three literals, a match of six at offset 3, then a literal.
        let block = [0x32, b'a', b'b', b'c', 3, 0, 0x10, b'X'];
        assert_eq!(lz4_block(&block, 10).unwrap(), b"abcabcabcX");
        assert!(lz4_block(&block, 11).is_err());
    }
}
