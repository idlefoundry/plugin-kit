# plugin-kit

The code Idle Foundry's circuit-derived plug-ins share: the [CA-72](https://github.com/idlefoundry/ca-72)
and the plug-ins that follow it. Each plug-in models its own instrument's circuit; what they
have in common, from measuring a render to the patched plug-in framework, lives here once,
so that a fix made for one reaches them all. Licensed under Apache-2.0 (`LICENSE`),
with brand and paid 4K `.ifskin` skin pack terms in `TRADEMARKS.md`.

**Status:** 0.3: the crates below, taken by the plug-ins at one commit. A plug-in moves onto
the kit one piece at a time; until it has, it keeps its own copy of that piece. How the kit
is divided, and what stays with each plug-in, is in `docs/architecture.md`.

## What is here

| Path | What |
|---|---|
| `crates/plugin-kit-analysis` | Measurements of rendered audio for the labs and the tests: loudness (ITU-R BS.1770-4), sample and true peak, a spectrum summary, onsets, a pitch track, A/B comparison of renders |
| `crates/plugin-kit-analysis/src/matching.rs` | Level-matched spectral comparisons, labelled spectrograms and checks on named regions of a recording |
| `crates/plugin-kit-test` | Test-only allocation accounting, in-process CLAP hosting, audio boundary sweeps and partial redraw checks |
| `crates/plugin-kit-standalone-ui` | Audio and MIDI menu choices, asynchronous settings drafts, alerts and error dialog text for standalone editors |
| `crates/plugin-kit-spice` | ngspice 47 as the offline circuit reference: runs netlists in batch mode, reads their rawfiles, fails on anything ngspice reports as an error; on Linux, macOS and Windows; at most four runs on a machine at once, at the lowest priority |
| `crates/plugin-kit-rt` | Real-time threads: promotion to the audio threads' scheduling (macOS time constraint, Linux `SCHED_FIFO`, Windows MMCSS), CPU pinning, a watchdog that demotes a starving thread, a backoff for waits |
| `crates/plugin-kit-pool` | The voices' worker threads: an instance's pool held only while it has voices to share, started and stopped by a helper thread of its own and never on the audio thread; one budget of workers for every process of the user's (seat files), shared evenly by the instances holding them; every voice played whole by one thread, so the samples are the same with any number of workers |
| `crates/plugin-kit-update` | The update check, made when the user asks: the latest release on GitHub through the system's curl (HTTPS only, 20 s, 1 MB, nothing sent but the request), read by the editor each frame with no thread waiting, and the installer for the system opened in the browser, from the repository's releases only |
| `crates/plugin-kit-learn` | MIDI Learn's core: the 16 × 128 table of atomics the audio thread reads, a plug-in's list of learnable parameters, reserved controllers, absolute 7-bit values on an exact channel, jump takeover, one controller a control and one control a controller, the table saved by parameter id with the host's project, the glide of a learned knob |
| `crates/plugin-kit-library` | The TOML preset library under the shared Idle Foundry root: built-in factory sounds with a user overlay, portable names, search, tags and favourites, complete file replacements and a plug-in supplied parameter codec; no window or framework types (`docs/architecture.md`) |
| `crates/plugin-kit-settings` | The computer's `settings.toml` beside its preset library: changes to chosen keys under a file lock, unknown values kept and unreadable files left alone; the shared data root and complete TOML replacements |
| `crates/plugin-kit-pixels` | Damage rectangles clipped and merged, sparse pictures, clipped replacement and source-over, conversion to window pixels within the damage, and phosphor masks blurred and tinted; every picture, colour and measurement supplied by the plug-in |
| `crates/plugin-kit-editor-state` | One frame clock and shared asynchronous still parts; drags by discrete steps; Unicode text carets and typed values; caller-measured menus; a preset browser's search, filters, prompts, scrolling and caller actions; no drawing, library I/O, dependencies or framework types |
| `crates/plugin-kit-materials` | The worn skins' materials: pictures placed and resampled at a scale, a display's glass, a lit button's light on the surface round it and its translucent cap lit from inside, dots filled as one shape, a dot-matrix display's lettering |
| `crates/plugin-kit-stereo` | The stereo and DRIVE's AUTO GAIN: a constant-power pan law, where SCATTER places the voices (EVEN, CENTER) and DOUBLE its pairs, INNER's band on either side, the places' glide and the trims of voices summed; AUTO GAIN's curve measured off the audio thread for each sound, K-weighted, read by the audio thread without a lock and saved with the session |
| `crates/plugin-kit-skin-pack` | Skin packs, every plug-in's looks: a pack's folder or `.ifskin` read as untrusted input within limits, its manifest, licence, provenance and declarations, its PNG, strict-SVG and font files checked, its signature verified offline against Idle Foundry's built-in key, and the shared `Idle Foundry/Skins/` folder (the format is the CA-72's `docs/skin-packs.md`) |
| `crates/plugin-kit-standalone` | Standalone instruments' audio/MIDI settings, safe stream ownership, routing, capture-clock adaptation, recovery and atomic sessions; CPAL 0.15.3 and midir 0.9.1, with a processor/editor adapter supplied by the instrument (`docs/standalone.md`) |
| `crates/plugin-kit-agent` | Agents operate a standalone instrument through MCP: a stdio bridge an agent's client starts, a local socket (owner-only, no TCP) the application opens only when the player allows it, discovery of running instances, and an inbox answered on the window thread; the instrument supplies its name and its tools |
| `crates/plugin-kit-circuit` | A transcribed circuit in real time: an instrument's typed parts and device cards as node equations, the operating point (SPICE's junction limiting, source and gmin stepping), the state space with its exact modal steps and its reduction by balanced truncation, and a stepper that solves each device by ngspice's equations (Gummel-Poon, diode, JFET, MOS level 1, op-amp and other behavioural models) each step; a decimator for a model run at twice the rate |
| `crates/plugin-kit-queue` | Packed atomic event/frame queues with one-attempt operations: no unsafe code, allocation, retry loop or dependency on an audio backend |
| `third_party/nih-plug` | The plug-in framework, at upstream's commit with twenty-five changes, its VST3 wrapper and GPL-3.0 bindings removed (`PATCHES.md`) |
| `third_party/baseview` | The editor's and the standalones' windows, with six changes for Windows, four for macOS and four for Linux (`PATCHES.md`) |
| `third_party/softbuffer` | The editor's pixels, at the 0.4.8 release with two changes for macOS: for hosts that load several plug-ins into one process, and the frame kept and shown in tiles, only where it changed (`PATCHES.md`) |
| `third_party/cpal` | The standalones' audio devices, at the 0.15.3 release with three changes to its CoreAudio backend (`PATCHES.md`) |
| `third_party/clap-wrapper`, `clap`, `AudioUnitSDK` | The Audio Unit, built from a plug-in's CLAP (`clap-wrapper/PATCHES.md`, `VENDORED.md`) |

