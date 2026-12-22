//! 对应 src/lib/sounds.ts 的音符、波形、滤波及包络，输出单声道 PCM。
use std::f32::consts::TAU;
pub(super) const RATE: u32 = 44100;
const STEP: f32 = 1.0 / RATE as f32;

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
    Square,
}
#[derive(Clone, Copy)]
enum Voice {
    // 波形、起止频率、失谐音分、低通频率及 Q
    Tone(Wave, f32, f32, f32, f32, f32),
    Noise(f32, f32),
    Mallet(f32, f32),
}
// 起始秒数、时长、峰值增益、音色
#[derive(Clone, Copy)]
struct Note(f32, f32, f32, Voice);

#[rustfmt::skip]
fn score(name: &str) -> &'static [Note] {
    use Voice::*;
    use Wave::*;
    match name {
        "default" => &[
            Note(0.0, 0.16, 0.12, Tone(Triangle, 523.0, 610.0, 0.0, 2600.0, 0.8)),
            Note(0.12, 0.26, 0.13, Tone(Sine, 659.0, 784.0, 0.0, 3200.0, 0.8)),
        ],
        "waiting" => &[
            Note(0.0, 0.14, 0.09, Tone(Sine, 392.0, 440.0, 0.0, 2200.0, 0.8)),
            Note(0.18, 0.18, 0.1, Tone(Triangle, 440.0, 523.0, 0.0, 2500.0, 0.8)),
        ],
        "alert" => &[
            Note(0.0, 0.09, 0.12, Tone(Square, 740.0, 740.0, 0.0, 1700.0, 1.2)),
            Note(0.13, 0.09, 0.12, Tone(Square, 740.0, 740.0, 0.0, 1700.0, 1.2)),
            Note(0.26, 0.15, 0.13, Tone(Square, 698.0, 622.0, 0.0, 1500.0, 1.1)),
        ],
        "chime" => &[
            Note(0.0, 0.42, 0.11, Tone(Sine, 880.0, 1046.0, 0.0, 3600.0, 0.8)),
            Note(0.02, 0.48, 0.045, Tone(Triangle, 1320.0, 1320.0, 7.0, 4200.0, 0.8)),
        ],
        "bell" => &[
            Note(0.0, 0.55, 0.11, Tone(Triangle, 659.0, 659.0, 0.0, 2400.0, 0.8)),
            Note(0.03, 0.62, 0.05, Tone(Sine, 987.0, 987.0, 4.0, 3200.0, 0.8)),
        ],
        "glass" => &[
            Note(0.0, 0.045, 0.022, Noise(1800.0, 5200.0)),
            Note(0.0, 0.22, 0.07, Tone(Triangle, 1180.0, 1320.0, 0.0, 3800.0, 0.8)),
            Note(0.02, 0.28, 0.035, Tone(Sine, 1660.0, 1660.0, 5.0, 4600.0, 0.8)),
        ],
        "bloom" => &[
            Note(0.0, 0.18, 0.09, Tone(Triangle, 554.0, 659.0, 0.0, 2400.0, 0.8)),
            Note(0.12, 0.32, 0.11, Tone(Sine, 659.0, 830.0, 0.0, 3200.0, 0.8)),
            Note(0.14, 0.44, 0.03, Tone(Sine, 987.0, 987.0, 6.0, 4200.0, 0.8)),
        ],
        "pebble" => &[
            Note(0.0, 0.03, 0.028, Noise(1200.0, 2800.0)),
            Note(0.0, 0.08, 0.08, Tone(Triangle, 480.0, 430.0, 0.0, 1600.0, 0.8)),
            Note(0.09, 0.09, 0.05, Tone(Sine, 610.0, 560.0, 0.0, 2200.0, 0.8)),
        ],
        "pulse" => &[
            Note(0.0, 0.16, 0.08, Tone(Sine, 440.0, 494.0, 0.0, 2100.0, 0.8)),
            Note(0.19, 0.2, 0.09, Tone(Triangle, 494.0, 554.0, 0.0, 2400.0, 0.8)),
        ],
        "signal" => &[
            Note(0.0, 0.07, 0.1, Tone(Square, 932.0, 932.0, 0.0, 2000.0, 1.1)),
            Note(0.11, 0.07, 0.1, Tone(Square, 880.0, 880.0, 0.0, 1900.0, 1.1)),
            Note(0.22, 0.18, 0.12, Tone(Triangle, 698.0, 622.0, 0.0, 1700.0, 0.9)),
        ],
        "slate" => &[
            Note(0.0, 0.14, 0.07, Tone(Triangle, 392.0, 370.0, 0.0, 1300.0, 0.8)),
            Note(0.1, 0.24, 0.06, Tone(Sine, 523.0, 494.0, 0.0, 1700.0, 0.8)),
        ],
        "aurora" => &[
            Note(0.0, 0.2, 0.08, Tone(Sine, 740.0, 880.0, 0.0, 2800.0, 0.8)),
            Note(0.08, 0.36, 0.045, Tone(Triangle, 988.0, 1174.0, 4.0, 3800.0, 0.8)),
            Note(0.11, 0.28, 0.02, Tone(Sine, 1480.0, 1480.0, 0.0, 4800.0, 0.8)),
        ],
        "hush" => &[
            Note(0.0, 0.12, 0.045, Tone(Sine, 330.0, 349.0, 0.0, 1100.0, 0.8)),
            Note(0.16, 0.14, 0.05, Tone(Triangle, 349.0, 392.0, 0.0, 1400.0, 0.8)),
        ],
        "resolve" => &[
            Note(0.0, 0.22, 0.16, Mallet(79.0, 0.55)),
            Note(0.1, 0.55, 0.2, Mallet(84.0, 0.65)),
        ],
        "query" => &[
            Note(0.0, 0.2, 0.17, Mallet(86.0, 0.6)),
            Note(0.16, 0.32, 0.13, Mallet(86.0, 0.5)),
        ],
        "fault" => &[
            Note(0.0, 0.2, 0.19, Mallet(75.0, 0.35)),
            Note(0.13, 0.38, 0.21, Mallet(72.0, 0.25)),
        ],
        _ => score("resolve"),
    }
}

