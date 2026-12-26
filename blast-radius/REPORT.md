# plugin-kit blast radius

**Two blind repins fail against the captured main.** The 808 plugin branch needs four editor crates that main lacks. IF-20 constructs an OTA with three fields that main lacks. The current pins pass the same focused checks. The CA-72 and CA-74 note queues are safe to carry forward from their current pins to this main. The kit's queue tests and both consumers' note tests passed against the same queue source.

## What it does

plugin-kit supplies the Rust plugin framework, window and pixel presentation, standalone audio and MIDI, shared parameters and MIDI Learn, scheduling and queues, and circuit tools. A Git pin can select both Rust crates and the C++ sources that package the Audio Unit. Some products override parts of that dependency graph with local copies or registry packages. The version of the kit alone cannot identify which code ships.

The main under review is `bc57597bfd9239f1ed9d8b22435ece9c53556a77`. It matched live `origin/main` and the starting commit of this thread branch. The primary checkout's local main was `729103aa5647ed2799587fe06f8535070635256d`, 11 commits behind. That delta adds the circuit engine and leaves the wrapper, X11 vendors, queue, scheduler and pool sources byte-identical. The important comparisons are each consumer's pin against current main, and the consumer's selected copy against that pin.

### Downstream revisions

Paths in the table and risks are relative to the named repository at the pinned commit. The main rows use the live origin heads confirmed with `git ls-remote`. The local rows record divergent checked-out or local main branches. These are the five product repos requested.

| Repo and ref | Consumer commit | Kit source selected in manifests and lockfile |
| --- | --- | --- |
| CA-72 origin/main | `bd7f5ad8082c73f67ca5702effa574dd42316102` | `91faf69` for materials, queue, stereo, standalone and its CPAL. `b29434f` for skin pack. Local NIH-plug, baseview, softbuffer and AU sources. `Cargo.toml:41`, `crates/ca72-panel/Cargo.toml:14,20`, `crates/ca72-plugin/Cargo.toml:67-74,92`, `scripts/auv2.sh:18,37-41`. |
| CA-72 local main | `edf1c7213d19254e5146123959be00fc7cfb2ede` | No kit Git dependency. Local NIH-plug and local analysis, RT and SPICE crates. `Cargo.toml:15-24`. |
| CA-74 origin/main | `34f039007e069b685db2d9465f1503468d4defdc` | `41eb9d1` for NIH-plug, baseview, kit crates and patched softbuffer. `729103a` for skin pack. `Cargo.toml:30-40,61-62`, `crates/ca74-panel/Cargo.toml:18`, `Cargo.lock:2465-2467`. |
| CA-74 local main and checked-out topic | `35c2adb741a64188eab69bfb62ec631e2ea50682` and `6aadfb32ec908aa73bfa6f85511dc040b49ec409` | Both use `a0de4f2` for the kit dependency group and patched softbuffer. `Cargo.toml:24-34,49-50` in both. |
| IF-20 main | `035709653590ccabeccd6e5945c1c8dcb94a507e` | `729103a` for stereo, NIH-plug, baseview and softbuffer. `15e79be` for lab analysis and SPICE. `f3973be` for circuit. `Cargo.toml:14-21`, `crates/if20-plugin/Cargo.toml:15-30`. |
| 808 plugin | `e4e7e48dee920f85c3eeee6f18aa1fe9744544c9` | `eceb990` for the Rust wrapper, editor dependencies, RT, SPICE and other kit crates. Local C++ wrapper and SDK. `Cargo.toml:20-38`, `scripts/auv2.py:45-52`. |
| 808 main | `e501d3169f522f23c493331226f9b51ebaa76451` | `15e79be` for lab SPICE and RT. `Cargo.toml:15-20`, `crates/tr808-lab/Cargo.toml:13-14`. The `808-circuit` checkout points to the same commit. |
| MC-79 main | `647b8de3142236df7cbf213c703e02f533ce6686` | `729103a` for kit crates, NIH-plug and baseview. Cargo resolves softbuffer 0.4.8 from the registry. `Cargo.toml:24-31`, `crates/mc79-plugin/Cargo.toml:33-38`, `Cargo.lock:2352-2354`. |

`git rev-list --left-right --count <pin>...bc57597` returned the following. The columns count commits reachable only from the pin and only from main.

