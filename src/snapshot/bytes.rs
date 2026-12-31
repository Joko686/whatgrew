//! Numbers, texts and checksums as bytes.

use super::format::{FormatError, damaged};

/// LEB128: seven bits per byte, lowest first.
pub fn put(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// Makes numbers near zero small, whatever their sign: 0, -1, 1, -2, 2, ...
pub fn zigzag(value: i64) -> u64 {
    (value << 1 ^ value >> 63) as u64
}

pub fn unzigzag(value: u64) -> i64 {
    (value >> 1) as i64 ^ -((value & 1) as i64)
}

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let Some((head, tail)) = self.0.split_at_checked(n) else { return damaged("cut off") };
        self.0 = tail;
        Ok(head)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let Some((head, tail)) = self.0.split_first_chunk() else { return damaged("cut off") };
        self.0 = tail;
        Ok(*head)
    }

    pub fn byte(&mut self) -> Result<u8, FormatError> {
        self.array().map(|[b]| b)
    }

    pub fn int(&mut self) -> Result<u64, FormatError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            let bits = u64::from(byte & 0x7F);
            if shift == 63 && bits > 1 {
                break;
            }
            value |= bits << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        damaged("number too large")
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], FormatError> {
        let len = self.int()?;
        self.take(usize::try_from(len).unwrap_or(usize::MAX))
    }

    pub fn end(&self) -> Result<(), FormatError> {
        if self.0.is_empty() { Ok(()) } else { damaged("trailing data") }
    }
}

/// CRC-32 as used by zip and gzip.
pub fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut bit = 0;
            while bit < 8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                bit += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |c, &b| TABLE[usize::from(c as u8 ^ b)] ^ (c >> 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_published_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn numbers_round_trip() {
        for value in [0, 1, 127, 128, 300, u64::MAX / 2, u64::MAX] {
            let mut out = Vec::new();
            put(&mut out, value);
            let mut r = Reader(&out);
            assert_eq!(r.int(), Ok(value));
            assert!(r.end().is_ok());
            assert_eq!(zigzag(unzigzag(value)), value);
        }
        assert_eq!([0, -1, 1, -2].map(zigzag), [0, 1, 2, 3]);
        assert!(Reader(&[0xFF; 11]).int().is_err());
        assert!(Reader(&[0x80]).int().is_err());
    }
}
