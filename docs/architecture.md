# Architecture

What the kit holds, how it is divided, and the rules a change to it keeps. The crates' own
documentation (`cargo doc --workspace --no-deps`) describes each interface; `README.md` lists
the crates.

## One kit, taken at one commit

Each plug-in models its own instrument's circuit. What the plug-ins have in common lives here
once, so that a fix made for one reaches them all. A plug-in takes the crates it needs from
this repository by name, every one at the same commit, and moves that commit forward when it
wants a fix. A fix to shared code is made here, never in a plug-in's copy.

The crates stay small and separate so that each part of a plug-in takes only what it needs: a
plug-in's lab runs ngspice and its plug-in never does, and an editor's state needs neither a
window nor an audio host.

## The parts

| Part | Crates | What it is for |
|---|---|---|
| Reference and measurement | `plugin-kit-spice`, `plugin-kit-analysis`, `plugin-kit-circuit` | ngspice as the offline reference for a transcribed circuit, the measurements a model is compared with it by, and the circuit solved in real time |
| Real time | `plugin-kit-rt`, `plugin-kit-pool`, `plugin-kit-queue`, `plugin-kit-stereo`, `plugin-kit-learn` | Audio-thread scheduling, the voices' workers, lock-free queues, the stereo placement, and MIDI Learn's table |
| Editor machinery | `plugin-kit-pixels`, `plugin-kit-editor-state`, `plugin-kit-materials`, `plugin-kit-skin-pack` | Drawing in parts, the editor's state without a window, the worn skins' materials, and skin packs read as untrusted input |
| Storage | `plugin-kit-library`, `plugin-kit-settings` | The preset library and the computer's settings beside it |
| The application | `plugin-kit-standalone`, `plugin-kit-standalone-ui`, `plugin-kit-agent`, `plugin-kit-update` | A standalone instrument's audio, MIDI and sessions (`docs/standalone.md`), its settings' menus, its local MCP transport, and the update check |
| Tests | `plugin-kit-test` | Allocation accounting, an in-process CLAP host and audio checks for a plug-in's own tests |
| Vendored | `third_party/` | The plug-in framework, the editor's window and pixels, the audio device library and the Audio Unit's wrapper, each with its changes recorded (`THIRD-PARTY-NOTICES.txt`) |

## The editor's machinery and each plug-in's look

The kit holds behaviour, state and machinery. The plug-in supplies artwork, colours, fonts,
measurements, layout, parameter identities and musical meaning.

- No editor crate needs the plug-in framework or a window: a plug-in's adapter translates
  its window's events and its host's actions. Only the crates that draw (the pixels, the
  materials and the skin packs) need tiny-skia.
- State is kept apart from drawing. A menu, a preset browser, a typed value or a stepped drag
  is state the caller draws and hit-tests itself; the kit supplies no lettering and no sizes.
- Storage is kept apart from the framework. The preset library takes a plug-in's codec and
  plain parameter ids; the settings keep keys they do not know.
- A skin pack holds no code and is treated as untrusted input: read within limits, each file
  checked by what it is, and signed packs verified against the keys built into the plug-in.

## Rules a change keeps

- **The audio thread** allocates nothing, locks nothing and waits for nothing. Work that
  must do any of these is handed to a helper thread, and a test counts the allocations.
- **ngspice is a tool, never a dependency.** Nothing in a plug-in links or starts it; tests
  that need it skip without it unless `REQUIRE_NGSPICE` is set.
- **A plug-in's sound does not change by accident.** After moving to a new commit of the kit,
  a plug-in renders every factory preset and compares it sample for sample with before. A
  change that alters samples needs its reason and a measurement.
- **A vendored crate's change is recorded and tested.** Each change is described in that
  crate's `PATCHES.md`, with the test that fails without it, and the kit's CI runs those
  tests.
- **Permissive licences only.** The kit is Apache-2.0, and nothing it takes may carry a
  copyleft licence: the vendored nih-plug has no VST3 wrapper, because upstream's needs
  GPL-3.0 bindings (`third_party/nih-plug/PATCHES.md`, change 25).

## Environment variables

| Variable | Read by | Meaning |
|---|---|---|
| `NGSPICE` | `plugin-kit-spice` | The ngspice binary, when it is not found by itself |
| `REQUIRE_NGSPICE` | `plugin-kit-spice` | A missing or other ngspice fails a test instead of skipping it |
| `NGSPICE_SLOTS_DIR` | `plugin-kit-spice` | Where the machine's run slots are locked (default `~/.cache/ngspice-slots`) |
| `IDLE_FOUNDRY_SHARED` | `plugin-kit-settings`, `plugin-kit-library` | The shared root of presets and settings |
| `PLUGIN_KIT_SEATS_DIR` | `plugin-kit-pool` | Where the processes' shared worker budget is kept |
| `PLUGIN_KIT_WORKER_PRIORITY` | `plugin-kit-pool` | `mmcss` puts Windows workers back in MMCSS, for a measurement |
| `PLUGIN_KIT_CIRCUIT_*` | `plugin-kit-circuit` | Solver traces and studies, for development only (`run.rs`, `live.rs`, `dc.rs`) |
| `<PREFIX>_PUBLIC_RELEASE`, `<PREFIX>_REQUIRE_NOTARIZATION` | `plugin-kit-skin-pack` (build script) | `1` marks a public release's build, which must carry the first-party signing key. `PREFIX` is `IDLEFOUNDRY`, `PLUGIN_KIT`, `CA72`, or any named in `PLUGIN_KIT_RELEASE_PREFIXES` (separated by commas) |
