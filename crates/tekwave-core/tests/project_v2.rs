//! project.json v2: the insert chain, the v1 -> v2 upgrade (with a seeded fuzz), and the
//! insert edits.
use serde_json::{json, Value};
use tekwave_core::edit::Edit;
use tekwave_core::fx::{BandType, Builtin, GraphicEq, Limiter, GRAPHIC_EQ, LIMITER, PARAM_EQ};
use tekwave_core::history::History;
use tekwave_core::project::{migrate_v1, Eq3, Project, MASTER, SCHEMA_VERSION};

/// A small, fixed-seed random generator (xorshift64*), so the fuzz is repeatable.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn v1_project(r: &mut Rng) -> (Value, Vec<(String, String, Eq3, bool)>) {
    let ntracks = r.below(5) as usize;
    let tracks: Vec<Value> = (0..ntracks).map(|i| json!({"id": format!("t{}", i + 1), "name": format!("Track {}", i + 1), "gain_db": -3.0, "color": "#E5573B", "lane_height": i})).collect();
    let mut targets: Vec<String> = (0..ntracks).map(|i| format!("t{}", i + 1)).collect();
    targets.push(MASTER.into());
    let mut effects = Vec::new();
    let mut expect = Vec::new();
    for (k, t) in targets.iter().enumerate() {
        if r.below(3) == 0 {
            continue;
        }
        // Wild values on purpose: v1 clamps on load, so the upgrade must clamp too.
        let eq = Eq3 {
            low_freq: r.f(0.0, 3000.0) as f32,
            low_gain_db: r.f(-40.0, 40.0) as f32,
            mid_freq: r.f(10.0, 30000.0) as f32,
            mid_gain_db: r.f(-40.0, 40.0) as f32,
            mid_q: r.f(0.0, 20.0) as f32,
            high_freq: r.f(500.0, 40000.0) as f32,
            high_gain_db: r.f(-40.0, 40.0) as f32,
        };
        let enabled = r.below(2) == 0;
        let id = format!("fx{}", 100 + k);
        effects.push(json!({"id": id, "target": t, "kind": "eq3", "enabled": enabled, "params": eq}));
        expect.push((id, t.clone(), eq, enabled));
    }
    let v = json!({
        "format": "tekwave-project", "version": 1, "created_by": "TekWave 0.1.0", "name": "Old", "sample_rate": 48000,
        "assets": {}, "tracks": tracks, "clips": [], "fades": [], "effects": effects, "markers": [],
        "master": {"gain_db": -1.5, "meter_mode": "peak"}, "next_id": 200, "future_feature": {"x": 1}
    });
    (v, expect)
}

#[test]
fn v1_projects_upgrade_without_losing_anything_fuzz() {
    let mut r = Rng(0x7E4_57A7E);
    for _ in 0..500 {
        let (v, expect) = v1_project(&mut r);
        let p = Project::from_json(&v.to_string()).expect("v1 loads");
        assert_eq!(p.version, SCHEMA_VERSION);
        assert_eq!(p.master.gain_db, -1.5);
        assert_eq!(p.master.unknown.get("meter_mode"), Some(&json!("peak")), "unknown master fields kept");
        assert_eq!(p.unknown.get("future_feature"), Some(&json!({"x": 1})), "unknown top-level fields kept");
        assert!(!p.unknown.contains_key("effects") && !p.unknown.contains_key("v1_effects_unread"));
        for t in &p.tracks {
            assert!(t.unknown.contains_key("lane_height"));
        }
        assert_eq!(p.all_inserts().count(), expect.len(), "one insert per v1 effect");
        for (id, target, eq, enabled) in &expect {
            let chain = p.inserts(target).unwrap();
            let ins = chain.iter().find(|i| &i.id == id).expect("same id, same target");
            assert_eq!((ins.kind.as_str(), ins.enabled, ins.bypass), (PARAM_EQ, *enabled, false));
            let Some(Builtin::ParamEq(pe)) = ins.builtin() else { panic!("param eq") };
            // Same curve as v1 played it: v1 clamped its EQ when building the filter.
            let c = eq.clamped();
            assert_eq!(pe.bands.len(), 3);
            assert_eq!((pe.bands[0].kind, pe.bands[0].freq as f32, pe.bands[0].gain_db as f32, pe.bands[0].slope), (BandType::LowShelf, c.low_freq, c.low_gain_db, 1.0));
            assert_eq!((pe.bands[1].kind, pe.bands[1].freq as f32, pe.bands[1].gain_db as f32, pe.bands[1].q as f32), (BandType::Peaking, c.mid_freq, c.mid_gain_db, c.mid_q));
            assert_eq!((pe.bands[2].kind, pe.bands[2].freq as f32, pe.bands[2].gain_db as f32, pe.bands[2].slope), (BandType::HighShelf, c.high_freq, c.high_gain_db, 1.0));
        }
        // Round trip: save as v2, load, save again: identical, and loading v2 is a no-op.
        let text = p.to_json().unwrap();
        assert!(text.contains("\"version\": 2") && !text.contains("\"effects\""));
        let back = Project::from_json(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.to_json().unwrap(), text);
    }
}

