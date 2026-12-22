//! Built-in sound layers (`layers[].preset`, `tool preset sound <name>`): one plain layer each in
//! the request's own vocabulary, named by the physical phenomenon. `basis` states the physics the
//! numbers come from; none of them has been checked by listening yet.
use crate::{R, json::*};

/// name, description, basis, layer (JSON).
const PRESETS: &[(&str, &str, &str, &str)] = &[
    (
        "impact",
        "metal plate struck: ringing modes, contact click, body thump",
        "Steel plate 0.3 m (thickness size/20) with thin-plate modes; steel contact lasts ~0.1 ms, so the click sits near 4 kHz; a 70 Hz body/floor mode falls 60 dB in 0.12 s; per-hit spread +-30 cents, +-1.5 dB.",
        r#"{"parts":{"ring":{"source":{"modal":{"shape":"plate","material":"steel","size_m":0.3}},"env":{"a":0.0002}},"click":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":4000,"q":1}}],"env":{"a":0.0005,"d":0.01,"s":0},"gain_db":-6},"thump":{"source":{"osc":"sine","hz":70},"env":{"a":0.002,"d":0.12,"s":0},"gain_db":-6}},"vary":{"pitch_cents":30,"gain_db":1.5}}"#,
    ),
    (
        "impact_wood",
        "wooden plank or stick struck",
        "Free wooden bar 0.6 x 0.03 m: f1 = 22.37/(2 pi) h/L^2 sqrt(E/(12 rho)) ~ 370 Hz, loss factor 0.01 gives T60 ~ 0.6 s at f1; soft-wood contact ~1 ms puts the click near 1 kHz.",
        r#"{"parts":{"ring":{"source":{"modal":{"shape":"bar","material":"wood","size_m":0.6,"thickness_m":0.03}},"env":{"a":0.0002}},"click":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":1000,"q":0.8}}],"env":{"a":0.0005,"d":0.015,"s":0},"gain_db":-8},"thump":{"source":{"osc":"sine","hz":90},"env":{"a":0.002,"d":0.08,"s":0},"gain_db":-10}},"vary":{"pitch_cents":40,"gain_db":1.5}}"#,
    ),
    (
        "impact_stone",
        "stone block or slab struck",
        "Stone slab 0.4 m, 0.1 m thick: plate modes from ~3.9 kHz with loss 0.01 die within 0.06 s (a dull tick); the block's mass gives a strong thud below 250 Hz; stone contact ~0.5 ms puts the click near 1.5 kHz.",
        r#"{"parts":{"ring":{"source":{"modal":{"shape":"plate","material":"stone","size_m":0.4,"thickness_m":0.1}},"env":{"a":0.0002}},"click":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":1500,"q":0.8}}],"env":{"a":0.0005,"d":0.02,"s":0},"gain_db":-4},"thud":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":250}}],"env":{"a":0.002,"d":0.15,"s":0},"gain_db":-2}},"vary":{"pitch_cents":40,"gain_db":1.5}}"#,
    ),
    (
        "impact_glass",
        "small glass object struck (cup, bottle)",
        "Glass shell modes (n,0), n = 2, 3, 4, f ~ n(n^2-1)/sqrt(n^2+1): ratios 1 : 2.83 : 5.42 from 1.5 kHz; T60 = 6.9/(pi eta f) with eta 0.002: 0.73, 0.26, 0.14 s; glass contact ~0.1 ms puts the click near 5 kHz.",
        r#"{"parts":{"ring":{"source":{"modal":{"modes":[[1500,0.73,1],[4240,0.26,0.5],[8130,0.14,0.3]]}},"env":{"a":0.0002}},"click":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":5000,"q":1}}],"env":{"a":0.0003,"d":0.008,"s":0},"gain_db":-10}},"vary":{"pitch_cents":25,"gain_db":1.5}}"#,
    ),
    (
        "footstep",
        "foot on a hard floor: heel, toe 25 ms later, grit",
        "The shoe sole damps highs, so the heel strike carries energy below ~900 Hz; the toe slaps ~25 ms after the heel, brighter (2.5 kHz); grit = grains under the sole; no two steps match: +-80 cents, +-2 dB per step.",
        r#"{"parts":{"heel":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":900}}],"env":{"a":0.001,"d":0.07,"s":0}},"toe":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":2500,"q":1}}],"env":[[0,-120],[0.025,-120],[0.027,0],[0.067,-60]],"gain_db":-8},"grit":{"source":{"dust":{"density_hz":300,"decay_ms":0.3}},"env":{"a":0.001,"d":0.04,"s":0},"gain_db":-14}},"vary":{"pitch_cents":80,"gain_db":2}}"#,
    ),
    (
        "scrape",
        "object sliding on metal: friction noise driving plate modes",
        "Surface roughness (~1 mm spacing) excites at f = v / spacing: 0.1 m/s -> 100 Hz, 5 m/s -> 5 kHz, into the sliding body's plate modes; friction power ~ v, so the friction noise is 10 log10(v) dB, silent at rest, and the plate adds most near 3 m/s, where the band meets its lowest mode; -50 dB takes back the resonance gain of the steel modes. Speed from the voice's event or follow.",
        r#"{"parts":{"main":{"source":{"noise":"pink"},"chain":[{"bpf":{"hz":{"from":"speed","map":[[0.1,100],[5,5000]]},"q":0.7}},{"modal":{"shape":"plate","material":"steel","size_m":0.3}},{"gain":{"db":-50}}],"gain_db":{"from":"speed","map":[[0,-120],[0.05,-13],[0.5,-3],[1,0],[10,10]]}}}}"#,
    ),
    (
        "debris",
        "fragments settling after a break or blast",
        "Centimetre fragments ring in the kHz range (band-pass 3 kHz); their arrival rate falls roughly exponentially as pieces settle, 400/s -> 2/s over 1.5 s.",
        r#"{"parts":{"main":{"source":{"dust":{"density_hz":[[0,400],[1.5,2]],"decay_ms":0.4}},"chain":[{"bpf":{"hz":3000,"q":0.7}}],"env":[[0,0],[1.5,-20],[2,-60]]}},"vary":{"time_pct":15,"gain_db":2}}"#,
    ),
    (
        "body_fall",
        "body hitting a wooden floor",
        "A torso (30-40 kg) is a soft, heavy impactor: contact lasts tens of ms, so the energy stays below ~300 Hz; the floorboard (wood plate 0.8 m) rings briefly.",
        r#"{"parts":{"thud":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":300}}],"env":{"a":0.003,"d":0.25,"s":0}},"floor":{"source":{"modal":{"shape":"plate","material":"wood","size_m":0.8}},"env":{"a":0.0002},"gain_db":-8}},"vary":{"pitch_cents":50,"gain_db":2}}"#,
    ),
    (
        "explosion",
        "blast: low boom, rumbling body, debris tail",
        "The blast wave is broadband; its boom sinks in pitch as the overpressure pulse lengthens (45 -> 25 Hz in 0.4 s); the burning or collapsing body lasts ~2.5 s below 800 Hz; saturation stands in for shock steepening; debris follows. Distance loses the highs through space.air_k.",
        r#"{"parts":{"boom":{"source":{"osc":"sine","hz":[[0,45],[0.4,25]]},"env":{"a":0.002,"d":0.8,"s":0}},"body":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":800}}],"env":{"a":0.005,"d":2.5,"s":0},"gain_db":-3},"debris":{"source":{"dust":{"density_hz":[[0.2,300],[2.5,2]],"decay_ms":0.4}},"chain":[{"bpf":{"hz":3000,"q":0.7}}],"env":[[0,-120],[0.2,-120],[0.25,-12],[2.5,-60]]}},"chain":[{"drive":{"db":6,"shape":"soft"}}]}"#,
    ),
    (
        "whoosh",
        "object swung or flying past through air",
        "Turbulent wake noise: its spectral peak scales with speed (Strouhal; 0 -> 30 m/s maps 300 -> 2500 Hz) and dipole sound power ~ v^6, i.e. 60 log10(v/30) dB (-70 dB at 2 m/s, 0 dB at 30 m/s). One swing; continuous use: env {s:1}.",
        r#"{"parts":{"air":{"source":{"noise":"pink"},"chain":[{"bpf":{"hz":{"from":"speed","map":[[0,300],[30,2500]]},"q":1.2}}],"env":{"a":0.06,"h":0.05,"d":0.35,"s":0},"gain_db":{"from":"speed","map":[[2,-70],[5,-47],[10,-29],[20,-11],[30,0]]}}}}"#,
    ),
    (
        "wind",
        "steady wind with gusts",
        "Turbulent air noise centred ~400 Hz (broad, q 0.5), decorrelated left/right; gustiness is a slow random level change, made as overlapping 4 s noise swells every 3.3 s alternating strong/weak (a 0.15 Hz gust cycle) with random strength (vary).",
        r#"{"seq":{"bpm":9,"root":55,"scale":"chromatic","steps":[[0,0,0.6,1],[0.5,0,0.6,0.6]],"loop_beats":1},"parts":{"air":{"source":{"noise":"pink"},"chain":[{"bpf":{"hz":400,"q":0.5}}],"stereo":true,"env":{"a":2.5,"s":1,"r":3}}},"vary":{"gain_db":3,"time_pct":20}}"#,
    ),
    (
        "turbulent_jet",
        "rocket or jet exhaust roar with crackle",
        "Jet mixing noise is broadband with most power low (brown + pink); shock-associated crackle = sparse sharp pressure spikes (~60/s); acoustic power rises steeply with exhaust speed (Lighthill ~U^8), here 28 dB over throttle 0..1. Distance colouring comes from space.air_k, not from this layer.",
        r#"{"parts":{"roar":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":1200}}],"stereo":true,"gain_db":{"from":"throttle","map":[[0,-28],[1,0]]}},"hiss":{"source":{"noise":"pink"},"chain":[{"lpf":{"hz":5000}},{"gain":{"db":-8}}],"stereo":true,"gain_db":{"from":"throttle","map":[[0,-28],[1,0]]}},"crackle":{"source":{"dust":{"density_hz":60,"decay_ms":0.2}},"chain":[{"gain":{"db":-6}}],"stereo":true,"gain_db":{"from":"throttle","map":[[0,-34],[1,0]]}}},"chain":[{"drive":{"db":4,"shape":"soft"}}]}"#,
    ),
    (
        "flutter_paper",
        "paper or talisman fluttering in the air",
        "A thin ~0.1 m sheet flaps at a rate growing with flow speed (12 Hz at 5 m/s to 35 Hz at 20 m/s, Strouhal 0.17-0.24); each flap is a slap: the saw's one step per cycle through a 3 kHz band-pass gives one tick per flap; dust = crinkle; air noise in the same band.",
        r#"{"parts":{"slap":{"source":{"osc":"saw","hz":{"from":"speed","map":[[5,12],[20,35]]}},"chain":[{"bpf":{"hz":3000,"q":2}}]},"air":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":3000,"q":0.8}}],"gain_db":-14},"crinkle":{"source":{"dust":{"density_hz":200,"decay_ms":0.2}},"chain":[{"hpf":{"hz":2000}}],"gain_db":-16}}}"#,
    ),
    (
        "flutter_cloth",
        "cloth or flag flapping",
        "A larger, heavier sheet (~0.5 m) flaps slower, 6 Hz at 5 m/s to 18 Hz at 20 m/s (Strouhal 0.45-0.6), and its slap is softer and lower: 900 Hz band, no crinkle.",
        r#"{"parts":{"slap":{"source":{"osc":"saw","hz":{"from":"speed","map":[[5,6],[20,18]]}},"chain":[{"bpf":{"hz":900,"q":1.5}}]},"air":{"source":{"noise":"pink"},"chain":[{"bpf":{"hz":900,"q":0.7}}],"gain_db":-12}}}"#,
    ),
    (
        "engine_combustion",
        "piston engine: firing pulses through an exhaust pipe",
        "Firing rate = rpm x cylinders / 120 (4-stroke, 4 cylinders, 800 -> 6000 rpm over throttle 0 -> 1: 26.7 -> 200 Hz); exhaust gas ~500 m/s in a ~2 m pipe resonates with an 8 ms round trip (comb); the muffler removes highs (1.2 kHz); saturation shapes the pulses and shifts their mean, which a 3 Hz high-pass removes (no DC in radiated sound); brown noise = mechanical noise.",
        r#"{"parts":{"firing":{"source":{"osc":"pulse","duty":0.15,"hz":{"from":"throttle","map":[[0,26.67],[1,200]]}},"chain":[{"comb":{"delay_s":0.008,"feedback":0.5,"damp_hz":2000}},{"lpf":{"hz":1200}}]},"mech":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":300}}],"gain_db":-14}},"chain":[{"drive":{"db":6,"shape":"soft"}},{"hp1":{"hz":3}},{"gain":{"db":-3}}]}"#,
    ),
    (
        "motor_whine",
        "electric motor whine",
        "Whine at the slot-passing rate = rpm/60 x 8 slots (1000 -> 18000 rpm over throttle 0 -> 1: 133 -> 2400 Hz); the housing resonance is a broad band-pass near 1.8 kHz.",
        r#"{"parts":{"whine":{"source":{"osc":"saw","hz":{"from":"throttle","map":[[0,133],[1,2400]]}},"chain":[{"bpf":{"hz":1800,"q":0.8}}]}}}"#,
    ),
    (
        "electric_hum",
        "mains hum (50 Hz and harmonics)",
        "Mains 50 Hz with 2nd and 3rd harmonics at -12 / -18 dB from nonlinear loads, lightly saturated, mean removed by a 3 Hz high-pass; 60 Hz grids: pitch_st 3.16 (12 log2(60/50)).",
        r#"{"parts":{"h1":{"source":{"osc":"sine","hz":50}},"h2":{"source":{"osc":"sine","hz":100},"gain_db":-12},"h3":{"source":{"osc":"sine","hz":150},"gain_db":-18}},"chain":[{"drive":{"db":3,"shape":"soft"}},{"hp1":{"hz":3}},{"gain":{"db":-0.8}}]}"#,
    ),
    (
        "fire",
        "campfire or burning wood",
        "Combustion roar = low turbulent noise below 500 Hz; crackle = small gas pockets bursting (~30/s, energy near 2.5 kHz); pops = larger resin or steam bursts (~2/s, near 1.2 kHz); decorrelated left/right for a wide source.",
        r#"{"parts":{"roar":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":500}}],"stereo":true},"crackle":{"source":{"dust":{"density_hz":30,"decay_ms":0.5}},"chain":[{"bpf":{"hz":2500,"q":0.8}}],"stereo":true,"gain_db":-4},"pops":{"source":{"dust":{"density_hz":2,"decay_ms":2}},"chain":[{"bpf":{"hz":1200,"q":0.7}}],"stereo":true}}}"#,
    ),
    (
        "rain",
        "rain on a hard surface",
        "Drop impacts (~900/s over a few m^2), each a short click with small-bubble resonances of 1-15 kHz (band-pass 4 kHz); a diffuse wash of distant drops below 6 kHz; decorrelated left/right.",
        r#"{"parts":{"drops":{"source":{"dust":{"density_hz":900,"decay_ms":0.3}},"chain":[{"bpf":{"hz":4000,"q":0.7}}],"stereo":true},"wash":{"source":{"noise":"pink"},"chain":[{"lpf":{"hz":6000}}],"stereo":true,"gain_db":-10}}}"#,
    ),
    (
        "bubbles",
        "bubbles in water (pouring, boiling, underwater)",
        "Minnaert resonance f = 3.26 kHz / radius_mm: radii 5, 2.5, 1.2 mm ring at 650, 1300, 2700 Hz with Q ~20 (T60 0.02-0.05 s); each bubble is born at random (dust) and rings its mode; larger bubbles are rarer. No upward chirp (fixed modal frequency).",
        r#"{"parts":{"large":{"source":{"dust":{"density_hz":4,"decay_ms":0.05}},"chain":[{"modal":{"modes":[[650,0.05,1]]}}]},"mid":{"source":{"dust":{"density_hz":10,"decay_ms":0.05}},"chain":[{"modal":{"modes":[[1300,0.03,1]]}}],"gain_db":-3},"small":{"source":{"dust":{"density_hz":20,"decay_ms":0.05}},"chain":[{"modal":{"modes":[[2700,0.02,1]]}}],"gain_db":-6}}}"#,
    ),
    (
        "room_tone",
        "quiet room background",
        "Ventilation and traffic leaking in, mostly below 400 Hz (walls pass lows); faint 50 Hz mains at -40 dB; decorrelated left/right.",
        r#"{"parts":{"air":{"source":{"noise":"pink"},"chain":[{"lpf":{"hz":400}}],"stereo":true},"hum":{"source":{"osc":"sine","hz":50},"gain_db":-40}}}"#,
    ),
    (
        "rumble",
        "distant thunder, earthquake or heavy machinery rumble",
        "Air absorption grows with f^2, so a far broadband source is heard mostly below ~120 Hz; slow 1 s onset.",
        r#"{"parts":{"low":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":120}}],"stereo":true,"env":{"a":1,"s":1,"r":2}},"sub":{"source":{"noise":"brown"},"chain":[{"lpf":{"hz":40}}],"env":{"a":1,"s":1,"r":2},"gain_db":-4}}}"#,
    ),
    (
        "voice_roar",
        "large creature roar (big cat, beast)",
        "Source-filter voice. Vocal tract 0.35 m (large felid) scales formants by 0.17/0.35 (spacing c/2L ~ 490 Hz); f0 rises then falls with subglottal pressure, 140 -> 150 -> 95 Hz; jitter 6 %, period doubling (sub 0.5) and breath give roughness; the mouth opens then closes (open 0.2 -> 0.9 -> 0.4). Bigger creature: larger tract_m, negative pitch_st.",
        r#"{"parts":{"voice":{"source":{"glottal":{"f0":[[0,140],[0.4,150],[2.5,95]],"oq":0.7,"jitter_pct":6,"shimmer_db":2,"sub":0.5,"breath":0.3}},"chain":[{"formant":{"tract_m":0.35,"open":[[0,0.2],[0.6,0.9],[2.5,0.4]],"front":0.4}},{"drive":{"db":4,"shape":"soft"}}],"env":[[0,-60],[0.25,0],[2,-4],[3.2,-60]]}}}"#,
    ),
    (
        "voice_growl",
        "low threatening growl",
        "Low f0 70 Hz with strong period doubling (sub 0.7: a 35 Hz rattle) and jitter 8 %; nearly closed mouth (open 0.2, front 0.3); vocal tract 0.3 m (large dog or cat).",
        r#"{"parts":{"voice":{"source":{"glottal":{"f0":70,"oq":0.6,"jitter_pct":8,"shimmer_db":3,"sub":0.7,"breath":0.2}},"chain":[{"formant":{"tract_m":0.3,"open":0.2,"front":0.3}}],"env":[[0,-60],[0.15,0],[1.2,-2],[1.6,-60]]}}}"#,
    ),
    (
        "voice_snarl",
        "snarl: tense, rasping, flutter",
        "Pressed high f0 220 Hz; the ~25 Hz rasp is tongue and soft-palate flutter, made as 25 Hz amplitude modulation of a pulse source (duty 0.4 ~ open quotient, -12/0/+12 cent unison for roughness); breath noise through the same 0.2 m tract with a front vowel (front 0.7).",
        r#"{"parts":{"voice":{"source":{"osc":"pulse","hz":220,"duty":0.4,"detune_cents":[-12,0,12],"am":{"hz":25,"depth":0.7}},"chain":[{"lp1":{"hz":1500}},{"formant":{"tract_m":0.2,"open":0.6,"front":0.7}}],"env":[[0,-60],[0.08,0],[0.8,-3],[1.1,-60]]},"breath":{"source":{"noise":"white"},"chain":[{"formant":{"tract_m":0.2,"open":0.6,"front":0.7}}],"env":[[0,-60],[0.08,0],[0.8,-3],[1.1,-60]],"gain_db":-4}}}"#,
    ),
    (
        "voice_hiss",
        "hiss (snake, cat): turbulent breath, no voicing",
        "Turbulent airflow through a narrow constriction: noise only (no vocal-fold source) shaped by an open, front tract, energy above 2 kHz.",
        r#"{"parts":{"breath":{"source":{"noise":"white"},"chain":[{"formant":{"tract_m":0.2,"open":0.8,"front":0.9}},{"hpf":{"hz":2000}}],"env":[[0,-60],[0.08,0],[0.9,-3],[1.3,-60]]}}}"#,
    ),
    (
        "voice_shout",
        "human shout, non-verbal (adult male)",
        "Adult male vocal tract 0.17 m (neutral formants 500/1500/2500 Hz); a loud voice raises f0 (200 -> 290 -> 210 Hz) and flattens the source tilt (pressed: oq 0.5, tilt 3 kHz); wide-open mouth (open 0.9); slight saturation of the strained voice. Adult female: tract_m 0.145, pitch_st +7.",
        r#"{"parts":{"voice":{"source":{"glottal":{"f0":[[0,200],[0.25,290],[0.8,250],[1.1,210]],"oq":0.5,"tilt_hz":3000,"jitter_pct":1.5,"shimmer_db":0.5,"breath":0.1}},"chain":[{"formant":{"tract_m":0.17,"open":0.9,"front":0.6}},{"drive":{"db":4,"shape":"soft"}}],"env":[[0,-50],[0.06,0],[0.9,-2],[1.2,-60]]}}}"#,
    ),
    (
        "voice_gasp",
        "sharp inhaled gasp",
        "Inhaled turbulent noise at the glottis (no voicing) shaped by a half-open tract (open 0.6): 0.15 s rise, fast stop.",
        r#"{"parts":{"breath":{"source":{"noise":"white"},"chain":[{"formant":{"tract_m":0.17,"open":0.6,"front":0.5}}],"env":[[0,-50],[0.15,0],[0.25,-3],[0.35,-60]]}}}"#,
    ),
    (
        "voice_grunt",
        "short effort grunt",
        "A short (0.15 s) low voiced burst, f0 120 -> 100 Hz, nearly closed mouth (open 0.3), mild period doubling (sub 0.3).",
        r#"{"parts":{"voice":{"source":{"glottal":{"f0":[[0,120],[0.15,100]],"oq":0.5,"jitter_pct":2,"sub":0.3,"breath":0.15}},"chain":[{"formant":{"tract_m":0.17,"open":0.3,"front":0.4}}],"env":[[0,-50],[0.02,0],[0.12,-4],[0.2,-60]]}}}"#,
    ),
    (
        "drone",
        "dark sustained drone",
        "Saw at 55 Hz (A1) in three voices at -7/0/+7 cents: they beat at 55 (2^(7/1200) - 1) ~ 0.22 Hz, a slow motion; spread 0.6 widens; a 400 Hz low-pass keeps it dark.",
        r#"{"parts":{"main":{"source":{"osc":"saw","hz":55,"detune_cents":[-7,0,7],"spread":0.6},"chain":[{"lpf":{"hz":400}}],"env":{"a":2,"s":1,"r":2}}}}"#,
    ),
    (
        "cluster_drone",
        "tense dissonant drone (semitone cluster)",
        "Three sines a minor second apart (220, 233, 247 Hz): neighbours beat at ~13 Hz, inside the roughness range of one critical band, heard as tension; 5 Hz tremolo.",
        r#"{"parts":{"main":{"source":{"osc":"sine","hz":220,"detune_cents":[0,100,200],"am":{"hz":5,"depth":0.3}},"env":{"a":3,"s":1,"r":3}}}}"#,
    ),
    (
        "pad",
        "soft minor-chord pad, loops every 4 beats",
        "Triad of scale degrees 0, 2, 4 (A minor, 60 bpm); detuned saws (+-8 cents) through a 1.2 kHz low-pass; the 1.5 s attack and 2 s release overlap the loop.",
        r#"{"seq":{"bpm":60,"root":"A2","scale":"minor","steps":[[0,0,4,0.8]],"chord":[0,2,4],"loop_beats":4},"parts":{"main":{"source":{"osc":"saw","detune_cents":[-8,0,8],"spread":0.5},"chain":[{"lpf":{"hz":1200}}],"env":{"a":1.5,"s":1,"r":2}}}}"#,
    ),
    (
        "pulse",
        "driving eighth-note bass pulse",
        "Square bass on A1 in eighths at 120 bpm (0.25 s); 800 Hz low-pass; a 0.18 s decay makes each note a pluck.",
        r#"{"seq":{"bpm":120,"root":"A1","scale":"minor","steps":[[0,0,0.5],[0.5,0,0.5],[1,0,0.5],[1.5,0,0.5],[2,0,0.5],[2.5,0,0.5],[3,0,0.5],[3.5,0,0.5]],"loop_beats":4},"parts":{"main":{"source":{"osc":"square"},"chain":[{"lpf":{"hz":800,"q":1.5}}],"env":{"a":0.003,"d":0.18,"s":0}}}}"#,
    ),
    (
        "sub_drop",
        "sub-bass drop (impact accent)",
        "Sine sweeping down 60 -> 28 Hz over 1.5 s while falling 60 dB: felt more than heard; the falling pitch reads as weight.",
        r#"{"parts":{"main":{"source":{"osc":"sine","hz":[[0,60],[1.5,28]]},"env":{"a":0.005,"d":1.5,"s":0}}}}"#,
    ),
    (
        "riser",
        "rising tension build, nominal 4 s (time_scale = wanted / 4)",
        "Brightness (band-pass 300 -> 6000 Hz), pitch (+12 st: 220 -> 440 Hz) and level (-30 -> 0 dB) climb together over 4 s, the cues of an approaching source; it stops at the peak.",
        r#"{"parts":{"noise":{"source":{"noise":"white"},"chain":[{"bpf":{"hz":[[0,300],[4,6000]],"q":1.5}}],"env":[[0,-30],[4,0],[4.05,-60]]},"tone":{"source":{"osc":"saw","hz":[[0,220],[4,440]]},"chain":[{"lpf":{"hz":3000}}],"env":[[0,-30],[4,0],[4.05,-60]],"gain_db":-8}}}"#,
    ),
    (
        "swell",
        "white-out swell: bright chord and air rising to a peak, nominal 3 s",
        "A major chord (C6 1046.5 Hz + 4, 7, 12 semitones) and air above 2 kHz rise 40 dB to full level at the end: spectral brightening up to the cut, the sound of a fade to white.",
        r#"{"parts":{"air":{"source":{"noise":"pink"},"chain":[{"hpf":{"hz":2000}}],"stereo":true,"env":[[0,-40],[3,0],[3.05,-60]]},"chord":{"source":{"osc":"sine","hz":1046.5,"detune_cents":[0,400,700,1200],"spread":0.4},"env":[[0,-40],[3,0],[3.05,-60]],"gain_db":-10}}}"#,
    ),
    (
        "stinger",
        "dramatic hit: metal impact, sub drop, cluster",
        "A large steel plate (0.5 m) for the transient, a 60 -> 28 Hz sub drop for weight, a saw semitone cluster (dissonance) decaying over 3 s.",
        r#"{"parts":{"hit":{"source":{"modal":{"shape":"plate","material":"steel","size_m":0.5}},"env":{"a":0.0002}},"sub":{"source":{"osc":"sine","hz":[[0,60],[1.5,28]]},"env":{"a":0.005,"d":2,"s":0}},"cluster":{"source":{"osc":"saw","hz":220,"detune_cents":[0,100,200]},"chain":[{"lpf":{"hz":2000}}],"env":{"a":0.005,"d":3,"s":0},"gain_db":-10}}}"#,
    ),
    (
        "heartbeat",
        "heartbeat (lub-dub), bpm = heart rate",
        "Two low thumps per beat, the second (S2) 0.25 beat after the first (S1) and weaker; 55 Hz chest resonance, 0.15 s decay.",
        r#"{"seq":{"bpm":60,"root":55,"scale":"chromatic","steps":[[0,0,0.2,1],[0.25,0,0.2,0.6]],"loop_beats":1},"parts":{"thump":{"source":{"osc":"sine"},"env":{"a":0.004,"d":0.15,"s":0}}}}"#,
    ),
];

