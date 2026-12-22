//! Rough tempo and key estimates. Good enough to guide a remix, not exact.

/// In-place radix-2 FFT; both slices have the same power-of-two length.
pub(crate) fn fft(real: &mut [f32], imaginary: &mut [f32]) {
    let length = real.len();
    let mut j = 0;
    for i in 1..length {
        let mut bit = length >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            real.swap(i, j);
            imaginary.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= length {
        let angle = -std::f32::consts::TAU / size as f32;
        for start in (0..length).step_by(size) {
            for k in 0..size / 2 {
                let (sin, cos) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + size / 2);
                let r = real[b] * cos - imaginary[b] * sin;
                let i = real[b] * sin + imaginary[b] * cos;
                (real[b], imaginary[b]) = (real[a] - r, imaginary[a] - i);
                real[a] += r;
                imaginary[a] += i;
            }
        }
        size *= 2;
    }
}

/// Beats per minute in 70..=180, from the periodicity of onsets.
pub fn tempo(samples: &[i16], rate: usize) -> Option<u16> {
    let hop = rate / 100;
    let energy: Vec<f32> = samples
        .chunks_exact(hop)
        .map(|block| {
            let power: f32 = block.iter().map(|&s| (f32::from(s) / 32768.).powi(2)).sum();
            (1. + 100. * power / hop as f32).ln()
        })
        .collect();
    if energy.len() < 800 {
        return None;
    }
    let onsets: Vec<f32> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.)).collect();
    let mean = onsets.iter().sum::<f32>() / onsets.len() as f32;
    let onsets: Vec<f32> = onsets.iter().map(|o| o - mean).collect();
    let power: f32 = onsets.iter().map(|o| o * o).sum();
    let correlate = |lag: usize| {
        onsets
            .iter()
            .zip(&onsets[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
    };
    // 100 frames per second: lag 33 is 182 bpm, lag 86 is 70 bpm.
    let (best, strength) = (33..=86)
        .map(|lag| {
            // Favour moderate tempos so half and double time do not tie.
            let weight = 1. - 0.25 * ((6000. / lag as f32 / 120.).log2()).abs();
            (lag, correlate(lag) * weight)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if power <= 0. || strength / power < 0.1 {
        return None;
    }
    let (a, b, c) = (correlate(best - 1), correlate(best), correlate(best + 1));
    let curve = a - 2. * b + c;
    let offset = if curve < 0. {
        0.5 * (a - c) / curve
    } else {
        0.
    };
    Some((6000. / (best as f32 + offset)).round() as u16)
}

const NOTES: [&str; 12] = [
    "C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B",
];
// Krumhansl–Kessler key profiles.
const MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

fn correlation(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let mean = |v: &[f32; 12]| v.iter().sum::<f32>() / 12.;
    let (ma, mb) = (mean(a), mean(b));
    let (mut top, mut left, mut right) = (0., 0., 0.);
    for i in 0..12 {
        top += (a[i] - ma) * (b[i] - mb);
        left += (a[i] - ma).powi(2);
        right += (b[i] - mb).powi(2);
    }
    top / (left * right).sqrt().max(f32::EPSILON)
}

/// Musical key such as "A minor".
pub fn key(samples: &[i16], rate: usize) -> Option<String> {
    const SIZE: usize = 4096;
    let mut chroma = [0_f32; 12];
    for frame in samples.as_chunks::<SIZE>().0 {
        let mut real: Vec<f32> = frame
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos();
                f32::from(s) / 32768. * window
            })
            .collect();
        let mut imaginary = vec![0.; SIZE];
        fft(&mut real, &mut imaginary);
        for bin in 1..SIZE / 2 {
            let hz = bin as f32 * rate as f32 / SIZE as f32;
            if !(65. ..=2000.).contains(&hz) {
                continue;
            }
            let note = (12. * (hz / 440.).log2() + 69.).round() as usize % 12;
            chroma[note] += real[bin].hypot(imaginary[bin]);
        }
    }
    let total: f32 = chroma.iter().sum();
    if total < 1. {
        return None;
    }
    let (score, tonic, mode) = (0..12)
        .flat_map(|tonic| {
            let rotated: [f32; 12] = std::array::from_fn(|i| chroma[(i + tonic) % 12]);
            [
                (correlation(&rotated, &MAJOR), tonic, "major"),
                (correlation(&rotated, &MINOR), tonic, "minor"),
            ]
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    // Noise has a flat chroma that matches nothing well.
    (score > 0.5).then(|| format!("{} {mode}", NOTES[tonic]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_click_track_tempo() {
        let rate = 8000;
        let samples: Vec<i16> = (0..rate * 16)
            .map(|i| if i % (rate / 2) < 200 { 20000 } else { 0 })
            .collect();
        assert_eq!(tempo(&samples, rate), Some(120));
        assert_eq!(tempo(&vec![0; rate * 16], rate), None);
    }

    #[test]
    fn finds_key_of_a_chord() {
        let rate = 8000;
        let samples: Vec<i16> = (0..rate * 4)
            .map(|i| {
                let t = i as f32 / rate as f32;
                // A minor triad with a stronger root
                [(220., 2.), (261.63, 1.), (329.63, 1.)]
                    .iter()
                    .map(|&(hz, gain)| (std::f32::consts::TAU * hz * t).sin() * gain * 6000.)
                    .sum::<f32>() as i16
            })
            .collect();
        assert_eq!(key(&samples, rate).as_deref(), Some("A minor"));
    }
}
