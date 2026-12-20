//! Sample-accurate mixing of decoded tracks, shared with the audio callback.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed},
};

/// Interleaved stereo tracks of one song. Positions count frames.
pub struct Mixer {
    tracks: Vec<Arc<Vec<i16>>>,
    gains: Vec<AtomicU32>,
    frames: usize,
    position: AtomicUsize,
    playing: AtomicBool,
    loop_start: AtomicUsize,
    /// Zero when there is no loop.
    loop_end: AtomicUsize,
}

impl Mixer {
    pub fn new(tracks: Vec<Arc<Vec<i16>>>) -> Self {
        Self {
            frames: tracks.iter().map(|t| t.len() / 2).max().unwrap_or(0),
            gains: tracks
                .iter()
                .map(|_| AtomicU32::new(1_f32.to_bits()))
                .collect(),
            tracks,
            position: AtomicUsize::new(0),
            playing: AtomicBool::new(false),
            loop_start: AtomicUsize::new(0),
            loop_end: AtomicUsize::new(0),
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn position(&self) -> usize {
        self.position.load(Relaxed)
    }

    pub fn playing(&self) -> bool {
        self.playing.load(Relaxed)
    }

    pub fn set_playing(&self, playing: bool) {
        if playing && self.position() >= self.frames {
            self.seek(0);
        }
        self.playing.store(playing, Relaxed);
    }

    pub fn seek(&self, frame: usize) {
        self.position.store(frame.min(self.frames), Relaxed);
    }

    pub fn set_gain(&self, track: usize, gain: f32) {
        if let Some(slot) = self.gains.get(track) {
            slot.store(gain.to_bits(), Relaxed);
        }
    }

    pub fn set_loop(&self, range: Option<(usize, usize)>) {
        let (start, end) = range.unwrap_or((0, 0));
        self.loop_end.store(0, Relaxed);
        self.loop_start.store(start, Relaxed);
        self.loop_end.store(end.min(self.frames), Relaxed);
    }

    /// Writes the next stereo frames into `out`; silence while paused.
    pub fn fill(&self, out: &mut [f32]) {
        out.fill(0.);
        if !self.playing() {
            return;
        }
        let mut position = self.position();
        let (start, end) = (self.loop_start.load(Relaxed), self.loop_end.load(Relaxed));
        for frame in out.as_chunks_mut::<2>().0 {
            if end > start && position >= end {
                position = start;
            }
            if position >= self.frames {
                self.playing.store(false, Relaxed);
                break;
            }
            for (track, gain) in self.tracks.iter().zip(&self.gains) {
                let gain = f32::from_bits(gain.load(Relaxed));
                if let Some(samples) = track.get(position * 2..position * 2 + 2) {
                    frame[0] += f32::from(samples[0]) / 32768. * gain;
                    frame[1] += f32::from(samples[1]) / 32768. * gain;
                }
            }
            frame[0] = frame[0].clamp(-1., 1.);
            frame[1] = frame[1].clamp(-1., 1.);
            position += 1;
        }
        self.position.store(position, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_mutes_loops_and_stops_at_the_end() {
        let mixer = Mixer::new(vec![Arc::new(vec![8192; 8]), Arc::new(vec![16384; 8])]);
        let mut out = [0.; 4];
        mixer.fill(&mut out);
        assert_eq!(out, [0.; 4], "paused");
        mixer.set_playing(true);
        mixer.fill(&mut out);
        assert_eq!(out, [0.75; 4]);
        mixer.set_gain(1, 0.);
        mixer.set_loop(Some((1, 3)));
        for _ in 0..5 {
            mixer.fill(&mut out);
            assert_eq!(out, [0.25; 4]);
            assert!((1..=3).contains(&mixer.position()));
        }
        mixer.set_loop(None);
        mixer.seek(3);
        mixer.fill(&mut out);
        assert_eq!(out, [0.25, 0.25, 0., 0.]);
        assert!(!mixer.playing());
    }
}