#[test]
fn damaged_v1_files_never_panic_fuzz() {
    // Mutate real v1 files at random (types swapped, keys dropped, junk inserted): loading must
    // return a project or a plain error, never panic, and whatever loads must validate.
    let mut r = Rng(0xBADC0FFEE);
    let junk = [json!(null), json!(7), json!("x"), json!([]), json!({}), json!(-1e300), json!([{"id": 3}]), json!({"target": "master"})];
    let mut loaded = 0;
    for _ in 0..3000 {
        let (mut v, _) = v1_project(&mut r);
        for _ in 0..1 + r.below(3) {
            let keys = ["effects", "tracks", "master", "version", "next_id", "name"];
            let k = keys[r.below(keys.len() as u64) as usize];
            match r.below(4) {
                0 => {
                    v.as_object_mut().unwrap().remove(k);
                }
                1 => v[k] = junk[r.below(junk.len() as u64) as usize].clone(),
                2 => {
                    if let Some(a) = v["effects"].as_array_mut() {
                        if !a.is_empty() {
                            let i = r.below(a.len() as u64) as usize;
                            let fields = ["id", "target", "params", "enabled", "kind"];
                            let f = fields[r.below(5) as usize];
                            if let Some(o) = a[i].as_object_mut() {
                                o.insert(f.into(), junk[r.below(junk.len() as u64) as usize].clone());
                            }
                        }
                    }
                }
                _ => {
                    if let Some(a) = v["effects"].as_array_mut() {
                        a.push(junk[r.below(junk.len() as u64) as usize].clone());
                    }
                }
            }
        }
        let text = v.to_string();
        if let Ok(p) = Project::from_json(&text) {
            p.validate().unwrap();
            loaded += 1;
        }
        // Cutting the text anywhere must not panic either.
        let cut = r.below(text.len() as u64) as usize;
        let _ = Project::from_json(text.get(..cut).unwrap_or(""));
    }
    assert!(loaded > 100, "most mutated files still load ({loaded})");
}

#[test]
fn unreadable_v1_effects_are_kept_not_dropped() {
    let mut v = json!({"format": "tekwave-project", "version": 1, "name": "x", "sample_rate": 48000,
        "tracks": [{"id": "t1", "name": "A"}], "effects": [{"id": "fx1", "target": "t9", "params": {}}, {"weird": true}]});
    migrate_v1(&mut v).unwrap();
    assert_eq!(v["version"], json!(2));
    assert_eq!(v["v1_effects_unread"].as_array().unwrap().len(), 2);
    let p: Project = serde_json::from_value(v).unwrap();
    assert!(p.unknown.contains_key("v1_effects_unread"));
}

