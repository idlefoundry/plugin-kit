# Decisions

The decisions behind the kit, in the order they were made. "The owner" is the person who
commissions the work; an agent decision is one the owner has not separately approved. Records
are numbered K1, K2 and so on, apart from each plug-in's own R records.

## K1. One kit for what the plug-ins share

**Owner decision, 2026-10-06.** Shown that the CA-72, the CA-74 and the MC-79 each carried
their own copies of the same code, near-identical in three crates and diverging in the rest,
and that a fix made in one reached the others only when someone copied it, the owner decided
that the shared code becomes one crate. They agreed the plan: a public repository under
GPL-3.0-or-later, `idlefoundry/plugin-kit` (a working name), taken by each plug-in at a
commit; the pieces moved in order, starting with the analysis, the ngspice runner, the
real-time threads and one patched copy of the plug-in framework and the editor's windows;
the CA-74 and the MC-79 moved first, on branches merged on the owner's word, and the CA-72
last, in a release of its own.

**Agent decisions, 2026-10-06** (not separately approved):

- **The crates keep their split and take the kit's name:** `plugin-kit-analysis`,
  `plugin-kit-spice`, `plugin-kit-rt`, so that a plug-in's lab, which runs ngspice, and its
  plug-in, which never does, take only what each needs.
- **Analysis:** the three copies were the same but for their doc comments; this is the
  CA-72's.
- **ngspice:** the three copies differed in their environment variables and in one rule. The
  variables are now `NGSPICE` (the binary) and `REQUIRE_NGSPICE` (a missing or other ngspice
  fails a test), in place of `CA72_`, `CA74_` and `MC79_NGSPICE` and their `_REQUIRE_`
  forms, so that one setting on the reference machine and in CI serves every plug-in. The
  rule kept is the stricter: a test runs only on ngspice 47, the version the references were
  made with (the CA-72's and the CA-74's; the MC-79's copy ran on any version).
- **Real-time threads:** the CA-72's, with the CA-74's `Backoff` (spin, yield, then sleep;
  on Windows it yields, since a sleep there lasts a timer tick) and the MC-79's `demote` on
  macOS, which sets the standard policy where the others did nothing (the MC-79's R13). The
  watchdog's and canary's threads are named `plugin-kit-rt-watchdog` and
  `plugin-kit-rt-canary`. A plug-in that takes this moves from the others' behaviour only in
  that demote.
- **nih-plug:** a three-way merge of the copies on their common base, the CA-74's (changes
  1 to 8): the CA-72's 9 to 11 (null channels, a parameter set from the audio thread, a test
  context) and the MC-79's two for the shared background thread, numbered 12 and 13 here. The
  code merged without a conflict; `PATCHES.md` lists all thirteen.
- **baseview, clap-wrapper, the CLAP headers and the AudioUnitSDK:** the CA-72's copies as
  they are, with their records. baseview's three changes need the editor's part to take
  effect: drawing its frame again on `WindowEvent::Damaged`, and `Window::set_wants_keys`
  while it holds the keyboard.
- **A plug-in takes the kit by git dependency at a commit,** not as a submodule: Cargo finds
  each crate by name in the repository, the commit is in the plug-in's `Cargo.lock`, and the
  release's source archive (the CA-72's `scripts/git-sources.sh`) carries it for the GPL.

**Evidence (the Mac, 2026-10-06):** rustc 1.97.1; `cargo fmt --all -- --check`, `cargo clippy
--workspace --all-targets -- -D warnings` and `cargo test --workspace` pass (14 tests; the
ngspice tests skip, ngspice not being installed there).

**Evidence (GitHub CI, 2026-10-07 UTC, `dbd0545`):** fmt, clippy and the tests green on macOS 15,
Windows 2025 and Ubuntu 22.04; on Linux with ngspice 47 built from its checked source and
`REQUIRE_NGSPICE=1`, so the runner's tests ran rather than skipped.

**Evidence (the plug-ins on `dbd0545`, 2026-10-06):** the CA-74 (its R11) and the MC-79 (its
R14), switched on their `plugin-kit` branches, rendered every factory preset the same to the bit
as their `main` (26 and 20 presets, `preset_render`), and passed fmt, clippy (with and without
`--all-features`) and their tests on the Mac, on the Linux reference machine with
`REQUIRE_NGSPICE=1`, and on Windows with MSVC, where each plug-in's DLL imports only the
system's libraries (the C runtime linked in).

## K2. One ngspice runner for every lab, the TR-808's improvements in it

**Owner decision, 2026-10-06.** Told that the TR-808's copy of the runner had become the best of
the four (it runs ngspice on Windows and keeps the shared machine's rules in its own code), the
owner agreed that its improvements come into the kit, that the TR-808 then takes the kit's
runner in place of its copy, and that the other plug-ins gain them by moving to the new commit.

**Agent decisions, 2026-10-06** (not separately approved):
- **From the TR-808's runner** (its decisions D3 and D32), into `plugin-kit-spice`: on
  Windows, the official package's console build (`C:\Spice64\bin\ngspice_con.exe`, which
  opens no window); every run at the lowest priority (`nice -n 19`; on Windows below normal,
  without a console window); every run holding `~/.cache/daw-timing.lock` shared, so that a
  timing run holding it exclusively keeps simulations from starting; and every run taking one of
  four slots, the owner's rule of at most four ngspice processes on a machine.
- **One slot directory for every lab,** `~/.cache/ngspice-slots` (or `NGSPICE_SLOTS_DIR`), in
  place of the TR-808's `~/.cache/808-ngspice-slots`, so the four are the machine's and not one
  project's. `Slot::try_acquire_in` takes a slot without waiting, for the test that four can be
  held and a fifth cannot.
