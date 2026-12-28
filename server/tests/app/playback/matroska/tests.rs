use super::{
    cues::points,
    ebml::fields,
    rebuild::{Reader, cluster, rebuild},
};

// Tiny Segment with one video track and no SeekHead. Timestamps use the
// default millisecond scale and a predictive frame hides the middle key.
fn sample(clusters: &[(u16, bool)]) -> tempfile::NamedTempFile {
    let mut segment = vec![
        0x16, 0x54, 0xae, 0x6b, 0x88, 0xae, 0x86, 0xd7, 0x81, 1, 0x83, 0x81, 1,
    ];
    for &(time, predictive) in clusters {
        let [high, low] = time.to_be_bytes();
        let mut data = vec![0xe7, 0x82, high, low];
        if predictive {
            data.extend([0xa3, 0x84, 0x81, 0, 0, 0]);
        }
        data.extend([0xa0, 0x86, 0xa1, 0x84, 0x81, 0, 0, 0]);
        segment.extend([0x1f, 0x43, 0xb6, 0x75, 0x80 | data.len() as u8]);
        segment.extend(data);
    }
    let mut bytes = vec![
        0x1a,
        0x45,
        0xdf,
        0xa3,
        0x80,
        0x18,
        0x53,
        0x80,
        0x67,
        0x80 | segment.len() as u8,
    ];
    bytes.extend(segment);
    let mut file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut file, &bytes).unwrap();
    file
}

#[test]
fn rebuilds_internal_and_trailing_gaps_without_inventing_keyframes() {
    let file = sample(&[(0, false), (32000, true), (64000, false)]);
    let path = file.path().to_str().unwrap();
    let (times, index) = rebuild(path, 70., 0.).unwrap();
    assert_eq!(times, [0., 32., 64., 70.]);
    assert_eq!(index.anchors.len(), 3);
    let mut cmd = tokio::process::Command::new("ffmpeg");
    let preview = index.input(&mut cmd, 32., 33., false);
    assert_eq!(preview.offset, index.anchors[1].1);
    assert_eq!(preview.offset + preview.length, index.anchors[2].1);
    let file = sample(&[(0, false), (32000, true)]);
    let path = file.path().to_str().unwrap();
    assert_eq!(rebuild(path, 65., 0.).unwrap().0, [0., 32., 65.]);
    assert!(rebuild(path, 100., 0.).is_none());
}

#[test]
fn referenced_groups_and_malformed_blocks_are_not_seek_targets() {
    for (bytes, expected) in [
        (
            vec![
                0xe7, 0x81, 0, 0xa0, 0x89, 0xa1, 0x84, 0x81, 0, 0, 0, 0xfb, 0x81, 1,
            ],
            Some(None),
        ),
        (vec![0xe7, 0x81, 0, 0xa3, 0x83, 0x81, 0, 0], None),
        (vec![0xe7, 0x89, 0, 0, 0, 0, 0, 0, 0, 0, 0], None),
    ] {
        let mut file = tempfile::tempfile().unwrap();
        std::io::Write::write_all(&mut file, &bytes).unwrap();
        assert_eq!(
            cluster(&mut Reader::new(file), 0, bytes.len() as u64, 1, true),
            expected
        );
    }
}

#[test]
fn ignores_audio_and_predictive_blocks_and_honors_signed_offsets() {
    let bytes = [
        0xe7, 0x81, 100, 0xa3, 0x84, 0x81, 0, 1, 128, 0xa3, 0x84, 0x82, 0, 2, 0, 0xa3, 0x84, 0x82,
        255, 253, 128,
    ];
    let mut file = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut file, &bytes).unwrap();
    let mut reader = Reader::new(file);
    let end = bytes.len() as u64;
    assert_eq!(cluster(&mut reader, 0, end, 2, false), Some(None));
    assert_eq!(cluster(&mut reader, 0, end, 2, true), Some(Some(97.)));
    assert_eq!(cluster(&mut reader, 0, end - 1, 2, true), None);
}

#[test]
fn filters_other_tracks_and_rejects_partial_indexes() {
    let mut cues = vec![];
    for (time, track) in [(0, 2), (4, 1), (6, 2), (10, 2)] {
        cues.extend([
            0xbb, 0x8b, 0xb3, 0x81, time, 0xb7, 0x86, 0xf7, 0x81, track, 0xf1, 0x81, 1,
        ]);
    }
    assert_eq!(points(&cues, 2, 1., 12., 0.), Some(vec![0., 6., 10., 12.]));
    assert!(points(&cues, 2, 1., 300., 0.).is_none());
    assert!(points(&cues[..9], 2, 1., 12., 0.).is_none());
    assert!(fields(&[0, 255]).next().is_none());
}