fn envelope(t: f32, attack: f32, duration: f32, peak: f32) -> f32 {
    if t < attack {
        0.0001 + (peak - 0.0001) * t / attack
    } else {
        peak * (0.0001 / peak).powf((t - attack) / (duration - attack))
    }
}

// 双二阶滤波器，采用 Web Audio 低通和高通的 Q（分贝）。
fn filter(samples: &mut [f32], hz: f32, q: f32, high: bool) {
    let (sin, cos) = (TAU * hz * STEP).sin_cos();
    let alpha = sin / (2.0 * 10f32.powf(q / 20.0));
    let sign = if high { -1.0 } else { 1.0 };
    let b = (1.0 - sign * cos) * 0.5;
    let (mut x1, mut x2, mut y1, mut y2) = (0., 0., 0., 0.);
    for x in samples {
        let y = (b * (*x + 2. * sign * x1 + x2) + 2. * cos * y1 - (1. - alpha) * y2) / (1. + alpha);
        (x2, x1, y2, y1) = (x1, *x, y1, y);
        *x = y;
    }
}

pub(super) fn render(name: &str) -> Vec<f32> {
    use Voice::*;
    let notes = score(name);
    let end = notes.iter().map(|n| n.0 + n.1).fold(0f32, f32::max);
    let mut mix = vec![0.; (end * RATE as f32).ceil() as usize + 2];
    for &Note(start, duration, gain, voice) in notes {
        let mut samples = vec![0.; (duration * RATE as f32).ceil() as usize];
        match voice {
            Tone(wave, from, to, cents, hz, q) => {
                let pitch = 2f32.powf(cents / 1200.);
                for (i, x) in samples.iter_mut().enumerate() {
                    let t = i as f32 * STEP;
                    let phase = TAU * pitch * t * (from + (to - from) * t / (2. * duration));
                    *x = match wave {
                        Wave::Sine => phase.sin(),
                        Wave::Triangle => phase.sin().asin() * 4. / TAU,
                        Wave::Square => phase.sin().signum(),
                    };
                }
                filter(&mut samples, hz, q, false);
            }
            Noise(hp, lp) => {
                let mut seed = 0xace1u32;
                for x in &mut samples {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    *x = seed as f32 / u32::MAX as f32 * 2. - 1.;
                }
                filter(&mut samples, hp, 1., true);
                filter(&mut samples, lp, 1., false);
            }
            Mallet(midi, brightness) => {
                let freq = 440. * 2f32.powf((midi - 69.) / 12.);
                let depth = 0.4 + brightness * 2.2;
                let mut phase = 0f32;
                for (i, x) in samples.iter_mut().enumerate() {
                    let t = i as f32 * STEP;
                    let angle = TAU * freq * t;
                    let fm = depth * (0.05 / depth).powf((t / 0.09).min(1.));
                    *x = phase.sin() * envelope(t, 0.004, duration, gain);
                    phase += TAU * freq * STEP * (1. + fm * angle.sin());
                    if t < 0.07 {
                        *x +=
                            (angle * 4.).sin() * envelope(t, 0.003, 0.07, gain * 0.35 * brightness);
                    }
                }
                filter(&mut samples, 1800. + brightness * 4200., 0.5, false);
            }
        }
        let offset = (start * RATE as f32) as usize;
        for (i, x) in samples.into_iter().enumerate() {
            let amp = if matches!(voice, Mallet(..)) {
                1.
            } else {
                envelope(i as f32 * STEP, 0.01, duration, gain)
            };
            mix[offset + i] += x * amp * 0.5;
        }
    }
    mix
}
