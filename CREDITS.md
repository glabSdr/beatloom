# Credits

## Sounds
Beatloom ships **no** audio files. Every built-in sound (kick, snare, clap, hats, tom, bass,
keys, pad, metronome) is generated procedurally at runtime by `crates/core/src/synth.rs`. The
test suites generate their own test tones.

## UI components
The Button, Badge, Card, Dialog, Input, Label, Select, Slider and Switch components in
`crates/app/src/ui/` are adapted from the **rust-ui** registry (https://rust-ui.com,
https://github.com/rust-ui/ui), which is MIT licensed (compatible with Beatloom's GPL-3.0). We modified them: `tw_merge` is replaced
by a local `cn()` helper, and the Switch is a controlled component. The theme token names
follow the shadcn/ui convention that rust-ui uses.

## Libraries
dioxus, cpal, hound, symphonia, serde, serde_json and ureq, each under its own license
(MIT and/or Apache-2.0, plus MPL-2.0 for symphonia). Tailwind CSS (MIT) is used at build time only.

## Workflow inspiration
The workflow concepts (channel rack, step sequencer, piano roll, playlist, browser) were
researched from Image-Line's public FL Studio online manual (see `docs/research.md`). We used
no code, assets, names or graphics from FL Studio.
