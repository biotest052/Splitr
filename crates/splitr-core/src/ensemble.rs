//! How the stems of several models become one.
//!
//! Follows the algorithms of Ultimate Vocal Remover and
//! Music-Source-Separation-Training: the average can weight models, the rest
//! pick one model's value per sample (waveform) or per frequency bin (spectrum).

use crate::analysis::fft;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    /// Weighted mean of the waveforms.
    #[default]
    Average,
    /// Median of the waveforms; needs three models to differ from the average.
    Median,
    /// Per sample, the value furthest from zero.
    MaxWave,
    /// Per sample, the value closest to zero.
    MinWave,
    /// Per frequency bin, the loudest model.
    MaxSpec,
    /// Per frequency bin, the quietest model; removes what only one model hears.
    MinSpec,
}

impl Algorithm {
    pub const ALL: [Self; 6] = [
        Self::Average,
        Self::Median,
        Self::MaxWave,
        Self::MinWave,
        Self::MaxSpec,
        Self::MinSpec,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Average => "Average",
            Self::Median => "Median",
            Self::MaxWave => "Max waveform",
            Self::MinWave => "Min waveform",
            Self::MaxSpec => "Max spectrum",
            Self::MinSpec => "Min spectrum",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Average => "Blends every model; weights decide how much each counts",
            Self::Median => "Ignores one model that disagrees; best with three or more",
            Self::MaxWave => "Keeps the loudest value, so nothing is lost but bleed stays",
            Self::MinWave => "Keeps the quietest value, so only shared sound survives",
            Self::MaxSpec => "Per frequency, keeps the loudest model",
            Self::MinSpec => "Per frequency, keeps the quietest model; cleanest vocals",
        }
    }

    pub fn is_average(self) -> bool {
        self == Self::Average
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ensemble {
    pub algorithm: Algorithm,
    /// How many times a model counts in an average; missing means 1.
    pub weights: BTreeMap<String, u32>,
}

impl Ensemble {
    pub const WEIGHT_RANGE: (u32, u32) = (1, 10);

    pub fn weight(&self, id: &str) -> u32 {
        self.weights
            .get(id)
            .copied()
            .unwrap_or(1)
            .clamp(Self::WEIGHT_RANGE.0, Self::WEIGHT_RANGE.1)
    }
}

const FRAME: usize = 2048;
const HOP: usize = FRAME / 2;

/// Merges interleaved stereo signals; shorter ones are padded with silence.
pub fn combine(inputs: &[Vec<f32>], weights: &[u32], algorithm: Algorithm) -> Vec<f32> {
    let length = inputs.iter().map(Vec::len).max().unwrap_or(0);
    match algorithm {
        Algorithm::Average => {
            let total: f32 = weights.iter().map(|&w| w as f32).sum::<f32>().max(1.);
            (0..length)
                .map(|i| {
                    inputs
                        .iter()
                        .zip(weights)
                        .map(|(input, &w)| input.get(i).copied().unwrap_or(0.) * w as f32)
                        .sum::<f32>()
                        / total
                })
                .collect()
        }
        Algorithm::Median | Algorithm::MaxWave | Algorithm::MinWave => (0..length)
            .map(|i| {
                let values: Vec<f32> = inputs
                    .iter()
                    .map(|input| input.get(i).copied().unwrap_or(0.))
                    .collect();
                pick(&values, algorithm)
            })
            .collect(),
        Algorithm::MaxSpec | Algorithm::MinSpec => {
            let mut out = vec![0.; length];
            for channel in 0..2 {
                let mono: Vec<Vec<f32>> = inputs
                    .iter()
                    .map(|input| input.iter().skip(channel).step_by(2).copied().collect())
                    .collect();
                let merged = spectral(&mono, algorithm == Algorithm::MaxSpec);
                for (frame, value) in merged.into_iter().enumerate() {
                    if let Some(slot) = out.get_mut(frame * 2 + channel) {
                        *slot = value;
                    }
                }
            }
            out
        }
    }
}

fn pick(values: &[f32], algorithm: Algorithm) -> f32 {
    match algorithm {
        Algorithm::MaxWave => values
            .iter()
            .copied()
            .max_by(|a, b| a.abs().total_cmp(&b.abs())),
        Algorithm::MinWave => values
            .iter()
            .copied()
            .min_by(|a, b| a.abs().total_cmp(&b.abs())),
        _ => {
            let mut sorted = values.to_vec();
            sorted.sort_by(f32::total_cmp);
            let middle = sorted.len() / 2;
            Some(if sorted.len() % 2 == 1 {
                sorted[middle]
            } else {
                (sorted[middle - 1] + sorted[middle]) / 2.
            })
        }
    }
    .unwrap_or(0.)
}

/// Per bin, the complex value with the largest or smallest magnitude, using
/// sqrt-Hann windows at 50% overlap so a lone input reconstructs exactly.
fn spectral(signals: &[Vec<f32>], largest: bool) -> Vec<f32> {
    let length = signals.iter().map(Vec::len).max().unwrap_or(0);
    let window: Vec<f32> = (0..FRAME)
        .map(|n| (0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / FRAME as f32).cos()).sqrt())
        .collect();
    let padded = length + FRAME * 2;
    let mut out = vec![0.; padded];
    let mut start = 0;
    while start < length + FRAME {
        // Frames start one hop early so the first samples are fully covered.
        let origin = start as isize - HOP as isize;
        let mut best: Option<(Vec<f32>, Vec<f32>, Vec<f32>)> = None;
        for signal in signals {
            let mut real: Vec<f32> = (0..FRAME)
                .map(|n| {
                    let at = origin + n as isize;
                    let value = if at >= 0 {
                        signal.get(at as usize).copied().unwrap_or(0.)
                    } else {
                        0.
                    };
                    value * window[n]
                })
                .collect();
            let mut imaginary = vec![0.; FRAME];
            fft(&mut real, &mut imaginary);
            let magnitude: Vec<f32> = real
                .iter()
                .zip(&imaginary)
                .map(|(r, i)| r * r + i * i)
                .collect();
            best = Some(match best {
                None => (real, imaginary, magnitude),
                Some((mut br, mut bi, mut bm)) => {
                    for k in 0..FRAME {
                        if (magnitude[k] > bm[k]) == largest && magnitude[k] != bm[k] {
                            (br[k], bi[k], bm[k]) = (real[k], imaginary[k], magnitude[k]);
                        }
                    }
                    (br, bi, bm)
                }
            });
        }
        if let Some((mut real, mut imaginary, _)) = best {
            // Inverse transform through the forward one: conjugate, transform, scale.
            for value in &mut imaginary {
                *value = -*value;
            }
            fft(&mut real, &mut imaginary);
            for n in 0..FRAME {
                let at = origin + n as isize;
                if at >= 0 && (at as usize) < padded {
                    out[at as usize] += real[n] / FRAME as f32 * window[n];
                }
            }
        }
        start += HOP;
    }
    out.truncate(length);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(length: usize, step: f32) -> Vec<f32> {
        (0..length).map(|i| (i as f32 * step).sin() * 0.5).collect()
    }

    #[test]
    fn weighted_average_leans_toward_heavier_models() {
        let merged = combine(&[vec![1.0; 4], vec![0.0; 4]], &[3, 1], Algorithm::Average);
        assert!(merged.iter().all(|v| (v - 0.75).abs() < 1e-6));
    }

    #[test]
    fn waveform_picks_follow_their_names() {
        let inputs = [vec![1., -3.], vec![2., 1.], vec![-4., 0.5]];
        assert_eq!(combine(&inputs, &[1; 3], Algorithm::MaxWave), [-4., -3.]);
        assert_eq!(combine(&inputs, &[1; 3], Algorithm::MinWave), [1., 0.5]);
        assert_eq!(combine(&inputs, &[1; 3], Algorithm::Median), [1., 0.5]);
    }

    #[test]
    fn spectral_merge_of_one_signal_reconstructs_it() {
        let signal = tone(10_000, 0.05);
        for algorithm in [Algorithm::MaxSpec, Algorithm::MinSpec] {
            let merged = combine(std::slice::from_ref(&signal), &[1], algorithm);
            let worst = signal
                .iter()
                .zip(&merged)
                .map(|(a, b)| (a - b).abs())
                .fold(0., f32::max);
            assert!(worst < 1e-3, "{algorithm:?} drifted by {worst}");
        }
    }

    #[test]
    fn min_spectrum_drops_what_only_one_model_hears() {
        let shared = tone(8192, 0.05);
        let noisy: Vec<f32> = shared
            .iter()
            .zip(tone(8192, 1.3))
            .map(|(a, b)| a + b)
            .collect();
        let inputs = [shared.clone(), noisy];
        let error = |algorithm| {
            let merged = combine(&inputs, &[1, 1], algorithm);
            merged[2048..6000]
                .iter()
                .zip(&shared[2048..6000])
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
        };
        assert!(error(Algorithm::MinSpec) < error(Algorithm::MaxSpec));
    }
}
