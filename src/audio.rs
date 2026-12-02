//! Plays sounds. Lives beside the game, because the sound card can't move between threads.

use crate::{scene::*, script::Sound};
use glam::*;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::Arc,
};

/// A sound played by an Audio Source.
struct Voice {
    sink: Sink,
    clip: String,
    held: bool,
}

/// A sound played once by a script.
struct Shot {
    sink: Sink,
    volume: f32,
    at: Option<Vec3>,
}

/// Everything that is playing, and the sound files already loaded.
#[derive(Default)]
pub struct Audio {
    out: Option<(OutputStream, OutputStreamHandle)>,
    tried: bool,
    files: HashMap<String, Arc<[u8]>>,
    voices: HashMap<Id, Voice>,
    shots: Vec<Shot>,
    seen: HashSet<Id>,
    pub errors: Vec<String>,
}

fn fade(a: &AudioSource, d: f32) -> f32 {
    let (lo, hi) = (a.min_distance.max(0.01), a.max_distance.max(0.02));
    let far = if d >= hi {
        0.0
    } else {
        (lo / d.max(lo)).min(1.0)
    };
    1.0 + (far - 1.0) * a.spatial.clamp(0.0, 1.0)
}

impl Audio {
    pub fn stop_all(&mut self) {
        self.voices.clear();
        self.shots.clear();
        self.seen.clear()
    }

    pub fn pause_all(&mut self, on: bool) {
        for s in &self.shots {
            if on {
                s.sink.pause()
            } else {
                s.sink.play()
            }
        }
        for v in self.voices.values() {
            if on || v.held {
                v.sink.pause()
            } else {
                v.sink.play()
            }
        }
    }

    fn open(&mut self, clip: &str, looping: bool, pitch: f32) -> Option<Sink> {
        if !std::mem::replace(&mut self.tried, true) {
            match OutputStream::try_default() {
                Ok(o) => self.out = Some(o),
                Err(e) => self.errors.push(format!("No sound: {e}")),
            }
        }
        let data = match self.files.get(clip) {
            Some(d) => d.clone(),
            None => match std::fs::read(clip) {
                Ok(d) => {
                    let d: Arc<[u8]> = d.into();
                    self.files.insert(clip.into(), d.clone());
                    d
                }
                Err(e) => {
                    self.errors
                        .push(format!("Could not open the sound {clip}: {e}"));
                    return None;
                }
            },
        };
        let sink = Sink::try_new(&self.out.as_ref()?.1).ok()?;
        sink.set_speed(pitch.clamp(0.05, 8.0));
        let r = if looping {
            Decoder::new_looped(Cursor::new(data)).map(|d| sink.append(d.convert_samples::<f32>()))
        } else {
            Decoder::new(Cursor::new(data)).map(|d| sink.append(d.convert_samples::<f32>()))
        };
        match r {
            Ok(_) => Some(sink),
            Err(e) => {
                self.errors.push(format!("Could not play {clip}: {e}"));
                None
            }
        }
    }

    fn play(&mut self, id: Id, scene: &Scene) {
        let Some(a) = scene.get(id).and_then(|o| o.audio()).cloned() else {
            return;
        };
        let Some(clip) = a.clip.clone() else { return };
        self.voices.remove(&id);
        if let Some(sink) = self.open(&clip, a.looping, a.pitch) {
            self.voices.insert(
                id,
                Voice {
                    sink,
                    clip,
                    held: false,
                },
            );
        }
    }

    /// Do what scripts asked, start what plays on awake, and follow volumes and positions. Returns
    /// what is playing.
    pub fn update(&mut self, scene: &Scene, sounds: Vec<Sound>) -> HashSet<Id> {
        let ear = scene
            .main_camera()
            .map_or(Vec3::ZERO, |c| scene.world_position(c));
        for (&id, o) in &scene.objects {
            let Some(a) = o.audio() else { continue };
            if a.play_on_awake && scene.is_active(id) && self.seen.insert(id) {
                self.play(id, scene)
            }
        }
        self.seen.retain(|i| scene.get(*i).is_some());
        for s in sounds {
            match s {
                Sound::Play(id) => {
                    self.seen.insert(id);
                    self.play(id, scene)
                }
                Sound::Stop(id) => {
                    self.voices.remove(&id);
                }
                Sound::Pause(id) => {
                    if let Some(v) = self.voices.get_mut(&id) {
                        v.held = true;
                        v.sink.pause()
                    }
                }
                Sound::UnPause(id) => {
                    if let Some(v) = self.voices.get_mut(&id) {
                        v.held = false;
                        v.sink.play()
                    }
                }
                Sound::Shot {
                    clip,
                    volume,
                    pitch,
                    at,
                } => {
                    if self.shots.len() < 64 {
                        if let Some(sink) = self.open(&clip, false, pitch) {
                            self.shots.push(Shot { sink, volume, at })
                        }
                    }
                }
            }
        }
        self.shots.retain(|s| !s.sink.empty());
        for s in &self.shots {
            let k =
                s.at.map_or(1.0, |p| (1.0 / p.distance(ear).max(1.0)).min(1.0));
            s.sink.set_volume(s.volume.max(0.0) * k);
        }
        self.voices.retain(|id, v| {
            let Some(a) = scene
                .get(*id)
                .filter(|_| scene.is_active(*id))
                .and_then(|o| o.audio())
            else {
                return false;
            };
            if v.sink.empty() || a.clip.as_ref() != Some(&v.clip) {
                return false;
            }
            v.sink.set_volume(if a.mute {
                0.0
            } else {
                a.volume.max(0.0) * fade(a, scene.world_position(*id).distance(ear))
            });
            v.sink.set_speed(a.pitch.clamp(0.05, 8.0));
            true
        });
        self.voices
            .iter()
            .filter(|v| !v.1.held)
            .map(|v| *v.0)
            .collect()
    }
}
