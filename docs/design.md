# Design

## Pipeline

`scan` builds a `Tree` -> `snapshot` stores it -> `diff` compares two trees ->
`report` or `tui` shows the result. `app` ties them together for each command.
The types in `src/model.rs` and `src/diff/mod.rs` are the contract between the
parts.

## Rules

1. **Read only.** The scanned tree is never written to, and reading it never
   downloads a cloud file.
2. **Rows add up.** For every report,
   `net == sum(changes) + sum(uncertain) + elsewhere`, and no byte is part of
   two rows.
3. **Say what is missing.** A folder that could not be read is flagged in the
   tree, stored in the snapshot, counted in every report. A folder that was
   readable in only one of two scans never shows up as growth.
4. **Same tree, same numbers.** Two scans of an unchanged folder give identical
   trees, whatever the number of threads. A file with several hard links counts
   once, at the path that sorts first.
5. **No panics** on any file name, tree shape or snapshot content. Trees can be
   deeper than the call stack, so nothing recurses along them.
6. **Guesses are marked** as `likely`.

## Tree

Sizes are allocated bytes: what the files occupy on the disk. Files of at least
1 MiB have their own node, smaller ones are summed up in their folder. This
keeps snapshots small and still names the single file that matters. The space
that folders themselves occupy is not counted.

## Attribution

Seen from the leaves up, an entry gets a row once the change that no row below
it explains reaches a threshold. Anything smaller is handed to the parent, so
many small changes surface in the closest folder that holds enough of them.
