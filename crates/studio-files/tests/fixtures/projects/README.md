# Old project files

Project files as earlier builds of nervess-studio wrote them, one per change to the saved shape
of the project, from the first model (no file header, "version 0") on. `tests/old_formats.rs`
opens every one with today's build and checks what it holds, and compares the result with the
`.expected.nervess` next to it: an old file must keep opening as the same project.

They were made by the code of the commit named in `make.sh`, not by hand: each applies
`commands.jsonl` with that commit's `studio-core` (skipping commands it did not have yet) and
saves the project the way that build did. Never edit them; add one when the format changes:

1. Bump `project::VERSION` and add the step to `project::migrate`.
2. Add a line to `make.sh` for the commit that writes the new format, and the commands that use
   what is new to `commands.jsonl` (at the end, so the older fixtures stay the same).
3. Run `make.sh`, then `UPDATE_GOLDEN=1 cargo test -p studio-files --test old_formats` to write
   the new `.expected.nervess`, and check its diff: the old fixtures' must not change.