## Using it

A plug-in takes the crates from this repository at one commit, by name, in its workspace's
`Cargo.toml`:

```toml
[workspace.dependencies]
plugin-kit-analysis = { git = "https://github.com/idlefoundry/plugin-kit", rev = "<commit>" }
plugin-kit-rt = { git = "https://github.com/idlefoundry/plugin-kit", rev = "<commit>" }
plugin-kit-spice = { git = "https://github.com/idlefoundry/plugin-kit", rev = "<commit>" }
nih_plug = { git = "https://github.com/idlefoundry/plugin-kit", rev = "<commit>" }
```

and `baseview`, `plugin-kit-pool`, `plugin-kit-update` and `plugin-kit-learn` the same way in its plug-in crate,
every one at the same commit. softbuffer replaces crates.io's for the whole build:

```toml
[patch.crates-io]
softbuffer = { git = "https://github.com/idlefoundry/plugin-kit", rev = "<commit>" }
```

A dependency's profiles are ignored, so a plug-in sets
`[profile.dev.package.plugin-kit-analysis] opt-level = 3` itself. Its release
archives third-party notices and attributions as required by their licences.

Tests that need ngspice skip without it unless `REQUIRE_NGSPICE` is set; `NGSPICE` names the
binary when it is not found by itself (`crates/plugin-kit-spice`).

