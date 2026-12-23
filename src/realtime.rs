//! Continuous listening cuts what is heard into lines, one subtitle each.
//!
//! A game never goes quiet: music and ambience play under its voices. A pause
//! is therefore measured against the line's own levels, not against silence,
//! and a line nobody pauses in is cut where it is quietest. The gate measures
//! loudness, not speech: what holds no words is told by Whisper.

/// The span one level is measured over: 30 ms.
const FRAMES_A_SECOND: usize = 33;
/// Below this level (RMS), nothing is heard.
const SILENCE: f32 = 0.002;
/// Loud frames without which a line holds nothing to transcribe: 180 ms.
const SHORTEST: usize = 6;
/// The pause that ends a line, and the one that is enough once it is long.
const PAUSE: usize = FRAMES_A_SECOND * 8 / 10;
const SHORT_PAUSE: usize = FRAMES_A_SECOND * 45 / 100;
const LONG: usize = FRAMES_A_SECOND * 5;
/// The longest a line grows: what a bar of subtitles still shows.
const LONGEST: usize = FRAMES_A_SECOND * 12;
/// Silence kept before a line, in case its first sound is faint.
const LEAD: usize = FRAMES_A_SECOND * 3 / 10;

/// The line being heard. Every sample belongs to one line at most, and only
/// silence belongs to none.
pub struct Segmenter {
    frame: usize,
    samples: Vec<f32>,
    /// One level for each whole frame of `samples`.
    levels: Vec<f32>,
}
impl Segmenter {
    pub fn new(rate: u32) -> Self {
        Self {
            frame: (rate as usize / FRAMES_A_SECOND).max(1),
            samples: Vec::new(),
            levels: Vec::new(),
        }
    }
    /// Hears `pcm`; the line it ends, if it ends one.
    pub fn push(&mut self, pcm: &[f32]) -> Option<Vec<f32>> {
        self.samples.extend_from_slice(pcm);
        while let Some(frame) = self
            .samples
            .get(self.levels.len() * self.frame..(self.levels.len() + 1) * self.frame)
        {
            let power = frame.iter().map(|s| s * s).sum::<f32>() / self.frame as f32;
            self.levels.push(power.sqrt());
            if let Some(end) = self.end() {
                return Some(self.cut(end));
            }
        }
        None
    }
    /// The line so far, once it holds something to transcribe.
    pub fn open(&self) -> Option<&[f32]> {
        self.sounds().then_some(self.samples.as_slice())
    }
    /// What remains when listening stops.
    pub fn finish(mut self) -> Option<Vec<f32>> {
        self.sounds().then(|| std::mem::take(&mut self.samples))
    }
    fn sounds(&self) -> bool {
        let loud = self.levels.iter().filter(|level| **level > SILENCE);
        loud.take(SHORTEST).count() == SHORTEST
    }
    /// The frame the line ends before, when it does.
    fn end(&mut self) -> Option<usize> {
        let quiet = self.quiet();
        let heard = self.levels.iter().filter(|level| **level >= quiet).count();
        let pause = self
            .levels
            .iter()
            .rev()
            .take_while(|level| **level < quiet)
            .count();
        if !self.sounds() {
            if pause >= LEAD * 2 {
                self.cut(self.levels.len() - LEAD);
            }
            return None;
        }
        let enough = if self.levels.len() < LONG {
            PAUSE
        } else {
            SHORT_PAUSE
        };
        if heard >= SHORTEST && pause >= enough {
            return Some(self.levels.len() - pause / 2);
        }
        (self.levels.len() >= LONGEST).then(|| self.quietest())
    }
    /// The level under which a frame is a pause: a third of the way from
    /// the line's background to its voices, once they stand apart. A beat of the
    /// music stays under it.
    fn quiet(&self) -> f32 {
        let mut sorted = self.levels.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: usize| sorted[(sorted.len() - 1) * share / 100];
        let (background, voices) = (at(4), at(95));
        if voices > background * 2.0 {
            (background + (voices - background) * 0.35).max(SILENCE)
        } else {
            SILENCE
        }
    }
    /// The middle of the quietest 150 ms of the line's second half.
    fn quietest(&self) -> usize {
        const SPAN: usize = 5;
        let half = self.levels.len() / 2;
        let loudness = |from: &usize| self.levels[*from..from + SPAN].iter().sum::<f32>();
        (half..self.levels.len() - SPAN)
            .min_by(|a, b| loudness(a).total_cmp(&loudness(b)))
            .map_or(self.levels.len(), |from| from + SPAN / 2)
    }
    /// Takes the samples before the frame `end` out.
    fn cut(&mut self, end: usize) -> Vec<f32> {
        let rest = self.samples.split_off(end * self.frame);
        self.levels.drain(..end);
        std::mem::replace(&mut self.samples, rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: usize = 3300;
    /// `seconds` of a sound whose level is `level`.
    fn sound(seconds: f32, level: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize)
            .map(|i| if i % 2 == 0 { level } else { -level })
            .collect()
    }
    /// The lines `heard` is cut into, fed as a sound card does.
    fn lines(heard: &[f32]) -> Vec<Vec<f32>> {
        let mut segmenter = Segmenter::new(RATE as u32);
        let mut lines: Vec<_> = heard
            .chunks(33)
            .filter_map(|chunk| segmenter.push(chunk))
            .collect();
        lines.extend(segmenter.finish());
        lines
    }
    fn seconds(line: &[f32]) -> f32 {
        line.len() as f32 / RATE as f32
    }

    #[test]
    fn a_pause_over_music_ends_a_line_and_no_sample_is_lost() {
        let heard = [
            sound(2.0, 0.1),
            sound(1.0, 0.01),
            sound(1.5, 0.12),
            sound(1.0, 0.012),
            sound(1.0, 0.1),
        ]
        .concat();
        let cut = lines(&heard);
        assert_eq!(cut.len(), 3);
        assert!((2.3..2.7).contains(&seconds(&cut[0])), "{}", cut[0].len());
        assert_eq!(cut.concat(), heard);
    }
    #[test]
    fn a_long_line_ends_at_a_shorter_pause() {
        let hesitation = || sound(0.6, 0.005);
        let short = [sound(2.0, 0.1), hesitation(), sound(1.0, 0.1)].concat();
        assert_eq!(lines(&short).len(), 1);
        let long = [sound(6.0, 0.1), hesitation(), sound(1.0, 0.1)].concat();
        assert_eq!(lines(&long).len(), 2);
    }
    #[test]
    fn sound_without_a_pause_is_cut_where_it_is_quietest() {
        let heard = [sound(9.0, 0.1), sound(0.2, 0.07), sound(9.0, 0.1)].concat();
        let cut = lines(&heard);
        assert!((9.0..9.2).contains(&seconds(&cut[0])), "{}", cut[0].len());
        assert!(cut.iter().all(|line| seconds(line) <= 12.1));
        assert_eq!(cut.concat(), heard);
    }
    #[test]
    fn silence_is_no_line_and_is_not_kept() {
        assert!(lines(&sound(60.0, 0.0005)).is_empty());
        let mut segmenter = Segmenter::new(RATE as u32);
        for _ in 0..600 {
            assert!(segmenter.push(&sound(0.1, 0.0)).is_none());
            assert!(segmenter.open().is_none());
            assert!(segmenter.samples.len() < RATE);
        }
        let cut = lines(&[sound(20.0, 0.0), sound(1.0, 0.1), sound(5.0, 0.0)].concat());
        assert_eq!(cut.len(), 1);
        assert!((1.6..1.9).contains(&seconds(&cut[0])), "{}", cut[0].len());
    }
}
