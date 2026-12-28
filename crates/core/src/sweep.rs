//! Lo común a HFS+, APFS y Btrfs: recorrer el volumen entero y armar las rutas.

use std::collections::HashMap;

use crate::ntfs::{Data, Found, Geometry, Scan, State, Times};
use crate::{BlockSource, salvage};

const CHUNK: u64 = 1 << 20;

/// Entrega cada tramo de 1 MiB de los primeros `end` bytes del volumen, con `tail`
/// bytes del siguiente. `see` recibe (posición, datos, cuántos son propios).
/// Devuelve los bytes ilegibles.
pub(crate) fn sweep(
    src: &mut dyn BlockSource,
    start: u64,
    end: u64,
    tail: usize,
    progress: &mut dyn FnMut(u64, u64),
    see: &mut dyn FnMut(u64, &[u8], usize),
) -> u64 {
    let mut buf = vec![0; CHUNK as usize + tail];
    let (mut pos, mut unreadable) = (0, 0);
    while pos < end && !crate::halted() {
        let take = ((end - pos) as usize).min(buf.len());
        let mut bad = Vec::new();
        salvage(src, start + pos, &mut buf[..take], &mut bad);
        let own = start + pos + CHUNK;
        unreadable += bad
            .iter()
            .map(|&(at, len)| (at + len).min(own).saturating_sub(at))
            .sum::<u64>();
        see(pos, &buf[..take], take.min(CHUNK as usize));
        pos += CHUNK;
        progress(pos.min(end), end);
    }
    unreadable
}

/// Ruta de un nombre a partir de su carpeta; `names` es carpeta -> (su carpeta, nombre).
pub(crate) fn path<K: std::hash::Hash + Eq + Copy>(
    names: &HashMap<K, (K, String)>,
    root: K,
    mut folder: K,
    name: &str,
) -> String {
    let mut parts = vec![name.replace('/', "_")];
    for _ in 0..64 {
        if folder == root {
            parts.reverse();
            return parts.join("/");
        }
        let Some((up, name)) = names.get(&folder) else {
            break;
        };
        parts.push(name.replace('/', "_"));
        folder = *up;
    }
    parts.push("_sin_carpeta".into());
    parts.reverse();
    parts.join("/")
}

/// Tramos ordenados y sin solaparse, para preguntar rápido si algo está ocupado.
pub(crate) fn merged(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (at, n) in ranges {
        match out.last_mut() {
            Some((from, len)) if at <= from.saturating_add(*len) => {
                *len = (*len).max(at.saturating_add(n) - *from);
            }
            _ => out.push((at, n)),
        }
    }
    out
}

pub(crate) fn overlaps(merged: &[(u64, u64)], at: u64, len: u64) -> bool {
    let i = merged.partition_point(|&(from, n)| from.saturating_add(n) <= at);
    merged
        .get(i)
        .is_some_and(|&(from, _)| from < at.saturating_add(len))
}

pub(crate) fn geometry(start: u64, size: u64, cluster: u64) -> Geometry {
    Geometry {
        start,
        size,
        cluster,
        record: 0,
        mft: 0,
        mirror: 0,
    }
}

/// Un archivo borrado, con el estado que se deduce de lo que se sabe de sus tramos.
pub(crate) fn found(
    path: String,
    size: u64,
    data: Data,
    geometry: Geometry,
    modified: Option<std::time::SystemTime>,
    (taken, checked, readable): (bool, bool, bool),
) -> Found {
    let held = match &data {
        Data::Resident(bytes) => bytes.len() as u64,
        Data::Runs(runs) => runs
            .iter()
            .fold(0u64, |sum, r| sum.saturating_add(r.1))
            .saturating_mul(geometry.cluster),
    };
    let state = if !readable {
        State::Unsupported
    } else if held < size || size > geometry.size {
        State::Incomplete
    } else if taken {
        State::Overwritten
    } else if checked {
        State::Probable
    } else {
        State::Unverified
    };
    Found {
        path,
        stream: None,
        size,
        state,
        data,
        initialized: size,
        geometry,
        unit: 0,
        times: Times {
            modified,
            ..Times::default()
        },
    }
}

pub(crate) fn finish(mut found: Vec<Found>, unreadable: u64, allocated: Vec<(u64, u64)>) -> Scan {
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Scan {
        found,
        unreadable,
        mft_unknown: false,
        other_cluster: None,
        allocated,
    }
}
