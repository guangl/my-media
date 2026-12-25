use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

pub(super) fn vint(input: &mut impl Read, id: bool) -> Option<u64> {
    let mut byte = [0];
    input.read_exact(&mut byte).ok()?;
    let extra = byte[0].leading_zeros();
    if extra >= 8 || (id && extra >= 4) {
        return None;
    }
    let mut n = u64::from(if id {
        byte[0]
    } else {
        byte[0] ^ (128 >> extra)
    });
    for _ in 0..extra {
        input.read_exact(&mut byte).ok()?;
        n = n * 256 + u64::from(byte[0]);
    }
    Some(n)
}

pub(super) fn uint(data: &[u8]) -> Option<u64> {
    (1..=8)
        .contains(&data.len())
        .then(|| data.iter().fold(0, |n, b| n * 256 + u64::from(*b)))
}

pub(super) fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    std::iter::from_fn(move || {
        let id = vint(&mut data, true)?;
        let size = usize::try_from(vint(&mut data, false)?).ok()?;
        let (field, tail) = data.split_at_checked(size)?;
        data = tail;
        Some((id, field))
    })
}

pub(super) fn value(data: &[u8], id: u64) -> Option<u64> {
    uint(fields(data).find(|f| f.0 == id)?.1)
}

pub(super) fn element(f: &mut File, offset: u64, id: u64, limit: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(offset)).ok()?;
    if vint(f, true)? != id {
        return None;
    }
    let len = vint(f, false)?;
    if len > limit {
        return None;
    }
    let mut data = vec![0; len as usize];
    f.read_exact(&mut data).ok()?;
    Some(data)
}

pub(super) fn video_track(tracks: &[u8]) -> Option<u64> {
    fields(tracks).find_map(|(id, entry)| {
        if id == 0xae && value(entry, 0x83) == Some(1) {
            value(entry, 0xd7)
        } else {
            None
        }
    })
}