#[test]
fn insert_edits_add_set_move_remove_and_undo() {
    let mut p = Project::new("Chain", 48000);
    let mut h = History::new();
    let t = h.apply(&mut p, &Edit::AddTrack { name: None, index: None }).unwrap().created[0].clone();
    let a = h.apply(&mut p, &Edit::AddInsert { target: t.clone(), kind: PARAM_EQ.into(), params: None, index: None, preset_ref: None }).unwrap().created[0].clone();
    let g = h.apply(&mut p, &Edit::AddInsert { target: t.clone(), kind: GRAPHIC_EQ.into(), params: None, index: Some(0), preset_ref: None }).unwrap().created[0].clone();
    let l = h.apply(&mut p, &Edit::AddInsert { target: MASTER.into(), kind: LIMITER.into(), params: None, index: None, preset_ref: None }).unwrap().created[0].clone();
    assert_eq!(p.tracks[0].inserts.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), vec![g.clone(), a.clone()]);
    // Limiter defaults: -1.0 dBTP ceiling.
    assert_eq!(p.master.inserts[0].builtin(), Some(Builtin::Limiter(Limiter::default())));
    assert_eq!(Limiter::default().ceiling_dbtp, -1.0);
    // Graphic EQ: 31 bands, out-of-range values clamp to the fader range.
    h.apply(&mut p, &Edit::SetInsert { target: t.clone(), id: g.clone(), enabled: None, bypass: Some(true), params: Some(json!({"gains_db": [99, -99, 3]})), preset_ref: None }).unwrap();
    let Some(Builtin::GraphicEq(ge)) = p.tracks[0].inserts[0].builtin() else { panic!() };
    assert_eq!((ge.gains_db.len(), ge.gains_db[0], ge.gains_db[1], ge.gains_db[2], ge.gains_db[30]), (31, 12.0, -12.0, 3.0, 0.0));
    assert!(p.tracks[0].inserts[0].bypass);
    assert_eq!(GraphicEq::default().gains_db.len(), 31);
    h.apply(&mut p, &Edit::MoveInsert { target: t.clone(), id: g.clone(), to: 5 }).unwrap();
    assert_eq!(p.tracks[0].inserts[1].id, g);
    // Wrong shapes and unknown kinds are refused in plain words.
    assert!(h.apply(&mut p, &Edit::SetInsert { target: t.clone(), id: a.clone(), enabled: None, bypass: None, params: Some(json!({"bands": "loud"})), preset_ref: None }).is_err());
    assert!(h.apply(&mut p, &Edit::AddInsert { target: t.clone(), kind: "builtin:flanger".into(), params: None, index: None, preset_ref: None }).is_err());
    assert!(h.apply(&mut p, &Edit::AddInsert { target: "t404".into(), kind: PARAM_EQ.into(), params: None, index: None, preset_ref: None }).is_err());
    h.apply(&mut p, &Edit::RemoveInsert { target: MASTER.into(), id: l }).unwrap();
    assert!(p.master.inserts.is_empty());
    // Undo everything back to the empty track.
    while h.undo(&mut p).is_some() && !p.tracks.is_empty() && !p.tracks[0].inserts.is_empty() {}
    assert!(p.tracks.first().map(|t| t.inserts.is_empty()).unwrap_or(true));
    // Insert ids never collide with other ids.
    let ids: Vec<&str> = p.all_inserts().map(|i| i.id.as_str()).collect();
    assert!(ids.iter().all(|i| p.track(i).is_none()));
}

#[test]
fn unknown_kinds_from_newer_versions_are_kept() {
    let text = json!({"format": "tekwave-project", "version": 2, "name": "x", "sample_rate": 48000,
        "tracks": [{"id": "t1", "name": "A", "inserts": [{"id": "fx1", "kind": "clap:com.example.reverb", "params": {"size": 0.7}, "state_blob": "AAEC", "slot_color": "red"}]}]}).to_string();
    let p = Project::from_json(&text).unwrap();
    let ins = &p.tracks[0].inserts[0];
    assert_eq!((ins.builtin(), ins.state_blob.as_deref(), ins.unknown.get("slot_color")), (None, Some("AAEC"), Some(&json!("red"))));
    let back = Project::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back, p);
    // A duplicate insert id is refused.
    let dup = json!({"format": "tekwave-project", "version": 2, "name": "x", "sample_rate": 48000,
        "tracks": [{"id": "t1", "name": "A", "inserts": [{"id": "fx1", "kind": "builtin:limiter"}]}], "master": {"inserts": [{"id": "fx1", "kind": "builtin:limiter"}]}}).to_string();
    assert!(Project::from_json(&dup).is_err());
}
