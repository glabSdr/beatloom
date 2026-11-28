# REAPER's track FX model and Beatloom's mapping

Source: *Up and Running: A REAPER User Guide* v7.86. Sections used: §2.10 Track FX Basics, §2.12 Controlling Track FX, §6.8 Serial vs Parallel FX Chains, §6.23–6.24 Audio Signal Flow Charts, and §11 sends ("Pre fader (Post FX)").

## The REAPER model

| REAPER | What the guide says |
|---|---|
| Track FX button | "Open a track's FX window: click on track's FX button. If no FX chain already exists for this track, click on Add." |
| FX chain | An ordered list of plug-ins per track (and per item take). "Change the FX order: drag and drop FX name up or down." Serial by default (§6.8). |
| Position in the signal flow | Track FX run **before** the track fader and pan. The send types "Pre fader (Post FX)" and "Post fader (Post FX)" show this ordering: items → FX chain → volume/pan → master. |
| Per-FX bypass | "Bypass an FX (toggle): click the FX check box next to the FX name in the FX chain" (Ctrl+B). |
| Chain bypass | "Bypass individual FX or an entire FX chain" — the FX button on the track panel toggles the whole chain. |
| Wet/dry per FX | "Adjust the wet/dry mix of any FX: … 0% (completely dry) to 100% (completely wet)." |
| Offline FX | A bypassed FX still uses CPU; an *offline* FX does not. |
| Master track | Has its own FX chain, after the sum of all tracks. |

## Beatloom's mapping

| Concept | Beatloom |
|---|---|
| FX chain | `TrackFx { enabled, chain: Vec<EffectInstance> }`, per playlist track (`Playlist.fx`, saved as `"fx"`), plus `Project.master_fx` |
| Plug-in | `EffectInstance { effect_id, enabled, params }`: a built-in effect from the registry (`fx::registry()`). No VST/AU hosting (see `decisions.md`). |
| FX button / Add | The **FX** button on the track header opens the chain editor: the effect library on the left, the chain on the right. |
| Chain bypass | The **⏻** toggle next to FX (`TrackFx.enabled`). The master has the same pair. |
| Per-FX bypass | A switch on each effect in the chain editor (`EffectInstance.enabled`). |
| Order | ↑ / ↓ buttons in the chain editor. |
| Parameters | Sliders plus numeric entry, generated from each effect's `ParamSpec` list: no per-effect UI code. |
| Wet/dry | A `Mix` parameter on the effects where it makes sense: overdrive, distortion, chorus, delay, reverb. |
| Signal flow | Clips sum into the track bus → chain → master bus (all tracks) → master chain → main volume → soft clipper. Beatloom tracks have no fader, so the chain is trivially pre-fader. Channel volume and pan act per voice, before the track bus. |
| Bypassed FX use no CPU | A fully bypassed effect or chain is skipped outright, which is also what makes "bypassed = no chain" bit-exact. Beatloom therefore needs no separate "offline" state. |
| Unknown plug-in on load | REAPER shows the plug-in as offline or missing. Beatloom keeps the slot, shows it as **missing**, never processes it, and saves it back unchanged. |

## Not mapped (this phase)

VST2/VST3/AU/JS hosting, parallel FX routing, item/take FX, FX parameter automation and MIDI learn, presets and chains, sends and buses, sidechain, PDC, oversampling.
