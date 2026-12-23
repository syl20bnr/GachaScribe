//! Continuous loopback is segmented locally. Metabolic accepts complete clips,
//! not an appendable PCM stream or revisable token hypotheses.
pub const MAX_PENDING: usize = 8;

/// An energy gate, not a voice detector. Music may force the 12-second boundary.
/// Every input sample belongs to exactly one segment; no overlapping windows.
pub struct Segmenter {
    rate: usize,
    samples: usize,
    quiet: usize,
    heard: bool,
}
impl Segmenter {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1) as usize,
            samples: 0,
            quiet: 0,
            heard: false,
        }
    }
    pub fn push(&mut self, pcm: &[f32]) -> bool {
        self.samples += pcm.len();
        let energy = pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32;
        if energy > 0.000_004 {
            self.heard = true;
            self.quiet = 0;
        } else {
            self.quiet += pcm.len();
        }
        self.samples >= self.rate * 12
            || (self.heard && self.samples >= self.rate && self.quiet >= self.rate * 7 / 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_boundary_and_continuous_audio_have_no_overlap_or_lost_samples() {
        let mut gate = Segmenter::new(100);
        assert!(!gate.push(&[0.05; 100]));
        assert!(!gate.push(&[0.0; 69]));
        assert!(gate.push(&[0.0; 1]));
        let input = vec![0.05; 2700];
        let mut lengths = Vec::new();
        let mut length = 0;
        let mut gate = Segmenter::new(100);
        for frame in input.chunks(10) {
            length += frame.len();
            if gate.push(frame) {
                lengths.push(length);
                length = 0;
                gate = Segmenter::new(100);
            }
        }
        lengths.push(length);
        assert_eq!(lengths, [1200, 1200, 300]);
        assert_eq!(lengths.iter().sum::<usize>(), input.len());
        assert!(Segmenter::new(100).push(&[0.0; 1200]));
    }
}
