//! How long a sound file plays, as World Editor works it out for the map's
//! script (`SetSoundDuration`), in milliseconds, rounded:
//!
//! - WAV: the size of its data over its bytes a second.
//! - FLAC (Reforged's): its samples over its sample rate, cut down.
//! - Ogg Vorbis (Reforged 3.0's): its last page's samples over its rate,
//!   cut down: `DeathPactTargetBirth1.ogg` of 3.0.1 is 36051 samples at
//!   22050 Hz (1634.97 ms), and Reforged's World Editor wrote 1634 for it
//!   (Castle Revival's `war3map.lua`); FLAC taken as the same, no map's
//!   number at hand to check it.
//! - MP3: the file's size from its first frame, over the first frame's bit
//!   rate, as if every frame had it. A file of variable bit rate whose
//!   first frame is its Xing frame comes out longer than it plays, and a
//!   file with an ID3v1 tag at its end (`TAG`, 128 bytes) is taken for 128
//!   bytes longer than it is: World Editor's numbers all the same (every
//!   MP3 of The Castle, 78), which is what a map's script has.

/// How long `bytes`, a WAV, FLAC or MP3 file, plays: `None` when it's
/// none, or doesn't read.
pub fn duration_ms(bytes: &[u8]) -> Option<u32> {
    if bytes.starts_with(b"RIFF") {
        wav(bytes)
    } else if bytes.starts_with(b"fLaC") {
        flac(bytes)
    } else if bytes.starts_with(b"OggS") {
        ogg(bytes)
    } else {
        mp3(bytes)
    }
}

/// Ogg Vorbis (Reforged 3.0's sounds): the last page's granule position
/// (its samples) over the identification header's sample rate, rounded.
fn ogg(b: &[u8]) -> Option<u32> {
    // The first page's packet: `\x01vorbis`, its rate at byte 12 of it.
    let segments = usize::from(*b.get(26)?);
    let packet = 27 + segments;
    if b.get(packet..packet + 7)? != b"\x01vorbis" {
        return None;
    }
    let rate = u32_le(b, packet + 12)?;
    // The last page: the last `OggS` with a granule position set.
    let last = (0..b.len().saturating_sub(27)).rev().find(|&i| &b[i..i + 4] == b"OggS")?;
    let granule = u64::from_le_bytes(b.get(last + 6..last + 14)?.try_into().ok()?);
    (rate > 0 && granule > 0 && granule != u64::MAX).then(|| (granule * 1000 / u64::from(rate)) as u32)
}

/// FLAC (Reforged's sounds): its `STREAMINFO`'s samples over its sample
/// rate, rounded.
fn flac(b: &[u8]) -> Option<u32> {
    // The first metadata block is STREAMINFO (type 0): 34 bytes after its
    // 4-byte header; the sample rate's 20 bits at byte 10, the total
    // samples' 36 bits ending at byte 18.
    let info = b.get(8..8 + 34)?;
    if b.get(4)? & 0x7F != 0 {
        return None;
    }
    let rate = (u32::from(info[10]) << 12) | (u32::from(info[11]) << 4) | (u32::from(info[12]) >> 4);
    let samples = (u64::from(info[13] & 0x0F) << 32) | u64::from(u32::from_be_bytes(info[14..18].try_into().ok()?));
    (rate > 0 && samples > 0).then(|| (samples * 1000 / u64::from(rate)) as u32)
}

fn u32_le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn wav(b: &[u8]) -> Option<u32> {
    if b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut rate, mut size) = (None, None);
    let mut at = 12;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let n = u32_le(b, at + 4)? as usize;
        match id {
            b"fmt " => rate = u32_le(b, at + 16),
            b"data" => size = Some(n),
            _ => {}
        }
        at += 8 + n + (n & 1);
    }
    let (rate, size) = (rate.filter(|&r| r > 0)?, size?);
    Some((size as f64 * 1000.0 / f64::from(rate)).round() as u32)
}

/// Kilobits a second, by bit rate index: MPEG-1 Layer III, MPEG-2 and 2.5
/// Layer III.
const BITRATES_1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const BITRATES_2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

fn mp3(b: &[u8]) -> Option<u32> {
    let mut at = 0;
    // An ID3v2 tag first: its size, seven bits a byte.
    if b.starts_with(b"ID3") && b.len() >= 10 {
        let size = (usize::from(b[6]) << 21) | (usize::from(b[7]) << 14) | (usize::from(b[8]) << 7) | usize::from(b[9]);
        at = 10 + size;
    }
    while at + 4 <= b.len() {
        let h = u32::from_be_bytes(b[at..at + 4].try_into().ok()?);
        let version = (h >> 19) & 3;
        let layer = (h >> 17) & 3;
        let index = ((h >> 12) & 15) as usize;
        let rate = (h >> 10) & 3;
        if (h >> 21) & 0x7FF != 0x7FF || version == 1 || layer != 1 || index == 0 || index == 15 || rate == 3 {
            at += 1;
            continue;
        }
        let kbps = if version == 3 { BITRATES_1[index] } else { BITRATES_2[index] };
        let id3v1 = if b.len() >= 128 && &b[b.len() - 128..b.len() - 125] == b"TAG" { 128 } else { 0 };
        let bits = (b.len() - at + id3v1) as f64 * 8.0;
        return Some((bits * 1000.0 / (f64::from(kbps) * 1000.0)).round() as u32);
    }
    None
}

#[cfg(test)]
#[path = "audio.test.rs"]
mod tests;
