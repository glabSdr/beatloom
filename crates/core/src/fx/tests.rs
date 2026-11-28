use super::*;

fn chain_of(ids: &[(&str, bool)], enabled: bool) -> ChainRt {
    let fx = TrackFx { enabled, chain: ids.iter().map(|(id, on)| EffectInstance { enabled: *on, ..EffectInstance::new(lookup(id).unwrap()) }).collect() };
    let mut c = fx.compile().unwrap();
    c.prepare(44_100, 120.0);
    c
}

#[test]
fn ramp_is_linear_and_lands_exactly() {
    let mut r = Ramp::at(0.0);
    r.set(1.0, 4);
    let mut v = Vec::new();
    for _ in 0..6 {
        r.tick();
        v.push(r.cur);
    }
    assert_eq!(v, vec![0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
    assert!(r.settled());
    r.set(0.3, 0);
    assert_eq!(r.cur, 0.3, "n = 0 jumps");
}

#[test]
fn registry_is_complete_and_defaults_are_in_range() {
    let ids: Vec<&str> = registry().iter().map(|d| d.id).collect();
    assert_eq!(ids, vec!["gain_pan", "eq3", "filter", "overdrive", "distortion", "compressor", "chorus", "delay", "reverb"]);
    for d in registry() {
        assert!(d.params.len() <= MAX_PARAMS, "{}", d.id);
        let e = (d.make)();
        assert_eq!(e.id(), d.id);
        for p in d.params {
            assert!(p.min <= p.default && p.default <= p.max, "{} {}", d.id, p.name);
        }
    }
}

#[test]
fn adopt_keeps_delay_state_across_a_param_edit() {
    // A delay with an impulse in flight; then the mix changes (a param edit = a new compiled
    // chain). The echo must still arrive: the instance (and its buffer) was carried over.
    let mut old = chain_of(&[("delay", true)], true);
    old.slots[0].params[4] = Ramp::at(1.0); // mix 100 %
    old.slots[0].params[3] = Ramp::at(0.0); // no feedback
    let mut io = [1.0, 1.0];
    old.process(&mut io);
    for _ in 1..5000 {
        let mut z = [0.0, 0.0];
        old.process(&mut z);
    }
    let mut fx = TrackFx { enabled: true, chain: vec![EffectInstance::new(lookup("delay").unwrap())] };
    fx.chain[0].params[3] = 0.0;
    fx.chain[0].params[4] = 1.0;
    let mut new = fx.compile().unwrap();
    let fresh = new.adopt(&mut old);
    assert_eq!(fresh, 0, "matched, not fresh");
    new.prepare_slots(fresh, 44_100, 120.0);
    let mut echo_at = None;
    for n in 5000..12_000 {
        let mut z = [0.0, 0.0];
        new.process(&mut z);
        if z[0].abs() > 0.5 && echo_at.is_none() {
            echo_at = Some(n);
        }
    }
    assert_eq!(echo_at, Some(11_025), "250 ms echo survived the swap");
}

#[test]
fn adopt_matches_by_id_and_occurrence_and_fades_new_effects_in() {
    let mut old = chain_of(&[("eq3", true), ("delay", true)], true);
    let mut new = TrackFx { enabled: true, chain: ["delay", "reverb", "eq3"].iter().map(|id| EffectInstance::new(lookup(id).unwrap())).collect() }.compile().unwrap();
    let fresh = new.adopt(&mut old);
    assert_eq!(fresh, 0b010, "only the reverb is new");
    assert_eq!(new.slots[1].mix.cur, 0.0, "new effect starts silent and fades in");
    assert_eq!(new.slots[0].mix.cur, 1.0);
}

#[test]
fn unknown_ids_are_flagged_and_params_clamped() {
    let mut e = EffectInstance { effect_id: "vst3.SuperVerb".into(), enabled: true, params: vec![1.0, 2.0], missing: false };
    e.sanitize();
    assert!(e.missing);
    assert_eq!(e.params, vec![1.0, 2.0], "kept as-is so the project round-trips");
    let mut d = EffectInstance { effect_id: "delay".into(), enabled: true, params: vec![0.0, 99_999.0, f32::NAN], missing: false };
    d.sanitize();
    assert_eq!(d.params.len(), 5);
    assert_eq!(d.params[1], 2000.0, "clamped to max");
    assert_eq!(d.params[2], 8.0, "NaN → default");
    let fx = TrackFx { enabled: true, chain: vec![e] };
    assert!(fx.compile().is_none(), "a missing effect is never processed");
}
