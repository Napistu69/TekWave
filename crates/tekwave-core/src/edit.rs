//! Non-destructive edits. Each one changes only project.json; audio files are never touched.
//! The window sends these as JSON, e.g. {"op":"split","clips":["c3"],"at":96000}.
use serde::{Deserialize, Serialize};

use crate::error::{invalid, Result};
use crate::fx::{Builtin, Insert, MAX_INSERTS};
use crate::project::{safe_relative, Asset, Clip, Curve, Edge, Fade, Marker, Project, Track, TrackView, MASTER, TRACK_COLORS};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    Rename { name: String },
    AddTrack { #[serde(default)] name: Option<String>, #[serde(default)] index: Option<usize> },
    RemoveTrack { track: String },
    MoveTrack { track: String, to: usize },
    SetTrack {
        track: String,
        #[serde(default)] name: Option<String>,
        #[serde(default)] gain_db: Option<f32>,
        #[serde(default)] pan: Option<f32>,
        #[serde(default)] mute: Option<bool>,
        #[serde(default)] solo: Option<bool>,
        #[serde(default)] arm: Option<bool>,
        #[serde(default)] color: Option<String>,
        #[serde(default)] view: Option<TrackView>,
    },
    /// Register an audio file already copied into the project's audio/ folder.
    AddAsset { id: String, asset: Asset },
    AddClip { track: String, asset: String, pos: u64, #[serde(default)] src_start: u64, #[serde(default)] len: Option<u64>, #[serde(default)] name: Option<String> },
    /// Move clips in time by delta samples and, optionally, down (+) or up (-) by whole tracks.
    MoveClips { clips: Vec<String>, delta: i64, #[serde(default)] track_offset: i32 },
    /// Drag one edge of a clip to a timeline position. Trimmed audio comes back when you drag out again.
    TrimClip { clip: String, edge: Edge, to: u64 },
    /// Split the given clips (or, when empty, every clip) under the playhead.
    Split { #[serde(default)] clips: Vec<String>, at: u64 },
    /// Delete clips. With ripple, later clips on the same track slide left to close the gap.
    DeleteClips { clips: Vec<String>, #[serde(default)] ripple: bool },
    /// Copy clips, placing each copy right after its original.
    DuplicateClips { clips: Vec<String> },
    SetClipGain { clips: Vec<String>, gain_db: f32 },
    SetFade { clip: String, edge: Edge, len: u64, #[serde(default)] curve: Curve },
    /// Point a clip at a new asset (after a processed copy was made, e.g. Reverse or Normalize).
    ReplaceClipAudio { clip: String, asset: String, src_start: u64, len: u64 },
    AddMarker { pos: u64, #[serde(default)] text: String },
    MoveMarker { marker: String, pos: u64 },
    RenameMarker { marker: String, text: String },
    RemoveMarker { marker: String },
    /// Add a processor to a track's or the master's chain (at index, or at the end).
    /// Without params it starts from the kind's defaults.
    AddInsert { target: String, kind: String, #[serde(default)] params: Option<serde_json::Value>, #[serde(default)] index: Option<usize>, #[serde(default)] preset_ref: Option<String> },
    /// Change a processor. Only the given fields change; params replace the old ones whole.
    SetInsert {
        target: String,
        id: String,
        #[serde(default)] enabled: Option<bool>,
        #[serde(default)] bypass: Option<bool>,
        #[serde(default)] params: Option<serde_json::Value>,
        /// Some("") clears it.
        #[serde(default)] preset_ref: Option<String>,
    },
    RemoveInsert { target: String, id: String },
    MoveInsert { target: String, id: String, to: usize },
    SetMasterGain { gain_db: f32 },
    /// Several edits as one undo step.
    Batch { label: String, edits: Vec<Edit> },
}

/// What an edit made: new clip ids to select, new track ids.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub select: Vec<String>,
    pub created: Vec<String>,
}

impl Edit {
    /// Plain words for the Undo/Redo menu.
    pub fn label(&self) -> String {
        match self {
            Edit::Rename { .. } => "Rename project".into(),
            Edit::AddTrack { .. } => "Add track".into(),
            Edit::RemoveTrack { .. } => "Remove track".into(),
            Edit::MoveTrack { .. } => "Reorder track".into(),
            Edit::SetTrack { mute: Some(_), .. } => "Mute".into(),
            Edit::SetTrack { solo: Some(_), .. } => "Solo".into(),
            Edit::SetTrack { arm: Some(_), .. } => "Arm track".into(),
            Edit::SetTrack { gain_db: Some(_), .. } => "Track volume".into(),
            Edit::SetTrack { pan: Some(_), .. } => "Track pan".into(),
            Edit::SetTrack { .. } => "Track settings".into(),
            Edit::AddAsset { .. } => "Add audio".into(),
            Edit::AddClip { .. } => "Add clip".into(),
            Edit::MoveClips { .. } => "Move clips".into(),
            Edit::TrimClip { .. } => "Trim clip".into(),
            Edit::Split { .. } => "Split".into(),
            Edit::DeleteClips { ripple: true, .. } => "Ripple delete".into(),
            Edit::DeleteClips { .. } => "Delete clips".into(),
            Edit::DuplicateClips { .. } => "Duplicate".into(),
            Edit::SetClipGain { .. } => "Clip gain".into(),
            Edit::SetFade { edge: Edge::In, .. } => "Fade in".into(),
            Edit::SetFade { .. } => "Fade out".into(),
            Edit::ReplaceClipAudio { .. } => "Apply effect".into(),
            Edit::AddMarker { .. } => "Add marker".into(),
            Edit::MoveMarker { .. } => "Move marker".into(),
            Edit::RenameMarker { .. } => "Rename marker".into(),
            Edit::RemoveMarker { .. } => "Remove marker".into(),
            Edit::AddInsert { kind, .. } => format!("Add {}", kind_name(kind)),
            Edit::SetInsert { enabled: Some(_), params: None, .. } => "Effect on/off".into(),
            Edit::SetInsert { bypass: Some(_), params: None, .. } => "Bypass effect".into(),
            Edit::SetInsert { .. } => "Effect settings".into(),
            Edit::RemoveInsert { .. } => "Remove effect".into(),
            Edit::MoveInsert { .. } => "Reorder effects".into(),
            Edit::SetMasterGain { .. } => "Master volume".into(),
            Edit::Batch { label, .. } => label.clone(),
        }
    }

    /// Apply to a project. On error the project may be half-changed; History restores it.
    pub fn apply(&self, p: &mut Project) -> Result<Outcome> {
        let mut out = Outcome::default();
        match self {
            Edit::Rename { name } => {
                let n = name.trim();
                if n.is_empty() {
                    return invalid("A project needs a name.");
                }
                p.name = n.chars().take(120).collect();
            }
            Edit::AddTrack { name, index } => {
                let id = p.fresh_id("t");
                let n = p.tracks.len();
                let t = Track {
                    id: id.clone(),
                    name: name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Track {}", n + 1)),
                    gain_db: 0.0,
                    pan: 0.0,
                    mute: false,
                    solo: false,
                    arm: false,
                    color: TRACK_COLORS[n % TRACK_COLORS.len()].into(),
                    view: TrackView::Wave,
                    inserts: Vec::new(),
                    unknown: Default::default(),
                };
                let at = index.unwrap_or(n).min(n);
                p.tracks.insert(at, t);
                out.created.push(id);
            }
            Edit::RemoveTrack { track } => {
                let i = need_track(p, track)?;
                p.tracks.remove(i);
                let gone: Vec<String> = p.clips.iter().filter(|c| &c.track == track).map(|c| c.id.clone()).collect();
                p.clips.retain(|c| &c.track != track);
                p.fades.retain(|f| !gone.contains(&f.clip));
            }
            Edit::MoveTrack { track, to } => {
                let i = need_track(p, track)?;
                let t = p.tracks.remove(i);
                let to = (*to).min(p.tracks.len());
                p.tracks.insert(to, t);
            }
            Edit::SetTrack { track, name, gain_db, pan, mute, solo, arm, color, view } => {
                let i = need_track(p, track)?;
                let t = &mut p.tracks[i];
                if let Some(n) = name {
                    let n = n.trim();
                    if !n.is_empty() {
                        t.name = n.chars().take(80).collect();
                    }
                }
                if let Some(g) = gain_db {
                    t.gain_db = finite(*g, 0.0).clamp(-60.0, 12.0);
                }
                if let Some(v) = pan {
                    t.pan = finite(*v, 0.0).clamp(-1.0, 1.0);
                }
                if let Some(v) = mute {
                    t.mute = *v;
                }
                if let Some(v) = solo {
                    t.solo = *v;
                }
                if let Some(v) = arm {
                    t.arm = *v;
                }
                if let Some(c) = color {
                    if !is_hex(c) {
                        return invalid("Colours look like #RRGGBB.");
                    }
                    t.color = c.to_ascii_uppercase();
                }
                if let Some(v) = view {
                    t.view = *v;
                }
            }
            Edit::AddAsset { id, asset } => {
                if p.assets.contains_key(id) {
                    return invalid(format!("Audio {id} is already in the project."));
                }
                if !safe_relative(&asset.file) || asset.channels == 0 || asset.frames == 0 {
                    return invalid("That audio file entry is not valid.");
                }
                p.assets.insert(id.clone(), asset.clone());
                p.next_id = p.next_id.max(1);
            }
            Edit::AddClip { track, asset, pos, src_start, len, name } => {
                need_track(p, track)?;
                let a = p.assets.get(asset).ok_or_else(|| crate::Error::Invalid(format!("Audio {asset} is not in the project.")))?;
                if *src_start >= a.frames {
                    return invalid("The clip would start after the end of its audio.");
                }
                let max = a.frames - src_start;
                let len = len.unwrap_or(max).min(max);
                if len == 0 {
                    return invalid("A clip needs some length.");
                }
                let nm = name.clone().unwrap_or_else(|| a.origin.name.clone());
                let id = p.fresh_id("c");
                p.clips.push(Clip { id: id.clone(), track: track.clone(), asset: asset.clone(), pos: *pos, src_start: *src_start, len, gain_db: 0.0, name: nm, unknown: Default::default() });
                out.select.push(id.clone());
                out.created.push(id);
            }
            Edit::MoveClips { clips, delta, track_offset } => {
                need_clips(p, clips)?;
                // Clamp the whole group so the earliest clip stops at zero and every clip stays on a real track.
                let min_pos = clips.iter().filter_map(|id| p.clip(id)).map(|c| c.pos).min().unwrap_or(0);
                let delta = (*delta).max(-(min_pos as i64));
                let idx: Vec<usize> = clips.iter().filter_map(|id| p.clip(id)).filter_map(|c| p.track_index(&c.track)).collect();
                let (lo, hi) = (*idx.iter().min().unwrap_or(&0) as i64, *idx.iter().max().unwrap_or(&0) as i64);
                let n = p.tracks.len() as i64;
                let off = (*track_offset as i64).clamp(-lo, n - 1 - hi);
                let track_ids: Vec<String> = p.tracks.iter().map(|t| t.id.clone()).collect();
                for id in clips {
                    let ti = {
                        let c = p.clip(id).expect("checked");
                        p.track_index(&c.track).expect("validated") as i64
                    };
                    let c = p.clip_mut(id).expect("checked");
                    c.pos = (c.pos as i64 + delta) as u64;
                    c.track = track_ids[(ti + off) as usize].clone();
                }
                out.select = clips.clone();
            }
            Edit::TrimClip { clip, edge, to } => {
                need_clips(p, std::slice::from_ref(clip))?;
                let c = p.clip(clip).expect("checked").clone();
                let frames = p.assets.get(&c.asset).map(|a| a.frames).unwrap_or(c.src_start + c.len);
                let mut n = c.clone();
                match edge {
                    Edge::In => {
                        // The left edge can go back to the start of the audio and forward to one sample before the end.
                        let earliest = c.pos.saturating_sub(c.src_start);
                        let to = (*to).clamp(earliest, c.end() - 1);
                        let start = c.src_start as i64 + (to as i64 - c.pos as i64);
                        n.src_start = start as u64;
                        n.pos = to;
                        n.len = c.end() - to;
                    }
                    Edge::Out => {
                        let latest = c.pos + (frames - c.src_start);
                        let to = (*to).clamp(c.pos + 1, latest);
                        n.len = to - c.pos;
                    }
                }
                *p.clip_mut(clip).expect("checked") = n;
                clamp_fades(p, clip);
                out.select.push(clip.clone());
            }
            Edit::Split { clips, at } => {
                let targets: Vec<String> = if clips.is_empty() {
                    p.clips.iter().filter(|c| c.pos < *at && *at < c.end()).map(|c| c.id.clone()).collect()
                } else {
                    need_clips(p, clips)?;
                    clips.iter().filter(|id| p.clip(id).is_some_and(|c| c.pos < *at && *at < c.end())).cloned().collect()
                };
                if targets.is_empty() {
                    return invalid("The playhead is not inside a clip, so there is nothing to split.");
                }
                for id in targets {
                    let c = p.clip(&id).expect("checked").clone();
                    let left_len = at - c.pos;
                    let rid = p.fresh_id("c");
                    let right = Clip { id: rid.clone(), pos: *at, src_start: c.src_start + left_len, len: c.len - left_len, ..c.clone() };
                    p.clip_mut(&id).expect("checked").len = left_len;
                    let i = p.clips.iter().position(|x| x.id == id).expect("checked");
                    p.clips.insert(i + 1, right);
                    // The fade-out moves to the right half.
                    for f in p.fades.iter_mut() {
                        if f.clip == id && f.edge == Edge::Out {
                            f.clip = rid.clone();
                        }
                    }
                    clamp_fades(p, &id);
                    clamp_fades(p, &rid);
                    out.select.push(rid.clone());
                    out.created.push(rid);
                }
            }
            Edit::DeleteClips { clips, ripple } => {
                need_clips(p, clips)?;
                let removed: Vec<Clip> = p.clips.iter().filter(|c| clips.contains(&c.id)).cloned().collect();
                p.clips.retain(|c| !clips.contains(&c.id));
                p.fades.retain(|f| !clips.contains(&f.clip));
                if *ripple {
                    ripple_close(p, &removed);
                }
            }
            Edit::DuplicateClips { clips } => {
                need_clips(p, clips)?;
                // Copies keep their relative layout: the whole group lands right after its own end.
                let group: Vec<Clip> = p.clips.iter().filter(|c| clips.contains(&c.id)).cloned().collect();
                let start = group.iter().map(|c| c.pos).min().unwrap_or(0);
                let end = group.iter().map(|c| c.end()).max().unwrap_or(0);
                let shift = end - start;
                for c in group {
                    let nid = p.fresh_id("c");
                    let fades: Vec<Fade> = p.fades.iter().filter(|f| f.clip == c.id).cloned().collect();
                    p.clips.push(Clip { id: nid.clone(), pos: c.pos + shift, ..c });
                    for f in fades {
                        p.fades.push(Fade { clip: nid.clone(), ..f });
                    }
                    out.select.push(nid.clone());
                    out.created.push(nid);
                }
            }
            Edit::SetClipGain { clips, gain_db } => {
                need_clips(p, clips)?;
                let g = finite(*gain_db, 0.0).clamp(-60.0, 24.0);
                for c in p.clips.iter_mut().filter(|c| clips.contains(&c.id)) {
                    c.gain_db = g;
                }
                out.select = clips.clone();
            }
            Edit::SetFade { clip, edge, len, curve } => {
                need_clips(p, std::slice::from_ref(clip))?;
                p.fades.retain(|f| !(f.clip == *clip && f.edge == *edge));
                if *len > 0 {
                    p.fades.push(Fade { clip: clip.clone(), edge: *edge, len: *len, curve: *curve });
                }
                clamp_fades(p, clip);
                out.select.push(clip.clone());
            }
            Edit::ReplaceClipAudio { clip, asset, src_start, len } => {
                need_clips(p, std::slice::from_ref(clip))?;
                let a = p.assets.get(asset).ok_or_else(|| crate::Error::Invalid(format!("Audio {asset} is not in the project.")))?;
                if *len == 0 || src_start + len > a.frames {
                    return invalid("The processed audio is shorter than the clip.");
                }
                let c = p.clip_mut(clip).expect("checked");
                c.asset = asset.clone();
                c.src_start = *src_start;
                c.len = *len;
                clamp_fades(p, clip);
                out.select.push(clip.clone());
            }
            Edit::AddMarker { pos, text } => {
                let id = p.fresh_id("m");
                let n = p.markers.len() + 1;
                let text = if text.trim().is_empty() { format!("Marker {n}") } else { text.trim().chars().take(80).collect() };
                p.markers.push(Marker { id: id.clone(), pos: *pos, text });
                p.markers.sort_by_key(|m| m.pos);
                out.created.push(id);
            }
            Edit::MoveMarker { marker, pos } => {
                p.markers.iter_mut().find(|m| &m.id == marker).ok_or_else(|| crate::Error::Invalid("That marker is gone.".into()))?.pos = *pos;
                p.markers.sort_by_key(|m| m.pos);
            }
            Edit::RenameMarker { marker, text } => {
                p.markers.iter_mut().find(|m| &m.id == marker).ok_or_else(|| crate::Error::Invalid("That marker is gone.".into()))?.text = text.trim().chars().take(80).collect();
            }
            Edit::RemoveMarker { marker } => {
                let before = p.markers.len();
                p.markers.retain(|m| &m.id != marker);
                if p.markers.len() == before {
                    return invalid("That marker is gone.");
                }
            }
            Edit::AddInsert { target, kind, params, index, preset_ref } => {
                need_chain(p, target)?;
                let b = match params {
                    Some(v) => Builtin::parse(kind, v).map_err(crate::Error::Invalid)?,
                    None => Builtin::default_for(kind),
                };
                let Some(b) = b else { return invalid(format!("TekWave has no built-in effect called {kind}.")) };
                let id = p.fresh_id("fx");
                let mut ins = Insert::new(id.clone(), &b);
                ins.preset_ref = preset_ref.clone().filter(|s| !s.trim().is_empty());
                let chain = p.inserts_mut(target).expect("checked");
                if chain.len() >= MAX_INSERTS {
                    return invalid(format!("A track can hold up to {MAX_INSERTS} effects."));
                }
                let at = index.unwrap_or(chain.len()).min(chain.len());
                chain.insert(at, ins);
                out.created.push(id);
            }
            Edit::SetInsert { target, id, enabled, bypass, params, preset_ref } => {
                need_chain(p, target)?;
                let ins = p.inserts_mut(target).expect("checked").iter_mut().find(|i| &i.id == id).ok_or_else(|| crate::Error::Invalid("That effect is gone.".into()))?;
                if let Some(v) = params {
                    // Built-in settings are range-checked and stored clamped; others are kept as given.
                    ins.params = match Builtin::parse(&ins.kind, v).map_err(crate::Error::Invalid)? {
                        Some(b) => b.to_params(),
                        None => v.clone(),
                    };
                }
                if let Some(e) = enabled {
                    ins.enabled = *e;
                }
                if let Some(b) = bypass {
                    ins.bypass = *b;
                }
                if let Some(r) = preset_ref {
                    ins.preset_ref = Some(r.clone()).filter(|s| !s.trim().is_empty());
                }
            }
            Edit::RemoveInsert { target, id } => {
                need_chain(p, target)?;
                let chain = p.inserts_mut(target).expect("checked");
                let before = chain.len();
                chain.retain(|i| &i.id != id);
                if chain.len() == before {
                    return invalid("That effect is gone.");
                }
            }
            Edit::MoveInsert { target, id, to } => {
                need_chain(p, target)?;
                let chain = p.inserts_mut(target).expect("checked");
                let i = chain.iter().position(|i| &i.id == id).ok_or_else(|| crate::Error::Invalid("That effect is gone.".into()))?;
                let ins = chain.remove(i);
                let to = (*to).min(chain.len());
                chain.insert(to, ins);
            }
            Edit::SetMasterGain { gain_db } => {
                p.master.gain_db = finite(*gain_db, 0.0).clamp(-60.0, 12.0);
            }
            Edit::Batch { edits, .. } => {
                for e in edits {
                    let o = e.apply(p)?;
                    out.select.extend(o.select);
                    out.created.extend(o.created);
                }
            }
        }
        Ok(out)
    }
}

fn finite(v: f32, d: f32) -> f32 {
    if v.is_finite() { v } else { d }
}

fn is_hex(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

fn need_chain(p: &Project, target: &str) -> Result<()> {
    if target == MASTER || p.track(target).is_some() { Ok(()) } else { invalid("That track is gone.") }
}

/// Plain name of an effect kind for the Undo menu.
pub fn kind_name(kind: &str) -> &str {
    match kind {
        crate::fx::PARAM_EQ => "Parametric EQ",
        crate::fx::GRAPHIC_EQ => "Graphic EQ",
        crate::fx::LIMITER => "Limiter",
        crate::fx::GATE => "Noise gate",
        crate::fx::COMPRESSOR => "Compressor",
        _ => "effect",
    }
}

fn need_track(p: &Project, id: &str) -> Result<usize> {
    p.track_index(id).ok_or_else(|| crate::Error::Invalid("That track is gone.".into()))
}

fn need_clips(p: &Project, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return invalid("Select a clip first.");
    }
    for id in ids {
        if p.clip(id).is_none() {
            return invalid("One of the selected clips is gone.");
        }
    }
    Ok(())
}

/// Keep fades no longer than their clip, and the two fades of a clip from crossing.
fn clamp_fades(p: &mut Project, clip: &str) {
    let Some(len) = p.clip(clip).map(|c| c.len) else { return };
    let fin = p.fade(clip, Edge::In).map(|f| f.len).unwrap_or(0);
    for f in p.fades.iter_mut().filter(|f| f.clip == clip) {
        f.len = match f.edge {
            Edge::In => f.len.min(len),
            Edge::Out => f.len.min(len.saturating_sub(fin.min(len))),
        };
    }
    p.fades.retain(|f| f.len > 0);
}

/// Close the gaps left by removed clips, track by track: every clip that starts after a
/// removed span slides left by that span's length. Overlapping removed spans count once.
fn ripple_close(p: &mut Project, removed: &[Clip]) {
    let mut tracks: Vec<&str> = removed.iter().map(|c| c.track.as_str()).collect();
    tracks.sort();
    tracks.dedup();
    for t in tracks {
        let mut spans: Vec<(u64, u64)> = removed.iter().filter(|c| c.track == t).map(|c| (c.pos, c.end())).collect();
        spans.sort();
        let mut merged: Vec<(u64, u64)> = Vec::new();
        for s in spans {
            match merged.last_mut() {
                Some(last) if s.0 <= last.1 => last.1 = last.1.max(s.1),
                _ => merged.push(s),
            }
        }
        for c in p.clips.iter_mut().filter(|c| c.track == t) {
            let shift: u64 = merged.iter().filter(|(_, e)| *e <= c.pos).map(|(s, e)| e - s).sum();
            c.pos -= shift;
        }
    }
}