- **Kept from the kit:** the variables `NGSPICE` and `REQUIRE_NGSPICE` (the TR-808's were
  `TR808_NGSPICE`, `TR808_REQUIRE_NGSPICE` and `TR808_SLOTS_DIR`), and `for_test`'s rule that a
  test runs only on ngspice 47 (the TR-808's ran on any version).
- **0.2.0:** a plug-in moving to it sees its lab's runs capped and lowered, and on Windows finds
  ngspice where the TR-808's package put it; nothing a run computes changes.

**Evidence (2026-10-06):** CI at `15e79be` green on macOS 15, Windows 2025 and Ubuntu 22.04 (the
slots' test allows a moment: macOS 15 frees a slot let go a little later than the others). The
CA-74 and the MC-79 on it: clippy clean and their tests green on the Mac, on the Linux reference
machine with `REQUIRE_NGSPICE=1`, and on the Windows machine, where the runner now finds
`C:\Spice64\bin\ngspice_con.exe` and their ngspice tests ran for the first time (139 and 194
passed, none skipped). The TR-808 on it: 14 tests green, and five hits made again with the kit's
runner the same to the bit as its reference (its D36).

## K3. The update check, MIDI Learn and softbuffer's fix, from the CA-72

**The owner's plan, 2026-10-06** (K1): the update check and MIDI Learn's core come into the kit
after the worker pool and the presets' library. The CA-74's release lead asked for these two
first, with the CA-72's fix to softbuffer, so that the CA-74 reaches the CA-72's features before
its release; the CA-72's code (its 0.1.3, `07a7dfb`, and its softbuffer fix, made on the Mac and
not yet committed there) is the spec, ported rather than redesigned.

**Agent decisions, 2026-10-06** (not separately approved):
- **`plugin-kit-update`, the CA-72's `update.rs` (its R27) given the plug-in.** A plug-in names
  itself with an `App`: its name as its release assets begin, its version, its repository. The
  releases' page, the API's address for the latest release and curl's user agent
  (`<NAME>/<version>`) come from it, as do the installers' names, the contract
  `<NAME>-<version>-macOS.pkg`, `-Windows-setup.exe` and `-Linux-x86_64.tar.gz`. Everything
  else is the CA-72's: the system's curl (`/usr/bin/curl` on macOS, `System32\curl.exe` on
  Windows, the one on the path elsewhere), HTTPS only, redirects too, 20 s, 1 MB, nothing sent
  but the request; curl writing a file made afresh that the editor polls each frame
  (`Update::tick`), no thread waiting, past 30 s a failure, curl killed and the file removed
  when the check is dropped; versions as three numbers; DOWNLOAD opening only addresses under
  the repository's releases, in the browser, never running anything; the scenes' texts.
- **What differs from the CA-72's file:** the drawer's scene is the kit's `Scene` and `Tone`,
  which the plug-in draws (its panel is its own); `Update::every_scene` lists every scene, a
  long version's among them, for a plug-in's test that each fits its drawer (the CA-72 tested
  its own scenes against its panel); the stand-ins for curl and the browser (`fake`) are public,
  for a plug-in's editor tests; Windows' shell is reached through `windows-sys`, which the kit
  already takes, in place of `winapi` (the same `ShellExecuteW`); the answer's file is named
  after the plug-in (`ca74-latest-release-…`).
- **Its tests are the CA-72's**, on a plug-in of the tests' own (`KIT-TEST`), the versions
  relative to `CARGO_PKG_VERSION` (the kit's), never written out; the three run by hand ask the
  CA-72's public releases as if from a version 0.0.1.
- **`plugin-kit-learn`, the CA-72's `learn.rs` (its R34) given the plug-in's list.** A
  `MidiMap<N>` holds a plug-in's `N` learnable parameters (at most 255): the 16 × 128 table of
  atomics the audio thread only loads, the arming taken with a compare-and-swap, every change
  made off the audio thread under a lock it never takes; reserved controllers refused with the
  reason; absolute 7-bit values on an exact channel; jump takeover; one controller a control and
  one control a controller; the table as versioned JSON by stable parameter id, read leniently.
  The plug-in lists its parameters (`knob`, `stepped`, `switch`) and says which parameter each
  is (`LearnTargets`, in place of the CA-72's `target` and `knob_param` functions); `check`
  holds the two together, as the CA-72's first test did.
- **What every plug-in would otherwise repeat around nih-plug:** `control_change` is the
  CA-72's `Ca72::midi` and `Ca72::learned` without the plug-in's own MIDI (a learnable
  controller to the table, an assigned one setting its parameter through the host with
  `ProcessContext::set_parameter_normalized`, the kit's nih-plug change 10, a knob gliding; a
  reserved one left to the plug-in); `Dezip<N>` glides learned knobs over 10 ms, set every 32
  samples; `filter_state` gives a state without a table an empty one.
- **The table in the state:** nih-plug's persistent field holds a `Persisted`, written by the
  instance with its keys in the CA-72's order (`version`, `assignments`; `param`, `channel`,
  `cc`), read as any JSON and checked against the list as it loads. The CA-72's own type could
  not serve: its JSON needs the plug-in's list, which serde cannot be given, and a
  `serde_json::Value` would order its keys by whether a plug-in builds serde_json with
  `preserve_order` (the CA-74 does).
- **The kit's nih-plug as a path dependency** of `plugin-kit-learn`, its default features off:
  a plug-in taking both from the kit at one commit has one nih-plug. So the kit's CI now builds
  nih-plug's core.
- **softbuffer 0.4.8, vendored and patched** (`third_party/softbuffer/PATCHES.md`), the copy
  committed unchanged first and the change after it: each copy registers its observer class
  under a name of its own at run time, so that a second plug-in's editor in one process (Bitwig
  Studio on macOS) is not blank. A plug-in takes it through `[patch.crates-io]`, by git at the
  kit's commit. The CA-72 found and made the fix; its test (`softbuffer_copies`, macOS only)
  stays in the plug-ins, which build softbuffer with their features.
- **0.3.0.** A plug-in that moves to it and takes none of the new crates sees nothing change.

**Evidence (the Linux reference machine, 2026-10-06, rustc 1.97.1):** `cargo fmt --all --
--check`; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test
--workspace`: `plugin-kit-update` 11 passed (3 ignored, run by hand), `plugin-kit-learn` 15
and its allocation test passed. The allocation test seen to fail (1,527 allocations) with a
`Vec` made in `learned`.

**Evidence (GitHub CI, 2026-10-07 UTC, `f217c14`):** fmt, clippy and the tests green on macOS 15,
Windows 2025 and Ubuntu 22.04 (on Linux with ngspice 47 and `REQUIRE_NGSPICE=1`):
`plugin-kit-learn`'s 15 tests and its allocation test, and `plugin-kit-update`'s 11, ran on each.

**Evidence (the CA-74 on `f217c14`, its branch `learn-update`, 2026-10-06):** every kit crate at
this commit, softbuffer through `[patch.crates-io]`, and the update check and MIDI Learn wired
into its plug-in (its R-UPDATE, R-LEARN, R-SOFTBUFFER): every one of its 26 factory presets
rendered the same to the bit as its `main` (`preset_render`); on the Linux reference machine,
with `REQUIRE_NGSPICE=1`, fmt, clippy with and without `--all-features` and its tests (179
passed, 0 failed) clean; its allocation test, through its own `process`, seen to fail with an
allocation in its MIDI path and passing without. On the Mac (Apple silicon, macOS 27.0) its
`softbuffer_copies` test passed with this softbuffer, which compiles this backend's change for
the first time from the kit, and panicked with crates.io's 0.4.8 ("could not create new class
"SoftbufferObserver", perhaps a class with that name already exists?").

## K4. An edit in the editor survives a host that reads it back, as Cubase does

**The owner's decision, 2026-10-07** (the CA-72's R36): users reported that the CA-72's buttons
did nothing in Cubase 15 on Windows 11. The fault was in the VST3 wrapper of the nih-plug the
plug-ins share; the owner had it fixed in the CA-72's own copy for its 0.1.4, and "the same
change in `plugin-kit` for the CA-74 and the MC-79".

**What was wrong**, as the CA-72's R36 has it: while the host processes audio, the wrapper did
not set a value the editor changed, but left it for the host to send back to the processor at
the next process call, and the controller reported the value from before the edit until then.
Within `endEdit()`, Cubase 15 reads the controller's value and sends that to the processor,
after the edit, so a click on a switch or a button set nothing, and a quick drag could end one
move short. The CA-74's and the MC-79's switches and buttons would have done nothing in Cubase
alike: their editors set parameters through the same wrapper.

**Agent decisions, 2026-10-07** (not separately approved):
- **The CA-72's change as it is**, its change 12, here change 14 (`PATCHES.md`): the edit is
  held, the latest for each parameter; the controller reports it; the next process call sets it
  at its start, before the host's own changes at its first sample; `setProcessing(false)` sets
  it if no call will. The kit's `src/wrapper/vst3/inner.rs` and `context.rs` were the CA-72's to
  the byte, and its `wrapper.rs` differs only by changes 12 and 13, which this does not touch.
- **The test in `plugin-kit-learn`,** the kit's one crate on nih-plug:
  `tests/vst3_host.rs`, the CA-72's, with nih-plug's VST3 wrapper switched on for the crate's
  tests alone (a dev-dependency), which brings `vst3-sys` into the kit's `Cargo.lock`.
- **0.3.1:** a fix. A plug-in takes it by moving its `rev` to this commit; until it does, its
  VST3 has the fault. Moving the CA-74's and the MC-79's (their `plugin-kit` branches) is their
  next step, with their factory presets checked bit-identical as before.

**Evidence (the Windows machine, 2026-10-07):** see the CA-72's R36 for Cubase. Here, on this
change: `cargo test -p plugin-kit-learn --test vst3_host`, 6 passed; with the wrapper restored,
4 failed.

## K5. The worn skins' materials, from the CA-74

**The owner, 2026-10-09:** asked, for the CA-72's realistic look, whether the CA-74's materials
code (its glow, glowing caps and dot lettering) should move into plugin-kit rather than be
copied: "plugin-kit".

**Agent decisions, 2026-10-09** (not separately approved):
- **`plugin-kit-materials`**, from the CA-74's `materials.rs` (its R36 to R38, R40): pictures
  placed and resampled at a scale (`place`, `sprite`, `resample`, `widened`), a display's glass
  (`glass`), a lit button's light on the surface round it (`Glow`), the translucent cap lit
  from inside made from an opaque cap's picture (`lighting`), its sheen as SVG (`lit_caps`),
  dots filled as one shape (`discs`, `fill`), a star's path, a rounded rectangle's path, and a
  dot-matrix display's lettering, five dots by seven with descenders (`font`). It depends only on
  resvg (0.45, the plug-ins'), for its tiny-skia.
- **The plug-in's own stays with it:** its pictures (the opaque cap, the glass), its colours
  and its SVG documents (`svg_over` in the CA-74). The colours a material takes are arguments:
  a lit button's light (`Underlight`; the CA-74's red, `RED_LIGHT`) and a translucent cap's
  (`Tint`, its lit and unlit colour of its glow and shade; the CA-74's red, `RED`, the same
  arithmetic as before).

**Evidence (the Linux reference machine, 2026-10-09):** the CA-74 on it (its branch
`kit-materials` from `release-0.1`, the crate by path while this is on its branch): its strip
(SCATTER and DOUBLE in use), its drop-down (twice) and its whole window with and without it
drawn the same to the bit as before; its panel's and plug-in's tests (213) pass; rustfmt;
clippy with `-D warnings`. This crate: rustfmt, clippy, its tests.

## K6. The stereo and AUTO GAIN, from the CA-74

**The owner, 2026-10-09**, of the CA-74's stereo copied into the CA-72: "are we going to move
the stereo effects to the plugin kit as well? seems like a common thing we would use"; told
the general parts would move, after the materials (K5), and on 2026-10-10: "Do 1 & 2" (K5
published, and this).

**Agent decisions, 2026-10-10** (not separately approved):
- **`plugin-kit-stereo`**, from the CA-74's stereo (its R25, R27 to R30, R41) as the CA-72 took
  it (its R-STEREO), moved without a change to its arithmetic:
  - `place`: the pan law (`pan_gains`, constant power, both sides whole at the centre),
    SCATTER's placement of a voice among VOICES at full SPREAD (`Placement`: EVEN, EDGES,
    CENTER) and DOUBLE's pair (`Placement::pair`, `pair_gains`), a voice's gains by SPREAD
    (`voice_gains`), the glide a voice's place follows its controls with (`GLIDE`,
    `glide_share`), DOUBLE's detune and trim, UNISON's trim.
  - `auto_gain`: DRIVE's correction at its steps (`Curve`, drawn straight between them), as a
    session saves it (`Saved`, `{"sound": .., "db": [..]}`), shared by the editor, the helper
    thread, the audio thread (read without a lock) and the host (`Calibration`), measured a
    render at a time (`Job`), K-weighted (`KWeighted`).
- **The instrument's own stays with it:** its voices, which measure a sound (the `Measure`
  trait: made for a sound at a rate, a sound's K-weighted energy at a DRIVE), what makes a
  sound and its key (passed to `Calibration::ask`), the number of steps (`N`), DRIVE's top and
  the average curve of its presets, and the session's field (nih-plug's `PersistentField`, on
  the plug-in's own wrapper: this crate takes no nih-plug, so a plug-in with its own, as the
  CA-72 has, can take it).

**Evidence (the Linux reference machine, 2026-10-10):** the CA-72 on it (its branch
`realistic-look`): every factory preset rendered with POLY's ten voices (`preset_render`) and
every factory preset's AUTO GAIN curve, measured at 48 kHz, the same to the bit as before;
three presets each with DOUBLE, UNISON and each placement forced on (eighteen renders) the same
to the bit as at the commit before; the session's field saved as the same text; its tests pass
(the placement's and the curve's moved here). This crate: its tests (14), rustfmt, clippy with
`-D warnings`. Not yet: the CA-74 on it.


## K7. INNER: the inner edge of each side's band

**The owner, 2026-10-10:** "right now, we have a way to control the outer edges, which is
width ... Imagine we're just dealing with the left-hand side of the stereo spectrum. You have
your far left-hand edge ... and then you have your right-hand edge, which is currently our
center. Width would bring things in from the left-hand edge, but we would have no control to
bring things in from the right-hand edge, from the center." Asked two questions, with a
recommendation for each, the owner chose the name: "Go with 'inner' and yes, this should affect
the CA-74 as well", taking the recommendations for the rest (below).

**Agent decisions, 2026-10-10**, as recommended to the owner:
- **INNER is a share of SPREAD (WIDTH), 0 to 100 %, not a place of its own.** Each side's voices
  sit in a band from INNER's share of SPREAD's way out to SPREAD's edge, each as far across it
  as its placement puts it at full SPREAD (`band`: `inner + (1 - inner) * out`). So both
  controls always do something, they never cross, and SPREAD still scales the whole picture
  as it did; at INNER 100 % every voice sits at SPREAD's edge, and at SPREAD 0 both sides are
  whole, whatever INNER.
- **A voice placed in the centre takes the side its turn falls on** (`Placement::side`), as
  EVEN takes them, the left first: EVEN's last voice of an odd number and CENTER's first. So
  INNER clears the centre of every voice; the voice moves only as far as INNER takes it, so
  there is no jump as INNER leaves 0.
- **DOUBLE's pairs keep to the band too** (`pair_gains`), still mirrored about the centre: a
  pair placed in the centre opens to INNER's share either side.
- **`voice_gains` and `pair_gains` take `inner` after `spread`.** INNER at 0 gives every voice
  and every pair the gains it got before, to the bit (`band(0, out)` is `out`), so a plug-in
  with INNER at 0 renders as before. **`voice_at` and `pair_at`** give where those gains put a
  voice or a pair, -1 to 1, so a plug-in's display of the field draws its voices where they are
  heard (the CA-74's and the CA-72's strips placed them by `place` times SPREAD themselves).

**Evidence (the Linux reference machine, 2026-10-10):** this crate's tests (19: INNER at 0 to
the bit for every placement, VOICES 1 to 12 and SPREAD 0 to 1; every voice within its side's
band and in its order; the centre's voice to its turn's side; the pairs; a display's places
where the gains put them), rustfmt, clippy with
`-D warnings`.

### EDGES dropped (2026-10-10)

**The owner, 2026-10-10**, in order: "I don't really see any difference between edge and even,
because edge is now just even with the inner controls on maximum, is it not?"; told it is close
but not identical at 8 to 10 voices: "if there is cases where it yields different behavior,
then maybe we can just leave it. Just make sure that that's true"; then "Do you think those
differences will be practically audible? I'm changing my mind again…"; "Drop it."; asked for
the renders first ("Actually render first"), listened, then: "k, I think we should remove
edges".

**Agent decisions, 2026-10-10:**
- **EDGES removed, because INNER covers it.** With VOICES 2 to 7, EVEN with the right INNER puts
  every voice where EDGES did (INNER 90 % at 3 voices down to 70 % at 7). With DOUBLE, EDGES
  (every pair at the edge) is any placement at INNER 100 %, to the bit (`band(1, out)` is 1).
  With VOICES 8 to 10 and no DOUBLE, EDGES filled strictly outside-in while EVEN puts its second
  pair halfway in, so no setting matches exactly; the closest EVEN is off by at most about 8 %
  of the way out (WIDTH 95 %, INNER 68 % at 10 voices), which the A/B renders showed is not
  heard in playing. CENTER never matched (its second voice goes left). The table's length,
  which was also the most voices placed apart, is now `MOST` (10).
- **`ALONE` (1) for a lone voice's pair** (POLY and UNISON off): all the way out at full SPREAD,
  whatever the placement and whatever INNER (`band(inner, 1)` is 1), since it has no place among
  others (the CA-74's R41). The plug-ins got that by passing EDGES for a lone voice; they pass
  `ALONE` to `pair_at` and `pair_gains` instead.
- **Two placements, EVEN (index 0) and CENTER (1)**; any other index is EVEN. The index is only
  how a voices' mix carries the placement to the worker threads; each plug-in maps its own
  parameter's index. `Placement::pair` is the voice's own place, as far out, for both.
- **The CA-74's more thorough pairs test moved here**
  (`double_pairs_are_as_far_out_as_their_voices_places`, without its EDGES loop), as its agent
  asked "next time the kit is open". Nothing in EVEN's or CENTER's places, `side`, `band`,
  `voice_at`, `pair_at`, `voice_gains`, `pair_gains` or `pan_gains` changed its arithmetic.

**Evidence (the Linux reference machine, 2026-10-10):** this crate's tests (20: every pair at
the edge is INNER at 100 % to the bit, for both placements, VOICES 2 to 10, every voice and
four SPREADs; a lone voice's pair at SPREAD's edge whatever INNER; each pair as far out as its
voice's place; the rest as before), rustfmt, clippy with `-D warnings`, and the workspace
checks without `Edges`. The A/B renders from the CA-72 (`ca72-edges-ab`): POLY and UNISON with
EDGES against EVEN with INNER 55 % measured the same stereo width (side over mid within
0.05 dB, the left-right correlation within 0.006); a single note, the worst case, differed by
about 2 dB of left-right balance on notes already 12 to 17 dB to one side, where plain EVEN,
the reference, differed by 6 to 8 dB.

## K8. The CA-72's two macOS fixes; the settings key's gear; DOUBLE_CENTS gone

**The owner, 2026-10-11**, of the CA-72's two macOS fixes, which the CA-74 takes from the kit
(its baseview and clap-wrapper are the kit's `third_party/`): "Fix them"; and of the gear both
plug-ins now draw, and the stereo constant the CA-74 stopped using: "Yup, tidy this up."

**Agent decisions, 2026-10-11** (not separately approved), on branch `mac-fixes` from the
`editor` branch's f22e2a5 (the CA-74's pin), so the `editor` branch's own work is untouched:
- **baseview change 4** (the CA-72's a0f06eb): on macOS each press and release reports the
  event's own position first, so the first click into a floating window Bitwig Studio sent no
  mouseMoved to lands where it is. **clap-wrapper change 5** (the CA-72's 8030fcd, its R-MAC):
  the AUv2 wrapper answers a plug-in's request to flush at the next idle while no block is
  rendered, so an editor's change takes in GarageBand while its transport is stopped. Both
  applied unchanged: the kit's vendored copies were the CA-72's, byte for byte, before them;
  their `PATCHES.md` entries came with them.
- **`gear_path`** in `plugin-kit-materials`, beside `star_path`: the settings key's mark, the
  CA-74's proportions (its R-SETTINGS); the CA-72's (its R-SKIN) is the same shape within a
  hair and can take this one at its next pin (`a_gear_has_eight_teeth_and_an_open_hub`).
- **`place::DOUBLE_CENTS` removed** from `plugin-kit-stereo`: it was the CA-74's 20 cents (its
  R28); the CA-74 now carries 100 as the CA-72 does (its R-DETUNE), and nothing in the kit or
  the plug-ins read it.

**Evidence (the Linux reference machine, 2026-10-11):** the kit's tests and Clippy with
warnings denied pass. The macOS fixes are the CA-72's, tried there in Bitwig and GarageBand;
the CA-74's build on this branch is tried on the Mac.

## K9. The CA-72's last editor fixes: softbuffer's tiles on macOS, baseview's press on Windows

**The owner, 2026-10-11,** of what the kit still lacked once the CA-72 was published (its
records R44 to R60): "get codex agents to do this"; then "merge anything into main that should
be merged. Just don't push anything public", and, for the workers, "You can run that launch
script".

**Agent decisions, 2026-10-11** (the CA-72's lead; two Codex workers, each reviewed), on branches
from `mac-fixes` (5cf2b39), merged after it (K8), in the order agreed with the CA-74's lead:
- **softbuffer change 2** (the CA-72's R59 and R60; `third_party/softbuffer/PATCHES.md`). On
  macOS the buffer is kept from frame to frame (`age` 1 once presented, as on Windows and X11)
  and shown through tiles of 256 pixels. A present gives new images only to the tiles its damage
  touches. The layer is flipped only where the layers above it leave the coordinates running up
  (`top_down`); without that, a flipped view (baseview's, so every editor's) showed the tiles
  in rows bottom to top. The code is the CA-72's, comments aside. An editor that presents only
  what changed (the CA-72's R58) now does so on macOS too; one that presents the whole frame is
  shown as before. A plug-in taking it should check the editor in a Mac host, settled against a
  whole repaint.
- **baseview change 5** (the CA-72's R60; `third_party/baseview/PATCHES.md`). On Windows a
  button's message gives the handler a `CursorMoved` at its own place before the press or
  release, as change 4 does on macOS, so a click with no move before it (Cubase 15) lands where
  it is. The worker's independent review found that the count of held buttons was read before
  that call and written after it, so a press or release let through by a modal loop run from the
  handler would be lost. It is now read after the call, in the kit and in the CA-72 alike, so the
  two copies stay the same.
- The tests stay in the plug-ins (K3): each change is proved with the CA-72's own tests, in an
  export of its main with the kit's copy put over its own.

**Evidence (2026-10-11):**
- **The Mac** (macOS 27.0, Rust 1.97.1, over SSH, nothing on its screen). The CA-72's
  `softbuffer_copies` passes with the kit's softbuffer, in a view of AppKit's own and in a
  flipped one. Without `top_down` it fails in the flipped view (180000 pixels wrong). With
  every tile given a new image, it fails at the one-pixel change. Restored, it passes again.
  Clippy over the CA-72's workspace with every feature and `-D warnings` passes. A present of
  the whole window took 1.43 ms, a usual frame's 0.10 ms.
- **Windows** (MSVC 1.97.1). The CA-72's seven window tests (`windows_window_tests`) pass in the
  desktop session with the kit's baseview, the counter's read moved included. Its
  `a_press_with_no_move_before_it_lands_where_it_is` fails with the kit's previous `window.rs`
  ("POLY's tab not chosen") and passes once it is restored. Clippy over the CA-72's workspace
  with every feature and `-D warnings` passes, and the kit's copy of baseview is the CA-72's,
  file for file.
- **Linux:** the kit's fmt, Clippy with warnings denied and tests (71 passed) pass on each
  branch.

## K10. On Windows, a held Escape reaches the editor before the host takes it (baseview change 6)

**The owner, 2026-10-11:** a host test of the CA-74 on Windows found that in REAPER 7.82, CLAP,
Escape closed the plug-in's window with a menu open or a value being typed (as VST3 it closed the
menu); asked, the owner had the fault fixed by a Codex worker ("preferably send codex agents to
fix them").

**Decisions, 2026-10-11** (the worker's, reviewed by the CA-74's lead; not separately approved):
- **The cause:** REAPER takes Escape from the queue for a CLAP's window before it asks the window
  `WM_GETDLGCODE` or dispatches the key, so change 3's answer (`DLGC_WANTALLKEYS` while the
  editor holds the keyboard) never comes into it. A trace of the window procedure showed neither
  the key nor the question before REAPER closed its window.
- **The fix:** each GUI thread with a parented baseview window installs a `WH_GETMESSAGE` hook
  (`third_party/baseview/src/win/escape.rs`). It acts only on a removed `WM_KEYDOWN` for Escape
  to a registered window that has the focus and holds the keyboard (`set_wants_keys`): it empties
  the queued message and sends the key to that window instead. Every other key, a peek, an
  unfocused window and an idle Escape keep their path, so REAPER's shortcuts work as before.
  The hook goes with the thread's last window; destruction inside the handler and after the
  thread's teardown are safe. Surge's REAPER fix uses a message hook too; no code was copied.
- **Numbered 6:** change 5 is the CA-72's press fix (K9). Both are Windows-only; macOS and Linux
  are unchanged. The README's baseview row counts five changes for Windows and one for macOS.

**Evidence (2026-10-11):** three native Windows tests in `src/win/window.rs` (retrieval, peeking,
focus, idle Escape, Space, two editors, destruction inside the handler and after the thread's
teardown): the two retrieval tests fail with the hook's registration disabled; all three pass,
on Windows with MSVC, after the rebase onto K9. Clippy with warnings denied passes for
`x86_64-pc-windows-gnu`, with and without all features; the kit's own checks pass (71 tests).
In REAPER 7.82 (CLAP and VST3) and Cubase 15 (VST3), the CA-74's renamed build closed QUALITY's
and the settings menus and cancelled a readout's typing with Escape, its window kept, Enter and
Backspace working; idle Escape and Space matched the VST3. The CA-72 has the same path and takes
this as its own baseview change 6.

## K-STANDALONE. Shared standalone audio, MIDI and sessions

**The owner, 2026-10-13:** asked for a researched standalone specification and each
task implemented, with the onscreen keyboard replacing the voices/stereo/output
area and a button on the preview/settings rail switching views. The CA-72's frozen
`docs/standalone-spec.md` records the scope and acceptance criteria.

**Decision:** put host services in `plugin-kit-standalone`, with an instrument/NIH
adapter owning parameters and the editor. Keep CPAL 0.15.3 and midir 0.9.1 rather
than raising the macOS floor. Native-default audio backends are the first support
tier; ASIO/native PipeWire/production JACK routing remain separate integrations.
The output callback owns the processor Box; destroying the stream returns it to
the control thread. MIDI/input queues are preallocated and multi-producer safe;
an overflow requests an emergency release. No callback acquires a mutex or does
file/UI work. Channel routing, capture-clock adaptation, recovery, startup
readiness, transactional apply and atomic sessions live in the same crate.

The first implementation conservatively rejected separate input/output devices.
Windows enumerates capture/render endpoints separately, so that would prevent
its external input. The final implementation uses a bounded adaptive capture
reservoir with linear interpolation and permits common-rate independent endpoints.
Input denial keeps output-only playback available with a visible warning.

**Evidence:** 19 deterministic tests pass on Linux, including zero counted
callback allocations with variable frame counts and MIDI traffic, and 60-second
independent-clock simulations at ±500 ppm, 48 kHz and 128/256 frames without
capture over/underflow after priming. Strict Clippy and formatting pass. No physical
audio/MIDI devices were opened. See `docs/standalone.md` for exact checks and
support limits: CPAL's lack of stable OS identifiers, preserved malformed
sessions, input adaptation quality/latency needing hardware verification, and
bounded caller shutdown with OS-driver operations that cannot be forcibly
terminated. Hardware and cross-OS acceptance remain unverified here.

**Independent review corrections, 2026-10-13:** the first source router conflated
channels and reported the final releaser's identity, and its controller clear
could erase another device's ownership. Merge devices only within channel/pitch,
retain the first emitted source, and give processors an explicit `Channel`/`Global`
controller policy. CA-72 chooses Global to preserve its existing omni behavior;
generic source/channel releases do not hard-mute an instrument's release tails.
Lost MIDI devices have independent generation invalidation and bounded releases;
surviving MIDI connections remain open.

The final save's result now reaches `shutdown()`. A fingerprinted bad-file guard
permits saving after the original is moved aside, while protecting a replacement
file. A cross-platform file lock refuses a second instance using the same state
directory. Saves coalesce. Sample-format choice checks the same buffer range as
negotiation. Capture starts after output construction; bounded startup/overflow
purging discards stale input before recent capture is played.

Crossbeam's packed-queue predecessor could retry when a producer was preempted
before publication. The shared `plugin-kit-queue` now uses atomic u64 slots,
one-attempt producer/consumer claims and publication only after the complete
payload is stored. It contains no unsafe code or retry loop. Failed MIDI claims
request an emergency release; source generations prevent a paused producer's
event from restarting a note afterward. There are 28 standalone tests and two
queue tests, including these reproductions; strict Clippy and formatting pass.
The separate CPAL CoreAudio retention/capability fixes are owned by the lead and
must be integrated before claiming verified macOS stream lifecycle behavior.

## K-APPLY-RECEIPT. Explicit standalone settings completion

2026-10-14: CA-72's Done/Apply UI needs the outcome of its exact application.
Running plus matching configuration cannot identify completion: an older snapshot
can match a queued request, and repeated failures can leave the same status and
configuration. Add `AppHandle::apply_tracked` alongside the existing `apply` API.
A bounded, nonblocking completion receipt returns the accepted normalised Config
or a failure after the control thread publishes the attempt's resulting status.
Each request has its own channel; dropping a dialog cannot block the host, and
control-thread exit reports a disconnected receipt. No callback, persistence or
automatic-recovery behavior changes. CA-72 is the first consumer; other instruments
can adopt this additive API when they add an explicit settings completion UI.

## K-PANIC-TOKEN. Preserve the identity of a captured standalone panic

2026-10-14: independent CA-72 integration review reproduced two UI PANIC clicks
straddling a captured callback. A boolean hardware reset could acknowledge the
newer UI epoch, allowing a later callback to cancel a fresh note. Add the optional
`AppHandle::panic_tagged` API and a default `AudioProcessor::panic_token` metadata
hook without changing `AudioBlock` or behavior for existing untagged callers.

One atomic packs the pending bit and a nonzero 63-bit UI token. The callback captures
both with one swap. Generic resets and MIDI queue overflow preserve a pending token;
multiple tagged requests coalesce to the last published one. Invalid tokens are
rejected without overwriting a pending request. Each process call receives its own
metadata, including None on following nonpanic blocks. Consumers acknowledge only
an exact matching UI token. Core tests cover capture interleaving, coalescing,
overflow, invalid tags and allocation-free per-block metadata clearing. CA-72 is
the first consumer; its adapter and note-source race regressions are checked there.

## K-STARTUP-READY. Restore the editor before warming the DSP

2026-10-14: CA-72's exact-artifact macOS native check opened a fresh session but
reported a startup timeout reopening its saved session. The control thread later
rewrote that session correctly. The GUI's two-second readiness wait included cold
processor preparation, whose circuit factory calibration may take seconds. That
work does not determine the editor's restored size and must not hold the handshake.

Publish readiness and the restored configuration immediately after session restore,
then prepare/deactivate the stopped processor on the same control thread before
handling commands or opening devices. Audio processing and persistence formats are
unchanged. A channel-gated cold processor proves restored state/configuration are
available while preparation is still pending; the test failed before this change.
All 43 standalone tests and strict workspace Clippy pass locally. The consumer's
native two-launch restoration check remains required on its updated artifact.

## K-DEVICE-LISTING. List devices by property reads, off the control thread

2026-10-19, CA-72 issue 112. On the owner's Mac the standalone opened with no audio
devices and no MIDI ports, and no error. The control thread listed devices with
cpal, whose CoreAudio probes made a HAL AudioUnit and set its device to read the
buffer frame size range; setting the device creates an IO proc, and for five
virtual drivers (Immersed, Steam Streaming Microphone and Speakers, Virtual Desktop
Mic and Speakers) that call never returned. Nothing was published and MIDI was
never polled. After a reboot cleared the drivers, the owner found the second face
of the same cause: the app asked for microphone access at every launch, with
external input disabled. "I don't think we should be requesting access for that
unless the user specified that they were wanting to use the microphone input."
The input probe's AudioUnit had input enabled.

cpal's macOS probes now read `kAudioDevicePropertyBufferFrameSizeRange` as a device
property (third_party/cpal change 3); only building a stream makes an AudioUnit,
and a hidden counter lets a Mac test prove that listing makes none. Devices are
listed by a worker with a 1.5-second limit per device, MIDI by a worker of its own;
the control loop only reads their results. A device past the limit is named in
`Devices::unresponsive` and the status, and skipped by later rounds while its call
is still blocked. WASAPI and ALSA listing open no stream (an audio client is
activated; the PCM is opened non-blocking for its parameters) and ask for no
permission; the same limit bounds them. Opening a chosen device describes only
devices of its name. On macOS the MIDI worker runs its run loop for an instant
before each poll: CoreMIDI serves endpoint notifications on the run loop of the
thread that made the process's first client, and with none served (as on the old
control thread) a source published after launch was never listed; on the owner's
Mac a long-lived client saw it only after one run-loop pass. Tests: a fake host whose devices block (one, five, and one
whose name never answers), MIDI that stalls and recovers, and the control loop
with a blocked device (MIDI published first, commands handled, the list published
naming the device, the apply answered, shutdown under two seconds).

## K-MICROPHONE-WAIT. Ask for the microphone without waiting; the output plays meanwhile

2026-10-19, CA-72 issue 112, after K-DEVICE-LISTING. With listing fixed, choosing
an external input on macOS showed the microphone prompt as it should, but opening
the input waited for the answer: the control thread sat in `CreateIOProcID`
(`_TellServerAboutStreamUsage`, a reply from the audio server that comes only once
the user answers), the same call as the original hang. Sound stopped and the
settings read STARTING until the prompt was answered.

The control thread now reads the permission before opening an input, without
waiting (`+[AVCaptureDevice authorizationStatusForMediaType:]`, audio). Granted:
the input opens as before. Not determined: one `requestAccessForMediaType:
completionHandler:`, which returns at once; the output opens alone and the status
reads "Waiting for microphone permission… The external input starts once access is
allowed."; the answer comes back as a command, and an Allow reopens the streams
with the input. Denied or restricted: no input is opened or asked for; the output
runs and the status reads "Microphone access denied. Allow <app> in System Settings
› Privacy & Security › Microphone." The choice of input is kept in the settings and
the saved session, not cleared as a failed open clears it: the user did choose it,
and once access is allowed (the prompt, or later in System Settings, which each
two-second device poll reads) it opens without choosing again. The request is made
only for an app whose Info.plist has `NSMicrophoneUsageDescription`, since without
it macOS ends the process; an unbundled binary keeps the plain open. The
Objective-C calls and the completion handler (a global block, by the Blocks ABI)
are written against the runtime directly, so the kit takes no new crates. Other
platforms are unchanged.

To test it, opening streams is now a trait the control loop holds (`Streams`,
cpal's or a fake that renders on a thread of its own) beside the device lists and
the permission (`Hardware`). `Snapshot::output_frames` counts rendered frames, so a
test, and a check of an installed app, can see sound continue. Tests: the prompt
pending (output rendering, the notice, the input not opened, a second apply asks
nothing more), then allowed (the input opens, the notice clears); the prompt
refused (output running, the denial, the choice kept, disabling the input clears
it); already denied (never asked, never opened; allowed later in settings, the
next poll opens it); and the notice taking the device-list warning's place and
handing it back, never covering another owner's warning.


## K-AU-PITCH-BEND. A channel pitch wheel reaches the instrument through the Audio Unit

2026-10-17: the CA-72's issue 43 (its R-AU-PITCH-BEND, 3647201): in GarageBand the AU ignored
the pitch wheel. clap-wrapper's AU adapter turned channel pitch bend into per-note tuning
whenever the plugin preferred CLAP notes, though the port took MIDI too; nih-plug makes that
`PolyTuning`, which the CA-72 and the CA-74 never read (they follow `MidiPitchBend`), and the
conversion fixed the range at two semitones. clap-wrapper's change 6 (`PATCHES.md`) keeps the
MIDI bytes when the port supports MIDI or MPE; a CLAP-only port keeps the tuning.

`third_party/clap-wrapper/tests/auv2-midi.cpp`, the adapter on its own event list, is built
and run by each plug-in's `scripts/auv2.sh` with its component. Measured with the CA-74's
(Highstead's, Apple silicon, macOS 27, in-process through the public AU API, its own test
code): before the change the adapter test failed for CLAP with MIDI and CLAP with MPE, and a
full bend up at MIDI BEND RANGE 2 moved A4 by +2.1 cents; after it, every adapter case passed
and the wheel moved A4 by +200.1 and -202.5 cents at range 2, +703.7 and -700.3 at 7, under 3
at 0, from MIDI bytes and MIDI 1 and MIDI 2 event lists alike. Not tried: a host (GarageBand,
Logic), a physical controller.

## K-RESIZE-RESULT. A host's answer to a resize reaches the editor (nih-plug change 17)

2026-10-17: the CA-72's R72 (its nih-plug change 14, b86a394), for the CA-74. VST3's
`request_resize()` returned success before the host answered, always on Linux (the request is
queued onto the host's `IRunLoop`), so a host that then refused left its frame and the editor's
window at different sizes. The frame now reports the host's answer, with the id of the request
the editor made (`Editor::resize_request()` and `resize_result()`), and the context says that
an answer will follow (`resize_response_will_follow()`). Each editor keeps its own record of
which request is which and what to restore; one that overrides neither hook is unchanged.
`crates/plugin-kit-learn/tests/vst3_host.rs`: `a_resize_reports_the_hosts_answer_or_queues_to_its_gui_thread`
and, on Linux, `a_queued_resize_reports_refusal_on_the_hosts_run_loop`, as the CA-72 has them.

## K-CURSOR. The pointer's look on macOS (baseview change 7)

2026-10-17: the CA-72's R-MAC-FIXES (eb2f705), for the CA-74's grip (its R-SIZE). baseview's
macOS `Window::set_mouse_cursor` was `todo!()`: a call panicked, so an editor could not show the
resize arrows over its grip on the Mac. `src/macos/cursor.rs` maps each `MouseCursor` to an
`NSCursor` (the diagonal arrows to AppKit's own window corners'); the window keeps the look
asked for and shows it again as the pointer moves and as AppKit updates it. Windows and Linux
are unchanged. The four macOS files are the CA-72's to the byte (they were the same before the
change), built and tried there on macOS 27; not built in the kit on the Mac this time.

## K-CA72-0.2.8. The CA-72's window, wrapper and Audio Unit fixes of its 0.2.6 to 0.2.8

**The owner, 2026-10-22**, asked for the CA-74's first release, of the CA-72's fixes the kit
lacked: "yes, you can push branches to the plugin kit and merge the 8 fixes once tests pass on all
3 machines". The eight, as the CA-72 numbers them in its own copies (`third_party/` at its
`5a8b3b9`): baseview's changes 8 to 12, nih-plug's 15 and 16 and clap-wrapper's 7.

**Agent decisions, 2026-10-23** (the CA-74's kit worker; not separately approved):
- **The whole trees compared, not only the numbered patches.** The CA-72's
  `third_party/{baseview,nih-plug,clap-wrapper}` at `5a8b3b9` against the kit's at `bcc4d8f`,
  every difference put in one of four kinds:
  - *already here by another route:* everything up to baseview's 7, nih-plug's 17 and
    clap-wrapper's 6 (the CA-72's nih-plug 12 to 14 are the kit's 14, 15 and 17, and its
    comments number them so); nih-plug taking `plugin-kit-standalone` by path here, by git in
    the CA-72; clap-wrapper's change 6 worded for any plug-in here. The kit alone has nih-plug's
    12 and 13 (the MC-79's gate for background tasks), kept.
  - *the eight:* baseview 8 to 12 under their own numbers; nih-plug 15 and 16 as 18 and 19
    (the kit's 16 and 17 took theirs); clap-wrapper 7 under its own.
  - *the CA-72's other changes to these crates in its 0.2.2 to 0.2.8, without a number there,*
    ported as nih-plug 20 to 22: the token of a standalone's PANIC (`e43d39c`, the adapter's
    half of K-PANIC-TOKEN, which the kit's adapter missed), the standalones' window (the
    nih-plug half of R-WIN-STANDALONE, `8109b28`: the kit's baseview by path, without OpenGL,
    and one scale on Windows) and quitting it (the nih-plug half of R-QUIT, `45d3104`).
  - *for the CA-72's 0.3 alone, left out:* `TestProcessContext::set_transport` (its
    arpeggiator, R-ARP) and `set_plugin_api` (its TEMPO as a modulation target, R-LFO);
    `util::with_flush_to_zero` (its offline rendering for the MCP, R-REFERENCE-AUDIO); and the
    lockfiles it commits for baseview and nih-plug, which the kit ignores.
- **The code is the CA-72's,** applied from its commits; the files of the eight are its own
  byte for byte, but for the comments that number the kit's changes, the kit's own changes
  kept beside them, and the tests' new homes. The four baseview commits of a first worker,
  stopped mid-task, were the CA-72's code; their `PATCHES.md` entries were missing and are
  here, and the two macOS tests build in baseview's own edition (they had a per-target
  edition, which Cargo deprecates).
- **The tests come with the crates.** The CA-72 keeps most of them in its plug-in; those that
  need only the crate are here, so that the kit's CI runs them: `tests/backing_scale.rs` and
  `tests/mac_quit.rs` (macOS, on the main thread), the X11 identity tests, a Windows test of
  change 9's styles, and `tests/x11_expose.rs` (an X server; in CI under Xvfb) in baseview;
  `visibility_tests` (the CA-72's), the note expressions' test and
  `src/wrapper/standalone/production_tests.rs` (the CA-72's test of the quit key, and new
  ones of the token, the window's scale and the request to quit) in nih-plug;
  `tests/native-window-occlusion.cpp` (the CA-72's) in clap-wrapper. Each change's test was
  seen to fail without it where the change can be undone (`PATCHES.md`). The CA-72's tests of
  its own editor stay with it.
- **`cargo fmt --all` now reaches baseview and softbuffer** (nih-plug takes baseview by path,
  baseview's macOS test softbuffer), so softbuffer's `cg.rs` has its imports in its own
  edition's order, as the CA-72's has them.
- **`mac_quit` is not run on the owner's Mac:** `open_blocking` puts a regular application's
  window in front, and the rules for the owner's Mac forbid a window on its screen. GitHub's
  macOS runner runs it.
- **0.3.1 still:** the changes are fixes, and what is new (`native_window_occlusion_reliable`,
  `standalone_panic_token`, `app_window`) is additive.

**What a plug-in must do to have each:**
- baseview 8 (a window moved to a screen of another scale) and 11 (a standalone's macOS menus
  and quitting): nothing but take this commit; an application that opens its own window must
  shut down after `open_blocking` returns, as nih-plug's adapters do.
- baseview 9 (no frame to drag on Windows): nothing for a standalone opened by nih-plug
  (change 21); its editor sizes the window, through the adapter, as before.
- baseview 10 (Linux): call `baseview::set_application_class` with its desktop entry's
  `StartupWMClass` before any window opens (the CA-72's `identify_standalone`); without it a
  standalone's class is its first window's title, nih-plug's `Plugin::NAME`.
- baseview 12 (X11): draw and present the whole frame at `WindowEvent::Damaged`, as change 2
  asks on Windows: an editor that presents only what changed now gets one after each map and
  resize under XWayland.
- nih-plug 18 and clap-wrapper 7: an editor that skips presenting while its macOS window is
  occluded asks `GuiContext::native_window_occlusion_reliable()` and keeps presenting where it
  is false; the AU and the CLAP inside it are built from this one commit (a plug-in's
  `scripts/auv2.sh` takes clap-wrapper from the kit's checkout), and its AU build may add
  `tests/native-window-occlusion.cpp` beside `tests/auv2-midi.cpp`.
- nih-plug 19: nothing; a plug-in that reads `PolyBrightness` or `PolyExpression` from VST3
  now gets each as the host meant it.
- nih-plug 20: a standalone that tags its PANIC (`AppHandle::panic_tagged`) reads
  `ProcessContext::standalone_panic_token()` before `take_standalone_panic()` and acknowledges
  only its own token.
- nih-plug 21: a plug-in no longer builds a second baseview for its standalone, and must not
  turn on baseview's `opengl` feature (the standalones' window options no longer name a
  `gl_config`); on Windows its editor is told the monitor's scale (`set_scale_factor`) before
  its first `size()`, and answers `size()` in logical pixels.
- nih-plug 22: a standalone's editor that holds the keys on Linux hands Ctrl+Q over: where it
  is the standalone and `app_window::quits(&key)`, it calls `app_window::request_quit()` before
  any use of its own (the CA-72's editor does so ahead of its typing).

**Evidence (omarchy, Linux, 2026-10-23, rustc 1.97.1, ngspice 47, load 4 to 6 from other
work):** `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings`;
`cargo test --workspace --no-fail-fast` with `REQUIRE_NGSPICE=1` (127 passed, 3 ignored, run by
hand); nih_plug_derive's 17; baseview's 6 identity tests, `x11_expose` (XWayland, its own
windows off the screen, override-redirect) and Clippy with warnings denied; nih-plug's 9
(`visibility_tests` 3, `note_expressions` 1, `production` 5) with `vst3,standalone-production`;
both standalone features compiled together; the occlusion test. Failing without their change:
`x11_expose` (timed out), two of `visibility_tests`' three, the note expressions' test, the
token's test, the occlusion test ("remote wrapper capability was not dispatched").

**Evidence (the Mac, macOS 27, M4 Pro, 2026-10-23, rustc 1.97.1; Live not running, load 11 to
22 from the owner's work, nothing timed):** workspace Clippy with warnings denied and its tests
(128 passed, 3 ignored); nih_plug_derive's 17; baseview's 6 identity tests and
`backing_scale` (a window never shown); nih-plug's 9; the occlusion test, built against
clap-wrapper's {fmt} headers. baseview's macOS backend fails Clippy with warnings denied, as
upstream's always has (objc 0.2's `msg_send!` trips `unexpected_cfgs`, and one `ptr_eq` in
upstream's `view.rs`); the kit does not check it. That run was of the tree at `a6a01fd`; what
followed changed only the order of softbuffer's `use` lists, `mac_quit` (which did not compile
in baseview's edition, the Mac having built it no more than it ran it) and text. By then the Mac
had 4.6 GiB free, below the 6 GiB the shared rules allow a build at, so GitHub's macOS runner
built and ran them.

**Evidence (Windows 11, MSVC, 2026-10-23, rustc 1.97.1):** over SSH, workspace Clippy with
warnings denied and its tests (125 passed, 3 ignored); nih_plug_derive's 17; nih-plug's 9 (the
refit is Windows'); both standalone features compiled together; baseview's Clippy with warnings
denied. In the signed-in session (a one-shot scheduled task), baseview's 10 library tests: the
6 identity tests, change 6's three and change 9's styles, which fails with the two styles put
back ("a frame to drag").

**Evidence (GitHub CI, PR #11, 2026-10-23, `cad311b`):** fmt, Clippy and the tests green on
macOS 15, Windows 2025 and Ubuntu 22.04
(https://github.com/idlefoundry/plugin-kit/actions/runs/39975306147), the vendored crates' steps
with them: on macOS `backing_scale` and `mac_quit`'s three (⌘Q, the menus, the quit Apple
event); on Windows baseview's 10 window tests; on Linux `x11_expose` under Xvfb; nih-plug's 9 on
each; the occlusion test on Linux and macOS.

## K-AGENT. Agents operate a standalone instrument through MCP (`plugin-kit-agent`)

**Agent decision, 2026-10-28** (the owner asked for the CA-72's agent support in Malleator and
for its shared part to live in the kit; not separately reviewed). The CA-72's agent transport
(its R-MCP: `crates/ca72-plugin/src/agent/` bridge, mcp, server, discovery, awake, setup) knew
nothing of the circuit but was written inside the CA-72. Malleator's R40 rebuilt it as an
instrument-independent crate and it moves here unchanged but for its manifest, which now takes
the workspace's version, edition, licence and shared dependencies.

- An instrument supplies `Config`: its identity, version, instructions and a table of `Tool`s.
  Its bridge binary runs `Bridge::at` then `mcp::serve` over stdio; its standalone's editor
  starts `Server::start_in` only after the player allows agents, drains at most 32 `Job`s a
  frame and answers them on the window thread. The plug-in in a host never listens.
- MCP revisions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05; newline-delimited JSON-RPC;
  input bounded to 1 MiB; eight connections; a request not taken in ten seconds is cancelled.
  Sockets live in a private (0700) per-user folder, each 0600; Windows uses AF_UNIX in the
  user's temporary folder. No TCP listener.
- The CA-72 keeps its own copy until it moves onto this crate, one change at a time, as the
  kit's other crates were taken.

**Evidence (Linux, 2026-10-28, rustc 1.97.1):** `cargo clippy -p plugin-kit-agent --all-targets
-- -D warnings` clean; `cargo test -p plugin-kit-agent` 15 passed; `cargo fmt --all -- --check`
clean. Malleator's R40 ran the whole flow on Linux through its packaged application (initialize,
13 tools, a chord played and listened to, consent saved, clean shutdown) under nih-plug's
allocation guard. Not built here on macOS or Windows.

**Owner decision, 2026-10-28.** Shown Malleator's R40 at work and its tools for presets and
modulation (23 in all, through this crate unchanged), the owner said yes to merging this branch
into main and to the CA-72 moving onto the crate.

## K-X11-REPEAT. A held key is one press and its repeats on X11 (baseview change 14)

**The owner, 2026-10-28** (through the CA-72's coordinator), of the held computer keys that
Malleator had first worked round in the plug-in (its `docs/decisions.md` R35): "fix it properly
in the shared toolkit, plugin-kit", with no grace period in place of the real fix, and timing no
constraint.

**The fault:** X11 repeats a held key itself and sends each repeat as a release and a press;
baseview marked no X11 key event as a repeat. A plug-in's editor or standalone was told the key
was let go and struck again some 25 times a second: Malleator's, the CA-72's and the CA-74's
typed notes were struck again while held, and their octave keys stepped while held. Malleator's
R35 held each release back 40 ms on Linux and took a press within it for a repeat; it named the
kit-level fix and left it to the kit.

**Agent decisions, 2026-10-28** (the CA-72's worker; not separately approved but for the owner's
choice above), baseview's `PATCHES.md` change 14:
- **Detectable auto-repeat, asked for and checked.** Each window's own connection asks the
  server for XKB's detectable auto-repeat (`XkbSetDetectableAutoRepeat`; per client, so a host's
  connections are untouched) and keeps whether it was granted (the call's answer and its
  `supported` mask both): `Window::key_repeats_detectable()`. The server then sends presses
  alone while the key is held, and its release once it is let go.
- **A press of a key down is a repeat.** The event loop keeps the keys down by keycode
  (`src/x11/key_repeat.rs`) and marks such a press `repeat: true`. Nothing waits: a release
  reaches the handler at once (R35's grace delayed each by 40 ms).
- **Without it, the server's pair is a repeat.** Each event is read with the one after it, if it
  has come (xcb's `poll_for_event`, as `XPending` and `XPeekEvent` do for Xlib): a release then
  a press of the same key in the same window at the same server time is the server's repeat,
  the classic signature; the release is dropped and the press marked. Always on: with the flag
  granted the server sends no such pairs. No plug-in sees a release while a key is held, on a
  server with or without XKB's flag.
- **The keys down forgotten when a release may go elsewhere,** so that a key let go meanwhile
  is struck afresh rather than taken for a repeat: at each `FocusIn` and `FocusOut` (the window
  now selects focus changes) and, for a parented window, at `LeaveNotify`.
- **A window of its own is told of the focus,** `Focused` and `Unfocused`, as on Windows and
  macOS (on X11 it was told nothing): a standalone can let its notes go as the focus leaves, the
  key's release then going to another window. Not for a grab's passing focus, nor the focus
  moving within the window or following the pointer. A parented window's handler is told
  nothing new.
- **Tests:** five unit tests of `KeyRepeats` on every system, and `tests/x11_key_repeat.rs`
  (Linux, an X server, ignored; in CI under Xvfb) holding A with XTEST: with the flag; with the
  flag turned off again on baseview's own connection (the fallback, on a real server); and the
  focus taken away and given back while A is held.
- **Numbered 14,** after the CA-72's change 13 (a standalone held to its size for Hyprland),
  which the kit has not taken, so that the copies keep one numbering.

**What a plug-in must do to take it:** move every kit `rev` (baseview's among them) to this
commit and show its sound unchanged (its `preset_render`, as the README asks); then:
- an editor that already ignores a press marked `repeat` for a key it holds needs nothing
  more: on Linux its held keys and octave keys now behave as on Windows and macOS;
- an editor that worked round the fault (Malleator's R35: `GRACE` and `Keys::settle` in
  `editor/app.rs`) takes the workaround out, or its releases stay 40 ms late for nothing;
- a standalone's editor on Linux is now told `Unfocused` as its window loses the focus, and
  `Focused` as it gains it: whatever it does there on Windows and macOS (letting notes go,
  ending gestures, closing menus) now happens on Linux too. An editor that tracks the focus
  from these events should start as focused: the first `Focused` may come before or after its
  first frame, and a server whose focus follows the pointer sends none.

**Evidence (omarchy, Linux, 2026-10-28, rustc 1.97.1, ngspice 47):** `cargo fmt --all --
--check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace
--no-fail-fast` with `REQUIRE_NGSPICE=1`, 127 passed, 3 ignored; nih-plug's 9
(`visibility_tests`, `note_expressions`, `production`, with `vst3,standalone-production`);
baseview's Clippy with warnings denied, for Linux and for `x86_64-pc-windows-gnu`; its 11
library tests; under Xvfb `x11_expose` and `x11_key_repeat`'s 3. The held A, 1.6 s: before
the change 25 releases and 25 presses, every one unmarked; after, 1 press, 24 repeats and 1
release. With the event loop's pairing taken out the first test still passes (the flag alone)
and the fallback's fails; with the change taken out all three fail.

**Evidence (oma-laptop, Omarchy 4.0.6, Hyprland's XWayland `:0`, 2026-10-28):** the test
binary built on omarchy and run under XWayland: `XkbSetDetectableAutoRepeat` granted; the held A
1 press, 24 repeats and 1 release, with the flag and without it; the unchanged baseview's 25
releases and 25 presses. The focus test, which opens a window of its own, ran there once by
mistake (a test filter that matched its name): it passed too, Hyprland's XWayland sending the
focus events as Xvfb does. Not built on the Mac (macOS's code is unchanged but for the method
that answers `true`); GitHub's runners build and run it.

## K-CA72-0.3. The standalone's size told to X11, and offline work flushed to zero (baseview 13, nih-plug 23)

**The owner, 2026-10-27**, asked for all of the CA-72's features in the CA-74 (Highstead), and
with them the two changes to these crates the CA-72 has made since K-CA72-0.2.8 that the kit
lacks: baseview's change 13 (the CA-72's `db7e20a`, 2026-10-27) and nih-plug's
`util::with_flush_to_zero` (its `third_party/nih-plug/PATCHES.md`, "Detached offline
rendering", its R-REFERENCE-AUDIO), which K-CA72-0.2.8 left out as the CA-72's 0.3 alone.
The owner was asleep: the branch, `w4/kit` from `a0de4f2`, is local and waits for the owner to
push and merge it.

**Agent decisions, 2026-10-27** (Highstead's round-4 tooling worker; not separately approved):
- **baseview 13 is the CA-72's, byte for byte** (`git apply` of `db7e20a`'s three files under
  `src/x11/`), its `PATCHES.md` entry with it, placed after change 12 and before the note on
  upstream's rewrite; the count in the list's head and the README's is three for Linux.
- **nih-plug's is change 23**, numbered after the kit's 22; the code is the CA-72's (a public
  `util::with_flush_to_zero` over the wrappers' own `ScopedFtz`, without `assert_no_alloc`).
  The CA-72 has no test of it; the kit's
  `offline_work_is_flushed_to_zero_and_the_threads_mode_put_back` is new (a subnormal result
  flushed inside, nested too, the thread's mode as it was outside).
- **CI** runs it with nih-plug's other library tests (`flush_to_zero` added to the filter);
  baseview's step already runs every library test.
- **0.3.1 still:** a fix and an addition.

**What a plug-in must do to have each:**
- baseview 13: nothing. A window of its own (a standalone's) now tells X11's window manager
  its size as its least and greatest, at opening and at each `Window::resize`, so a tiling
  manager floats it at that size; a plug-in's editor in a host's window is unchanged.
- nih-plug 23: a render made with no host wraps its processing in
  `nih_plug::util::with_flush_to_zero(|| ...)` to give a host's samples where denormals
  arise; a plug-in that compares such a render with one made without it (Highstead's
  `preset_render`, its agents' renders) should expect them to differ there, and check.

**Evidence (oma-laptop, Linux, Omarchy, 2026-10-27, rustc 1.97.1, no ngspice, load 5 to 11 from
other work, nothing timed):** `cargo fmt --all -- --check`; `cargo clippy --workspace
--all-targets -- -D warnings`; `cargo test --workspace --no-fail-fast` (127 passed, 3 ignored:
ngspice's tests skip without it, as they say); nih_plug_derive's 17; baseview's library tests (8,
the two of change 13 among them); nih-plug's 10 (`visibility_tests` 3, `note_expressions` 1,
`production` 5, `flush_to_zero` 1) with `vst3,standalone-production`. Failing without its
change: the flush-to-zero test (a subnormal left as it was). Not run: `x11_expose` (no Xvfb on
this machine), the Mac and Windows, and a graphical check of change 13 under Hyprland.

## K-CA74-LATE-0.3. Shared release fixes for Highstead

User authorized all late CA-72 0.3.0 fixes on 2026-10-28. This candidate combines
K-X11-REPEAT (PR12, 91faf69), the pending K-CA72-0.3 sizing and FTZ helper (6db2e80),
and nih-plug change24, the production closing hook from CA-72 5fbc5da.
Based on merged main696328b, retaining plugin-kit-agent without requiring its adoption.
Implementation source conflicts were absent; documentation and CI retain both histories.
The owner merges main; instruments move production pins only after that merge.

Validation on Linux: workspace 142 passed, zero failed, three ignored (including doc tests); wrapper
production/visibility/note-expression/FTZ cases 11 passed; baseview 13 passed, four ignored.
Workspace all-target Clippy denies warnings and passes. The first combined compile caught
and removed a duplicate top_level field introduced by combining changes13 and14.
No local Xvfb is installed, so real-server checks remain in CI's virtual display.

## K-EXTERNAL-LEARN. Explicit application controls in MIDI Learn

CA74's effects pins are continuous controls with no host parameter or synth smoother.
LearnTargets::external_kind opts an entry into application dispatch. The checker still
requires every undeclared entry to resolve, and rejects external entries with a host target,
a smoother or a mismatched kind. The new regression fails without external checking; the
16 learn tests and package/all-target Clippy pass. Existing consumers retain the default
parameter-only behavior.

## K-X11-FRAME-SLEEP. The X11 event loop sleeps until its frame (baseview change 15)

**Agent decision, 2026-10-29** (the owner asked Malleator for performance across the board;
not separately reviewed). baseview's X11 loop truncated its wait for the next frame to whole
milliseconds and spun through the last part of each one: about 6.7 % of a core for every open
editor on Linux. Rounded up instead (`third_party/baseview/PATCHES.md` 15). The frame interval
and the pacing are unchanged; a frame can come up to 1 ms later. Numbered 15 so that the branch
made for Malleator's pin (from `696328b`, which has changes 1 to 12) and main (1 to 14) agree.

**Evidence (Linux, 2026-10-29):** Malleator's `scripts/hosts/editor-idle-linux.py` on its
packaged application, with this line in a `[patch]` copy of baseview: idle CPU with the window
open fell 16.8 % → 4.9 % of a core with audio, 13.1 % → 0.7 % with no devices; the editor's
frames unchanged. Not measured on macOS or Windows, whose loops pace with their own timers.

## K-X11-FOCUS-OUT. An embedded editor knows when its keyboard leaves

**Owner-approved scope, 2026-10-29:** Malleator R63 requested the shared baseview fix.
**Agent decisions, 2026-10-29 (not separately approved):** notify parented handlers for
ordinary direct and pointer focus changes, and for normal crossings when keys follow the
pointer. Keep direct focus across pointer leave and ignore temporary grabs and crossings
into descendants. Do not acquire focus or alter host key forwarding. Deduplicate ownership
changes and preserve an adjacent Out/In switch between direct and pointer focus. Linux/X11
only; see baseview `PATCHES.md` item 16 for the reproduction and tests.

**Evidence:** under Xvfb, the new embedded regression failed before with neither focus
notification and a held key receiving no release; after it passes. The child received
`FocusOut(NORMAL, POINTER)` with focus on its host and `FocusOut(NORMAL, NONLINEAR)` with
focus on itself. The four X11 keyboard tests and the expose test pass, including the existing
top-level focus test and one press/24 repeats/one release with detectable repeat enabled and
disabled. `cargo test --manifest-path third_party/baseview/Cargo.toml`: 13 passed, 5 ignored
(X server tests run separately). The crate's `cargo clippy --all-targets -- -D warnings` and
`cargo fmt -- --check` pass. No audio processing or other platform was changed.


## K-X11-PRESENT. A quiet editor's last frame reaches the X server

**Agent decisions, 2026-10-29 (not separately approved).** Malleant R68 measured an
apparent Escape failure and traced Escape press/release reaching the embedded window.
The old settings image remained until a later frame. softbuffer's X11 backend queued its
image and SHM completion query without flushing; the next buffer request's reply wait
flushed them. Flush at the end of present, for both SHM and wire images. Keep the completion
wait before buffer reuse; no focus or audio code changes. softbuffer PATCHES item 3 and
baseview item 16's addendum record the distinction from K-X11-FOCUS-OUT.

**Evidence:** one shared target, four Cargo jobs, nice 19. Under Xvfb,
`cargo test --manifest-path third_party/softbuffer/Cargo.toml --test x11_present --
--ignored --nocapture`: before **0 passed, 1 failed** (`got 0x0, wanted 0x123456`);
after **1 passed, 0 failed**, whole and damaged presents observed on a second connection
without another frame. baseview portable tests **13 passed**, X11 expose **1 passed**
and key/focus/repeat **4 passed** (both repeat modes 1 press/24 repeats/1 release);
baseview strict Clippy and fmt pass. Full softbuffer test: unit **1 passed**, display test
ignored by default; doctests **2 passed, 1 failed** because the vendored README refers to
`examples/utils/winit_app.rs`, deliberately absent from this copy. No unrelated vendoring
change made. Malleant's R68 records the host runs and integration checks.

The pixel test also passes with Xvfb's MIT-SHM extension disabled (wire fallback).
Default-feature softbuffer strict Clippy fails on the existing `manual_option_zip` in
`src/backends/kms.rs:416`; the X11-only feature check is run separately. Those unrelated
backend and vendoring issues are retained, not suppressed.

`cargo clippy --manifest-path third_party/softbuffer/Cargo.toml --no-default-features
--features x11,x11-dlopen --all-targets -- -D warnings` and softbuffer fmt: **exit 0**.

## K-EDITOR-STORAGE. The preset library and the computer's settings, shared (the editor's machinery, round 1)

**The owner, 2026-11-04** (the TR-808's D119): the TR-808's lead may change the kit as long as
the CA-72 and the CA-74 are not broken. Here that means what is added sits beside what they use,
and the CA-74, built against the new commit, passes its whole suite with every factory preset
the same to the bit. `docs/brief-editor.md` stays the job's baseline.

**Agent decisions, 2026-11-04 (not separately approved).** The job's split is
`docs/editor-split.md`, made from the CA-72's public `main` (88575ba4) and the CA-74's (2ab6e04):
what is general, what stays with each plug-in, and the later crates' interfaces in outline
(`plugin-kit-pixels`, `plugin-kit-editor-state`). Arrangements, skin packs' slots, What's New
and every drawing stay with the plug-ins. This round adds two crates and changes no existing
one:
- **`plugin-kit-library`**: the TOML preset library under the shared "Idle Foundry" folder,
  factory sounds supplied and never written, user overlays, portable names (a clash reported,
  never overwritten), search, tags and favourites, files written whole and moved into place.
  A plug-in supplies a `PresetCodec`; its parameter list, player controls, versions,
  migrations and tuning laws stay its own. Unchanged preset sections keep their bytes,
  comments and line endings included (the CA-72's R-FX-PRESETS).
- **`plugin-kit-settings`**: `settings.toml` beside the library, changed key by key under an
  operating-system file lock after reading it again, unknown keys kept, a bad file left alone,
  the whole file replaced at once. Defaults and schema stay with each plug-in.

Both use only packages already in the kit's lockfile (`toml_edit` for parsing, `serde_json`,
`tempfile`). Neither plug-in is switched to them yet. Each one's switch comes on a branch of its
own, proven as the brief says.

**Evidence (the Linux reference machine):** fmt; strict Clippy on the workspace and all
targets; `cargo test --workspace` in debug: 172 passed, none failed, 3 ignored, 29 of them in the
new crates (rerun by the lead for the new crates: 22 and 7 passed). **The CA-74 unbroken:** a
scratch copy at its `main` pointed at this commit (exported, not committed), `cargo test
--workspace --no-fail-fast` in debug: 818 passed, 1 failed, 90 ignored. The failure was the agent
bridge's test (`an_agent_plays_notes_and_changes_settings_view_and_midi_learn`) hitting its
15-second socket deadline during the parallel run on a heavily loaded machine; the same build
passed it alone in 19.6 s, with no test or deadline changed. All 28 factory presets rendered the
same sample for sample as at the kit's previous pin (41eb9d1): 4 s, 48 kHz, HI. The kit changes
the CA-74 would also take from `main` since its pin touch X11 focus and presentation, not audio.
Not run this round: macOS and Windows.

## K-EDITOR-PIXELS. Frames drawn in part, one frame clock and shared still parts (the editor's machinery, round 2)

**Agent decisions, 2026-11-04 (not separately approved), under the owner's condition of
K-EDITOR-STORAGE.** Two more crates beside what the CA-72 and CA-74 use, no existing one
changed, neither plug-in switched yet:
- **`plugin-kit-pixels`**: damage rectangles added, merged by the caller's choice and clipped;
  large mostly clear pictures laid only where they have pixels (`Sparse`); replacement and
  source-over with one rounding; the frame turned into the window's pixels only within the
  damage; a buffer-age helper that allows partial work only over a complete previous frame of
  age one; the phosphor coverage (strokes, discs, three box passes, clipped tint). Repaint,
  resize and presentation stay in each plug-in's window adapter; palettes, measurements and
  layout stay with each plug-in (K5's rule). From the CA-72's R44, R48 and R58 to R60.
- **`plugin-kit-editor-state`**, its first two modules: `clock`, one time source at most 30
  frames a second, moved on by at most 50 ms at once, its interval kept through a rapid stop
  and start (a regression test fails on the first version); `cache`, still parts built once for
  an exact key (the caller, its appearance's generation and the scale), the build reserved
  while it runs so that editors opening together share it, held by the editors and weakly by
  the cache, its threads joined.

**Evidence (the Linux reference machine):** fmt; strict Clippy on the workspace; the kit's whole
suite in debug run serially: 194 passed, none failed, 3 ignored (22 tests new; rerun by the lead
for the two crates). Among them, 600 randomised frame updates drawn in parts equal to the frame
drawn whole, 500 sparse against dense clipping cases, conversion and blur against independent
references. A first parallel run had two existing standalone device-listing tests fail their
time assertions at a load above 100; both passed alone unchanged. **The CA-74 unbroken:** its
scratch copy against this commit, in debug with ngspice required: 818 passed, 1 failed, 90
ignored; the failure, `mcp_bridge::the_bridge_serves_mcp_and_survives_its_instance_and_its_client`,
times a cancellation with fixed sleeps against the server's 100 ms poll, and passed alone in
1.0 s with nothing changed; round 1's agent-bridge timeout passed in this run. All 28 factory
presets the same sample for sample as at the kit's pin 41eb9d1. Not run: macOS and Windows.

## K-EDITOR-STATE. Stepped drags, typed values, menus and the presets' browser as state (the editor's machinery, round 3)

**Agent decisions, 2026-11-04 (not separately approved), under the owner's condition of
K-EDITOR-STORAGE.** `plugin-kit-editor-state` gains five modules beside its `clock` and `cache`,
still with no dependency of its own and no drawing; nothing either plug-in uses changed:
- **`drag`**: a stepped control's position from its count, start, signed distance, distance a
  step and a rate the caller picks (fine with a modifier); every position lies on a step (the
  CA-72's R51).
- **`text`** and **`value`**: a text field counting Unicode scalar values, its selection and
  caret kept consistent, never truncating a prefix to a length limit; typed entry begun by a
  caller-timed double click or directly, Enter returning a value only when the text was edited
  and the caller's parse and clamp accept it (an unedited Enter keeps the exact value), Escape
  leaving it (R52, R-KNOB-ENTRY).
- **`menu`**: titles, group heads, items enabled or not and the current one marked; headings
  never chosen; a measured menu fitted within the window (R34, R51).
- **`browser`**: the presets' list and drawer as state over a snapshot of
  `plugin-kit-library`'s entries: search, tag filters, ALL, FAVORITES, MINE and an optional
  FACTORY, scrolling by measured rows, the keys' prompts as caller requests with completion
  tokens so that a late reply to an old prompt is refused. The newer CA-72's prompt lifetime is
  kept: a filter change keeps a prompt bound to its preset; deleting it, changing its origin or
  choosing another preset ends it. Selection and prompts follow names and origins, never row
  numbers. SAVE AS reports what it replaces; DELETE asks first; a repeated confirmation issues
  no second operation. The CA-74's INIT and preset pads are optional caller actions.
Drawing, units, validation, file input and output, host gestures, MIDI Learn and when to
refresh stay with each plug-in.

**Evidence (the Linux reference machine):** fmt; strict Clippy on the workspace; the kit's whole
suite in debug, serially: 226 passed, none failed, 3 ignored (32 new; the crate's tests rerun by
the lead: 36 and 7 passed); two scratch adapter tests against real library entries.
**The CA-74 unbroken:** its scratch copy against this commit, in debug with ngspice required:
819 passed, none failed, 90 ignored, both earlier timing-sensitive tests passing in the parallel
run; its 28 factory presets the same to the bit as at the kit's pin 41eb9d1. Not run: macOS and
Windows.

## K-EDITOR-CA72-PROOF. The CA-72 on the new crates: the same to the bit, and where the kit's copies differ (the editor's machinery, round 4)

**Agent decisions, 2026-11-04 (not separately approved).** As `docs/brief-editor.md` asks, the
CA-72 was switched onto the four new crates on a branch of its own (`kit-editor`, from its
`main` at 8d4c05b; not pushed or merged), keeping its own nih-plug and baseview. **The proof:**
872 editor frames (both skins and letterings at 0.44 and 0.87 of the drawing, menus, the presets'
prompts, MIDI Learn, typed values and the lower pages) the same byte for byte before and after,
with one build label fixed on both sides and no pixel masked; its debug suite passes (166 panel
and 738 plug-in tests), with the approval test and the frames-drawn-in-parts tests. Its wall
timings at loads of 35 to 114 qualify nothing; its main thread's processor time over the frames
example was the same within 2 % (13.1 to 13.3 s).

**What switched:** text and typed values, stepped drags, menu fitting, the drawer's shared still
parts, clipped replacement and source-over, the frame's conversion, the library's portable
names, tags and format, and the settings' shared folder and locks.

**What stayed in the CA-72, because the kit's copy behaves differently** (none of it changed in
the kit this round): the preset codec and library transactions (the generic codec cannot carry
the CA-72's opaque effects text or its rewrite rules); the browser (tags that disappear stay at
its end in the CA-72, the kit sorts them; a refresh keeps a different top row); the deadline
clock (the CA-72 paces on average over 15 ms callbacks, the kit strictly between ticks); damage
(the CA-72 merges later and keeps rectangles' order); `Sparse` (the CA-72 divides by 256, the kit
rounds by 255); coverage (an f32 radius and an unclamped box pass); the settings' schema and
reading a newer file (the kit refuses it); the atomic writer (the CA-72 creates files 0664, the
kit 0600).

**Decided by the lead:** the released product's behaviour is the kit's to match, not the reverse:
the kit's copies are unreleased and nothing uses them yet. The next round makes the kit's
defaults the CA-72's where the CA-74 agrees or has no counterpart, offers a caller option only
where the two plug-ins genuinely differ, and then completes the CA-72's switch.

## K-EDITOR-RELEASED-DEFAULTS. Shared editor mechanisms match the released products

2026-11-04, agent decision (not separately approved): round five implements the
K-EDITOR-CA72-PROOF settlement. The four new editor crates use the released
CA-72's behaviour by default wherever the CA-74 agrees or has no counterpart.
The two justified options are CA-74's row-bound prompts and eager inclusive
damage merging; source counterparts and records are in docs/editor-split.md.

Preset transactions reconstruct recognised fields, move an owned filename
before rewriting, and serialise within the process without a new library lock
file. Raw-source and writer hooks carry caller-owned opaque sections. Browser
ordering, focus and prompt state, deadline pacing, sparse division by 256,
coverage, future-settings reading and file creation modes follow the released
sources. Existing framework, audio, materials and standalone crates are unchanged.

The CA-72 proof branch now delegates every retained mechanism. All 872 frame
comparisons and 184 library files/read snapshots are byte- and hash-identical;
all 28 CA-74 factory renders and its settings remain bit-identical. Kit debug
results: 240 passed, none failed, three ignored. The CA-72 full run recorded
1304 passed, one scheduler failure, 114 ignored; the CA-74 recorded 818 passed,
one known cancellation race, 90 ignored. Both affected complete targets passed
unchanged on retry. Neither full product run is claimed green. Approval and
recomposition checks, eleven negative regressions against old sources, fmt and
strict Clippy pass. Independent review verified the comparison artifacts and
exports and found no blocking kit or adapter defect or private-path matches.

The metadata helpers have a source-compatibility exception: explicit generic
arguments now name an entry type, rather than its parameter payload. Type
inference remains compatible; no reviewed consumer uses the old explicit form.
Codec callbacks under a mutating library transaction must not synchronously
start another mutating library operation, including one on another library:
the shared process-wide mutex is non-reentrant. Both constraints are documented.

The CA-72 branch is a review proof with a separately exported local kit, not a
release-ready dependency arrangement. No CA-72 main merge is authorised here.
Olifant adoption requires focused codec, metadata rewrite, malformed-overlay,
rename-failure and renderer checks before moving its pin; its manual player-field
exclusion already works, and it currently uses neither shared browser nor glow.
No macOS, Windows, real-host, ignored-test or qualified performance result is
claimed by this round.

## K-SLOT-COUNT. A machine may set its own number of ngspice slots

**Owner decision, 2026-11-04** (ARP 2600 D37): the idle Windows machine may run 12 ngspice
slots for the ARP 2600's reference run (about 8 hours instead of about 24 at four). The shared
machines keep the owner's rule of at most four.

**Agent decisions, 2026-11-04** (not separately approved): the count is a file, `count`, in the
machine's slot directory (`~/.cache/ngspice-slots/count`, or under `NGSPICE_SLOTS_DIR`), holding
a whole number from 1 to `MAX_SLOTS` (32); without it, or with anything else in it, the default
`SLOTS` (4) applies. A file rather than an environment variable, so the count belongs to the
machine and one process cannot raise it on a shared one. Every lab on the machine reads the same
file at each slot it takes; nothing a run computes changes, and a machine without the file
behaves exactly as before.

**Evidence:** `cargo test -p plugin-kit-spice` (with ngspice 47 on the Linux reference machine):
5 passed, including the new `a_machines_count_file_sets_its_slots` (a missing, empty, zero,
negative, fractional or too large count gives four; a count of 12 holds 12 and refuses a 13th)
and the existing four-slot cap; clippy with warnings denied and fmt pass.

## K-POOL. The voices' workers, held only while needed, from one budget for the machine (`plugin-kit-pool`)

**Owner decision, 2026-11-04.** The MC-79 dropped out in Cubase 15 on Windows on a record-armed
track at 480 samples: 4 to 8 times in 16 s at UNISON 2, never at UNISON 1 (the MC-79's R30). Each
instance started four workers at activation, whatever UNISON was; they ran in MMCSS at 26 and spun
between runs, above Cubase's engine threads at 25 on the same performance cores. Shown that, the
owner approved moving the CA-72's thread model (its 0.2.6 and later) into the kit as its shared
worker pool, the kit's planned step 4, with the MC-79 its first user ("3. Yes"). The CA-74 and the
CA-72 move onto it later.

**Owner decisions, 2026-11-04, later** (on the questions the first version of this record raised):
the workers at time-critical priority on Windows, "Yes"; the MC-79's spare voices mended on the
helper thread rather than nih-plug's, "Yes"; this record's pull request and the MC-79's branch
merged after an independent review, "Yes". The paced figures on the Linux reference machine are
taken by the session that arranges the timing lock's window with the other sessions.

**Agent decisions, 2026-11-04** (not separately approved):

- **One crate, generic over the voices.** A plug-in's voice implements `Play`; what a run tells
  every voice is a `Run`, carried to the workers as words in atomics, so that a worker late for a
  run reads whole words and can take no voice of a run that is over. The pool's core is the
  MC-79's (R6, R13): a voice counted as played only once its worker has marked it and let it go,
  and a struck voice's later deadline. The budget, the seats, the crew and the helper are the
  CA-72's (its R21, R23, R-THREADS).
- **Workers only while wanted** (the CA-72's R21). An instance's `Crew` holds a pool only while
  the plug-in asks for workers. At a block's start the audio thread asks for one or lets it go
  (`Crew::follow`); the instance's own `Helper` thread starts and stops pools (`Crew::serve`).
  Nothing is started, joined, allocated or freed on the audio thread, and no seat file is
  touched there.
- **One budget for the machine** (the CA-72's R-THREADS, as approved there):
  - B = max(floor, N − 2 − A) for the A instances holding workers;
  - an instance at most C = max(floor, F − 2), N the hardware threads and F the fast ones, read
    as the CA-72 reads them;
  - never more than its voices less one, which the plug-in says in what it asks for;
  - on macOS, as the CA-72's macOS rule, at least the instances and two more, never more than
    N − 2;
  - the floor is the CA-72's R39 count, one worker from 3 hardware threads up;
  - shares are even, the remainder to the first seats;
  - a pool whose seat's share has moved, or which got fewer than its share while some is free
    again, is let go and asked for again.
- **Seats bound every process of the user's**: lock files in the user's temporary folder (on
  Linux `$XDG_RUNTIME_DIR`), as the CA-72's. The folder is shared by every plug-in on the kit
  (`idlefoundry-seats-1`; the number is the files' format), so that two different plug-ins share
  the machine too. `PLUGIN_KIT_SEATS_DIR` moves it, for tests and measurements.
- **One pool for the whole process** stays rejected (the CA-72's R-THREADS): nothing measured here
  argues for it.
- **Short spins**: a worker spins 50 µs for the next run, not 200 (the CA-72's R-SPIN). It parks
  at once when the plug-in says the block is over (`Pool::rest`, the CA-72's R-LO-WORKERS). The
  audio thread wakes no more workers than the run's voices less its own.
- **The CA-72's R-DROPOUTS.** In real time the audio thread waits for the workers spinning, its
  clock read every 16 looks, never yielding or sleeping. A run offered past the voices' deadline
  is still shared until the block's grace, the period's end, which the plug-in gives.
- **On Windows the workers run at time-critical priority (15), outside MMCSS** (approved by the
  owner, above), below a host's
  own audio and engine threads, where `plugin-kit-rt` puts them in MMCSS's "Pro Audio" at 26.
  Measured in Cubase (below): with four instances at UNISON 4, MMCSS gave 0, 1 and 2 dropouts in
  three runs and time-critical none, with Cubase's Real Time meter at 52 % against 39 %. The risk
  is that another process's thread above 15 preempts a worker. That worker's voice is then silent
  for its run, rather than the host's whole block being late. `PLUGIN_KIT_WORKER_PRIORITY=mmcss`
  (read once) puts them back in MMCSS, for measurements.
- **Not ported**, each the CA-72's and none needed by the MC-79:
  - its R-MAC-512 per-run work intervals: macOS keeps the MC-79's interval of half the period,
    which the first worker now opens again at a block's next run after it has parked;
  - its paired voices (R-HI-PAIRS) and its waking of the fewest threads on macOS;
  - ULTRA's split crews;
  - promoting a standalone's own audio thread (R-DROPOUTS, R-RTKIT).
- **The helper does the crew's work and anything else a plug-in gives it**, on bits of its own
  (`SERVE` is the crew's; the MC-79 mends its spare voices there). Between asks it looks at the
  other processes' seats every 0.5 s.
- **Work on the helper is told when the helper is being stopped** (`Stopping`, given to the work
  with the asks), so that a long task stops at its next step: a host destroying the plug-in in the
  middle of a mend of four voices then waits for one at most. The helper is joined when dropped,
  so no work of it runs once the plug-in is gone; a plug-in drops it before its pool, and the
  work holds its own references to what it uses.

**Evidence (2026-11-04).**
- **Tests:** `cargo test -p plugin-kit-pool` at `90bd207` (after the reviews, below) on the Linux
  reference machine: 38 passed, 1 ignored (the seat holder, a child process of the tests), and
  the integration test 1 passed. On the Windows machine with the release toolchain
  (`1.97.1-x86_64-pc-windows-msvc`): 36 passed, 1 ignored, 1 passed (two Linux-only tests are not
  built there). Clippy with warnings denied, with and without `--all-features`, on Linux and for
  Windows (GNU and MSVC); rustfmt. Among the tests:
  - the budget's arithmetic: B, C and the shares on the three machines R-THREADS measured, on a
    quad-core, and the MC-79's UNISON (`the_count_follows_the_machine`,
    `unisons_voices_bound_an_instance`, `shares_are_even`);
  - seats across two processes: a child process holding two seats makes this instance's share a
    third, and all of it again once the child is killed (`the_shares_follow_other_processes_instances`,
    `a_killed_holder_s_seats_are_free_again`);
  - workers given back when a plug-in is deactivated (`a_cleared_plan_gives_every_worker_back`)
    and when it no longer wants them (`a_crew_holds_workers_only_while_wanted`);
  - the shares following the instances (`the_shares_follow_the_instances`);
  - the audio thread starting, joining, allocating and freeing nothing, and touching no seat file,
    while two instances' workers come and go through six changes, a helper serving each, asked
    by the audio thread (`tests/audio_thread.rs`);
  - a helper dropped in the middle of a task of many steps stopping it at its next one, the drop
    returning once it has, nothing of the work left (`a_helper_dropped_mid_task_stops_it_at_its_next_step`).
- **Cubase Pro 15.0.30 on the Windows machine** (i5-13600K: 6 performance cores, 8 efficiency;
  20 hardware threads). The MC-79's VST3 built with the release toolchain, on a record-armed track
  (outside ASIO-Guard). Steinberg's built-in ASIO driver at 480 samples and 48 kHz, out through
  "Digital Output (High Definition Audio Device)". Anvil, R30's 30 notes sent live over loopMIDI
  while the transport ran, 16.5 s a run. A dropout is counted each time the Audio Performance
  Monitor's overload light lit; the light was reset at once after each.
  - "Before" is the build then installed: the MC-79's branch `keys` (0c0674b, SHA-256
    `e3ad1246…`), whose pool is main's.
  - Each cell gives the dropouts of each run, then Real Time's mean as a range over the runs.

  | Build | Instances | UNISON 1 | UNISON 2 | UNISON 4 |
  |---|---|---|---|---|
  | before | 1 | 0, 0, 0 · 21–22 % | 16, 6, 2 · 25–38 % | 5, 0, 3 · 26–33 % |
  | before | 4 | 0, 0, 0 · 26–28 % | 6, 8, 5 · 36–40 % | 17, 12, 17 · 58–59 % |
  | the kit, workers in MMCSS | 1 | 0, 0, 0 · 25 % | 0, 0, 0 · 24 % | 0, 0, 0 · 29–30 % |
  | the kit, workers in MMCSS | 4 | 0, 0, 0 · 27–28 % | 0, 0, 1 · 35–42 % | 0, 1, 2 · 52–53 % |
  | the kit, time-critical (`79a7019`) | 1 | 0, 0, 0 · 24–26 % | 0, 0, 0 · 23–25 % | 0, 0, 0 · 26–31 % |
  | the kit, time-critical (`79a7019`) | 4 | 0, 0, 0 · 26–27 % | 0, 0, 0 · 40–41 % | 0, 0, 0 · 39–41 % |

  The runs of the final build are the last two rows (DLL SHA-256 `3556e361…`). Before them, the
  same priority as a measurement's switch (`fac19d4`) gave, four instances at UNISON 4: 0, 0, 0
  dropouts, Real Time 39 %; at UNISON 2, six runs: 1, 0, 0, 0, 0, 0 at 33–40 %. And four instances
  at UNISON 2 with no worker at all: six runs with no dropout, Real Time 51–54 %.
- **Paced:**
  - **On the Linux reference machine** (the MC-79's `unison_bench`, as its R-POOL gives it: the engine as a host calls it, one host
    thread at `SCHED_FIFO`, 48 kHz, 20 s a run), before (`263bf1a`, main's pool with four
    workers) against after (this pool, `auto`) and after with no workers. At 128 and 256 frames
    and UNISON 1, 2 and 4, two rounds, the second in the opposite order. Under the exclusive
    timing lock, 21:21:54 to 21:34:55, after the other sessions held off for the window. Their
    work without the lock went on, so the load average was 12 to 32 at the starts. The after
    build predates the mend's move to the helper, which adds to the audio thread only a check at
    the block's end that these runs never take. Worst block in ms (rounds 1 and 2), late blocks
    (of 7,500 at 128 frames, 3,750 at 256), and the process's processor time in % of a core:

    | Frames | UNISON | Before (4 workers) | After (`auto`) | After, no workers |
    |---|---|---|---|---|
    | 128 | 1 | 1.90, 1.95; 0 late; 25–27 % | 1.95, 1.96 (0 workers); 0 late; 26–28 % | |
    | 128 | 2 | 2.00, 2.06; 0 late; 73–84 % | 2.15, 2.02 (1); 0 late; 52–59 % | 3.93, 3.88; 15, 44 late |
    | 128 | 4 | 2.26, 2.07; 0 late; 128–130 % | 2.02, 2.01 (3); 0 late; 119–122 % | 7.66, 7.89; 7,386, 3,614 late |
    | 256 | 1 | 3.14, 3.12; 0 late; 29–30 % | 3.17, 3.21 (0); 0 late; 28–30 % | |
    | 256 | 2 | 3.18, 3.24; 0 late; 84 % | 3.25, 3.21 (1); 0 late; 58–61 % | 6.17, 6.87; 14, 21 late |
    | 256 | 4 | 3.37, 3.36; 0 late; 134–140 % | 3.28, 3.31 (3); 0 late; 124 % | 12.48, 12.20; 3,597–3,701 late |

    No voice run was cut in any run, and the watchdog never demoted the thread. So the worst block
    is the same before and after, within 0.15 ms either way. After takes 20 to 26 points less of
    a core at UNISON 2 and 5 to 16 less at UNISON 4. Without its worker, UNISON 2 is late in 14 to
    44 blocks, so it keeps one (above).
  - **On the Windows machine instead** (the same bench, the release toolchain, its host thread in
    MMCSS's "Pro Audio" as a host's is; unpinned; two rounds in opposite order, 20 s each). The
    machine was otherwise idle (15 to 40 % busy at the start). Its figures are not to be relied
    on: UNISON 1, which has no worker in either build, varied from 0.6 to 3.0 ms mean at 256 frames
    and from 1 to 851 late blocks of 3,750 between rounds. That looks like the scheduler placing
    the bench's own thread on the hybrid processor's efficiency cores some of the time. Within
    that noise before and after are alike in the host thread's worst block; the process's
    processor time is lower after:
    - at UNISON 2 and 128 frames, 50 to 55 % of a core after against 78 to 79 % before;
    - at UNISON 4 and 256 frames, 142 to 180 % after against 144 to 165 %.
  - **The workers' priority, paced** (the same bench, the after build, time-critical against MMCSS
    interleaved, three rounds; voice runs cut at the deadline, late blocks):
    - UNISON 2 at 128 frames: time-critical 15, 240 and 0 cut (8, 142, 0 late); MMCSS 1, 323 and
      0 cut (2, 220, 1 late);
    - UNISON 4 at 256 frames: time-critical 0, 0, 0 cut (no block late); MMCSS 84, 4 and 4 cut
      (22, 0, 2 late).

    So time-critical cuts no more voices than MMCSS in a bench with no host's engine threads
    beside it.

**An independent review, 2026-11-04** (of `dfada07`; no blocker), and what was done on each
item, at `76a4042` (agent decisions, not separately approved, but for the owner's go to the
review):
1. **A seat kept when an ask was withdrawn while the helper started its pool** (UNISON back to 1
   meanwhile): the late pool was stopped but the seat never given up. `Crew::deliver` now gives it
   up when nothing is asked for, ready or let go
   (`an_ask_withdrawn_while_its_pool_starts_gives_up_the_seat`).
2. **Every share's move restarted every pool**, a pool of one worker included when its share went
   from six to three, the audio thread then playing every voice alone for a block or more. A pool
   now keeps the most it may have whatever its share (its ask, the voices less one, the cap) and
   is started again only when that and the share give another number of workers
   (`a_pool_is_kept_while_its_share_still_covers_it`).
3. **A voice that panicked on a worker left an offline caller waiting for ever** (the worker
   unwound without marking it). The worker now locks, plays and marks the voice inside a catch:
   a voice that panics unwinds with its lock held, so the lock is poisoned as on any thread, and
   the worker marks it failed and plays on. The voice is then failed for good: neither a worker
   nor the caller's thread (which only tries its lock) plays it again, so the panic does not come
   again, and the host's thread never meets it. The first fix (`90bd207` corrects it, after a
   second review) caught the panic outside the lock, which left the voice unpoisoned: the
   caller's thread could then play it and panic through the host's process call
   (`a_voice_that_panics_on_a_worker_is_failed_for_good`: no wait, one panic only, the voice never
   heard, the other voices playing on).
4. **Windows: the last core's record was dropped**: the reading needed the type's 80 bytes left
   where a core's record has 48. The records are now read as bytes, each by its own size, at least
   a core's, never past the end; the offsets are checked against the system's types when built
   for Windows (`every_cores_record_is_read`).
5. **64 seat files were held open for the process's life** (macOS's soft limit is 256 files a
   process). Only a held seat's file stays open now; the others are opened, tried and closed at
   each look (`only_the_seats_held_are_kept_open`, Linux).
6. **`Crew::follow` did not check the plan's generation**: a pool for an earlier plan with the same
   count and share was kept (playing the old voices), and an ask made before a new plan was never
   made again. A pool now carries its plan's generation and `Ask` the generation it is for; either
   for another plan counts as none (`a_new_plan_is_followed_whatever_the_ask`). `Ask` changed:
   `Waiting` and `Answered` carry the generation.
7. **Windows, a host in the real-time priority class**: there time-critical is 31, above the
   host's threads. In that class the workers take the lowest priority instead, 22, below the
   host's threads at 24 and up, rather than MMCSS; elsewhere time-critical (15) as before
   (`the_workers_sit_below_a_hosts_audio_threads`). An agent decision, the reviewer's
   recommendation to the owner, whose answer is awaited.
8. **Linux's priority** (`SCHED_FIFO` at 70, `plugin-kit-rt`'s) is left as it is: the owner's to
   decide.
9. **`tests/audio_thread.rs`'s check that the audio thread touches no seat file proved nothing**
   (its budget had no seat folder). It now has a temporary one, and also requires that both
   instances held their seats in it; it waits for the helper to give the seat up after the pool.
10. **The user's id** is `geteuid()` (it was read from `/proc` on Linux and from the temporary
    folder's owner on macOS, root where `TMPDIR` is unset); the seats' folder is checked with
    `symlink_metadata`, so a link put in its place is refused. The run counter's wrap is left.

Each of 1, 2, 3 and 5's tests fails without its fix and passes with it.

**A second review, 2026-11-04** (of `9de82b3`: 1, 2, 4 to 7, 9 and 10 confirmed fixed, with no new
race), and what was done, at `90bd207`:
- item 3's fix corrected (above);
- **a pool the system would not start kept its seat**: `Crew::start` took the seat, then the
  start failed and nothing gave it up. It gives it up now (`a_pool_refused_gives_its_seat_back`,
  which fails without it). The MC-79 starts its first pool through `Crew::start`, so this covers
  it too.
- the panicking voice's test first failed on CI's macOS runner: it assumed a worker would take
  the voice within 20 ms, and there the caller took it first. At `8690ac2` the voice panics only
  when a worker plays it, and the test runs until one has, then ten runs more (passed on 3 of
  the Linux reference machine's processors, as CI's runners have).

**Not tried:** macOS (CI's runners only); a hybrid processor on Linux; hosts other than Cubase
with this build; the CA-74 and the CA-72 on the crate.

## K-SKIN-PACK. Skin packs move from the CA-72 into the kit

**The owner, 2026-11-06:** "we absolutely should move the skin pack crates into the plug-in kit",
and every plug-in's skins are to be made this way from now on: anyone can make a look and
import it, and the plug-in's own looks are packs too.

**Decision:** the CA-72's `skin-pack` crate (its `main`, `4df5c8b`, the CA-72's R-SKIN-PACKS and
R-SKIN-KEYS) is here as `plugin-kit-skin-pack`, its code unchanged but for its name. One reader,
one set of checks and one signing key for every plug-in; a plug-in takes it as the other kit
crates, and may keep its old name in its code with `skin-pack = { package =
"plugin-kit-skin-pack", ... }`. A pack names its plug-in in its manifest (`plugin = "mc-79"`),
so a pack for one is never loaded by another. What stays in each plug-in: its layout (the
controls a pack places, in its `layout.toml`), its renderer, its built-in packs, the LOOK menu
and its user guide and starter.

- **The release gate** (the first-party key must be in the slot) is on for any of
  `IDLEFOUNDRY_`, `CA72_`, `CA74_` or `MC79_` `PUBLIC_RELEASE=1` or `REQUIRE_NOTARIZATION=1`,
  the variables the three plug-ins' packaging already sets; a new plug-in adds its prefix to
  `build.rs`.
- **The tests' files** that lived elsewhere in the CA-72 are here: its CC0 starter pack
  (`tests/fixtures/starter`) and URW Gothic Book with its licence (`tests/fixtures/urw-gothic`,
  for the font checks; a fixture, not in any binary).
- The `R-` references in the crate's comments are the CA-72's `docs/decisions.md`.

**Tested:** `cargo test -p plugin-kit-skin-pack --all-targets` (87 tests, all
passing), clippy and rustfmt clean, and the gate built with `MC79_REQUIRE_NOTARIZATION=1`, on
Linux.

**Not tried:** Windows and macOS (CI's runners); the CA-72 on the kit's crate (its own branch).


## K-CIRCUIT. The TR-808's circuit engine's foundation moves into the kit (`plugin-kit-circuit`)

**The owner, 2026-11-07,** asked that no tooling the plug-ins already have be written again ("make
sure you're not building the same tooling that might exist in our other emulator projects"). Three
plug-ins each keep a private circuit solver (the CA-72's nodal Newton, the MC-79's with its device
equations, the TR-808's pipeline from typed parts to a real-time model); asked where the shared one
should live, a new kit crate, public as the kit is: "a)". The MS-20 is its first new user; the TR-808
moves onto it on a branch of its own, which proves it bit-identical.

**Decision:** the foundation of the TR-808's engine (its plug-in's `olifant` crate, 808-plugin
`a1a0a9c`, with the performance rounds of its D131 to D136) is here as `plugin-kit-circuit`:
`la` (dense and complex linear algebra), `dev` (the devices' equations as ngspice 47 evaluates them:
Gummel-Poon, the diode with breakdown, the level-1 JFET, each with its charges; the op-amp's,
Schmitt's, comparator's and OTA's behavioural subcircuits), `net` (the parts as node equations),
`dc` (the operating point: SPICE's junction limiting, source and gmin stepping), `ss` (the state
space and its exact modal steps), `red` (balanced truncation), `run` (the stepper: the modes
advanced exactly, each device solved by Newton at the step's end), `over` (a decimator by two) and
`cancel` (stopping a long build). Four are byte-identical to their source (`la`, `red`, `run`,
`cancel`), `dc` differs by its trace's switch (`PLUGIN_KIT_CIRCUIT_DC_TRACE`) and a message, `over` by its
doc comment; the rest differ only at the boundary below.

- **The boundary.** The engine read the TR-808's parts, device cards and constants. Here they are
  the kit's own: `part` (the units, `Taper`, `Kind`, `Part`, a part's section by its id string),
  `devices` (the parameter types, the TR-808's from the MC-79's, and a `Library` of an
  instrument's cards by name) and `sim` (the behavioural models' constants, a pot's sections, a
  film capacitor's loss, SPICE's shunt). An instrument builds its network with `Net::build(parts,
  opts, &Circuit { library, rails })`, converting its own parts (its section enum by its id) as it
  writes them into its netlists. `Opts::cap_loss` defaults to no loss: the TR-808 passes its
  fitted loss.
- **What stays in the TR-808, for now:** its voices and builds, its capacitor loss and noise data,
  its sequencer's constants, its model fingerprint, the `phase-cost` scopes (they attribute time to
  its eleven voices) and the light curves (`live/curves.rs`, whose groups and tables name its parts).
  **Staged, not left for good:** the reduced stepper (`fast`) and most of the live engine (`live`)
  are generic numerical machinery (the review, below); they move when an instrument needs them,
  with the live engine's strike-and-ring life cycle separated from its numerics.
- **What an instrument whose parts follow this format must add or convert** (the MS-20's, checked
  by the review): a JFET's junction potential (fixed at 1 V in `dev`; the MS-20's cards use 2 V)
  and its ohmic contacts; an op-amp's load-corrected slew; kinds for CMOS (MOS level 1, the MC-79's
  equations), rheostats, key contacts, subcircuits and regulators; and a part's package instance,
  without which two packages' internal transistors would share internal node names (`net::el`).
  A pot's position here is the knob's, turned into the track's fraction by its taper; an
  instrument whose position is already the electrical fraction passes taper B.
- **One behaviour added:** `ss` no longer calls a network singular when it has no algebraic part
  (every unknown with a capacitor); every TR-808 network had one.
- **The tests' cards:** nine of the TR-808's device cards are kept as test fixtures, in no
  instrument's library.

**Tested:** `cargo test -p plugin-kit-circuit --all-targets` (the engine's ten tests, the Jacobians
against central differences among them, and three generic networks against their closed forms: an
RC low-pass stepped exactly within 1e-9 V, a diode clipper's operating point within 1 uV of the
diode equation, a transistor stage's base-referred gain within 0.3 % of the hybrid-pi model's with
the card's series resistances), clippy and rustfmt clean, on Linux; CI's Linux, Windows and macOS
runners pass (pull request #22).

**Reviewed** independently (another vendor's agent, fresh context, given the source and the branch):
the move is faithful (the four modules byte-identical, `dc`, `over` and the rest changed only as
recorded, no default or constant changed silently, no private data); its findings, the boundary's
gaps above, the staging of `fast` and `live`, and a transistor test that passed with the card's base
resistance removed, are recorded or fixed (the test now takes the hybrid-pi gain with the card's
base and emitter resistances and holds it within 0.3 %; with the base resistance removed from the
engine it fails by 2 %).

**Not tried:** the TR-808 on the kit's crate (its own branch, next); the MS-20's first use.

**Merged** on the owner's go, 2026-11-07: "yes, please merge".

## K-CIRCUIT-MS20. What the MS-20 needs of `plugin-kit-circuit`: MOS level 1, a JFET's PB and contacts, the op-amp's slew load and clamp

**Agent decision, 2026-11-07,** for the MS-20, the crate's second instrument (its real-time stage;
K-CIRCUIT's review listed what its device cards need). Each addition leaves every existing card's
behaviour as it was, so the TR-808's renders do not move:

- **MOS level 1** (`devices::Mos`, `dev::MosP`, `part::Kind::M`, drain, gate, source, bulk;
  `Library::mos`): ngspice's `mos1load.c` with GAMMA 0, the channel's Shichman-Hodges current in
  normal and inverse mode, and the bulk-source and bulk-drain junctions with ngspice's own branches
  (`is (e^(v / vt) - 1) + gmin v` above -3 vt, `gmin v - is` below). Left out, with its bound: the
  gate's Meyer charge from TOX (about 0.35 fF for the MS-20's CD4007 at W = L = 1 um, against the
  10 pF its cards give each input). Its controls are stepped by at most 0.5 V a Newton iteration
  (vgs, vds) and its junctions limited as SPICE's.
- **A JFET's built-in potential and ohmic contacts** (`Jfet::pb`, `rd`, `rs`): the gate junctions'
  depletion charge takes the card's PB instead of the fixed 1 V; RD and RS are internal drain and
  source nodes, as ngspice adds them. The TR-808's cards: PB 1, no contacts.
- **The op-amp's slew load and clamp** (`OpAmp::sr_load`, `clamp_g`, `clamp_knee`): the internal
  current limit is `sr cx (1 + rout / sr_load)`, as the MS-20's macromodel writes it; the clamp's
  conductance and knee are the card's instead of `sim::OPAMP_CLAMP_G` and `OPAMP_CLAMP_KNEE` (0.1 S,
  0.02 V; the MS-20's 0.01 S, 0.01 V). The TR-808's cards: `sr_load` infinite, the old constants.

- **SPICE's `rshunt` as an option** (`Opts::rshunt`): the network has put 1e12 ohm from every node
  to ground, as the TR-808's netlists write it; the MS-20's write none. `Some(sim::RSHUNT)` is the
  default, so the TR-808's networks are unchanged; `None` leaves it out.
- **ngspice's junction start, as an option** (`dc::operating_point_with` and `dc::Init`): each fresh
  Newton start (plain Newton, source stepping's first step, gmin stepping's first) can evaluate its
  junction devices first at ngspice's `MODEINITJCT` voltages (`Dev::init_junctions`: a diode and an
  emitter junction at their critical voltage, a collector junction at 0, a JFET's gates at -1 V, a
  MOS transistor at its threshold with its bulk junctions at -1 V) instead of at the starting nodes'
  voltages. Found on the MS-20's first network: the KLM-307's LM13600s put a diode from a node to
  the -15 V rail, which from 0 V starts 15 V forward, from where Newton comes down one thermal
  voltage an iteration and no operating point was found; with the junction start it converges in
  35 iterations and matches ngspice. `operating_point` keeps `Init::Nodes`, so the TR-808's
  operating points are unchanged.

**Reviewed** independently (another vendor's agent, given ngspice 47's source): the MOS equations,
the JFET's PB and contacts and the op-amp's limit and clamp match ngspice and the MS-20's netlists;
its findings are fixed: the P-channel's junction limiting had the wrong polarity (the network now
gives the device its controls and takes its currents in its own polarity, as `mos1load.c` works,
so a forward junction is positive for every type), the junctions' exponent lacked ngspice's cap at
709, and the tests checked consistency more than fidelity (they now hold the device to ngspice's
own numbers, below). Recorded, not changed: the JFET's gate leakage below -5 vt is constant here
where ngspice's is a cubic extension below -3 vt (from the TR-808's engine; correcting it would move
the TR-808's renders, so it waits for a change of its own).

**Tested** against ngspice 47 (omarchy, 2026-11-07), its numbers kept in the tests:

- **MOS:** both polarities' terminal currents at eight bias points (cut off, linear, saturated,
  inverse linear and saturated, the bulk-source junction forward, deep linear) within 1e-12 of
  ngspice's, from an operating point of cards written as the MS-20's CD4007's (`LEVEL=1 VTO=1.5
  KP=0.36e-3 LAMBDA=0.01 TOX=100n`, W = L = 1u, each terminal held by a voltage source); the
  Jacobian against central differences; a 20 V forward excursion finite.
- **A JFET with contacts and PB 2** (`VTO=-0.8 BETA=1.6e-3 LAMBDA=0.005 PB=2 RD=10 RS=1000`), 15 V
  through 100 ohm into its drain, its gate at 0, -0.3 and -0.6 V: the drain within 1e-12 V of
  ngspice's (`rshunt=1e12`, RELTOL 1e-12).
- **A CMOS inverter** of those MOS cards: switching at half its supply within 1 uV; and with 100 nF
  on its output, its input ramped 0 to 15 V over the third sample at 192 kHz, against ngspice's
  transient (Gear order 2, 0.05 us steps): the stepper converges on it at second order (0.41,
  0.099, 0.023, 0.0058, 0.0014 V at 1, 2, 4, 8 and 16 times the rate), as a 15 V edge in under ten
  samples is its step's error, not the device's.
- The junction start: a diode to a -15 V rail found from the junctions in a few iterations, at the
  diode equation's anode within 1 nV, and at the same point from the nodes.
- The op-amp's limit with a slew load; every Jacobian; twenty tests, clippy and rustfmt clean,
  on Linux.

## K-CIRCUIT-LIVE. The TR-808's live engine and reduced stepper move into the kit; MOS limiting as ngspice's; a failed sample taken again

**The owner, 2026-11-07,** chose the order for the MS-20's real-time model: first the TR-808's
remaining performance engines, staged by K-CIRCUIT to "move when an instrument needs them" ("1.
Yes, do it."), then fewer ports at the same circuit.

**Decision:** `live` (the live engine: the linear part's modes packed, Newton over the devices'
controls alone with its Jacobian kept while they stay near, Woodbury corrections, Newton by blocks,
the pots folded in exactly, the switches' rounds, sub-steps at a source's edge) and `fast` (the
reduced ring) are here, from 808-plugin `a1a0a9c`, with `serial::array` (serde for the devices'
fixed arrays). Changed in the move, and nothing else:

- **The TR-808's names:** its study switches read `PLUGIN_KIT_CIRCUIT_*` (were `OLIFANT_*`); its
  `phase-cost` scopes (they attribute time to the TR-808's voices) are left out; its light curves
  (`live/curves.rs`, an `impl Live` that names the TR-808's parts and reads the engine's private
  state) stay in the TR-808. **Staged:** the TR-808, when it moves onto the kit, needs a way for
  its curves to reach that state (a generic table-ring interface here, or the fields it reads made
  public); decided then, on its own branch, which proves its renders bit-identical.
- **The bit-identity test** (the baseline step against the x86-64-v3 copy over 4096 samples of
  eight transistor stages) is the TR-808's, its parts written as the kit's.

**Agent decisions, 2026-11-07** (not separately approved), found on the MS-20's EG2 (two CD4007
packages and a CD4069, 23 MOS transistors, the hold latch two inverters closed by 10 Mohm):

- **MOS controls limited as `mos1load.c` limits them** (`dev::MosP::limit`, through
  `run::limit_controls` wherever the engines limit a Newton step): the gate-source voltage (the
  gate-drain in inverse mode) by `DEVfetlim`, the drain-source by `DEVlimvds`, then the junction on
  the source's side by `DEVpnjlim` and the other made from it, so `vbd = vbs - vds` holds.
  K-CIRCUIT-MS20 limited each of the four controls alone, vgs and vds by 0.5 V a step: on a CMOS
  latch at its snap Newton then cycled between two drain voltages 0.5 V apart, every step capped,
  and the latch's output stuck at 5.47 V with its input at 15 V (on the full stepper at 1/64 of a
  48 kHz sample too). Only MOS transistors change: every other device is limited control by
  control as before, so the TR-808's arithmetic is unchanged. The operating point (`dc`) keeps its
  own limits (the MS-20's operating points already match ngspice's, K-CIRCUIT-MS20).
- **A failed sample taken again in sub-steps** (`Live::set_retry`, off by default): each sample's
  state is saved at its start (room made when it is turned on: nothing allocated on the audio
  path); a whole sample's Newton solve not converged after 24 iterations (twice the restart's 12)
  is given up, the state restored (Newton's Jacobian made again, each device evaluated again) and
  the sample taken in the sub-steps of a source's edge (the fourth of `with_levels`' sub-step
  counts), its sources on the line between their values at its start and end. SPICE cuts its
  time step the same way when Newton fails. A latch's regeneration can be faster than a sample,
  and at its fold no step of a microsecond converges (its transistors, not its capacitances, rule
  the step's equations there), so a sample with one is taken again in tens of sub-steps.

**What it buys the MS-20** (deliverable 1 of its real-time brief; one run each on omarchy at nice 19,
not under the timing lock, the load average 4 to 25 from other work):

| Path | Controls | Full stepper | Live | Live, Newton by blocks |
|---|---|---|---|---|
| REV 1 filters and VCA, 192 kHz | 42 | 56 us a step | 7.5 us | 9.8 us (with the `prof` timers) |
| REV 2 filters and VCA, 192 kHz | 152 | 1098 us | 258 us | 76 us |
| EG2, 48 kHz | 127 | 329 us a sample | 29 us | 18.6 us, worst 256-sample block 63 ms |

Against ngspice: the filters' harmonics as the full stepper's (REV 1 within 0.035 dB, REV 2 0.041
dB); live within 4 uV of the dense solve with blocks. EG2 with the MOS limiting and the retry: no
step capped (217 before), within 9 mV of ngspice at `eg2_vca` over 36 s (0.34 V off at the
retrigger before) and 19 mV at the switching node `eg2_reverse` (5.8 V before). Still above the
MS-20's budget (about 21 us a sample for the whole voice): fewer ports is next.

**Tested:** `cargo test -p plugin-kit-circuit` (23 tests): the bit-identity test; the live engine
against the full stepper on a transistor stage driven by a 10 mV sine (within 3e-8 V, first figure
1.0e-8); the CMOS latch at 48 kHz, whole samples on both engines with no step capped, within 0.05 V
of the full stepper at 1/64 of the sample (first figure 0.033 V, the snap's sample); the latch at
8 kHz, where the snap fails one whole sample on either engine: with the retry none capped, the
sample taken again once, within 5e-4 V of the full stepper at 1/1024 of the sample (first figure
3.1e-4 V of 15 V). Clippy and rustfmt clean, on Linux.

## K-CIRCUIT-OTA. The transconductance amplifier's gain, high-current knee and input currents

**The owner, 2026-11-07,** asked for fewer ports at the same circuit for the MS-20's real-time
model ("go on with option 2"): each LM13600 section of its REV 2 filters (13 transistors and 4
diodes, 30 controls) as one transconductance amplifier, fitted to its transistors and checked
against them.

**Agent decision, 2026-11-07** (not separately approved): `devices::Ota` gains three fields, each
of which leaves the BA662's arithmetic unchanged at its value there (a test holds the ideal
device to the old formula, bit for bit, and to its two outputs):

- `gain`: the output's full scale per unit bias current at low currents (1 for ideal mirrors).
  The MS-20's LM13600 sections give 0.959 (TI's LM13700 equivalent circuit on the MS-20's cards).
- `i_knee`: the full scale is `gain * Iabc * (1 + Iabc / i_knee)`; infinite for none. In those
  sections the mirrors' transistors lose gain at high current (their `IKF`) and their matched
  diodes do not, so each mirror's ratio rises with the current: 0.959 at 1 uA, 0.978 at 100 uA,
  1.17 at 830 uA, the top of the MS-20's cutoff dial.
- `beta_in`: the input pair's current gain; finite, each input draws `Iabc (1 +- tanh) / (2
  beta_in)` to V- (two more outputs, no more controls). In the MS-20's 220 ohm input dividers
  they take about 0.3 % of the transconductance, which its filters' resonance shows.

**Tested:** the device's Jacobian against central differences with all three, up to a bias current
past the knee; the ideal device's outputs and Jacobian equal to the old formula's.
