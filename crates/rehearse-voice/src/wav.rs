//! How long a WAV sounds.

/// In seconds; none when it is no WAV. A server that makes one as it speaks can't know its size yet,
/// and writes the largest there is: then it is as long as what came.
pub fn seconds(bytes: &[u8]) -> Option<f64> {
    let at = |from: usize, n: usize| bytes.get(from..from.checked_add(n)?);
    let size = |from: usize| Some(u32::from_le_bytes(at(from, 4)?.try_into().ok()?) as usize);
    if at(0, 4)? != b"RIFF" || at(8, 4)? != b"WAVE" {
        return None;
    }
    let (mut from, mut a_second) = (12, None);
    loop {
        let (name, long) = (at(from, 4)?, size(from + 4)?);
        from += 8;
        match name {
            b"fmt " => a_second = size(from + 8).filter(|n| *n > 0),
            b"data" => return Some(long.min(bytes.len() - from) as f64 / a_second? as f64),
            _ => {}
        }
        // Each part starts at an even place.
        from = from.checked_add(long)?.checked_add(long % 2)?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// 16 kHz in 16 bits, with a part before the sound as some have.
    fn wav(data: usize, said: u32) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVEfmt \x12\0\0\0\x01\0\x01\0".to_vec();
        out.extend(16_000u32.to_le_bytes());
        out.extend(32_000u32.to_le_bytes());
        out.extend(b"\x02\0\x10\0\0\0LIST\x03\0\0\0abc\0data");
        out.extend(said.to_le_bytes());
        out.extend(vec![0; data]);
        out
    }

    #[test]
    fn as_long_as_its_sound_whatever_it_says_of_its_size() {
        assert_eq!(seconds(&wav(48_000, 48_000)), Some(1.5));
        assert_eq!(seconds(&wav(48_000, u32::MAX)), Some(1.5), "made as it was sent");
        assert_eq!(seconds(&wav(48_000, 16_000)), Some(0.5), "something may follow it");
        for none in [&b"ID3\x04"[..], b"", b"RIFF\0\0\0\0WAVE", &wav(0, 0)[..40]] {
            assert_eq!(seconds(none), None);
        }
    }
}
