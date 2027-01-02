//! Finds a stretch of sound two recordings share, such as a show's opening.
//!
//! Each slice of about a tenth of a second is reduced to 32 bits saying how the
//! loudness of neighbouring pitches changed since the slice before (after
//! Haitsma and Kalker). The same recording gives much the same bits however it
//! was encoded, and unrelated sound agrees on about half of them.

use std::collections::HashMap;

/// Samples a second, one channel.
pub const RATE: usize = 8000;
const WINDOW: usize = 2048;
const HOP: usize = 512;
const BANDS: usize = 33;
/// Quieter than this is silence, which matches everything and says nothing.
const SILENCE: f64 = 60.0 * 60.0;

/// Seconds between one slice and the next.
pub const STEP: f64 = HOP as f64 / RATE as f64;

/// The bits of each slice; `None` for silence.
pub type Print = Vec<Option<u32>>;

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let (step_im, step_re) = angle.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0, 0.0);
            for at in start..start + len / 2 {
                let other = at + len / 2;
                let t_re = re[other] * w_re - im[other] * w_im;
                let t_im = re[other] * w_im + im[other] * w_re;
                re[other] = re[at] - t_re;
                im[other] = im[at] - t_im;
                re[at] += t_re;
                im[at] += t_im;
                (w_re, w_im) = (
                    w_re * step_re - w_im * step_im,
                    w_re * step_im + w_im * step_re,
                );
            }
        }
        len *= 2;
    }
}

pub fn print(samples: &[i16]) -> Print {
    // Band edges from 300 to 2000 Hz, spaced as pitch is heard.
    let edge = |n: usize| {
        let hz = 300.0 * (2000.0_f64 / 300.0).powf(n as f64 / BANDS as f64);
        (hz * WINDOW as f64 / RATE as f64) as usize
    };
    let shape: Vec<f64> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / WINDOW as f64).cos())
        .collect();
    let mut found = Print::new();
    let mut before: Option<[f64; BANDS]> = None;
    let mut start = 0;
    while start + WINDOW <= samples.len() {
        let slice = &samples[start..start + WINDOW];
        start += HOP;
        let power = slice.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / WINDOW as f64;
        let mut re: Vec<f64> = slice
            .iter()
            .zip(&shape)
            .map(|(s, w)| f64::from(*s) * w)
            .collect();
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let mut bands = [0.0; BANDS];
        for (n, band) in bands.iter_mut().enumerate() {
            let (from, to) = (edge(n), edge(n + 1).max(edge(n) + 1));
            *band = (from..to).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
        }
        let bits = before.filter(|_| power > SILENCE).map(|before| {
            (0..BANDS - 1).fold(0u32, |bits, n| {
                let change = (bands[n] - bands[n + 1]) - (before[n] - before[n + 1]);
                bits | (u32::from(change > 0.0) << n)
            })
        });
        found.push(bits);
        before = Some(bands);
    }
    found
}

/// A stretch both share: where it starts in each, and how long it lasts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shared {
    pub first: f64,
    pub second: f64,
    pub seconds: f64,
}

/// Bits that may differ, on average over a second, for slices to count as alike.
const ALIKE: u32 = 11;
/// How many slices that average is taken over.
const AVERAGE: usize = 16;
/// The longest run of unlike slices that does not end a stretch.
const GAP: usize = 24;

