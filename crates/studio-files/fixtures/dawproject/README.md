DAWproject test fixtures.

- `bitwig-5.0-example.xml`: the example `project.xml` saved by Bitwig Studio 5.0, from the
  README of the official repository (github.com/bitwig/dawproject, MIT licence, (c) 2020 Bitwig).
  The tests zip it with stand-in audio and plugin state.
- `features.xml`: hand-built from `Project.xsd` (DAWproject 1.0) after the scenarios of the
  official `DawProjectTest` generator (plugins, cue markers, clips, alias clips, automation,
  warped and raw-seconds audio, fades, loops), plus groups, returns, sends and generic devices.
