//! Desktop event cues, deliberately independent from capture/RTP/call devices.
use std::{
    f32::consts::TAU,
    io::Write,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue { Joined, Left }
impl Cue {
    fn event(self) -> &'static str { match self { Self::Joined=>"service-login", Self::Left=>"service-logout" } }
}
#[derive(Default)]
pub struct CallCues { connected: bool }
impl CallCues {
    pub fn observe(&mut self, phase: crate::native_call::Phase) -> Option<Cue> {
        if phase == crate::native_call::Phase::Connected && !self.connected {
            self.connected=true; Some(Cue::Joined)
        } else if phase.terminal() && std::mem::take(&mut self.connected) { Some(Cue::Left) }
        else { None }
    }
}
struct Worker { sender: mpsc::SyncSender<(Instant,Cue)>, stop: Arc<AtomicBool> }
#[derive(Default)]
pub struct Sounds { worker: Option<Worker> }
impl Sounds {
    pub fn play(&mut self, cue: Cue) {
        // Tests and ordinary fictional previews must never emit desktop audio.
        if cfg!(test) { return; }
        if self.worker.is_none() {
            let (sender,receiver)=mpsc::sync_channel::<(Instant,Cue)>(2);
            let stop=Arc::new(AtomicBool::new(false));let cancel=stop.clone();
            if std::thread::Builder::new().name("teams-event-sounds".into()).spawn(move|| {
                while !cancel.load(Ordering::Acquire) {
                    match receiver.recv_timeout(Duration::from_millis(100)) {
                        Ok((at,cue)) if at.elapsed()<Duration::from_secs(3) => {
                            if desktop_allows_sound(&cancel) && !cancel.load(Ordering::Acquire) {
                                let played = bounded(
                                    Command::new("canberra-gtk-play")
                                        .args(["--id", cue.event(), "--description", "Teams Linux"]),
                                    &cancel,
                                )
                                .is_some()
                                    || (!cancel.load(Ordering::Acquire)
                                        && play_pipewire_chime(cue, &cancel));
                                crate::live_trace::record(if played{"event_sound_played"}else{"event_sound_failed"},0,1,0);
                            }
                        },
                        Ok(_) | Err(mpsc::RecvTimeoutError::Timeout)=>{},
                        Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                    }
                }
            }).is_err() {return;}
            self.worker=Some(Worker{sender,stop});
        }
        if let Some(worker)=&self.worker {let _=worker.sender.try_send((Instant::now(),cue));}
    }
    pub fn reset(&mut self) {if let Some(worker)=self.worker.take(){worker.stop.store(true,Ordering::Release);}}
}
impl Drop for Sounds {fn drop(&mut self){self.reset();}}

const CHIME_SAMPLE_RATE: usize = 48_000;

/// Synthesizes a soft two-tone chime (48 kHz mono s16le) for environments such as
/// Flatpak where `canberra-gtk-play` and system sound themes are not bundled.
fn cue_pcm(cue: Cue) -> Vec<u8> {
    let notes: &[(f32, usize, usize)] = match cue {
        // Ascending E5 -> A5 chime (~260ms total)
        Cue::Joined => &[(659.25, 0, 120), (880.0, 90, 170)],
        // Descending A5 -> E5 chime (~240ms total)
        Cue::Left => &[(880.0, 0, 110), (659.25, 85, 155)],
    };
    let total_ms = notes
        .iter()
        .map(|(_, start_ms, dur_ms)| start_ms + dur_ms)
        .max()
        .unwrap_or(0);
    let total_samples = (CHIME_SAMPLE_RATE * total_ms) / 1000;
    let mut mix = vec![0.0f32; total_samples];
    for &(freq, start_ms, dur_ms) in notes {
        let start = (CHIME_SAMPLE_RATE * start_ms) / 1000;
        let len = (CHIME_SAMPLE_RATE * dur_ms) / 1000;
        let attack = (CHIME_SAMPLE_RATE * 10) / 1000; // 10ms soft attack
        for i in 0..len {
            let idx = start + i;
            if idx >= total_samples {
                break;
            }
            let t = i as f32 / CHIME_SAMPLE_RATE as f32;
            let env_attack = if i < attack {
                i as f32 / attack as f32
            } else {
                1.0
            };
            let progress = i as f32 / len as f32;
            let env_decay = (1.0 - progress).powf(2.0);
            let wave = (TAU * freq * t).sin() + 0.18 * (TAU * freq * 2.0 * t).sin();
            mix[idx] += wave * env_attack * env_decay * 0.14;
        }
    }
    let mut pcm = Vec::with_capacity(total_samples * 2);
    for sample in mix {
        let clamped = (sample.clamp(-0.9, 0.9) * i16::MAX as f32).round() as i16;
        pcm.extend_from_slice(&clamped.to_le_bytes());
    }
    pcm
}

fn play_pipewire_chime(cue: Cue, stop: &AtomicBool) -> bool {
    let pcm = cue_pcm(cue);
    let mut child = match Command::new("pw-play")
        .args([
            "--raw",
            "--media-category",
            "Playback",
            "--media-role",
            "Notification",
            "--rate",
            "48000",
            "--channels",
            "1",
            "--format",
            "s16",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(&pcm).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
    }
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

// Every child has a deadline and is reaped; no shell and no UI-thread I/O.
fn bounded(command:&mut Command, stop:&AtomicBool)->Option<Vec<u8>> {
    let mut child=command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start=Instant::now();
    loop {
        if stop.load(Ordering::Acquire)||start.elapsed()>Duration::from_secs(3) {let _=child.kill();let _=child.wait();return None;}
        match child.try_wait() {
            Ok(Some(status))=>return if status.success(){child.wait_with_output().ok().map(|o|o.stdout)}else{None},
            Ok(None)=>std::thread::sleep(Duration::from_millis(20)),
            Err(_)=>{let _=child.kill();let _=child.wait();return None;}
        }
    }
}
fn desktop_allows_sound(stop:&AtomicBool)->bool {
    [
        ("org.gnome.desktop.notifications","show-banners"),
        ("org.gnome.desktop.sound","event-sounds"),
        ("org.gnome.desktop.notifications.application:/org/gnome/desktop/notifications/application/io-github-gutopardini-teamslinux/","enable"),
        ("org.gnome.desktop.notifications.application:/org/gnome/desktop/notifications/application/io-github-gutopardini-teamslinux/","enable-sound-alerts"),
    ].iter().all(|(schema,key)|bounded(Command::new("gsettings").args(["get",schema,key]),stop).is_some_and(|value|value==b"true\n"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_call::Phase;
    #[test]
    fn cues_require_actual_connection_and_do_not_repeat_on_pulses_or_failed_join() {
        let mut cues=CallCues::default();
        assert_eq!(cues.observe(Phase::Ended),None);
        assert_eq!(cues.observe(Phase::Connected),Some(Cue::Joined));
        assert_eq!(cues.observe(Phase::Connected),None);
        assert_eq!(cues.observe(Phase::Ending),None);
        assert_eq!(cues.observe(Phase::Ended),Some(Cue::Left));
        assert_eq!(cues.observe(Phase::Ended),None);
        assert_eq!(cues.observe(Phase::Connected),Some(Cue::Joined));
    }
    #[test]
    fn cancelled_children_are_reaped_without_waiting_for_their_deadline() {
        let stop=AtomicBool::new(true);let at=Instant::now();
        assert!(bounded(Command::new("sleep").arg("30"),&stop).is_none());
        assert!(at.elapsed()<Duration::from_secs(1));
    }
    #[test]
    fn fallback_chimes_are_bounded_click_free_pcm() {
        for cue in [Cue::Joined, Cue::Left] {
            let pcm = cue_pcm(cue);
            assert!(pcm.len() > CHIME_SAMPLE_RATE / 4 && pcm.len() % 2 == 0);
            let samples: Vec<i16> = pcm
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            assert_eq!(samples[0], 0);
            assert!(samples.last().copied().unwrap().abs() <= 4);
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 1_000 && peak < 12_000, "unexpected peak={peak}");
        }
        assert_ne!(cue_pcm(Cue::Joined), cue_pcm(Cue::Left));
    }
}