/// Preset names in table order (the schema enum `$defs/sound_preset` lists the same).
pub(crate) const NAMES: &[&str] = &{
    let mut names = [""; PRESETS.len()];
    let mut i = 0;
    while i < PRESETS.len() {
        names[i] = PRESETS[i].0;
        i += 1;
    }
    names
};

fn find(name: &str) -> R<&'static (&'static str, &'static str, &'static str, &'static str)> {
    PRESETS.iter().find(|p| p.0 == name).ok_or_else(|| {
        format!(
            "unknown sound preset '{name}'{}",
            crate::discovery::name_help(name, NAMES.iter().copied())
        )
        .into()
    })
}

/// The layer a preset stands for; the request layer merges over it.
pub(crate) fn preset(name: &str) -> R<J> {
    parse(find(name)?.3.as_bytes())
}

/// `tool preset sound <name>`: description, basis (the physics behind the numbers) and the layer.
pub(crate) fn preset_fields(name: &str) -> R<J> {
    let &(_, description, basis, layer) = find(name)?;
    Ok(obj([
        ("description", st(description)),
        ("basis", st(basis)),
        ("fields", parse(layer.as_bytes())?),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_parses_and_the_schema_lists_the_same_names() {
        for name in NAMES {
            let layer = preset(name).unwrap();
            assert!(layer["parts"].obj().is_ok_and(|p| !p.is_empty()), "{name}");
            assert_eq!(preset_fields(name).unwrap()["fields"], layer);
        }
        let listed = &crate::discovery::schema()["$defs"]["sound_preset"]["enum"];
        assert_eq!(*listed, arr(NAMES.iter().map(|n| st(n))));
    }

    #[test]
    fn every_preset_is_a_valid_layer_request() {
        for name in NAMES {
            let mut layer = preset(name).unwrap();
            layer["id"] = st("a");
            let job = obj([
                ("op", st("sound")),
                ("dry_run", J::Bool(true)),
                ("duration_s", J::Num(1.)),
                ("layers", arr([layer])),
            ]);
            if let Err(e) = crate::validate::request(&job) {
                panic!("{name}: {e}");
            }
        }
    }

    #[test]
    fn unknown_name_names_the_nearest() {
        let e = preset("roar").unwrap_err().to_string();
        assert!(e.contains("'voice_roar'"), "{e}");
    }
}