## Asking for a GitHub star

The editor can opt in with a `StarConfig` naming the plug-in and its public GitHub
repository. Leave `repository` at its default of `None` to disable the prompt.
Create one prompt per editor, off the audio thread. Skip it if the settings
cannot be read or the open cannot be saved.

```rust
use plugin_kit_settings::Settings;
use plugin_kit_update::star::{StarConfig, StarPrompt, repo_slug};
use std::time::Instant;

fn on_open(settings: Settings, config: StarConfig, now: Instant) -> Option<StarPrompt> {
    repo_slug(config.repository?)?;
    let record = settings.record_open()?;
    let check = settings.clone();
    let prompt = StarPrompt::new(config, record.opens, record.dismissed, now, move || {
        let _ = settings.dismiss_star_prompt();
    });
    Some(prompt.with_dismissal_check(move || check.is_star_prompt_dismissed()))
}
```

Call `record_activity(now)` for pointer, key and wheel input. Before each
`tick(now)`, call `set_blocked` with whether another view like What's New is
open. Closing that view restarts the idle wait. Just before showing, the
example checks for a dismissal saved by another editor.

Draw `scene()` and route Star on GitHub to `press_star(now)`, Dismiss
and Escape to `press_dismiss()`. Dismiss and Escape only close a visible
prompt or thank-you message. Only Star on GitHub starts a command. It asks
the GitHub CLI to star the repository and opens the page in the browser if
that fails. Either button saves the dismissal.

## Changing it

A fix to anything here is made here, never in a plug-in's copy, then each plug-in moves its
`rev` to the new commit and shows that its sound has not changed: every factory preset
rendered sample for sample as before (its `preset_render` test). A change that alters a
plug-in's samples needs its reason and a measurement, in that plug-in's records too.

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace --no-fail-fast`
- the vendored crates' own tests of the kit's changes, as the CI's last steps run them

The vendored crates are not members of this workspace; the plug-ins build and test them
(`plugin-kit-learn` builds nih-plug's core here, without its wrappers' features).

### Ignored X11 tests on Linux

Run these commands from the repository root on Linux. They require `xvfb-run`, `Xvfb`,
`xauth`, and the X11 and Xlib-XCB development libraries.

```sh
xvfb-run -a cargo test --manifest-path third_party/baseview/Cargo.toml \
  --test x11_expose --test x11_key_repeat -- --ignored --test-threads=1
xvfb-run -a -s "-screen 0 1280x1024x24" cargo test \
  --manifest-path third_party/softbuffer/Cargo.toml \
  --no-default-features --features x11,x11-dlopen --test x11_present -- --ignored
```

Each command starts a private X server without a window manager. The baseview tests run
serially because they share the server's keyboard and focus state.

Softbuffer's X11 damage-rectangle unit tests run without a display.

```sh
cargo test --manifest-path third_party/softbuffer/Cargo.toml \
  --no-default-features --features x11,x11-dlopen --lib
```

## Credits and licences

- nih-plug, by Robbert van der Helm (ISC; this copy has no VST3 wrapper, so it takes none of
  the GPL-3.0 VST3 bindings upstream's does).
- baseview, by the RustAudio contributors (MIT or Apache-2.0).
- softbuffer, by the rust-windowing contributors (MIT or Apache-2.0).
- clap-wrapper, by the Free Audio contributors (MIT); the CLAP headers (MIT); Apple's
  AudioUnitSDK (Apache-2.0).
- CPAL, by the RustAudio contributors (Apache-2.0); midir, by its contributors (MIT);
  crossbeam-channel (MIT or Apache-2.0); tempfile (MIT or Apache-2.0).

Each keeps its licence in its folder, and `THIRD-PARTY-NOTICES.txt` lists them with their
upstream sources and the changes made here. Everything else here is licensed under
`Apache-2.0` (`LICENSE`), Copyright © 2026 Idle Foundry Ltd.
See `TRADEMARKS.md` for trademark and paid 4K `.ifskin` skin pack terms.