| Kit revision | Pin only | Main only |
| --- | ---: | ---: |
| `91faf69ae98045b9c1d3b4846c7831262353be98` | 1 | 46 |
| `b29434f4355c6ca798442805ad0f6bea00270574` | 0 | 12 |
| `41eb9d15095884d9658d2da717d8bcdfda1fc21a` | 0 | 34 |
| `a0de4f2c7abe1f18fd74dffe63a0b481794c0415` | 0 | 46 |
| `15e79be7117aa4a047205c07d2a3fed2344bc30e` | 0 | 127 |
| `f3973bea670d984731f75a36402e190da76a485f` | 1 | 0 |
| `729103aa5647ed2799587fe06f8535070635256d` | 0 | 11 |
| `eceb990d1060dcfd63be89af800c8a00041ec9c1` | 20 | 11 |

A shallow scan of top-level Cargo manifests also found **Olifant** local HEAD `6e2a09c1ca878bd43db3db2a9efc78275c852fd2` and cached origin/main `5d217f7a2df085d1053e7b1f70d138ccb4344a8d` already on kit main for NIH-plug, stereo, baseview and softbuffer (`Cargo.toml:21,24,29-30)). **Resonator** HEAD `2a451b8b744ef76228de2ca2ba2aa893ac638758` uses `c46f7a1fa5ef2929a60bef61e77947ce6d760805` for those GUI dependencies except stereo, plus standalone, analysis and agent (`Cargo.toml:31-38,46`). That pin is 31 commits behind. **Delay Circuits** HEAD `0e1e9c85320c7dd4d189ecbb93e46642eff53693` pins SPICE at `15e79be` (`Cargo.toml:15`), and the **ARP 2600 circuit lab** HEAD `de01d1c7ea528c72b06ffb699dbfbc2c3389640c` pins SPICE at `759fd595c03dd2cec3f6e57ea74fac28b62295cd`, 29 behind (`Cargo.toml:17`). These were manifest checks. Their transitive graphs and runtime behavior are unproven.

## The facts that determine whether a repin is safe

**1. Main lacks APIs selected by the 808 and IF-20 pins. Level 4.** `./blast-radius/prove-pins.py` reads the pinned downstream manifests, resolves the 808's four actual kit package manifests with offline Cargo metadata, and compiles IF-20's exact `LM13600_OTA` declaration against the complete `devices.rs` at both revisions. Cargo uses path dependencies pointed at exports of the immutable trees. The expected failures are checked by crate name and compiler diagnostic. This proves the package and Rust type boundaries. Full consumer builds and circuit renders are unproven.

```text
808 eceb990d1060dcfd63be89af800c8a00041ec9c1: resolved all four editor packages
808 bc57597bfd9239f1ed9d8b22435ece9c53556a77: error: failed to load manifest for dependency `plugin-kit-editor-state`
808 main tree: all four editor packages absent
IF-20 f3973bea670d984731f75a36402e190da76a485f: real LM13600_OTA declaration compiles
IF-20 bc57597bfd9239f1ed9d8b22435ece9c53556a77: rustc E0560 for gain, i_knee, beta_in
```

**2. The queue and downstream note producers agree on publication and overflow. Level 4.** `./blast-radius/prove-note-queue.sh` checks source equality at both product pins, runs the kit's deterministic preempted-producer and full-queue tests, then links each product's real `local_notes.rs` tests against the main queue. Rejected pushes advance the local note generation so a dropped NoteOff does not strand a note. The tests cover queue wrap, stale publication, and preserving physical notes when a local source releases. The callback deadline under a DAW and other OS or architecture memory models are unproven.

```text
plugin-kit main bc57597bfd9239f1ed9d8b22435ece9c53556a77

running 2 tests
test tests::preempted_producer_does_not_publish_or_block_consumer ... ok
test tests::replacing_full_queue_keeps_fifo_and_never_duplicates ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

ca-72 bd7f5ad8082c73f67ca5702effa574dd42316102, kit 91faf69ae98045b9c1d3b4846c7831262353be98 matches main queue source

running 6 tests
test tests::a_local_note_carries_its_velocity ... ok
test tests::concurrent_publication_preserves_complete_events_and_per_producer_order ... ok
test tests::only_the_matching_standalone_token_can_finish_a_request_and_wrap_skips_zero ... ok
test tests::overflow_invalidates_pending_attacks_without_needing_queue_space ... ok
test tests::queue_wrap_and_resumed_stale_producer_never_revive_a_released_note ... ok
test tests::releasing_one_source_preserves_the_other_sources_pitch ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

ca-74 34f039007e069b685db2d9465f1503468d4defdc, kit 41eb9d15095884d9658d2da717d8bcdfda1fc21a matches main queue source

running 6 tests
test tests::a_standalone_panic_is_finished_only_by_its_own_token ... ok
test tests::concurrent_publication_preserves_complete_events_and_per_producer_order ... ok
test tests::overflow_invalidates_pending_attacks_without_needing_queue_space ... ok
test tests::queue_wrap_and_resumed_stale_producer_never_revive_a_released_note ... ok
test tests::releasing_one_source_preserves_the_other_sources_pitch ... ok
test tests::the_panic_s_generation_wraps_past_zero ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

```

## Risks

| How it breaks | Likelihood and cost | Evidence and cheapest check |
| --- | --- | --- |
| **808 loses its editor, preset library and settings dependencies on a blanket repin.** A build using 808 main would miss this because that branch only builds the lab dependency set. | Certain on a blanket repin to captured main. Plugin build stops at dependency resolution. | Level 4 above. 808 plugin `Cargo.toml:30-38`, `crates/drum-plugin/src/editor.rs:20`, `crates/drum-panel/src/render.rs:4-6`. Run the pin probe before changing the branch pin. |
| **IF-20 cannot build against the main OTA type.** Its Hi engine also reads the pin-specific fitted values. The kit's circuit crate name and version do not distinguish the APIs. | Certain on a blind repin of the circuit dependency. Build stops. A mechanical change that removes the fields can change the filter model. | Level 4 for the compile failure. IF-20 `crates/ms20/src/adapt.rs:167-179` and `hi/rev2.rs:3124,3248,3279` under the same `src/` directory. Kit `crates/plugin-kit-circuit/src/devices.rs:129-140` on main and `:129-149` on `f3973be`. Filter response after an API port is unproven. Compare an LM13600 render before changing the fit. |
| **X11 changes can land in the wrong copy or change focus behavior when they reach the right copy.** CA-72's local softbuffer and CA-74's older pin lack the final flush in kit main. CA-72's local baseview handles Caps Lock for preset text, which the kit's letter path lacks. Main also delivers direct focus transitions to a parented child, which CA-74 uses to cancel text entry, close menus and release notes. | Repinning CA-72's current Git kit dependencies leaves its GUI copies in place. Wholesale replacement loses the Caps Lock fix. A CA-74 update changes focus handling and final presentation. Host-dependent cost ranges from missing text or a stale final frame to a stranded note or gesture. | Level 2 for runtime behavior. CA-72 `third_party/baseview/src/x11/keyboard.rs:49-54,420-434` and `third_party/softbuffer/src/backends/x11.rs:501-512`. Kit `third_party/baseview/src/x11/keyboard.rs:35-49`, `src/x11/event_loop.rs:325-371` under the same baseview root and `third_party/softbuffer/src/backends/x11.rs:510-516`. CA-74 `crates/ca74-plugin/src/editor.rs:3849-3860,4606`; its pinned baseview focus handler is at `third_party/baseview/src/x11/event_loop.rs:323-342`. Host reproduction is unproven. Test a parented editor using the resolved dependency. |
| **Cargo's source and feature resolution vary by product.** CA-74's version-only softbuffer entry selects the workspace's Git patch. MC-79's version-only entry selects registry softbuffer. Updating the kit leaves MC-79 on the registry copy, whose fixed macOS Objective-C observer name can collide with a second unpatched plugin binary in the same process. IF-20 and the 808 take `x11` plus `x11-dlopen`. CA-72, CA-74 and MC-79 take `kms` plus `x11`. NIH-plug's legacy standalone feature pulls in JACK. Its production standalone is a separate dependency path. | Source selection is confirmed. The macOS collision depends on loading two unpatched binaries in one process. It can prevent the second editor from opening. Accidentally enabling legacy standalone can add a build-time system dependency. | Level 2 for runtime. CA-74 `Cargo.toml:61-62`, `crates/ca74-plugin/Cargo.toml:67-70`; MC-79 `Cargo.lock:2352-2354`, `crates/mc79-plugin/Cargo.toml:33-38`; registry softbuffer 0.4.8 `src/backends/cg.rs:28-30`; kit `third_party/softbuffer/PATCHES.md:24-39,52-54` and `third_party/nih-plug/Cargo.toml:14-32`. IF-20 `crates/if20-plugin/Cargo.toml:17,30`; 808 `Cargo.toml:38`; CA-72 `crates/ca72-plugin/Cargo.toml:16-20,74`. Run the locked, target-specific feature graph check below. The host collision and standalone builds are unproven. |
| **The AU build can package a different C++ wrapper than the Rust update assumes.** CA-72 and 808 take local C++ sources. CA-74 takes the first NIH-plug manifest in Cargo metadata. MC-79 filters to the kit Git source and prints every matching root, so a second revision would produce an invalid multiline path. A private occlusion capability depends on the same literal in C++ and Rust. The editor uses it when macOS hosts the AU out of process. | Low with today's single NIH-plug entry and matching wrapper code. A second wrapper source can fail packaging, and an extension mismatch can leave a hosted editor blank on reopen. | Level 2 for behavior. CA-72 `scripts/auv2.sh:18,37-41`, 808 `scripts/auv2.py:45-52`, CA-74 `scripts/auv2.sh:30-43`, MC-79 `scripts/auv2.sh:32-43`. Kit `third_party/clap-wrapper/include/clapwrapper/native-window-occlusion.h:10`, `third_party/clap-wrapper/src/detail/auv2/auv2_base_classes.h:626`, `third_party/clap-wrapper/src/clap_proxy.cpp:561`, and `third_party/nih-plug/src/wrapper/clap/wrapper.rs:103,1980`. CA-72 and CA-74 `crates/ca72-plugin/src/editor.rs:6360` and `crates/ca74-plugin/src/editor.rs:3791`. Assert exactly one selected wrapper path and compare the extension literal before building. AU runtime is unproven. |
| **Projects and automation can break independently.** Save files key plain, unmodulated values by string ID, use stable enum IDs where declared, and store each persisted field as a JSON string. CLAP prefixes the payload with an eight-byte little-endian length. VST3 writes the payload directly. AU stores the framed CLAP bytes in its state and discards the CLAP load result. Standalone has its own plain JSON path. Turning on `zstd` keeps reads of old plain state but changes bytes old readers expect. Changing the ID hash or normalization can break old automation even when saved state restores. The CLAP and VST3 wrappers also use the product's sample-accurate setting to decide where to split blocks around automation. | Conditional on changing IDs, mapping, serialization or the compression feature. High cost because saved projects may reopen with defaults and automation can silently move a different value. | Level 2. Kit `third_party/nih-plug/src/wrapper/state.rs:15-52,85-122,134-159,174-181,228-236,245-289`, `wrapper/clap/wrapper.rs:3263-3306`, `wrapper/vst3/wrapper.rs:423-442,476-486`, `wrapper/standalone/production.rs:153-174`, `wrapper/util.rs:39-51` `wrapper/vst3/inner.rs:223`, `params/range.rs:65-123`, and the automation paths in `wrapper/clap/wrapper.rs:2121-2144` and `wrapper/vst3/wrapper.rs:998,1075` (all under that NIH-plug `src/` root), and `third_party/clap-wrapper/src/wrapasauv2.cpp:425-438,1537-1539,1573,1655-1667`. CA-72 opts into sample-accurate automation at `crates/ca72-plugin/src/lib.rs:647`. CA-74 sets it false at `crates/ca74-plugin/src/lib.rs:552`. Check old bytes, read back a sentinel parameter and persisted field, and check automation by its existing ID. Host restore is unproven. |
| **Relaxing callback guarantees can drop audio or leave notes stuck.** CA-72 and CA-74 drain a bounded batch at block start. A queue retry or an incorrectly reported success can defeat the generation-based fallback. MC-79 also calls the worker pool on its callback. Adding blocking I/O or moving worker teardown there can cause an underrun. Seat filenames and their numbered directory form a cross-process protocol for old and new instances sharing worker credits. | A plausible regression when replacing the queue or changing scheduling. High cost at low buffers. Different seat directories can cause hosts to oversubscribe cores across processes. | Queue and note modules level 4. Kit `crates/plugin-kit-queue/src/lib.rs:50-108`; CA-72 `crates/ca72-plugin/src/local_notes.rs:64-84` and `src/lib.rs:511-529`; CA-74 corresponding paths `:72-92` and `:449-469`. Pool and host timing level 2. MC-79 `crates/mc79-plugin/src/engine.rs:1044,1605`; kit `crates/plugin-kit-pool/src/crew.rs:243-267`, `src/pool.rs:395-455,518-523`, `src/seats.rs:41-65,120-145` under the same kit crate, and `third_party/nih-plug/src/wrapper/util.rs:202-213`. Use the existing pool callback test for allocation and I/O checks and run a mixed-version two-process test if changing seat accounting. Host timing and mixed-version seat behavior are unproven. |
| **808 settings and preset files can disappear or be rewritten incorrectly after adopting shared editor code.** These are TOML files with format numbers, overlay identity and atomic replacement. They are independent of the DAW state chunk. The 808 also still owns its local live engine. A circuit fix in main does not reach that copy. | Conditional on changing editor persistence or moving the 808 to kit circuit. A format or directory change can hide saved presets and settings. An unreviewed solver port can alter published renders. | Level 2. 808 `crates/drum-plugin/src/settings.rs:53-56,328,358,378-379`, `crates/drum-plugin/src/presets.rs:13,86,125`, `crates/drum-model/src/lib.rs:19` and `src/live.rs:499` in the same model crate. Kit `eceb990` `crates/plugin-kit-settings/src/lib.rs:83-94,137-156` and `crates/plugin-kit-library/src/lib.rs:523-542`. Main `docs/decisions.md:1427-1443` records the live engine move and the 808-only parts. Read and update a copy of an existing settings file and overlay. Compare one known drum render on any solver port. Both are unproven. |

## Cleared

- **Current-main wrapper changes for the `729103a` cohort.** The full `third_party` tree is `02b0425476f07e5d56c1f65881f4ce85b6634092` at `729103a`, `eceb990` and `bc57597`. `git diff --exit-code 729103a bc57597 -- third_party scripts crates/plugin-kit-{learn,queue,rt,pool,stereo,standalone}` exited zero with no output. IF-20 and MC-79's kit-hosted wrappers receive the same code at this main. That comparison covers the wrapper source and leaves the IF-20 circuit and MC-79 registry dependencies as described above.
- **State schema source drift.** `git rev-parse <rev>:third_party/nih-plug/src/wrapper/state.rs` returned `62b166a4f67ce91f3930abdfe1dd807fad684a70` across every kit pin in the table that supplies NIH-plug and both CA-72 local NIH-plug trees. This is a byte comparison. CLAP/VST3 wrapper behavior, the consumer migration hooks and host state restores still have their own compatibility tests.
- **C++ vendor drift at the captured copies.** `git rev-parse <rev>:third_party/<vendor>` produced matching CLAP and AudioUnitSDK tree IDs for CA-72, 808 and kit main. CA-72's and 808's `clap-wrapper` trees both resolve to `f8c6debea9588d818c21c83e980bee6c4f06ae73`. Kit main resolves to `f1ca1c747c07edfaa2db72b0d4703b9f45321b04`. `git archive` and `diff -qr` narrowed the difference to `PATCHES.md`, tests and one comment in `src/detail/auv2/process.cpp:596-603`. No C++ runtime difference was found in that comparison.
- **Draft PR #26 scope.** The draft is pinned at `c867ba917c8aa59ed6c41458c558609b24624111`. `git diff --name-only bc57597 c867ba9` returned `README.md` and `third_party/softbuffer/src/backends/x11.rs`. The X11 diff extracts MIT-SHM damage geometry checks and adds boundary tests. Its signed-coordinate check still implies the unsigned source-coordinate limit because `Rect` origins are unsigned. The existing thread owns its Xvfb and non-display verification. [Issue #25](https://github.com/idlefoundry/plugin-kit/issues/25) · [Draft PR #26](https://github.com/idlefoundry/plugin-kit/pull/26).

## Before you merge

1. **For a pin change**, run `./blast-radius/prove-pins.py`. Keep the currently required editor and circuit APIs in the candidate commit or migrate the affected downstream calls first. When testing a proposed update, resolve the candidate in the actual 808 `plugin` and IF-20 workspaces with `cargo metadata --locked --format-version 1`, then run `cargo check --locked -p drum-plugin` and `cargo check --locked -p ms20` in their respective workspaces.
2. **For X11 or AU changes**, use `cargo tree --locked --target x86_64-unknown-linux-gnu -e features -i softbuffer` in each GUI consumer to identify the effective source. On the product that adopts the change, open a parented X11 editor, type with Caps Lock, change focus with a key or gesture held, and check that the last frame appears even after the editor goes idle. For AU packaging, check the selected C++ tree and capability string, then reopen the AU in an out-of-process host and read back a known state value. The kit-only Xvfb checks already belong to #25/#26.
3. **For state or parameter changes**, run the existing CLAP host cases at CA-72 `crates/ca72-plugin/tests/clap_host.rs:872` and CA-74 `crates/ca74-plugin/tests/clap_host.rs:560`. These exercise old-state migration plus automation and MIDI Learn persistence, respectively. Include an AU sentinel readback when changing envelope or bridge code, since AU restore status can report success when CLAP rejects the state.
4. **For a queue or scheduling change**, run `./blast-radius/prove-note-queue.sh` against the captured baseline and repeat the same product tests with the candidate queue source. Use kit `crates/plugin-kit-pool/tests/audio_thread.rs:162-195` and the downstream allocation-assert feature when changing callback work. If changing the pool seat directory or lock protocol, run old and new workers in separate processes and check they count the same budget.

## Existing work and verification scope

T3 Code's project and cross-project thread lists showed the following adjacent work. It was used for scope only.

- [plugin-kit #25 · X11 ignored-test docs and non-display coverage](t3-thread://v2/af4276fe-b5c3-4a60-8bea-7e672f5c2af1/mcp:launch:5150d72cd33065656e4ea7f8cb4f03b6943711a18111529dadb54d8c88201669)
- [808 #1 · plugin-branch build and test docs](t3-thread://v2/af4276fe-b5c3-4a60-8bea-7e672f5c2af1/mcp:launch:bdf040c6330aa1e3c2e8651003376563fcf7e483c58467d3d9fd5fcda6f243ee)
- [MC-79 #12 · fast always-on counterparts for ignored tests](t3-thread://v2/af4276fe-b5c3-4a60-8bea-7e672f5c2af1/mcp:launch:0ad47d5f8c54b966fb2ebd4bfa391cfbb5b5b9f011cfff9fa935e0f89cf6e9e9)
- [PF-11 · IF-20 olifant/if20-phase1 (1cb563c) merge check: ms20 tests + null tests (omarchy)](t3-thread://v2/af4276fe-b5c3-4a60-8bea-7e672f5c2af1/mcp:launch:43f6fb9cd2d74c11c7d811a41ab96bc99982c15baec493804028ed24c8e37517)
- [IF-20 #2 + #4 · Linux verification (omarchy, load ≤ 14)](t3-thread://v2/af4276fe-b5c3-4a60-8bea-7e672f5c2af1/mcp:launch:3fd4e91232924c333f0d11b14d5501b5a02044e0f658a02f39ad95668264858c)

Fleet also showed CA-72, CA-74 and IF-20 merge-readiness leases and the Vulkan battle prototype. Their thread links and additional per-repo review titles did not appear in this host's T3 title results. This report uses no findings from those jobs.

Verified on Omarchy on 2026-12-01 with Rust 1.97.1. `git ls-remote origin` confirmed main heads, 808 `plugin` and PR #26. `git worktree add --detach --no-checkout` hit an automount wait on CA-72. The review recovered with independent detached Git directories reading the pinned objects through alternates. Both sets of scratch directories were removed. The manifests, lockfiles, source comparisons and tests above read the pinned objects. The two proof commands exited zero and removed their scratch directories. They expect the downstream Git objects under `~/Code`. Set `PLUGIN_REPOS` to use a different checkout parent. The pin probe also uses the existing offline Cargo registry cache.

Fleet declined an Omarchy slot on effective RAM and nominated off-host machines on broader picks. Their leases were released without running work on them. This audit used only offline metadata and single-process `nice rustc` compiles of individual source files. Full builds, DAW sessions, Xvfb, Audio Unit packaging and performance measurements remain unproven here. The commit contains only this report and the two proof scripts. The report and proofs are in this thread's `blast-radius/` directory.
