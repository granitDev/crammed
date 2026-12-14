use std::f32::consts::TAU;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44_100;
const FREQ_HZ: f32 = 880.0;
const BEEP_COUNT: usize = 3;
const BEEP_MS: u32 = 140;
const GAP_MS: u32 = 90;
const COOLDOWN: Duration = Duration::from_secs(5);

static BEEPING: AtomicBool = AtomicBool::new(false);

pub struct BeepController {
    last_beep: Option<Instant>,
}

impl BeepController {
    pub fn new() -> Self {
        Self { last_beep: None }
    }

    pub fn update(&mut self, usage_ratio: f64, threshold: f64) -> bool {
        if usage_ratio <= threshold {
            self.last_beep = None;
            return false;
        }

        let now = Instant::now();
        let should_beep = match self.last_beep {
            None => true,
            Some(prev) => now.duration_since(prev) >= COOLDOWN,
        };

        if should_beep {
            self.last_beep = Some(now);
            play_beep_async();
            return true;
        }

        false
    }
}

fn play_beep_async() {
    if BEEPING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    thread::spawn(|| {
        let pcm = generate_beep_pcm();
        let played = try_pipe(
            "pw-play",
            &[
                "--raw",
                "--rate",
                "44100",
                "--channels",
                "1",
                "--format",
                "s16",
                "--volume",
                "1.0",
                "-",
            ],
            &pcm,
        ) || try_pipe(
            "paplay",
            &["--raw", "--rate=44100", "--channels=1", "--format=s16le"],
            &pcm,
        ) || try_pipe(
            "aplay",
            &["-q", "-t", "raw", "-r", "44100", "-c", "1", "-f", "S16_LE"],
            &pcm,
        );

        if !played {
            let _ = std::io::stderr().write_all(b"\x07");
        }
        BEEPING.store(false, Ordering::SeqCst);
    });
}

fn try_pipe(program: &str, args: &[&str], data: &[u8]) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(data);
    }

    child.wait().map(|s| s.success()).unwrap_or(false)
}

fn generate_beep_pcm() -> Vec<u8> {
    let beep_samples = (SAMPLE_RATE * BEEP_MS / 1000) as usize;
    let gap_samples = (SAMPLE_RATE * GAP_MS / 1000) as usize;
    let fade_samples = (SAMPLE_RATE * 8 / 1000) as usize;
    let total_samples = BEEP_COUNT * beep_samples + (BEEP_COUNT - 1) * gap_samples;
    let mut bytes = Vec::with_capacity(total_samples * 2);

    for pulse in 0..BEEP_COUNT {
        for i in 0..beep_samples {
            let t = i as f32 / SAMPLE_RATE as f32;
            let env = if i < fade_samples {
                i as f32 / fade_samples as f32
            } else if i + fade_samples > beep_samples {
                (beep_samples - i) as f32 / fade_samples as f32
            } else {
                1.0
            };
            let sample = (TAU * FREQ_HZ * t).sin() * env * 0.95;
            let pcm = (sample * i16::MAX as f32) as i16;
            bytes.extend_from_slice(&pcm.to_le_bytes());
        }
        if pulse + 1 < BEEP_COUNT {
            bytes.resize(bytes.len() + gap_samples * 2, 0);
        }
    }

    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_expected_pcm_length() {
        let pcm = generate_beep_pcm();
        let beep_samples = (SAMPLE_RATE * BEEP_MS / 1000) as usize;
        let gap_samples = (SAMPLE_RATE * GAP_MS / 1000) as usize;
        let expected_samples = BEEP_COUNT * beep_samples + (BEEP_COUNT - 1) * gap_samples;
        assert_eq!(pcm.len(), expected_samples * 2);
    }
}