/// The longest stretch the two share that lasts at least `least` seconds.
pub fn shared(first: &Print, second: &Print, least: f64) -> Option<Shared> {
    let mut places: HashMap<u32, Vec<usize>> = HashMap::new();
    for (at, bits) in second.iter().enumerate() {
        if let Some(bits) = bits {
            places.entry(*bits).or_default().push(at);
        }
    }
    // How far apart the two may be lined up, by how many slices agree exactly.
    let mut votes: HashMap<isize, u32> = HashMap::new();
    for (at, bits) in first.iter().enumerate() {
        let Some(there) = bits.and_then(|b| places.get(&b)) else {
            continue;
        };
        // A sound heard everywhere says nothing about alignment.
        if there.len() > 20 {
            continue;
        }
        for other in there {
            *votes.entry(*other as isize - at as isize).or_default() += 1;
        }
    }
    let mut shifts: Vec<(isize, u32)> = votes.into_iter().collect();
    shifts.sort_by_key(|(shift, count)| (std::cmp::Reverse(*count), *shift));
    shifts
        .into_iter()
        .take(40)
        .filter_map(|(shift, _)| run(first, second, shift))
        .filter(|found| found.seconds >= least)
        .max_by(|a, b| a.seconds.total_cmp(&b.seconds))
}

/// The longest alike stretch with the two lined up `shift` slices apart.
fn run(first: &Print, second: &Print, shift: isize) -> Option<Shared> {
    let from = (-shift).max(0) as usize;
    let to = first
        .len()
        .min((second.len() as isize - shift).max(0) as usize);
    let differences: Vec<Option<u32>> = (from..to)
        .map(|at| {
            let other = second[(at as isize + shift) as usize];
            Some((first[at]? ^ other?).count_ones())
        })
        .collect();
    let mut best: Option<(usize, usize)> = None;
    let mut current: Option<(usize, usize)> = None;
    for at in 0..differences.len() {
        let around = &differences[at..differences.len().min(at + AVERAGE)];
        let (heard, total) = around
            .iter()
            .flatten()
            .fold((0, 0), |(heard, total), bits| (heard + 1, total + bits));
        let alike =
            differences[at].is_some() && heard * 2 >= around.len() && total <= ALIKE * heard as u32;
        if !alike {
            continue;
        }
        current = Some(match current {
            Some((start, last)) if at - last <= GAP => (start, at),
            _ => (at, at),
        });
        if let Some((start, last)) = current
            && best.is_none_or(|(s, l)| last - start > l - s)
        {
            best = current;
        }
    }
    let (start, last) = best?;
    let first_at = (from + start) as f64 * STEP;
    Some(Shared {
        first: first_at,
        second: (from as isize + start as isize + shift) as f64 * STEP,
        seconds: (last - start + 1) as f64 * STEP,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tune: a new chord of three tones every quarter second, decided by `seed`.
    pub fn tune(seed: u64, seconds: f64) -> Vec<i16> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut tones = [0.0f64; 3];
        (0..(seconds * RATE as f64) as usize)
            .map(|i| {
                if i % (RATE / 4) == 0 {
                    tones = [(); 3].map(|()| 300.0 + (random() % 1700) as f64);
                }
                let at = i as f64 / RATE as f64;
                let sum: f64 = tones
                    .iter()
                    .map(|f| (2.0 * std::f64::consts::PI * f * at).sin())
                    .sum();
                (sum * 5000.0) as i16
            })
            .collect()
    }

    #[test]
    fn a_shared_opening_is_found_in_both() {
        let opening = tune(1, 40.0);
        // It starts at different moments, off the slice boundaries, and one
        // copy is quieter, as another release might be.
        let first = [tune(2, 12.3), opening.clone(), tune(3, 30.0)].concat();
        let quieter: Vec<i16> = opening.iter().map(|s| s / 2).collect();
        let second = [tune(4, 47.9), quieter, tune(5, 20.0)].concat();
        let found = shared(&print(&first), &print(&second), 15.0).unwrap();
        assert!((found.first - 12.3).abs() < 1.5, "{found:?}");
        assert!((found.second - 47.9).abs() < 1.5, "{found:?}");
        assert!((found.seconds - 40.0).abs() < 2.5, "{found:?}");
    }

    #[test]
    fn unrelated_sound_and_silence_share_nothing() {
        let one = print(&tune(7, 60.0));
        assert_eq!(shared(&one, &print(&tune(8, 60.0)), 15.0), None);
        let quiet = print(&vec![0; RATE * 60]);
        assert_eq!(shared(&quiet, &quiet, 15.0), None);
    }
}
