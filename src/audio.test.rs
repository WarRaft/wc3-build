use super::*;

fn wav_bytes(rate: u32, data: usize) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 1, 0]);
    b.extend(22050u32.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend([2, 0, 16, 0]);
    b.extend(b"LIST");
    b.extend(3u32.to_le_bytes());
    b.extend([0, 0, 0, 0]);
    b.extend(b"data");
    b.extend((data as u32).to_le_bytes());
    b.extend(vec![0; data]);
    b
}

#[test]
fn wav_its_data_over_its_rate() {
    // 44100 bytes a second, 49920 of data: 1131.97, rounded.
    assert_eq!(duration_ms(&wav_bytes(44100, 49920)), Some(1132));
    assert_eq!(duration_ms(b"RIFF\0\0\0\0WAVE"), None);
}

#[test]
fn mp3_from_its_first_frame() {
    // An ID3 tag of 6 bytes, a byte of junk, then frames of MPEG-1 Layer
    // III, 128 kbps, 44.1 kHz: 16000 bytes from the first is a second.
    let mut b = b"ID3\x03\0\0\0\0\0\x06abcdef\x00".to_vec();
    let frame = [0xFF, 0xFB, 0x90, 0x00];
    let start = b.len();
    b.extend(frame);
    b.resize(start + 16000, 0);
    assert_eq!(duration_ms(&b), Some(1000));
    // MPEG-2, 64 kbps: 8000 bytes a second.
    let mut b = vec![0xFF, 0xF3, 0x84, 0x00];
    b.resize(4000, 0);
    assert_eq!(duration_ms(&b), Some(500));
    // An ID3v1 tag at the end: 128 bytes more, as World Editor counts.
    let mut b = vec![0xFF, 0xF3, 0x84, 0x00];
    b.resize(4000 - 128, 0);
    b.extend(b"TAG");
    b.resize(4000, 0);
    assert_eq!(duration_ms(&b), Some(516));
    assert_eq!(duration_ms(b"not a sound"), None);
}

/// FLAC (Reforged's): its STREAMINFO's samples over its rate. Made as
/// `Buildings/Human/Farm/FarmDeath1.flac` of 3.0.1 has them (84796 samples
/// at 44100 Hz: macOS's `afinfo` says 1.922812 s).
#[test]
fn flac_by_its_stream_info() {
    let mut b = b"fLaC".to_vec();
    b.extend([0x80, 0, 0, 34]);
    let mut info = [0u8; 34];
    let (rate, samples): (u32, u64) = (44100, 84796);
    info[10] = (rate >> 12) as u8;
    info[11] = (rate >> 4) as u8;
    info[12] = ((rate & 0xF) << 4) as u8;
    info[13] = ((samples >> 32) & 0xF) as u8;
    info[14..18].copy_from_slice(&(samples as u32).to_be_bytes());
    b.extend(info);
    assert_eq!(duration_ms(&b), Some(1922));
}

/// Ogg Vorbis (Reforged 3.0's): its last page's granule over its rate, cut
/// down, as `DeathPactTargetBirth1.ogg` of 3.0.1 has them (36051 samples at
/// 22050 Hz) and Reforged's World Editor's 1634 for it.
#[test]
fn ogg_by_its_last_page() {
    let page = |granule: u64, packet: &[u8]| {
        let mut p = b"OggS".to_vec();
        p.extend([0, 0]);
        p.extend(granule.to_le_bytes());
        p.extend([0; 12]);
        p.push(1);
        p.push(packet.len() as u8);
        p.extend(packet);
        p
    };
    let mut id = b"\x01vorbis".to_vec();
    id.extend([0, 0, 0, 0, 1]);
    id.extend(22050u32.to_le_bytes());
    id.extend([0; 13]);
    let mut b = page(0, &id);
    b.extend(page(36051, b"audio"));
    assert_eq!(duration_ms(&b), Some(1634));
}
